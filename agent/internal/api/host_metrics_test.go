package api

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"runtime"
	"testing"
	"time"
)

func readHostMetrics(t *testing.T, s *Server) map[string]any {
	t.Helper()
	rec := httptest.NewRecorder()
	s.hostMetrics(rec, httptest.NewRequest(http.MethodGet, "/api/host/metrics", nil))
	var env struct {
		Success bool           `json:"success"`
		Data    map[string]any `json:"data"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &env); err != nil || !env.Success {
		t.Fatalf("answer: %v %s", err, rec.Body)
	}
	return env.Data
}

func TestHostMetrics(t *testing.T) {
	s := &Server{}
	first := readHostMetrics(t, s)
	if v, present := first["cpu_percent"]; !present || v != nil {
		t.Errorf("cpu before the first sample = %v, want null", v)
	}
	if runtime.GOOS != "windows" {
		return
	}
	for range 40 {
		time.Sleep(100 * time.Millisecond)
		if cpu, ok := readHostMetrics(t, s)["cpu_percent"].(float64); ok {
			if cpu < 0 || cpu > 100 {
				t.Errorf("cpu = %v", cpu)
			}
			return
		}
	}
	t.Error("no load sample after 4 s")
}

func TestHostMetricsAreOwnerOnly(t *testing.T) {
	if _, open := guestCap("/api/host/metrics"); open || guestOpenPaths["/api/host/metrics"] {
		t.Error("guests must not reach the host's metrics")
	}
}
