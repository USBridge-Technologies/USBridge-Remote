//go:build !(js && wasm)

package service

import (
	"context"
	"crypto/tls"
	"fmt"
	"net"
	"net/http"
	"net/netip"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"

	"tailscale.com/client/local"
	"tailscale.com/ipn/ipnstate"
	"tailscale.com/tailcfg"
	"tailscale.com/tsnet"

	"github.com/sirupsen/logrus"
)

type TailscaleStatus struct {
	Running   bool
	LoggedIn  bool
	Backend   string
	Self      TailscalePeer
	Peers     []TailscalePeer
	Userspace bool
}

type TailscalePeer struct {
	ID        string
	HostName  string
	DNSName   string
	OS        string
	Online    bool
	Active    bool
	IP4       string
	UserLogin string
	Relay     string
	CurAddr   string
	Addrs     []string
}

// TailscaleService always runs Tailscale in userspace (tsnet) mode — a Go-only
// WireGuard/netstack embedded in the app, no kernel TUN or system daemon
// required on any platform.
type TailscaleService struct {
	mu             sync.Mutex
	server         *tsnet.Server
	latestAuthURL  string
	authURLHandler func(string)
	// loginDoneHandler runs when a sign-in opened in the browser completes
	// (watchSignIn); watchingSignIn keeps one watcher at a time.
	loginDoneHandler   func()
	watchingSignIn     bool
	lastBackendState   string
	recoveringIdentity bool

	// lastLoginStart is when StartLogin last began an interactive login; a
	// second press right after it reuses the pending sign-in instead of
	// resetting the node.
	lastLoginStart time.Time

	// Guest node (NewGuestTailscaleService); zero for the user's own node.
	controlURL string
	authKey    string
	hostname   string
	// ownControl: the control server the user's own node was started with
	// (OwnControlURL at the time), so a switch can tell it must restart.
	ownControl string
}

func NewTailscaleService() *TailscaleService {
	return &TailscaleService{}
}

// NewGuestTailscaleService is the node a guest connects through: it joins the
// USBridge-run Headscale (controlURL) with a one-use key from the guest's
// ticket, under its own name and state directory, so it never touches the
// user's own Tailscale login.
func NewGuestTailscaleService(controlURL, authKey, hostname string) *TailscaleService {
	return &TailscaleService{controlURL: controlURL, authKey: authKey, hostname: hostname}
}

func (s *TailscaleService) Start(ctx context.Context) error {
	_, err := s.serverInstance()
	return err
}

func (s *TailscaleService) Stop() error {
	s.mu.Lock()
	server := s.server
	s.server = nil
	s.mu.Unlock()

	if server != nil {
		logrus.Info("🛰️ [Tailscale] Stopping tsnet server...")
		// Attempt a clean logout before closing so the coordination server
		// immediately deregisters this node instead of waiting for a timeout.
		func() {
			ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
			defer cancel()
			lc, err := server.LocalClient()
			if err == nil {
				_ = lc.Logout(ctx)
			}
		}()
		return server.Close()
	}
	return nil
}

// Reset closes the user's own node without signing it out, when its control
// server changed (SetOwnControlURL): the next use starts a node on the new
// one, and the old server's login stays in its own state directory.
func (s *TailscaleService) Reset() {
	s.mu.Lock()
	server := s.server
	if s.controlURL != "" || server == nil || s.ownControl == OwnControlURL() {
		s.mu.Unlock()
		return
	}
	s.server = nil
	s.mu.Unlock()
	logrus.Infof("🛰️ [Tailscale] control server changed, restarting the node")
	_ = server.Close()
}

