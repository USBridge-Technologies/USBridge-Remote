package app

import (
	"errors"
	"fmt"
	"path/filepath"
	"testing"
	"time"

	"usbridge_agent/internal/config"
	"usbridge_agent/internal/netutil"
	"usbridge_agent/internal/tlshost"
)

func TestDeviceCertTickOutcome(t *testing.T) {
	const ip = "192.168.1.5"
	now := time.Date(2026, 10, 4, 12, 0, 0, 0, time.UTC)
	for _, err := range []error{nil, errors.New("boom")} {
		if gotIP, gotTime := deviceCertTickOutcome(err, ip, now); gotIP != ip || !gotTime.Equal(now) {
			t.Errorf("outcome(%v) = (%q, %v): the watchdog would ask at every poll", err, gotIP, gotTime)
		}
	}
	if gotIP, gotTime := deviceCertTickOutcome(fmt.Errorf("x: %w", errTailnetStarting), ip, now); gotIP != "" || !gotTime.IsZero() {
		t.Errorf("starting = (%q, %v), want (\"\", zero): the watchdog must ask again at once", gotIP, gotTime)
	}
}

// Without Tailscale there is the self-signed certificate only, also right
// after a Tailscale that was still starting is turned off.
func TestTickDeviceCert_SelfSignedWithoutTailscale(t *testing.T) {
	if netutil.PreferredIPv4() == "" {
		t.Skip("no LAN interface available in this sandbox to derive a preferred IPv4 from")
	}
	dir := t.TempDir()
	a := &App{cfgPath: filepath.Join(dir, "config.yaml"), cfg: config.Config{StateDir: dir}, tlsMgr: tlshost.NewManager(dir)}
	a.tailnetStarting.Store(true)
	if err := a.tickDeviceCert(t.Context()); err != nil {
		t.Fatal(err)
	}
	if st := a.CertStatus(); st.TailnetHostname != "" || st.ExpiresAt.IsZero() {
		t.Errorf("CertStatus = %+v, want the self-signed cert only", st)
	}
}
