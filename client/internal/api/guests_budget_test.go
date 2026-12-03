package api

import (
	"encoding/json"
	"testing"
)

// A newer agent reports how each guest gets in and the allowance; an older
// agent or a KVM reports neither, and the client works both out.
func TestGuestAccessAndBudgetFromNewAndOldHosts(t *testing.T) {
	var newer GuestList
	if err := json.Unmarshal([]byte(`{"guests":[
		{"id":"a","email":"g@example.test","access":"tailscale","live":true},
		{"id":"b","label":"bench","local":true,"access":"local","live":true}],
		"live":2,"free_limit":1,"paid":true,"budget":{"used":2,"limit":0,"paid":true}}`), &newer); err != nil {
		t.Fatal(err)
	}
	if got := newer.Guests[0].AccessKind(); got != GuestAccessTailscale {
		t.Errorf("invitation access = %q", got)
	}
	if got := newer.Guests[1]; got.AccessKind() != GuestAccessLocal || got.Name() != "bench" {
		t.Errorf("local key = %q %q", got.AccessKind(), got.Name())
	}
	if b := newer.GuestBudget(); b != (GuestBudget{Used: 2, Paid: true}) || b.Full() {
		t.Errorf("Pro budget = %+v full=%v", b, b.Full())
	}

	var older GuestList
	if err := json.Unmarshal([]byte(`{"guests":[{"id":"a","email":"g@example.test","live":true}],"live":1,"free_limit":1,"paid":false}`), &older); err != nil {
		t.Fatal(err)
	}
	if got := older.Guests[0].AccessKind(); got != GuestAccessHeadscale {
		t.Errorf("older host's invitation access = %q, want headscale", got)
	}
	if b := older.GuestBudget(); b != (GuestBudget{Used: 1, Limit: 1}) || !b.Full() {
		t.Errorf("older host's Free budget = %+v full=%v", b, b.Full())
	}
}