func (s *TailscaleService) Status(ctx context.Context) (status *TailscaleStatus, err error) {
	defer func() {
		if r := recover(); r != nil {
			logrus.Errorf("🔥 PANIC in TailscaleService.Status: %v", r)
			err = fmt.Errorf("panic in tailscale status: %v", r)
		}
	}()

	// Don't auto-start the tsnet server during a status check.
	// Only query the local client if the server was already explicitly started.
	s.mu.Lock()
	serverStarted := s.server != nil
	s.mu.Unlock()
	if !serverStarted {
		return &TailscaleStatus{Running: false}, nil
	}

	refreshAndroidDefaultRouteInterface()
	lc, err := s.localClient()
	if err != nil {
		return &TailscaleStatus{Running: false}, nil
	}
	if ctx == nil {
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(context.Background(), 5*time.Second)
		defer cancel()
	}
	state, err := lc.Status(ctx)
	if err != nil || state == nil {
		return &TailscaleStatus{Running: false}, nil
	}

	out := tailscaleStatusFromIPN(state)

	s.mu.Lock()
	if s.lastBackendState != out.Backend {
		logrus.Infof("🛰️ [Tailscale] State transition: %s -> %s", s.lastBackendState, out.Backend)
		s.lastBackendState = out.Backend
	}
	s.mu.Unlock()

	if state.Self != nil {
		out.Self = s.convertPeer(state, state.Self)
	}

	for _, key := range state.Peers() {
		peer := state.Peer[key]
		if peer == nil {
			continue
		}
		out.Peers = append(out.Peers, s.convertPeer(state, peer))
	}

	return out, nil
}

func tailscaleStatusFromIPN(state *ipnstate.Status) *TailscaleStatus {
	if state == nil {
		return &TailscaleStatus{Running: false}
	}
	backend := strings.TrimSpace(state.BackendState)
	hasAuthURL := strings.TrimSpace(state.AuthURL) != ""
	// A node resumed from a cached netmap (nm=true) can report Running even
	// after control rejects it with machineAuthorized=false and issues an
	// AuthURL. An active AuthURL always means re-authentication is required.
	loggedIn := backend != "" && backend != "NeedsLogin" && backend != "NoState" && !hasAuthURL
	running := backend == "Running" && !hasAuthURL
	if hasAuthURL && backend == "Running" {
		backend = "NeedsLogin"
	}
	return &TailscaleStatus{
		Running:   running,
		LoggedIn:  loggedIn,
		Backend:   backend,
		Userspace: !state.TUN,
	}
}

func (s *TailscaleService) convertPeer(st *ipnstate.Status, p *ipnstate.PeerStatus) TailscalePeer {
	return TailscalePeer{
		ID:        string(p.ID),
		HostName:  strings.TrimSpace(p.HostName),
		DNSName:   trimDotSuffix(p.DNSName),
		OS:        strings.TrimSpace(p.OS),
		Online:    p.Online,
		Active:    p.Active,
		IP4:       firstAddr(p.TailscaleIPs),
		UserLogin: userLogin(st, p.UserID),
		Relay:     p.Relay,
		CurAddr:   p.CurAddr,
		Addrs:     p.Addrs,
	}
}

// WaitForPeerReachable repeatedly tries to open (and immediately close) a
// real TCP connection to tailscaleIP:port through tsnet, returning as soon
// as one attempt succeeds or maxWait elapses. Meant to run right before the
// *first* real network call after a reconnect, in place of just firing that
// call straight away.
//
// This used to check ipnstate.PeerStatus's Online/CurAddr/Relay fields
// instead of actually dialing -- cheaper, but confirmed live it was the
// wrong signal: after a DERP home-relay change on our own node, Status()
// already reported the peer Online (control-plane/netmap catches up fast)
// while a real dial to it still hung for the full 20s (data-plane path
// hadn't actually re-converged yet) -- so the old check returned instantly
// and let GetServerInfo() eat that 20s timeout anyway, defeating the entire
// point. A real bounded dial is the only way to ask the question that
// actually matters: "would a connection right now actually work". This is
// the synchronous version of WarmUpPeer, which already tried to pre-dial
// for exactly this reason but never being awaited meant Moonlight's own
// serverinfo call routinely won the race against it.
//
// Never blocks past maxWait even if every attempt fails: the real call that
// follows afterward is still the source of truth and can succeed or fail on
// its own -- this just avoids wasting a fixed 20s timeout when a cheap
// bounded dial loop would have shown the path wasn't back yet after 1-2s.
// In the common case (peer already reachable) this costs one fast dial, not
// the full maxWait.
func (s *TailscaleService) WaitForPeerReachable(ctx context.Context, tailscaleIP, port string, maxWait time.Duration) {
	if tailscaleIP == "" {
		return
	}
	srv, err := s.serverInstance()
	if err != nil {
		return
	}
	addr := net.JoinHostPort(tailscaleIP, port)
	deadline := time.Now().Add(maxWait)
	for {
		dialCtx, cancel := context.WithTimeout(ctx, 1500*time.Millisecond)
		conn, dialErr := srv.Dial(dialCtx, "tcp", addr)
		cancel()
		if dialErr == nil {
			conn.Close()
			return
		}
		if !time.Now().Before(deadline) {
			return
		}
		select {
		case <-ctx.Done():
			return
		case <-time.After(300 * time.Millisecond):
		}
	}
}

