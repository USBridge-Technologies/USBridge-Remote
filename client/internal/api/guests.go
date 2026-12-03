package api

import (
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"strings"
	"time"
)

// GuestInviteTimeout bounds InviteGuest. Creating a share brings the host's
// guest node up on the USBridge Headscale, which on a KVM board means starting
// a second tailscaled and registering it (15-30 s); the client's usual 8 s
// budget cut that off every time, and the host then revoked the half-made
// invitation when the connection dropped.
const GuestInviteTimeout = 150 * time.Second

// Guest access on an agent (agent/internal/api/guest.go) or a KVM
// (usbridge/web/guest.go). All of these are owner calls -- signed with the
// master key; an older agent or KVM answers 404.

// Guest is one share as the agent reports it.
type Guest struct {
	ID             string `json:"id"`
	Email          string `json:"email"`
	// Label names a local key (it has no e-mail).
	Label string `json:"label"`
	Local bool   `json:"local"`
	// Access is how the guest gets in: GuestAccessHeadscale or
	// GuestAccessTailscale for an e-mail invitation, GuestAccessLocal for a
	// key. Empty from an older agent or a KVM: see AccessKind.
	Role           string `json:"role"`
	RequireConsent bool   `json:"require_consent"`
	ExpiresAt      int64  `json:"expires_at"`
	CreatedAt      int64  `json:"created_at"`
	RevokedAt      int64  `json:"revoked_at"`
	LastSeenAt     int64  `json:"last_seen_at"`
	Live           bool   `json:"live"`
	// Session is "pending" while the guest waits for the host's OK, "allowed"
	// while connected, "" otherwise.
	Session string `json:"session"`
	// Status is the cloud's view: "invited" until the guest signs in, then "accepted".
	Status     string `json:"status"`
	AcceptedAt int64  `json:"accepted_at"`
	Access     string `json:"access"`
}

// How a guest reaches the shared computer (agent guestauth.Share.Access).
const (
	GuestAccessHeadscale = "headscale"
	GuestAccessTailscale = "tailscale"
	GuestAccessLocal     = "local"
)

// AccessKind is Access, filled in for hosts that don't report it: there a
// share is a local key when it says so, an e-mail invitation over the
// USBridge guest network (Headscale) otherwise.
func (g Guest) AccessKind() string {
	switch {
	case g.Access != "":
		return g.Access
	case g.Local:
		return GuestAccessLocal
	}
	return GuestAccessHeadscale
}

// Name is who the share is for: the invited e-mail, or a local key's label.
func (g Guest) Name() string {
	if g.Email != "" {
		return g.Email
	}
	if g.Label != "" {
		return g.Label
	}
	return g.ID
}

// GuestBudget is the guest allowance local keys and e-mail invitations share:
// Used live shares out of Limit (0 = unlimited, on a paid plan).
type GuestBudget struct {
	Used  int  `json:"used"`
	Limit int  `json:"limit"`
	Paid  bool `json:"paid"`
}

// Full reports a Free plan with no guest left to give.
func (b GuestBudget) Full() bool { return !b.Paid && b.Limit > 0 && b.Used >= b.Limit }

// GuestList is GET /api/guests.
type GuestList struct {
	Guests    []Guest `json:"guests"`
	Live      int     `json:"live"`
	FreeLimit int     `json:"free_limit"`
	Paid      bool    `json:"paid"`
	// Budget is reported by newer agents; see GuestBudget for the rest.
	Budget *GuestBudget `json:"budget"`
}

// GuestBudget is the host's guest allowance, worked out from the older
// fields when it doesn't report one.
func (l *GuestList) GuestBudget() GuestBudget {
	if l.Budget != nil {
		return *l.Budget
	}
	b := GuestBudget{Used: l.Live, Paid: l.Paid}
	if !l.Paid {
		b.Limit = l.FreeLimit
		if b.Limit == 0 {
			b.Limit = 1
		}
	}
	return b
}

// GuestInvite is what the owner chooses when sharing.
type GuestInvite struct {
	Email string `json:"email"`
	Role  string `json:"role"` // viewer | operator | technician
	// Policy, when set, is the checkbox matrix and takes the place of Role.
	Policy *GuestPolicy `json:"policy,omitempty"`
	// ExpiresIn is seconds from now; 0 = no end date.
	ExpiresIn      int64 `json:"expires_in"`
	RequireConsent bool  `json:"require_consent"`
}

// Errors the owner UI tells apart.
var (
	ErrGuestFreeLimit   = errors.New("the free plan allows one guest")
	ErrGuestCloudDown   = errors.New("cannot reach the USBridge cloud to send the invitation")
	ErrGuestRateLimit   = errors.New("too many invitations, try again later")
	ErrGuestUnsupported = errors.New("this agent does not support guest access")
	// ErrGuestNetwork: the shared computer could not bring up the network its
	// guests join (the invitation was not created).
	ErrGuestNetwork = errors.New("this computer could not set up the guest network")
)

