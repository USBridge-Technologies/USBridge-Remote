package service

import (
	"testing"
	"time"

	"usbridge-client/internal/guestclient"
)

func TestMoonlightService_NeedsEmbeddedTailnetForGuestEvenWithSystemTailscale(t *testing.T) {
	systemTailscaleMu.Lock()
	prevAt, prevOK := systemTailscaleAt, systemTailscaleOK
	systemTailscaleAt = time.Now()
	systemTailscaleOK = true
	systemTailscaleMu.Unlock()
	defer func() {
		systemTailscaleMu.Lock()
		systemTailscaleAt = prevAt
		systemTailscaleOK = prevOK
		systemTailscaleMu.Unlock()
	}()

	ts := NewTailscaleService()
	ms := &MoonlightService{tailscaleSvc: ts}

	// Owner session on 100.x: system Tailscale handles it when SystemTailscaleUp() is true.
	if ms.needsEmbeddedTailnet("100.64.0.1") {
		t.Fatal("owner session should use system Tailscale when SystemTailscaleUp() is true")
	}

	// Guest session on 100.x: ephemeral Headscale tailnet is unreachable via system Tailscale,
	// so it MUST always route through the embedded tsnet node.
	ms.SetGuestSession(&guestclient.Session{})
	if !ms.needsEmbeddedTailnet("100.64.0.1") {
		t.Fatal("guest session must use embedded tsnet even when SystemTailscaleUp() is true")
	}
}
