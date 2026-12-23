package hoststat

import (
	"testing"
	"time"
)

func TestParsers(t *testing.T) {
	if got := parseUptime("90.5 12.0\n"); got != 90500*time.Millisecond {
		t.Errorf("uptime = %v", got)
	}
	used, total := parseMeminfo("MemTotal: 100 kB\nMemFree: 1 kB\nMemAvailable: 60 kB\n")
	if used != 40*1024 || total != 100*1024 {
		t.Errorf("memory = %d/%d", used, total)
	}
	dev := "Inter-|   Receive\n face |bytes\n  eth0: 10 0 0 0 0 0 0 0 5 0 0 0 0 0 0 0\n    lo: 99 0 0 0 0 0 0 0 99 0 0 0 0 0 0 0\n"
	if got := sumNetDev(dev, func(n string) bool { return n == "eth0" }); got != 15 {
		t.Errorf("net = %d", got)
	}
}
