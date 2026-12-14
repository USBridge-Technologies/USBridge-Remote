package service

import (
	"testing"

	"tailscale.com/ipn/ipnstate"
)

func TestTailscaleStatusFromIPN_AuthURLOverridesStaleRunning(t *testing.T) {
	// Normal Running node with no AuthURL -> LoggedIn=true, Running=true.
	st := tailscaleStatusFromIPN(&ipnstate.Status{
		BackendState: "Running",
	})
	if !st.LoggedIn || !st.Running || st.Backend != "Running" {
		t.Fatalf("normal Running: got %+v, want LoggedIn=true Running=true Backend=Running", st)
	}

	// Stale cached netmap: BackendState="Running" while control issued an AuthURL
	// (machineAuthorized=false) -> must report NeedsLogin / LoggedIn=false so the
	// header toggle turns off and auto sign-in can re-auth.
	stale := tailscaleStatusFromIPN(&ipnstate.Status{
		BackendState: "Running",
		AuthURL:      "https://login.tailscale.com/a/example",
	})
	if stale.LoggedIn || stale.Running || stale.Backend != "NeedsLogin" {
		t.Fatalf("stale Running with AuthURL: got %+v, want LoggedIn=false Running=false Backend=NeedsLogin", stale)
	}
}
