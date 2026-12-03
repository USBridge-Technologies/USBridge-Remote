package guestauth

import (
	"context"
	"errors"
	"log"
	"strings"
	"sync"
	"time"
)

// Manager ties the local share list, request verification, live sessions and
// the cloud together. It is what the API and the host UI talk to.
type Manager struct {
	Store      *Store
	Auth       *Authenticator
	Sessions   *Sessions
	Cloud      *Cloud
	LocalAudit *LocalAuditWriter

	// DeviceName is how this machine is called in the invite e-mail.
	DeviceName func() string
	// Tailnet brings up this machine's guest node (on the USBridge-run
	// Headscale) if it is not up yet and returns the address guests reach it
	// at. nil = no guest network (tests).
	Tailnet func(ctx context.Context) (string, error)
	// OwnTailscale says guests use the owner's own Tailscale instead (the
	// Tailnet hook then returns that address and no guest node is started).
	OwnTailscale func() bool
	// Unpair removes a guest's Moonlight client certificate from the stream
	// host's trust list (and so ends what it could still stream).
	Unpair func(fingerprint string) error
	// Paid reports whether the license is Pro/Enterprise (Free: one guest).
	Paid func() bool

	regOnce sync.Once
	regErr  error

	auditMu sync.Mutex
	pending []AuditEvent
}

// FreeMaxShares is the Free tier's limit on simultaneously live shares. Local
// keys and e-mail invitations share it: both let one more person in.
const FreeMaxShares = 1

// Budget is the guest allowance as the owner sees it: Used live shares of
// either kind, out of Limit (0 = unlimited, on a paid plan).
type Budget struct {
	Used  int  `json:"used"`
	Limit int  `json:"limit"`
	Paid  bool `json:"paid"`
}

// Budget reports the guest allowance right now.
func (m *Manager) Budget(now time.Time) Budget {
	b := Budget{Used: m.Store.LiveCount(now), Paid: m.paid()}
	if !b.Paid {
		b.Limit = FreeMaxShares
	}
	return b
}

func (m *Manager) paid() bool { return m.Paid != nil && m.Paid() }

// full reports a Free machine that has no guest left to give.
func (m *Manager) full(now time.Time) bool {
	return !m.paid() && m.Store.LiveCount(now) >= FreeMaxShares
}

// ErrCloudUnavailable: an invitation needs the cloud (it sends the e-mail).
var ErrCloudUnavailable = errors.New("guestauth: cannot reach the USBridge cloud")

// Networks a share can run on; the backend hands out guest-network keys only
// for NetworkUSBridge, and the guest's app uses its own Tailscale otherwise.
const (
	NetworkUSBridge  = "usbridge"
	NetworkTailscale = "tailscale"
)

// ErrTailnetUnavailable: a guest reaches this machine over the guest network,
// which could not be brought up (no cloud, no key, node did not come online).
var ErrTailnetUnavailable = errors.New("guestauth: cannot bring up the guest network")

// NodeName is the name a guest's app registers on the guest network for a
// share; the agent lets only nodes with a live share's name through. Matches
// guestNodeName in the backend (headscale.ts).
func NodeName(shareID string) string {
	var b strings.Builder
	for _, r := range strings.ToLower(shareID) {
		if r >= 'a' && r <= 'z' || r >= '0' && r <= '9' {
			b.WriteRune(r)
		}
	}
	n := b.String()
	if len(n) > 20 {
		n = n[:20]
	}
	return "g-" + n
}

// Invite creates a share and has the cloud e-mail it. The local record is
// removed again if the cloud refuses, so nothing is left half-created.
func (m *Manager) Invite(ctx context.Context, email string, role Role, policy *Policy, expiresAt int64, requireConsent bool) (*Share, *CreateResult, error) {
	now := time.Now()
	if m.full(now) {
		return nil, nil, ErrFreeLimit
	}
	sh, err := m.Store.AddWithPolicy(email, role, policy, expiresAt, requireConsent, now)
	if err != nil {
		return nil, nil, err
	}
	if m.Cloud == nil {
		m.Store.Remove(sh.ID)
		return nil, nil, ErrCloudUnavailable
	}
	m.regOnce.Do(func() { m.regErr = m.Cloud.Register(ctx) })
	if m.regErr != nil {
		err := m.regErr
		m.regOnce = sync.Once{} // try again next time
		m.Store.Remove(sh.ID)
		return nil, nil, wrapCloud(err)
	}
	name := ""
	if m.DeviceName != nil {
		name = m.DeviceName()
	}
	network := NetworkUSBridge
	if m.OwnTailscale != nil && m.OwnTailscale() {
		network = NetworkTailscale
	}
	if err := m.Store.SetNetwork(sh.ID, network); err != nil {
		m.Store.Remove(sh.ID)
		return nil, nil, err
	}
	sh.Network = network
	res, err := m.Cloud.CreateShare(ctx, sh, name, network)
	if err != nil {
		m.Store.Remove(sh.ID)
		return nil, nil, wrapCloud(err)
	}
	// The guest network needs a live share to get its key, so it comes up now
	// and its address is added to the invitation (the guest only gets it when
	// they sign in). If it cannot, the invitation is taken back.
	if m.Tailnet != nil {
		addr, terr := m.Tailnet(ctx)
		if terr == nil {
			terr = m.Cloud.SetShareHost(ctx, sh.ID, addr)
		}
		if terr != nil {
			_ = m.Revoke(ctx, sh.ID)
			return nil, nil, errors.Join(ErrTailnetUnavailable, terr)
		}
	}
	m.Audit(AuditEvent{ShareID: sh.ID, Event: "created", TS: now.Unix(), Detail: sh.Email + " " + string(sh.Role)})
	return sh, res, nil
}

