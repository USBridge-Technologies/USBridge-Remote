package hostload

import (
	"sync"
	"time"
)

const (
	monitorInterval = 5 * time.Second
	// monitorIdle is how long sampling goes on after the last question: the
	// counters cost CPU, so nobody watching means no sampling.
	monitorIdle = time.Minute
)

// Monitor keeps a current Sample while someone keeps asking for it.
type Monitor struct {
	mu      sync.Mutex
	running bool
	asked   time.Time
	latest  *Sample
}

// Latest returns the newest sample, nil until the first one is taken (about
// a second after the first call) and on platforms without sampling.
func (m *Monitor) Latest() *Sample {
	m.mu.Lock()
	defer m.mu.Unlock()
	m.asked = time.Now()
	if !m.running {
		m.running = true
		go m.loop()
	}
	return m.latest
}

func (m *Monitor) loop() {
	r, err := newReader()
	if err != nil {
		// running stays true: the platform will not learn to sample later.
		logf("host load monitoring unavailable: %v", err)
		return
	}
	defer r.close()
	for wait := time.Second; ; wait = monitorInterval {
		time.Sleep(wait)
		sample, err := r.read()
		m.mu.Lock()
		if err == nil {
			m.latest = &sample
		}
		if time.Since(m.asked) > monitorIdle {
			m.running, m.latest = false, nil
			m.mu.Unlock()
			return
		}
		m.mu.Unlock()
	}
}
