package guestauth

import (
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"
	"time"
)

func TestPresetVFXTPN(t *testing.T) {
	p := PresetVFXTPN()
	if !p.Has(CapView) || !p.Has(CapAudio) || !p.Has(CapInput) || !p.Has(CapPenTablet) || !p.Has(CapDisplay) {
		t.Fatalf("expected core VFX caps enabled, got %#x", uint32(p.Caps))
	}
	if p.Has(CapClipToHost) || p.Has(CapClipFromHost) || p.Has(CapFileTransfer) || p.Has(CapDisks) {
		t.Fatalf("TPN strict preset must block clipboard, files, and disks; got %#x", uint32(p.Caps))
	}
	if !p.USB.AllowHID || !p.USB.AllowPenTablet {
		t.Fatalf("TPN strict preset must allow HID (incl. SpaceMouse) and Wacom pen tablet")
	}
	if p.USB.AllowMassStorage || p.USB.AllowOther {
		t.Fatalf("TPN strict preset must block Mass Storage and arbitrary USB")
	}
}

func TestLocalTokenAuthAndAudit(t *testing.T) {
	dir := t.TempDir()
	store, err := OpenStore(dir)
	if err != nil {
		t.Fatalf("OpenStore: %v", err)
	}
	now := time.Now()
	sh, tok, err := store.AddLocal("vfx-artist-01", PresetVFXTPN(), 0, false, now)
	if err != nil {
		t.Fatalf("AddLocal: %v", err)
	}
	id, secret, ok := ParseLocalToken(tok)
	if !ok || id != sh.ID || secret == "" {
		t.Fatalf("ParseLocalToken failed: ok=%v id=%q", ok, id)
	}

	auth := NewAuthenticator(store, nil, func() string { return "hw" })
	ts := strconv.FormatInt(now.Unix(), 10)
	sig := CalculateLocalHMAC("GET", "/api/status", ts, nil, secret)
	p, err := auth.VerifyLocal("GET", "/api/status", ts, sig, id, nil)
	if err != nil {
		t.Fatalf("VerifyLocal: %v", err)
	}
	if !p.Local || p.Label != "vfx-artist-01" || !p.Policy.Has(CapPenTablet) || p.Policy.Has(CapClipFromHost) {
		t.Fatalf("unexpected principal: %+v", p)
	}
	// Same-second identical GETs with HMAC must succeed (clients poll multiple
	// endpoints per second; timestamp window provides replay bounding).
	if _, err := auth.VerifyLocal("GET", "/api/status", ts, sig, id, nil); err != nil {
		t.Fatalf("expected same-second GET to succeed, got %v", err)
	}
	// Revoked share must be rejected
	if err := store.Revoke(sh.ID, now); err != nil {
		t.Fatalf("Revoke: %v", err)
	}
	sig2 := CalculateLocalHMAC("GET", "/api/video/info", ts, nil, secret)
	if _, err := auth.VerifyLocal("GET", "/api/video/info", ts, sig2, id, nil); err != ErrRevoked {
		t.Fatalf("expected ErrRevoked, got %v", err)
	}

	// Local JSONL audit log writes with 0600 permissions
	aw := NewLocalAuditWriter(dir)
	aw.Write(LocalAuditRecord{Event: "local_created", ShareID: sh.ID, Label: sh.Label})
	info, err := os.Stat(filepath.Join(dir, "audit.log"))
	if err != nil {
		t.Fatalf("stat audit.log: %v", err)
	}
	if info.Mode().Perm() != 0o600 {
		t.Fatalf("expected 0600 audit.log, got %o", info.Mode().Perm())
	}
	raw, _ := os.ReadFile(filepath.Join(dir, "audit.log"))
	if !strings.Contains(string(raw), `"local_created"`) {
		t.Fatalf("audit.log missing event: %s", raw)
	}
}

