package hoststat

import (
	"runtime"
	"testing"
	"time"
)

func TestReadThisHost(t *testing.T) {
	switch runtime.GOOS {
	case "windows", "linux", "darwin":
	default:
		t.Skip("not implemented here")
	}
	s := Read()
	if s.Uptime <= 0 || s.MemUsed == 0 || s.MemUsed > s.MemTotal || s.DiskUsed == 0 || s.DiskUsed > s.DiskTotal {
		t.Fatalf("implausible: %+v", s)
	}
}

func TestRate(t *testing.T) {
	var r Rate
	start := time.Now()
	if got := r.update(5000, start); got != 0 {
		t.Errorf("first reading = %d, want 0", got)
	}
	if got := r.update(6000, start.Add(2*time.Second)); got != 4000 {
		t.Errorf("rate = %d, want 4000", got)
	}
	if got := r.update(9000, start.Add(2100*time.Millisecond)); got != 4000 {
		t.Errorf("a second client right after = %d, want the same 4000", got)
	}
	if got := r.update(10, start.Add(4*time.Second)); got != 0 {
		t.Errorf("after the count dropped = %d, want 0", got)
	}
}