func (c *USBClient) guestCall(method, endpoint string, body any, out any) error {
	return c.guestCallTimeout(method, endpoint, body, out, 0)
}

// guestCallTimeout is guestCall with its own HTTP budget (0 = the client's usual one).
func (c *USBClient) guestCallTimeout(method, endpoint string, body any, out any, timeout time.Duration) error {
	var raw []byte
	if body != nil {
		raw, _ = json.Marshal(body)
	}
	var resp []byte
	var err error
	if timeout > 0 && method == "POST" {
		resp, err = c.PostRawWithTimeout(endpoint, raw, timeout)
	} else {
		resp, err = c.makeRequest(method, endpoint, raw)
	}
	if err != nil {
		return mapGuestError(err)
	}
	var env struct {
		Success bool            `json:"success"`
		Message string          `json:"message"`
		Error   string          `json:"error"`
		Data    json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal(resp, &env); err != nil {
		return fmt.Errorf("failed to parse response: %v", err)
	}
	if !env.Success {
		return guestCodeError(env.Message, fmt.Errorf("%s", env.Message))
	}
	if out != nil && len(env.Data) > 0 {
		return json.Unmarshal(env.Data, out)
	}
	return nil
}

// ListGuests returns the agent's shares and whether the plan is paid.
func (c *USBClient) ListGuests() (*GuestList, error) {
	var out GuestList
	if err := c.guestCall("GET", "/api/guests", nil, &out); err != nil {
		return nil, err
	}
	return &out, nil
}

// InviteGuest shares the agent with an e-mail address; the invitation is mailed by the cloud.
func (c *USBClient) InviteGuest(inv GuestInvite) (inviteURL string, mailSent bool, err error) {
	var out struct {
		InviteURL string `json:"invite_url"`
		MailSent  bool   `json:"mail_sent"`
	}
	if err = c.guestCallTimeout("POST", "/api/guests", inv, &out, GuestInviteTimeout); err != nil {
		return "", false, err
	}
	return out.InviteURL, out.MailSent, nil
}

// GuestHello starts (or continues) this guest's session on the agent and says
// where it stands: "allowed", "pending" (the person at the computer has not
// answered) or "denied". Every other guest call needs it to be "allowed".
func (c *USBClient) GuestHello() (string, error) {
	raw, err := c.PostRaw("/api/guest/hello", []byte("{}"))
	if err != nil {
		return "", err
	}
	var env struct {
		Data struct {
			State string `json:"state"`
		} `json:"data"`
	}
	if err := json.Unmarshal(raw, &env); err != nil {
		return "", err
	}
	return strings.ToLower(env.Data.State), nil
}

// RevokeGuest ends a share for good.
func (c *USBClient) RevokeGuest(id string) error {
	return c.guestCall("DELETE", "/api/guests/"+url.PathEscape(id), nil, nil)
}

// EndGuestSession disconnects a guest now but keeps the share.
func (c *USBClient) EndGuestSession(id string) error {
	return c.guestCall("POST", "/api/guests/"+url.PathEscape(id)+"/end", nil, nil)
}

// DecideGuest answers a guest's pending request to connect.
func (c *USBClient) DecideGuest(id string, allow bool) error {
	return c.guestCall("POST", "/api/guests/"+url.PathEscape(id)+"/decide", map[string]bool{"allow": allow}, nil)
}

// mapGuestError turns makeRequest's "HTTP error 402: {json}" into a typed
// error: the agent answers its refusals with a non-200 status and the code in
// the JSON body's message.
func mapGuestError(err error) error {
	msg := err.Error()
	if strings.Contains(msg, "HTTP error 404") || strings.Contains(msg, "HTTP error 501") {
		return ErrGuestUnsupported
	}
	if i := strings.Index(msg, "{"); i >= 0 {
		var env struct {
			Message string `json:"message"`
			Error   string `json:"error"`
		}
		if json.Unmarshal([]byte(msg[i:]), &env) == nil {
			if code := env.Message; code != "" {
				return guestCodeError(code, err)
			} else if env.Error != "" {
				return guestCodeError(env.Error, err)
			}
		}
	}
	return err
}

func guestCodeError(code string, fallback error) error {
	switch code {
	case "free_limit":
		return ErrGuestFreeLimit
	case "cloud_unavailable":
		return ErrGuestCloudDown
	case "rate_limit":
		return ErrGuestRateLimit
	case "guest_access_off":
		return ErrGuestUnsupported
	case "tailscale_key_required", "tailscale_key_invalid", "tailnet_unavailable":
		return ErrGuestNetwork
	}
	return fallback
}