// A local token never reaches the cloud, so it must not make the agent dial the
// signal relay or bring up the guest network (both are refused for it).
func TestLiveCloudCountSkipsLocalTokens(t *testing.T) {
	store, err := OpenStore(t.TempDir())
	if err != nil {
		t.Fatalf("OpenStore: %v", err)
	}
	now := time.Now()
	if _, _, err := store.AddLocal("bench", PresetVFXTPN(), 0, false, now); err != nil {
		t.Fatalf("AddLocal: %v", err)
	}
	if got := store.LiveCount(now); got != 1 {
		t.Fatalf("LiveCount = %d, want 1", got)
	}
	if got := store.LiveCloudCount(now); got != 0 {
		t.Fatalf("LiveCloudCount with only a local token = %d, want 0", got)
	}
	if _, err := store.Add("guest@example.test", RoleViewer, 0, false, now); err != nil {
		t.Fatalf("Add: %v", err)
	}
	if got := store.LiveCloudCount(now); got != 1 {
		t.Fatalf("LiveCloudCount with a cloud share = %d, want 1", got)
	}
}

// Local keys and e-mail invitations draw on one guest allowance: Free has one,
// a paid plan has no limit.
func TestGuestBudgetIsSharedByLocalKeysAndInvitations(t *testing.T) {
	store, err := OpenStore(t.TempDir())
	if err != nil {
		t.Fatalf("OpenStore: %v", err)
	}
	paid := false
	m := &Manager{Store: store, Sessions: NewSessions(nil, nil, nil), Paid: func() bool { return paid }}
	now := time.Now()

	if b := m.Budget(now); b != (Budget{Used: 0, Limit: 1}) {
		t.Fatalf("empty Free budget = %+v", b)
	}
	if _, err := store.Add("guest@example.test", RoleViewer, 0, false, now); err != nil {
		t.Fatalf("Add: %v", err)
	}
	if b := m.Budget(now); b != (Budget{Used: 1, Limit: 1}) {
		t.Fatalf("Free budget with an invitation = %+v", b)
	}
	if _, _, err := m.CreateLocal("bench", PresetVFXTPN(), 0, false); err != ErrFreeLimit {
		t.Fatalf("CreateLocal on a full Free budget: err = %v, want ErrFreeLimit", err)
	}

	paid = true
	if _, _, err := m.CreateLocal("bench", PresetVFXTPN(), 0, false); err != nil {
		t.Fatalf("CreateLocal on Pro: %v", err)
	}
	if b := m.Budget(now); b != (Budget{Used: 2, Limit: 0, Paid: true}) {
		t.Fatalf("Pro budget = %+v", b)
	}
}

// Extending an expired share on a full Free budget would let a second guest in.
func TestExtendingAnExpiredShareNeedsAFreeSlot(t *testing.T) {
	store, err := OpenStore(t.TempDir())
	if err != nil {
		t.Fatalf("OpenStore: %v", err)
	}
	m := &Manager{Store: store, Sessions: NewSessions(nil, nil, nil)}
	past := time.Now().Add(-2 * time.Hour)
	old, _, err := store.AddLocal("old", PresetVFXTPN(), past.Add(time.Hour).Unix(), false, past)
	if err != nil {
		t.Fatalf("AddLocal: %v", err)
	}
	if _, _, err := m.CreateLocal("new", PresetVFXTPN(), 0, false); err != nil {
		t.Fatalf("CreateLocal: %v", err)
	}
	if _, err := m.UpdatePolicy(old.ID, "old", PresetVFXTPN(), false, 0); err != ErrFreeLimit {
		t.Fatalf("extend with no free slot: err = %v, want ErrFreeLimit", err)
	}
}

func TestShareAccessKinds(t *testing.T) {
	cases := []struct {
		sh   Share
		want string
	}{
		{Share{Local: true}, AccessLocal},
		{Share{Email: "g@example.test", Network: NetworkUSBridge}, AccessHeadscale},
		{Share{Email: "g@example.test"}, AccessHeadscale},
		{Share{Email: "g@example.test", Network: NetworkTailscale}, AccessTailscale},
	}
	for _, c := range cases {
		if got := c.sh.Access(); got != c.want {
			t.Errorf("%+v Access() = %q, want %q", c.sh, got, c.want)
		}
	}
}