func (s *TailscaleService) StartLogin(ctx context.Context) (string, error) {
	refreshAndroidDefaultRouteInterface()
	lc, err := s.localClient()
	if err != nil {
		return "", err
	}
	// A node key left by an earlier sign-in (say Google) makes the control
	// server refuse a different account (Microsoft): "device with nodekey
	// ... already exists; please log out explicitly". We are not signed in
	// here, so log out explicitly first and sign in with a fresh key. A
	// press within a minute of the last start keeps the pending sign-in. So does
	// an AuthURL tsnet already issued on its own (and the app already opened):
	// logging out would invalidate that page and open a second one.
	s.mu.Lock()
	recent := time.Since(s.lastLoginStart) < time.Minute
	s.lastLoginStart = time.Now()
	s.mu.Unlock()
	if st, serr := lc.Status(ctx); !recent && serr == nil && st != nil && strings.TrimSpace(st.BackendState) == "NeedsLogin" && strings.TrimSpace(st.AuthURL) == "" {
		if lerr := lc.Logout(ctx); lerr != nil {
			logrus.WithError(lerr).Debug("🛰️ [Tailscale] logout before a new sign-in failed (continuing)")
		} else {
			logrus.Info("🛰️ [Tailscale] cleared the previous node key before signing in")
		}
		s.setLatestAuthURL("")
	}
	_ = lc.StartLoginInteractive(ctx)
	deadline := time.Now().Add(30 * time.Second)
	for time.Now().Before(deadline) {
		status, err := lc.Status(ctx)
		if err == nil && status != nil {
			if url := strings.TrimSpace(status.AuthURL); url != "" {
				// Feed it through the same setLatestAuthURL/authURLHandler
				// path SetAuthURLHandler's callers rely on, instead of
				// leaving them dependent on handleUserLogf scraping this
				// same URL back out of tsnet's log stream -- which it does
				// via UserLogf, but a fresh interactive login triggered by
				// an explicit re-login (as opposed to tsnet's own
				// once-per-process-lifetime auto-login) can log the AuthURL
				// through the internal Logf stream instead, which
				// handleUserLogf never sees. Status() here is the actual
				// source of truth either way, so use it directly rather
				// than hoping the log line shows up on the right stream.
				s.setLatestAuthURL(url)
				return url, nil
			}
			if strings.TrimSpace(status.BackendState) == "Running" && strings.TrimSpace(status.AuthURL) == "" {
				return "", nil
			}
		}
		time.Sleep(500 * time.Millisecond)
	}
	return "", fmt.Errorf("auth URL timeout")
}

func (s *TailscaleService) Logout(ctx context.Context) error {
	lc, err := s.localClient()
	if err != nil {
		return err
	}
	return lc.Logout(ctx)
}

func (s *TailscaleService) HTTPClient() (*http.Client, error) {
	srv, err := s.serverInstance()
	if err != nil {
		return nil, err
	}

	client := srv.HTTPClient()
	if t, ok := client.Transport.(*http.Transport); ok {
		t.Proxy = http.ProxyURL(nil)
		t.TLSNextProto = make(map[string]func(authority string, c *tls.Conn) http.RoundTripper)
	}
	return client, nil
}