// CreateLocal creates a self-hosted local access token directly on the agent
// with a granular Policy matrix. Never contacts any cloud service.
func (m *Manager) CreateLocal(label string, policy Policy, expiresAt int64, requireConsent bool) (*Share, string, error) {
	now := time.Now()
	if m.full(now) {
		return nil, "", ErrFreeLimit
	}
	sh, tok, err := m.Store.AddLocal(label, policy, expiresAt, requireConsent, now)
	if err != nil {
		return nil, "", err
	}
	m.Audit(AuditEvent{ShareID: sh.ID, Event: "local_created", TS: now.Unix(), Detail: sh.Label})
	return sh, tok, nil
}

// UpdatePolicy updates an existing share's label, Policy matrix, consent, and
// expiry in place and logs the change to the local audit trail.
func (m *Manager) UpdatePolicy(id, label string, policy Policy, requireConsent bool, expiresAt int64) (*Share, error) {
	// Extending an expired share lets its guest back in: it needs a free slot.
	now := time.Now()
	if old := m.Store.Get(id); old != nil && !old.Live(now) && old.RevokedAt == 0 && (expiresAt == 0 || expiresAt > now.Unix()) && m.full(now) {
		return nil, ErrFreeLimit
	}
	sh, err := m.Store.UpdatePolicy(id, label, policy, requireConsent, expiresAt)
	if err != nil {
		return nil, err
	}
	m.Audit(AuditEvent{ShareID: sh.ID, Event: "policy_updated", Detail: sh.DisplayName()})
	return sh, nil
}

func wrapCloud(err error) error {
	if errors.Is(err, ErrFreeLimit) || errors.Is(err, ErrRateLimit) {
		return err
	}
	return errors.Join(ErrCloudUnavailable, err)
}

// Revoke ends a share for good: the local record decides access, so this
// takes effect at once even when the cloud is unreachable.
func (m *Manager) Revoke(ctx context.Context, id string) error {
	if err := m.Store.Revoke(id, time.Now()); err != nil {
		return err
	}
	m.Sessions.End(id, "revoked")
	m.dropCertificates(id)
	if m.Cloud != nil {
		if err := m.Cloud.RevokeShare(ctx, id); err != nil {
			// Harmless for security (the agent refuses the share regardless);
			// the cloud merely keeps handing the guest tickets that fail here.
			log.Printf("[guest] revoke %s: cloud not told: %v", id, err)
		}
	}
	return nil
}

// Delete removes a share permanently from the local store (revoking it first
// if it was still live so active sessions and certificates are cleaned up).
func (m *Manager) Delete(ctx context.Context, id string) error {
	if sh := m.Store.Get(id); sh != nil && sh.Live(time.Now()) {
		_ = m.Revoke(ctx, id)
	} else {
		m.Sessions.End(id, "deleted")
		m.dropCertificates(id)
	}
	m.Store.Remove(id)
	m.Audit(AuditEvent{ShareID: id, Event: "deleted"})
	return nil
}

// dropCertificates removes the Moonlight certificates a share paired. A
// failed removal puts the fingerprint back so the next sweep tries again.
func (m *Manager) dropCertificates(id string) {
	if m.Unpair == nil {
		return
	}
	for _, fp := range m.Store.TakeFingerprints(id) {
		if err := m.Unpair(fp); err != nil {
			log.Printf("[guest] unpair certificate of share %s: %v", id, err)
			_ = m.Store.AddFingerprint(id, fp)
		}
	}
}

// Audit writes an event to the local JSONL audit log (always, offline-safe)
// and queues it for the cloud's trail (kept for Pro/Enterprise when online).
func (m *Manager) Audit(ev AuditEvent) {
	if ev.TS == 0 {
		ev.TS = time.Now().Unix()
	}
	ev.Detail = strings.TrimSpace(ev.Detail)
	if m.LocalAudit != nil {
		var label, email string
		if ev.ShareID != "" && m.Store != nil {
			if sh := m.Store.Get(ev.ShareID); sh != nil {
				label = sh.Label
				email = sh.Email
			}
		}
		m.LocalAudit.Write(LocalAuditRecord{
			TS:      ev.TS,
			Event:   ev.Event,
			ShareID: ev.ShareID,
			Label:   label,
			Email:   email,
			Detail:  ev.Detail,
		})
	}
	m.auditMu.Lock()
	if len(m.pending) < 500 {
		m.pending = append(m.pending, ev)
	}
	m.auditMu.Unlock()
}

// FlushAudit uploads queued events; failed uploads stay queued.
func (m *Manager) FlushAudit(ctx context.Context) {
	if m.Cloud == nil || m.Paid == nil || !m.Paid() {
		m.auditMu.Lock()
		m.pending = nil
		m.auditMu.Unlock()
		return
	}
	m.auditMu.Lock()
	batch := m.pending
	m.pending = nil
	m.auditMu.Unlock()
	if len(batch) == 0 {
		return
	}
	if err := m.Cloud.PostAudit(ctx, batch); err != nil {
		m.auditMu.Lock()
		m.pending = append(batch, m.pending...)
		m.auditMu.Unlock()
	}
}

// Sweep ends sessions whose share has expired or been revoked; call it periodically.
func (m *Manager) Sweep() {
	now := time.Now()
	for _, sh := range m.Store.List() {
		if len(sh.Fingerprints) > 0 && !sh.Live(now) {
			m.dropCertificates(sh.ID)
		}
	}
	for _, sess := range m.Sessions.List() {
		sh := m.Store.Get(sess.ShareID)
		if sh == nil || !sh.Live(now) {
			m.Sessions.End(sess.ShareID, "expired")
		}
	}
}
