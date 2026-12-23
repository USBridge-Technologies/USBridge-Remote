// Package hoststat reads the host's memory, disk, uptime and network
// traffic for the client's fleet view. A value a platform cannot tell is 0.
package hoststat

import (
	"sync"
	"time"
)

// Stat is one reading. Sizes are bytes; the disk is the system drive.
type Stat struct {
	Uptime    time.Duration
	MemUsed   uint64
	MemTotal  uint64
	DiskUsed  uint64
	DiskTotal uint64
}

// Rate turns the network's running byte count into bits per second.
type Rate struct {
	mu    sync.Mutex
	at    time.Time
	bytes uint64
	last  uint64
}

// minRateWindow keeps two clients asking at once from measuring over an instant.
const minRateWindow = time.Second

// BitsPerSec is the traffic, both ways, since the previous reading.
func (r *Rate) BitsPerSec() uint64 {
	return r.update(netBytes(), time.Now())
}

func (r *Rate) update(bytes uint64, now time.Time) uint64 {
	r.mu.Lock()
	defer r.mu.Unlock()
	elapsed := now.Sub(r.at)
	if elapsed < minRateWindow {
		return r.last
	}
	// The count drops when an adapter goes away.
	if r.at.IsZero() || bytes < r.bytes {
		r.last = 0
	} else {
		r.last = uint64(float64(bytes-r.bytes) * 8 / elapsed.Seconds())
	}
	r.at, r.bytes = now, bytes
	return r.last
}