// WarmUpPeer proactively dials a Tailscale peer via tsnet to trigger the
// WireGuard handshake before Moonlight tries to use it for HTTP.
func (s *TailscaleService) WarmUpPeer(tailscaleIP string) {
	srv, err := s.serverInstance()
	if err != nil {
		return
	}
	go func() {
		ctx, cancel := context.WithTimeout(context.Background(), 6*time.Second)
		defer cancel()
		httpPort, _ := MoonlightPorts()
		conn, err := srv.Dial(ctx, "tcp", net.JoinHostPort(tailscaleIP, strconv.Itoa(httpPort)))
		if err == nil {
			conn.Close()
		}
		logrus.Debugf("🛰️ [tsnet] peer warmup %s:%d done (err=%v)", tailscaleIP, httpPort, err)
	}()
}

// WaitUntilReady blocks until the tsnet node is online (Running state) or
// the context expires.
func (s *TailscaleService) WaitUntilReady(ctx context.Context) error {
	srv, err := s.serverInstance()
	if err != nil {
		return err
	}
	_, err = srv.Up(ctx)
	return err
}

// ResolveLoginState starts the node and waits (up to maxWait) for tsnet to
// finish reading its saved state, then reports whether it is signed in.
// Status() on a node that was never started, or one still in NoState, says
// "signed out" even when a valid session sits on disk, and a sign-in started
// on that answer forces a needless browser login.
func (s *TailscaleService) ResolveLoginState(ctx context.Context, maxWait time.Duration) (bool, error) {
	if _, err := s.serverInstance(); err != nil {
		return false, err
	}
	deadline := time.Now().Add(maxWait)
	for {
		st, err := s.Status(ctx)
		if err == nil && st != nil {
			if b := st.Backend; b != "" && b != "NoState" {
				return st.LoggedIn, nil
			}
		}
		if !time.Now().Before(deadline) {
			return false, nil
		}
		select {
		case <-ctx.Done():
			return false, ctx.Err()
		case <-time.After(200 * time.Millisecond):
		}
	}
}

// WaitForPeer waits (up to maxWait) until tailscaleIP is a peer in the node's
// network map. A node resumed from its saved state reports Running at once on
// the netmap cached on disk, which can hold no peers; a dial made before
// control sends the fresh map has no route through the tunnel and hangs
// until its timeout. Returns early on any non-tailnet address.
func (s *TailscaleService) WaitForPeer(ctx context.Context, tailscaleIP string, maxWait time.Duration) bool {
	ip, err := netip.ParseAddr(strings.TrimSpace(tailscaleIP))
	if err != nil {
		return false
	}
	deadline := time.Now().Add(maxWait)
	for {
		if srv, err := s.serverInstance(); err == nil {
			if lc, err := srv.LocalClient(); err == nil {
				if st, err := lc.Status(ctx); err == nil && st != nil {
					for _, key := range st.Peers() {
						if p := st.Peer[key]; p != nil && slices.Contains(p.TailscaleIPs, ip) {
							return true
						}
					}
				}
			}
		}
		if !time.Now().Before(deadline) {
			logrus.Warnf("🛰️ [Tailscale] %s is not in the network map after %s", ip, maxWait)
			return false
		}
		select {
		case <-ctx.Done():
			return false
		case <-time.After(200 * time.Millisecond):
		}
	}
}

func (s *TailscaleService) ValidateAddress(raw string) error { return nil }

func (s *TailscaleService) TailnetIPv4(ctx context.Context) (ip string, err error) {
	defer func() {
		if r := recover(); r != nil {
			logrus.Errorf("🔥 PANIC in TailscaleService.TailnetIPv4: %v", r)
			err = fmt.Errorf("panic in tailnet ipv4: %v", r)
		}
	}()

	lc, err := s.localClient()
	if err != nil {
		return "", err
	}
	if ctx == nil {
		ctx = context.Background()
	}
	st, err := lc.Status(ctx)
	if err != nil || st.Self == nil {
		return "", fmt.Errorf("status failed")
	}
	return firstAddr(st.Self.TailscaleIPs), nil
}

