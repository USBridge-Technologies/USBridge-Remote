package api

import (
	"net/http"
	"runtime"

	"usbridge_agent/internal/hoststat"
)

// AgentVersion is this engine's version, set by app.Start. (Not taken from
// adminapi, which imports this package through update.)
var AgentVersion string

// hostMetrics is the client's fleet view of this machine. A percentage is
// absent (null) when it is not known, which is not the same as 0.
type hostMetrics struct {
	Version          string   `json:"version"`
	OS               string   `json:"os"`
	UptimeSec        int64    `json:"uptime_sec"`
	CPUPercent       *float64 `json:"cpu_percent"`
	GPUPercent       *float64 `json:"gpu_percent"`
	GPUEncodePercent *float64 `json:"gpu_encode_percent"`
	MemUsed          uint64   `json:"mem_used"`
	MemTotal         uint64   `json:"mem_total"`
	DiskUsed         uint64   `json:"disk_used"`
	DiskTotal        uint64   `json:"disk_total"`
	NetBitsPerSec    uint64   `json:"net_bits_per_sec"`
}

// hostMetrics implements GET /api/host/metrics. Owner-only: it is absent
// from routeCaps.
func (s *Server) hostMetrics(w http.ResponseWriter, _ *http.Request) {
	stat := hoststat.Read()
	m := hostMetrics{
		Version:       AgentVersion,
		OS:            runtime.GOOS,
		UptimeSec:     int64(stat.Uptime.Seconds()),
		MemUsed:       stat.MemUsed,
		MemTotal:      stat.MemTotal,
		DiskUsed:      stat.DiskUsed,
		DiskTotal:     stat.DiskTotal,
		NetBitsPerSec: s.netRate.BitsPerSec(),
	}
	if load := s.hostLoad.Latest(); load != nil {
		m.CPUPercent = &load.CPU
		engine := func(names ...string) *float64 {
			for _, name := range names {
				if v, ok := load.GPU[name]; ok {
					return &v
				}
			}
			return nil
		}
		m.GPUPercent = engine("3d")
		// AMD has one block for encoding and decoding.
		m.GPUEncodePercent = engine("encode", "codec")
	}
	s.ok(w, "host_metrics", m)
}
