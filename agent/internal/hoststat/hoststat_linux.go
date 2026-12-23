package hoststat

import (
	"os"
	"strconv"
	"strings"
	"time"
)

func Read() Stat {
	var s Stat
	if data, err := os.ReadFile("/proc/uptime"); err == nil {
		s.Uptime = parseUptime(string(data))
	}
	if data, err := os.ReadFile("/proc/meminfo"); err == nil {
		s.MemUsed, s.MemTotal = parseMeminfo(string(data))
	}
	s.DiskUsed, s.DiskTotal = rootDisk()
	return s
}

func parseUptime(text string) time.Duration {
	first, _, _ := strings.Cut(strings.TrimSpace(text), " ")
	seconds, _ := strconv.ParseFloat(first, 64)
	return time.Duration(seconds * float64(time.Second))
}

func parseMeminfo(text string) (used, total uint64) {
	var available uint64
	for line := range strings.Lines(text) {
		f := strings.Fields(line)
		if len(f) < 2 {
			continue
		}
		kib, _ := strconv.ParseUint(f[1], 10, 64)
		switch f[0] {
		case "MemTotal:":
			total = kib * 1024
		case "MemAvailable:":
			available = kib * 1024
		}
	}
	return total - min(available, total), total
}

func netBytes() uint64 {
	data, err := os.ReadFile("/proc/net/dev")
	if err != nil {
		return 0
	}
	return sumNetDev(string(data), func(name string) bool {
		// Only adapters with hardware behind them: bridges and VPNs carry
		// the same bytes a second time.
		_, err := os.Stat("/sys/class/net/" + name + "/device")
		return err == nil
	})
}

func sumNetDev(text string, physical func(string) bool) uint64 {
	var sum uint64
	for line := range strings.Lines(text) {
		name, rest, ok := strings.Cut(line, ":")
		f := strings.Fields(rest)
		if !ok || len(f) < 9 || !physical(strings.TrimSpace(name)) {
			continue
		}
		in, _ := strconv.ParseUint(f[0], 10, 64)
		out, _ := strconv.ParseUint(f[8], 10, 64)
		sum += in + out
	}
	return sum
}