func (s *TailscaleService) RefreshNetwork() {
	logrus.Info("🛰️ [Tailscale] Refreshing network state...")
	refreshAndroidDefaultRouteInterface()

	s.mu.Lock()
	srv := s.server
	s.mu.Unlock()

	if srv != nil {
		logrus.Debug("🛰️ [Tailscale] tsnet server re-discovery triggered via netmon update")
	}
}

// VideoRelayDebugInfo returns a human-readable string describing the tsnet
// peer path for bridgeHost, for diagnostic logging when no video frames arrive.
func (s *TailscaleService) VideoRelayDebugInfo(bridgeHost string) string {
	if bridgeHost == "" {
		return "tsnet"
	}
	cleanBridge := strings.Split(bridgeHost, ":")[0]

	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if st, err := s.Status(ctx); err == nil && st != nil {
		for _, peer := range st.Peers {
			if peer.IP4 == cleanBridge || strings.Contains(peer.DNSName, cleanBridge) || peer.HostName == cleanBridge {
				if peer.CurAddr != "" {
					return fmt.Sprintf("tsnet: direct via %s", peer.CurAddr)
				} else if peer.Relay != "" {
					return fmt.Sprintf("tsnet: DERP via %s", peer.Relay)
				}
				return "tsnet: routing unknown"
			}
		}
	}

	return "tsnet"
}

// GetPeerDirectIP returns the non-Tailscale (LAN/direct) IP of a peer when
// both nodes are on the same local network, as seen via the tsnet peer list.
// Returns "" when the peer is only reachable via DERP relay (different networks).
// Used so C-level sockets (which bypass tsnet's netstack) can reach the peer
// directly over the LAN instead of needing a tsnet proxy.
func (s *TailscaleService) GetPeerDirectIP(tailscaleIP string) string {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	st, err := s.Status(ctx)
	if err != nil || st == nil {
		return ""
	}
	for _, peer := range st.Peers {
		if peer.IP4 != tailscaleIP {
			continue
		}

		var candidates []string

		// CurAddr is the active endpoint, e.g. "192.168.1.108:41641"
		if peer.CurAddr != "" {
			if host, _, err := net.SplitHostPort(peer.CurAddr); err == nil {
				candidates = append(candidates, host)
			}
		}
		// Also look in Addrs list
		for _, addr := range peer.Addrs {
			if host, _, err := net.SplitHostPort(addr); err == nil {
				candidates = append(candidates, host)
			}
		}
		logrus.Debugf("🎯 [Tailscale] tsnet peer %s candidates: %v", tailscaleIP, candidates)

		// Filter and prioritize candidates
		var bestIP string
		maxPriority := -1

		for _, ipStr := range candidates {
			ip := net.ParseIP(ipStr)
			if ip == nil || ip.IsLoopback() || strings.HasPrefix(ipStr, "100.") || strings.Contains(ipStr, ":") {
				continue
			}

			priority := 0
			if strings.HasPrefix(ipStr, "192.168.") {
				priority = 10
			} else if strings.HasPrefix(ipStr, "10.") {
				priority = 8
			} else if strings.HasPrefix(ipStr, "172.") {
				// 172.16.x.x to 172.31.x.x is private, but let's just prefer others
				priority = 5
			}

			if priority > maxPriority {
				maxPriority = priority
				bestIP = ipStr
			}
		}

		if bestIP != "" {
			logrus.Infof("🎯 [Tailscale] Selected best direct IP %s for peer %s (priority %d)", bestIP, tailscaleIP, maxPriority)
			return bestIP
		}
		break
	}
	return ""
}

