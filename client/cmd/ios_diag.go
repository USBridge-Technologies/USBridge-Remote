//go:build ios

package main

import (
	"bytes"
	"fmt"
	"os"
	"runtime"
	"runtime/pprof"
	"sort"
	"strings"
	"syscall"
	"time"

	"fyne.io/fyne/v2"
	"github.com/google/pprof/profile"
	"github.com/sirupsen/logrus"
)

// startIOSDiagnostics logs, once a second, process CPU use, goroutine count and
// how long the UI thread takes to run a queued callback. While CPU is high it
// also samples which goroutines are running or runnable, so a busy-loop shows
// up in the syslog as a function name.
func startIOSDiagnostics() {
	// Six Ps on the A11 mean idle threads being woken and parked for every
	// packet handed between goroutines; four keep the same throughput.
	if os.Getenv("GOMAXPROCS") == "" && runtime.NumCPU() > 4 {
		runtime.GOMAXPROCS(4)
	}
	go func() {
		time.Sleep(5 * time.Second) // let the fyne app come up before queueing UI callbacks
		var lastCPU time.Duration
		var lastPaints, lastPaintNs int64
		var lastProf, lastHot time.Time
		last := time.Now()
		for range time.Tick(time.Second) {
			var ru syscall.Rusage
			_ = syscall.Getrusage(syscall.RUSAGE_SELF, &ru)
			cpu := time.Duration(ru.Utime.Nano() + ru.Stime.Nano())
			now := time.Now()
			pct := 100 * float64(cpu-lastCPU) / float64(now.Sub(last))
			lastCPU, last = cpu, now

			paints, paintNs := fyne.DiagPaintCount.Load(), fyne.DiagPaintNanos.Load()
			dp, dns := paints-lastPaints, paintNs-lastPaintNs
			lastPaints, lastPaintNs = paints, paintNs

			if pct > 40 && time.Since(lastProf) > 45*time.Second {
				lastProf = time.Now()
				go logCPUProfile(5 * time.Second)
			}

			lat := uiLatency()
			if pct > 40 || lat > 150*time.Millisecond || dp > 30 {
				hot := ""
				if time.Since(lastHot) > 10*time.Second { // Stack(all) stops the world
					lastHot = time.Now()
					hot = hotGoroutines()
				}
				logrus.Warnf("[diag] cpu=%.0f%% goroutines=%d ui-latency=%v paints/s=%d paint-ms/s=%d hot: %s",
					pct, runtime.NumGoroutine(), lat.Round(time.Millisecond), dp, dns/1e6, hot)
			}
		}
	}()
}

// uiLatency measures how long fyne's UI thread takes to run a queued callback.
func uiLatency() (d time.Duration) {
	defer func() {
		if recover() != nil {
			d = 0
		}
	}()
	done := make(chan struct{})
	start := time.Now()
	fyne.Do(func() { close(done) })
	select {
	case <-done:
		return time.Since(start)
	case <-time.After(5 * time.Second):
		return 5 * time.Second
	}
}

// hotGoroutines takes a few goroutine dumps and counts the top frame of every
// goroutine that is running or runnable.
func hotGoroutines() string {
	counts := map[string]int{}
	buf := make([]byte, 1<<20)
	for i := 0; i < 10; i++ {
		n := runtime.Stack(buf, true)
		for _, g := range strings.Split(string(buf[:n]), "\n\n") {
			lines := strings.SplitN(g, "\n", 3)
			if len(lines) < 2 {
				continue
			}
			st := lines[0]
			if !strings.Contains(st, "[running") && !strings.Contains(st, "[runnable") {
				continue
			}
			fn := lines[1]
			if j := strings.LastIndex(fn, "("); j > 0 {
				fn = fn[:j]
			}
			if len(lines) > 2 { // top frame's file:line
				loc := strings.TrimSpace(strings.SplitN(lines[2], "\n", 2)[0])
				if k := strings.Index(loc, " +0x"); k > 0 {
					loc = loc[:k]
				}
				fn += " @" + loc[strings.LastIndex(loc, "/")+1:]
			}
			if strings.Contains(fn, "hotGoroutines") || strings.HasPrefix(fn, "runtime.Stack") {
				continue
			}
			counts[st[strings.Index(st, "[")+1:strings.Index(st, "]")]+" "+fn]++
		}
		time.Sleep(20 * time.Millisecond)
	}
	type kv struct {
		k string
		v int
	}
	var all []kv
	for k, v := range counts {
		all = append(all, kv{k, v})
	}
	sort.Slice(all, func(a, b int) bool { return all[a].v > all[b].v })
	var out []string
	for i, e := range all {
		if i == 6 {
			break
		}
		out = append(out, fmt.Sprintf("%dx %s", e.v, e.k))
	}
	return strings.Join(out, " | ")
}

// logCPUProfile profiles the process for d and logs where the CPU time went:
// the hottest leaf functions and the hottest functions including their callees.
func logCPUProfile(d time.Duration) {
	var buf bytes.Buffer
	if err := pprof.StartCPUProfile(&buf); err != nil {
		logrus.Warnf("[prof] cannot start: %v", err)
		return
	}
	time.Sleep(d)
	pprof.StopCPUProfile()
	p, err := profile.ParseData(buf.Bytes())
	if err != nil || len(p.SampleType) < 2 {
		logrus.Warnf("[prof] cannot parse: %v", err)
		return
	}
	flat, cum := map[string]int64{}, map[string]int64{}
	var total int64
	for _, smp := range p.Sample {
		v := smp.Value[1] // cpu nanoseconds
		total += v
		if len(smp.Location) > 0 && len(smp.Location[0].Line) > 0 {
			flat[smp.Location[0].Line[0].Function.Name] += v
		}
		seen := map[string]bool{}
		for _, loc := range smp.Location {
			for _, ln := range loc.Line {
				if n := ln.Function.Name; !seen[n] {
					seen[n] = true
					cum[n] += v
				}
			}
		}
	}
	logrus.Warnf("[prof] %v window, cpu=%dms (%.0f%% of one core) flat: %s", d, total/1e6,
		100*float64(total)/float64(d), topN(flat, total, 14))
	logrus.Warnf("[prof] cum: %s", topN(cum, total, 22))
}

func topN(m map[string]int64, total int64, n int) string {
	type kv struct {
		k string
		v int64
	}
	var all []kv
	for k, v := range m {
		all = append(all, kv{k, v})
	}
	sort.Slice(all, func(a, b int) bool { return all[a].v > all[b].v })
	var out []string
	for i, e := range all {
		if i == n {
			break
		}
		name := e.k
		if j := strings.LastIndex(name, "/"); j >= 0 {
			name = name[j+1:]
		}
		out = append(out, fmt.Sprintf("%d%% %s", 100*e.v/max(total, 1), name))
	}
	return strings.Join(out, " | ")
}
