//go:build ios

package main

import (
	"fmt"
	"runtime"
	"sort"
	"strings"
	"syscall"
	"time"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

// startIOSDiagnostics logs, once a second, process CPU use, goroutine count and
// how long the UI thread takes to run a queued callback. While CPU is high it
// also samples which goroutines are running or runnable, so a busy-loop shows
// up in the syslog as a function name.
func startIOSDiagnostics() {
	go func() {
		time.Sleep(5 * time.Second) // let the fyne app come up before queueing UI callbacks
		var lastCPU time.Duration
		var lastPaints, lastPaintNs int64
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

			lat := uiLatency()
			if pct > 40 || lat > 150*time.Millisecond || dp > 30 {
				logrus.Warnf("[diag] cpu=%.0f%% goroutines=%d ui-latency=%v paints/s=%d paint-ms/s=%d hot: %s",
					pct, runtime.NumGoroutine(), lat.Round(time.Millisecond), dp, dns/1e6, hotGoroutines())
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