// Dial reaches addr through this service's embedded tsnet stack instead of
// the kernel's own BSD sockets -- needed for anything (like usbpass.Attach's
// AES control-plane connection) that has to reach a 100.x tailnet IP the OS
// itself can't route to without a real system-level Tailscale VPN. Same
// mechanism moonlight_tsnet_proxy.go already uses for the video/control
// streams, exposed here for other client-side dialers to reuse directly.
func (s *TailscaleService) Dial(ctx context.Context, network, addr string) (net.Conn, error) {
	srv, err := s.serverInstance()
	if err != nil {
		return nil, fmt.Errorf("tsnet: %w", err)
	}
	return srv.Dial(ctx, network, addr)
}

func (s *TailscaleService) serverInstance() (*tsnet.Server, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.server != nil {
		return s.server, nil
	}

	initAndroidTailscaleUserspace()

	// The NanoKVM streams 1392-byte video packets over the tailnet: raise the
	// userspace tunnel's MTU from 1280 to fit them (1500 minus WireGuard and
	// the outer UDP/IPv4 headers); the host's tailscaled does the same.
	if os.Getenv("TS_DEBUG_MTU") == "" {
		os.Setenv("TS_DEBUG_MTU", "1440")
	}

	appName, nodeName := "usbridge-client", "usbridge-client"
	controlURL := s.controlURL
	if s.controlURL != "" {
		appName, nodeName = "usbridge-guest", s.hostname
	}
	stateDir := tailscaleStateDir(appName)
	if s.controlURL == "" {
		// The user's own node: Tailscale, or their own Headscale (each with
		// its own identity, see ownControlStateSubdir).
		controlURL = OwnControlURL()
		s.ownControl = controlURL
		stateDir = filepath.Join(filepath.Dir(stateDir), ownControlStateSubdir(controlURL))
	}
	if s.controlURL != "" {
		// One-use key, ephemeral node: nothing to resume, and a stale identity
		// from an earlier session would only get in the way of the new key.
		_ = os.RemoveAll(stateDir)
	}
	logrus.Infof("🛰️ [Tailscale] State directory: %s", stateDir)
	if err := os.MkdirAll(stateDir, 0755); err != nil {
		logrus.WithError(err).Errorf("🛰️ [Tailscale] Failed to create state directory: %s", stateDir)
	}

	s.server = &tsnet.Server{
		Dir:        stateDir,
		Hostname:   nodeName,
		ControlURL: controlURL,
		AuthKey:    s.authKey,
		UserLogf:   s.handleUserLogf,
		// Logf is required for tsnet's own internal diagnostics (netstack,
		// magicsock, wgengine, and — critically — the compiled ACL packet
		// filter's accept/drop decisions on outbound dials). Without it,
		// an ACL denying a specific destination port is indistinguishable
		// from any other "connection refused" in the app's own logs.
		Logf: s.handleInternalLogf,
		// Ephemeral=true: the node is automatically removed from the Tailscale
		// coordination server when it disconnects. This prevents zombie "offline"
		// entries from accumulating in the peer list and causing repeated failed
		// WireGuard handshake retries. Auth credentials are preserved in the
		// state directory and re-used on the next connection.
		Ephemeral: true,
	}

	logrus.Info("🛰️ [Tailscale] Starting tsnet server...")
	if err := s.server.Start(); err != nil {
		logrus.WithError(err).Error("🛰️ [Tailscale] Failed to start tsnet server")
		return nil, err
	}
	logrus.Info("🛰️ [Tailscale] tsnet server started successfully")
	// The in-memory LocalAPI needs no token, but without OmitAuth every request
	// asks safesocket for the macOS sameuserproof token, which execs lsof
	// (denied by the iOS sandbox) on each Status poll.
	if lc, err := s.server.LocalClient(); err == nil {
		lc.OmitAuth = true
		go logPeerPaths(lc)
	}
	return s.server, nil
}

func (s *TailscaleService) localClient() (*tsnetLocalClient, error) {
	srv, err := s.serverInstance()
	if err != nil {
		return nil, err
	}
	lc, err := srv.LocalClient()
	if err != nil {
		return nil, err
	}
	return &tsnetLocalClient{Client: lc}, nil
}

type tsnetLocalClient struct{ *local.Client }

func (s *TailscaleService) handleUserLogf(format string, args ...any) {
	msg := fmt.Sprintf(format, args...)
	if strings.Contains(msg, "https://login.tailscale.com") {
		for _, p := range strings.Fields(msg) {
			if strings.HasPrefix(p, "https://") {
				s.setLatestAuthURL(p)
			}
		}
	}
	logrus.Infof("📡 [Tailscale/User] %s", msg)
}

// handleInternalLogf receives tsnet's own internal diagnostics (netstack,
// magicsock, wgengine, ...) — notably the compiled ACL packet filter's
// accept/drop decisions on outbound dials. Without it, an ACL denying a
// destination port is indistinguishable from any other "connection refused"
// in the app's own logs.
func (s *TailscaleService) handleInternalLogf(format string, args ...any) {
	msg := fmt.Sprintf(format, args...)
	logrus.Infof("🛰️ [Tailscale/Internal] %s", msg)

	// A persisted node identity (in the on-disk state dir) can outlive the
	// registration the coordination server actually holds for it — most
	// commonly because Stop() calls LocalClient.Logout() (or the server is
	// Ephemeral and got reaped after a previous disconnect) but leaves the
	// state files on disk untouched. On the next Start(), tsnet resumes that
	// now-dead identity and PollNetMap comes back "404: node not found"
	// forever, retried with growing backoff, with no way to recover short of
	// wiping app data. Detect that specific failure and self-heal once: drop
	// the stale identity and let tsnet re-run interactive login from scratch
	// (SetAuthURLHandler/setLatestAuthURL already surfaces the new login URL
	// to the user automatically on Android).
	if strings.Contains(msg, "node not found") {
		s.mu.Lock()
		already := s.recoveringIdentity
		if !already {
			s.recoveringIdentity = true
		}
		s.mu.Unlock()

		if !already {
			logrus.Warn("🛰️ [Tailscale] Detected stale node identity (404 node not found) — resetting local state and re-authenticating")
			go s.recoverStaleIdentity()
		}
	}
}

// recoverStaleIdentity tears down the current tsnet server, wipes its on-disk
// state directory, and starts a fresh server so tsnet performs a brand-new
// interactive login instead of endlessly retrying a node identity the
// coordination server no longer recognizes.
func (s *TailscaleService) recoverStaleIdentity() {
	defer func() {
		s.mu.Lock()
		s.recoveringIdentity = false
		s.mu.Unlock()
	}()

	if err := s.Stop(); err != nil {
		logrus.WithError(err).Warn("🛰️ [Tailscale] Error stopping tsnet server during identity recovery")
	}

	stateDir := tailscaleStateDir("usbridge-client")
	if err := os.RemoveAll(stateDir); err != nil {
		logrus.WithError(err).Errorf("🛰️ [Tailscale] Failed to clear stale state directory: %s", stateDir)
		return
	}
	logrus.Infof("🛰️ [Tailscale] Cleared stale state directory: %s", stateDir)

	if _, err := s.serverInstance(); err != nil {
		logrus.WithError(err).Error("🛰️ [Tailscale] Failed to restart tsnet server after identity recovery")
	}
}

// SetAuthURLHandler registers a callback invoked whenever tsnet produces a new
// interactive-login AuthURL, regardless of which caller (the explicit Sign-In
// button, or an incidental first touch of the server by WarmUpPeer/
// WaitUntilReady/HTTPClient/TailnetIPv4) triggered it. tsnet only auto-starts
// an interactive login once, on the very first Start() of the server's
// lifetime — whichever of those callers happens to get there first "wins" and
// silently owns that one attempt. Centralizing the browser-open here, keyed
// purely off "a genuinely new URL appeared," is what makes the login surface
// reliably instead of depending on which caller's own polling loop (if any)
// happened to be watching at the right moment.
func (s *TailscaleService) SetAuthURLHandler(fn func(string)) {
	s.mu.Lock()
	s.authURLHandler = fn
	s.mu.Unlock()
}

func (s *TailscaleService) setLatestAuthURL(u string) {
	s.mu.Lock()
	alreadyHave := s.latestAuthURL == u
	s.latestAuthURL = u
	handler := s.authURLHandler
	s.mu.Unlock()

	if !alreadyHave && u != "" {
		logrus.Infof("🔗 [Tailscale] New AuthURL: %s", u)
		if runtime.GOOS == "android" || runtime.GOOS == "ios" {
			logrus.Info("🌐 [Tailscale] opening the sign-in page over the app")
			if !OpenSignInPage(u) {
				logrus.Error("❌ [Tailscale] could not open the sign-in page")
			}
		}
		if handler != nil {
			handler(u)
		}
		go s.watchSignIn()
	}
}

// SetLoginDoneHandler registers a callback run once a sign-in opened in the
// browser completes, so the UI (the Tailscale toggle) catches up without
// another tap.
func (s *TailscaleService) SetLoginDoneHandler(fn func()) {
	s.mu.Lock()
	s.loginDoneHandler = fn
	s.mu.Unlock()
}

// watchSignIn waits for the sign-in just opened in the browser to finish,
// then brings the app back from the browser (Android: closes the Custom Tab)
// and tells the UI.
func (s *TailscaleService) watchSignIn() {
	s.mu.Lock()
	if s.watchingSignIn {
		s.mu.Unlock()
		return
	}
	s.watchingSignIn = true
	s.mu.Unlock()
	defer func() {
		s.mu.Lock()
		s.watchingSignIn = false
		s.mu.Unlock()
	}()

	deadline := time.Now().Add(10 * time.Minute)
	for time.Now().Before(deadline) {
		time.Sleep(time.Second)
		ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		st, err := s.Status(ctx)
		cancel()
		if err != nil || st == nil || !st.LoggedIn {
			continue
		}
		logrus.Info("🛰️ [Tailscale] sign-in completed")
		s.mu.Lock()
		s.latestAuthURL = ""
		done := s.loginDoneHandler
		s.mu.Unlock()
		CloseSignInPage()
		if done != nil {
			done()
		}
		return
	}
}

func tailscaleStateDir(appName string) string {
	if runtime.GOOS == "android" {
		dir, err := getAndroidFilesDir()
		if err == nil && dir != "" {
			return filepath.Join(dir, appName, "tailscale")
		}
		logrus.Warnf("tailscale android: getAndroidFilesDir() failed or empty, using fallback: %v", err)
	}
	base, _ := os.UserConfigDir()
	return filepath.Join(base, appName, "tailscale")
}
func firstAddr(values []netip.Addr) string {
	for _, v := range values {
		if v.Is4() {
			return v.String()
		}
	}
	return ""
}

func trimDotSuffix(v string) string { return strings.TrimSuffix(v, ".") }

func userLogin(st *ipnstate.Status, id tailcfg.UserID) string {
	if st == nil || st.User == nil {
		return ""
	}
	if u, ok := st.User[id]; ok {
		return u.LoginName
	}
	return ""
}

// logPeerPaths logs, while a peer is carrying traffic, whether the path to it is direct
// (CurAddr) or a DERP relay, with the endpoints this node advertises and the peer's, so a
// stream that goes through the relay shows why no direct path was found. Quiet otherwise.
func logPeerPaths(lc *local.Client) {
	var last string
	for {
		time.Sleep(5 * time.Second)
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		st, err := lc.Status(ctx)
		cancel()
		if err != nil || st == nil {
			continue
		}
		for _, p := range st.Peer {
			if !p.Active {
				continue
			}
			path := "none"
			switch {
			case p.CurAddr != "":
				path = "direct " + p.CurAddr
			case p.Relay != "":
				path = "DERP " + p.Relay
			}
			var self []string
			if st.Self != nil {
				self = st.Self.Addrs
			}
			line := fmt.Sprintf("peer %s path=%s peerAddrs=%v selfAddrs=%v", p.HostName, path, p.Addrs, self)
			if line != last {
				last = line
				logrus.Infof("🛰️ [Tailscale] %s", line)
			}
		}
	}
}
