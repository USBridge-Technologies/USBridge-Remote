package adminapi

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"net/url"
	"sync"
	"time"

	"usbridge_agent/internal/account"
	"usbridge_agent/internal/config"
	"usbridge_agent/internal/guestauth"
	"usbridge_agent/internal/entitlement"
	"usbridge_agent/internal/streamhost"
	"usbridge_agent/internal/tailscale"
	"usbridge_agent/internal/tlshost"
	"usbridge_agent/internal/usbpass"
)

// Client is a thin RPC client for Server. A single Client value satisfies
// all three interfaces internal/ui.Window needs (token, perms, ts) — it can
// be passed to ui.NewWindow in place of *app.App/*permissions.Service/
// *tailscale.Service.
type Client struct {
	httpClient *http.Client
	base       string

	mu          sync.Mutex
	authHandler func(string)
	streamStop  chan struct{}
}

// Dial connects to the admin socket at socketPath and confirms a server is
// actually listening (via /ping) before returning. A non-nil error means
// no instance is running there — the caller should proceed to start its
// own engine rather than treating this as fatal.
func Dial(socketPath string) (*Client, error) {
	c := &Client{
		base: "http://admin",
		// No client-wide Timeout: the long-lived /ts/auth-stream request
		// must be allowed to stay open indefinitely. Regular request/response
		// calls get their own bounded context in do() instead.
		httpClient: &http.Client{
			Transport: &http.Transport{
				DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
					return dial(ctx, socketPath)
				},
			},
		},
	}

	ctx, cancel := context.WithTimeout(context.Background(), 750*time.Millisecond)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.base+"/ping", nil)
	if err != nil {
		return nil, err
	}
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("admin socket ping: unexpected status %d", resp.StatusCode)
	}
	return c, nil
}

// Close stops the auth-URL stream goroutine (if started) and idle connections.
func (c *Client) Close() {
	c.mu.Lock()
	if c.streamStop != nil {
		close(c.streamStop)
		c.streamStop = nil
	}
	c.mu.Unlock()
	c.httpClient.CloseIdleConnections()
}

func (c *Client) do(method, path string, body any, out any) error {
	var reader *bytes.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			return err
		}
		reader = bytes.NewReader(b)
	} else {
		reader = bytes.NewReader(nil)
	}
	// 90s covers the slowest calls (RequestAccessibility/RequestKMSCapture
	// wait on an interactive pkexec/polkit prompt) with headroom; ordinary
	// calls return in milliseconds.
	ctx, cancel := context.WithTimeout(context.Background(), 90*time.Second)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, method, c.base+path, reader)
	if err != nil {
		return err
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	resp, err := c.httpClient.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()

	if resp.StatusCode != http.StatusOK {
		var eb errorBody
		_ = json.NewDecoder(resp.Body).Decode(&eb)
		if eb.Error == "" {
			eb.Error = fmt.Sprintf("admin request failed: status %d", resp.StatusCode)
		}
		return fmt.Errorf("%s", eb.Error)
	}
	if out == nil {
		return nil
	}
	return json.NewDecoder(resp.Body).Decode(out)
}

// CurrentConfig fetches the engine's live config — used once at GUI startup
// in place of the cfg a locally-owned App would already have in hand.
func (c *Client) CurrentConfig() (config.Config, error) {
	var cfg config.Config
	err := c.do(http.MethodGet, "/config", nil, &cfg)
	return cfg, err
}

// --- TokenBackend ---

func (c *Client) RegenerateMasterKey() (config.Config, error) {
	var cfg config.Config
	err := c.do(http.MethodPost, "/token/regenerate-master-key", nil, &cfg)
	return cfg, err
}

func (c *Client) SaveConfig(cfg config.Config) error {
	return c.do(http.MethodPost, "/token/save-config", cfg, nil)
}

func (c *Client) SunshineCaptureMode() string {
	var body captureModeBody
	_ = c.do(http.MethodGet, "/token/capture-mode", nil, &body)
	return body.Mode
}

func (c *Client) SetSunshineCaptureMode(mode string) error {
	return c.do(http.MethodPost, "/token/capture-mode", captureModeBody{Mode: mode}, nil)
}

func (c *Client) KMSCaptureGranted() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/kms-granted", nil, &body)
	return body.Value
}

func (c *Client) RequestKMSCapture() bool {
	var body boolBody
	_ = c.do(http.MethodPost, "/token/request-kms", nil, &body)
	return body.Value
}

func (c *Client) KMSCaptureTargetPath() string {
	var body stringBody
	_ = c.do(http.MethodGet, "/token/kms-capexec-path", nil, &body)
	return body.Value
}

func (c *Client) RecheckKMSCapture() bool {
	var body boolBody
	_ = c.do(http.MethodPost, "/token/kms-recheck", nil, &body)
	return body.Value
}

func (c *Client) GPUClockLockSupported() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/gpu-clock-lock-supported", nil, &body)
	return body.Value
}

func (c *Client) NvidiaPowerPrefsSupported() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/nvidia-power-prefs-supported", nil, &body)
	return body.Value
}

func (c *Client) LockGPUClocksEnabled() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/gpu-clock-lock-enabled", nil, &body)
	return body.Value
}

func (c *Client) SetLockGPUClocksEnabled(enabled bool) error {
	return c.do(http.MethodPost, "/token/gpu-clock-lock-enabled", boolBody{Value: enabled}, nil)
}

func (c *Client) NvencTwoPassEnabled() bool {
	body := boolBody{Value: false}
	_ = c.do(http.MethodGet, "/token/nvenc-two-pass", nil, &body)
	return body.Value
}

func (c *Client) SetNvencTwoPass(enabled bool) error {
	return c.do(http.MethodPost, "/token/nvenc-two-pass", boolBody{Value: enabled}, nil)
}

func (c *Client) AWDLDisableDuringStreamingSupported() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/awdl-disable-supported", nil, &body)
	return body.Value
}

func (c *Client) AWDLDisableDuringStreamingEnabled() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/awdl-disable-enabled", nil, &body)
	return body.Value
}

func (c *Client) SetAWDLDisableDuringStreaming(enabled bool) error {
	return c.do(http.MethodPost, "/token/awdl-disable-enabled", boolBody{Value: enabled}, nil)
}

func (c *Client) AWDLSudoersPreview() string {
	var body stringBody
	_ = c.do(http.MethodGet, "/token/awdl-sudoers-preview", nil, &body)
	return body.Value
}

func (c *Client) GPUs() []config.GPUInfo {
	var gpus []config.GPUInfo
	_ = c.do(http.MethodGet, "/token/gpus", nil, &gpus)
	return gpus
}

func (c *Client) NvidiaPowerMode() string {
	body := stringBody{Value: "max"}
	_ = c.do(http.MethodGet, "/token/nvidia-power-mode", nil, &body)
	return body.Value
}

func (c *Client) SetNvidiaPowerMode(mode string) error {
	return c.do(http.MethodPost, "/token/nvidia-power-mode", stringBody{Value: mode}, nil)
}

func (c *Client) StreamerAutoUpdateEnabled() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/streamer-auto-update", nil, &body)
	return body.Value
}

func (c *Client) SetStreamerAutoUpdate(enabled bool) error {
	return c.do(http.MethodPost, "/token/streamer-auto-update", boolBody{Value: enabled}, nil)
}

func (c *Client) SnoozeStreamerUpdate(version string) error {
	return c.do(http.MethodPost, "/token/snooze-streamer-update", stringBody{Value: version}, nil)
}

func (c *Client) GuestPending() []guestauth.Session {
	var out []guestauth.Session
	_ = c.do(http.MethodGet, "/token/guest-pending", nil, &out)
	return out
}

func (c *Client) GuestDecide(shareID string, allow bool) error {
	return c.do(http.MethodPost, "/token/guest-decide", struct {
		ShareID string `json:"share_id"`
		Allow   bool   `json:"allow"`
	}{shareID, allow}, nil)
}

func (c *Client) RemoteWindowLockEnabled() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/remote-window-lock", nil, &body)
	return body.Value
}

func (c *Client) SetRemoteWindowLock(enabled bool) error {
	return c.do(http.MethodPost, "/token/remote-window-lock", boolBody{Value: enabled}, nil)
}

func (c *Client) RestartSunshine() error {
	return c.do(http.MethodPost, "/token/restart-sunshine", nil, nil)
}

func (c *Client) SendSAS() error {
	return c.do(http.MethodPost, "/token/send-sas", nil, nil)
}

// RelinquishEngine asks the instance on the other end of this socket to
// gracefully step down from owning the engine -- see
// app.App.RelinquishEngine's doc comment and enginelock.go's
// evictEngineLockHolder, the only caller.
func (c *Client) RelinquishEngine() error {
	return c.do(http.MethodPost, "/engine/relinquish", nil, nil)
}

func (c *Client) ListSunshineClients() ([]streamhost.Client, error) {
	var clients []streamhost.Client
	err := c.do(http.MethodGet, "/token/clients", nil, &clients)
	return clients, err
}

func (c *Client) HostApps() ([]streamhost.HostApp, error) {
	var apps []streamhost.HostApp
	err := c.do(http.MethodGet, "/token/apps", nil, &apps)
	return apps, err
}

func (c *Client) SetHostApps(apps []streamhost.HostApp) (bool, error) {
	var res hostAppsResult
	err := c.do(http.MethodPost, "/token/apps", apps, &res)
	return res.Pending, err
}

func (c *Client) UnpairSunshineClient(uniqueID string) error {
	return c.do(http.MethodPost, "/token/unpair", unpairBody{UniqueID: uniqueID}, nil)
}

func (c *Client) SubmitMoonlightPIN(pin string) error {
	return c.do(http.MethodPost, "/token/pin", pinBody{PIN: pin}, nil)
}

func (c *Client) UpdateListenAddr(host string, port int) (config.Config, error) {
	var cfg config.Config
	err := c.do(http.MethodPost, "/token/listen-addr", listenAddrBody{Host: host, Port: port}, &cfg)
	return cfg, err
}

func (c *Client) UpdateTLSAddr(port int, enabled bool) (config.Config, error) {
	var cfg config.Config
	err := c.do(http.MethodPost, "/token/tls-addr", tlsAddrBody{Port: port, Enabled: enabled}, &cfg)
	return cfg, err
}

func (c *Client) SetTailscaleControlURL(url string) (config.Config, error) {
	var cfg config.Config
	err := c.do(http.MethodPost, "/token/tailscale-control-url", controlURLBody{URL: url}, &cfg)
	return cfg, err
}

func (c *Client) UpdateSunshinePort(port int) (config.Config, error) {
	var cfg config.Config
	err := c.do(http.MethodPost, "/token/sunshine-port", sunshinePortBody{Port: port}, &cfg)
	return cfg, err
}

func (c *Client) UpdateSunshineStreamAddr(host string, streamPort int) (config.Config, error) {
	var cfg config.Config
	err := c.do(http.MethodPost, "/token/sunshine-stream-addr", sunshineStreamAddrBody{Host: host, StreamPort: streamPort}, &cfg)
	return cfg, err
}

// adminCredentials caches the streaming host's admin user/pass fetched over
// the socket, refreshed on every call — cheap, and the password can rotate
// across a Restart on the engine side.
func (c *Client) adminCredentials() adminCredentialsBody {
	var body adminCredentialsBody
	_ = c.do(http.MethodGet, "/token/admin-credentials", nil, &body)
	return body
}

func (c *Client) AdminUser() string { return c.adminCredentials().User }

func (c *Client) AdminPass() string { return c.adminCredentials().Pass }

func (c *Client) SunshineStreamHost() string {
	var body stringBody
	_ = c.do(http.MethodGet, "/token/sunshine-stream-host", nil, &body)
	return body.Value
}

func (c *Client) StreamerName() string {
	var body stringBody
	_ = c.do(http.MethodGet, "/token/streamer-name", nil, &body)
	return body.Value
}

func (c *Client) DeviceHostname() string {
	var body stringBody
	_ = c.do(http.MethodGet, "/token/device-hostname", nil, &body)
	return body.Value
}

func (c *Client) CertStatus() tlshost.CertStatus {
	var status tlshost.CertStatus
	_ = c.do(http.MethodGet, "/token/cert-status", nil, &status)
	return status
}

// RetryDeviceCert mirrors CancelPurchase's own "always safe to call, no
// error surfaced" contract -- the Status UI's cert-error retry button
// doesn't need to know or care whether the retry it triggered ends up
// succeeding; CertStatus's next poll reflects that.
func (c *Client) RetryDeviceCert() {
	_ = c.do(http.MethodPost, "/token/retry-device-cert", nil, nil)
}

func (c *Client) StreamerRunning() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/streamer-running", nil, &body)
	return body.Value
}

func (c *Client) SessionActive() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/token/session-active", nil, &body)
	return body.Value
}

func (c *Client) EntitlementStatus() entitlement.Status {
	var status entitlement.Status
	_ = c.do(http.MethodGet, "/token/entitlement-status", nil, &status)
	return status
}

func (c *Client) StartFreeTrial() error {
	return c.do(http.MethodPost, "/token/start-trial", nil, nil)
}

func (c *Client) StartPurchase(tier string) (string, error) {
	var body stringBody
	if err := c.do(http.MethodPost, "/token/start-purchase", stringBody{Value: tier}, &body); err != nil {
		return "", err
	}
	return body.Value, nil
}

// CancelPurchase mirrors App.CancelPurchase's "always safe to call, no
// error surfaced" contract -- the GUI's Cancel button doesn't need to know
// or care whether a purchase was actually in flight on the engine side.
func (c *Client) CancelPurchase() {
	_ = c.do(http.MethodPost, "/token/cancel-purchase", nil, nil)
}

func (c *Client) ClearLicense() error {
	return c.do(http.MethodPost, "/token/clear-license", nil, nil)
}

// DownloadRustShine ignores onProgress over the thin-client path -- the
// engine process runs the actual download and reports progress via
// EntitlementStatus polling instead (see handleDownloadRustShine's doc
// comment); onProgress exists only so this satisfies the same signature
// App.DownloadRustShine has for an engine-owning ui.Window.
func (c *Client) DownloadRustShine(onProgress entitlement.ProgressFunc) error {
	return c.do(http.MethodPost, "/token/download-rustshine", nil, nil)
}

// CheckRustShineUpdateNow mirrors DownloadRustShine's own thin-client shape
// (fire-and-forget; the GUI polls EntitlementStatus for
// RustShineUpdateInProgress/RustShineVersion/LastError instead of waiting
// on this response) -- see handleCheckRustShineUpdateNow's doc comment.
func (c *Client) CheckRustShineUpdateNow() error {
	return c.do(http.MethodPost, "/token/check-rustshine-update", nil, nil)
}

func (c *Client) CheckPunktfunkUpdateNow() error {
	return c.do(http.MethodPost, "/token/check-punktfunk-update", nil, nil)
}

func (c *Client) CheckSunshineUpdateNow() error {
	return c.do(http.MethodPost, "/token/check-sunshine-update", nil, nil)
}

func (c *Client) CheckVibepolloUpdateNow() error {
	return c.do(http.MethodPost, "/token/check-vibepollo-update", nil, nil)
}

func (c *Client) CheckRubylightUpdateNow() error {
	return c.do(http.MethodPost, "/token/check-rubylight-update", nil, nil)
}

func (c *Client) SetStreamBackend(kind string) error {
	return c.do(http.MethodPost, "/token/set-stream-backend", map[string]string{"kind": kind}, nil)
}

// StreamerChannel is "release" or "test" for one streamer.
func (c *Client) StreamerChannel(kind string) string {
	var out struct {
		Channel string `json:"channel"`
	}
	if err := c.do(http.MethodGet, "/token/streamer-channel?kind="+url.QueryEscape(kind), nil, &out); err != nil || out.Channel == "" {
		return "release"
	}
	return out.Channel
}

func (c *Client) SetStreamerChannel(kind, channel string) error {
	return c.do(http.MethodPost, "/token/set-streamer-channel", map[string]string{"kind": kind, "channel": channel}, nil)
}

func (c *Client) CaptureModeChoices(kind string) []string {
	var out streamCaptureBody
	if err := c.do(http.MethodPost, "/token/stream-capture-mode", streamCaptureBody{Kind: kind}, &out); err != nil {
		return nil
	}
	return out.Choices
}

func (c *Client) StreamCaptureMode(kind string) string {
	var out streamCaptureBody
	_ = c.do(http.MethodPost, "/token/stream-capture-mode", streamCaptureBody{Kind: kind}, &out)
	return out.Mode
}

func (c *Client) SetStreamCaptureMode(kind, mode string) error {
	return c.do(http.MethodPost, "/token/set-stream-capture-mode", streamCaptureBody{Kind: kind, Mode: mode}, nil)
}

func (c *Client) SetRustShineWebRTCEnabled(enabled bool) error {
	return c.do(http.MethodPost, "/token/set-rustshine-webrtc-enabled", map[string]bool{"enabled": enabled}, nil)
}

func (c *Client) SetRustShineWebTransportEnabled(enabled bool) error {
	return c.do(http.MethodPost, "/token/set-rustshine-webtransport-enabled", map[string]bool{"enabled": enabled}, nil)
}

func (c *Client) USBPassthroughStatus() usbpass.Status {
	var st usbpass.Status
	_ = c.do(http.MethodGet, "/token/usb-driver-status", nil, &st)
	return st
}

// EnableUSBBroker mirrors DownloadRustShine's own thin-client shape
// (fire-and-forget; the GUI polls USBPassthroughStatus for ConsentGiven/
// BrokerAlive instead of waiting on this response) -- see
// handleEnableUSBBroker's doc comment. onProgress is ignored over this path
// for the same reason DownloadRustShine's is.
func (c *Client) EnableUSBBroker(onProgress entitlement.ProgressFunc) error {
	return c.do(http.MethodPost, "/token/enable-usb-broker", nil, nil)
}

// InstallUSBDriver mirrors DownloadRustShine's own thin-client shape
// (fire-and-forget; the GUI polls USBPassthroughStatus for VhciDriver
// instead of waiting on this response) -- see
// handleInstallUSBDriver's doc comment.
func (c *Client) InstallUSBDriver() error {
	return c.do(http.MethodPost, "/token/install-usb-driver", nil, nil)
}

func (c *Client) GrantUSBAttach() error {
	return c.do(http.MethodPost, "/token/grant-usb-attach", nil, nil)
}

func (c *Client) AccountStatus() account.Status {
	var status account.Status
	_ = c.do(http.MethodGet, "/token/account-status", nil, &status)
	return status
}

func (c *Client) StartAccountLogin() (string, error) {
	var body stringBody
	if err := c.do(http.MethodPost, "/token/start-account-login", nil, &body); err != nil {
		return "", err
	}
	return body.Value, nil
}

// CancelAccountLogin mirrors CancelPurchase's own "always safe to call, no
// error surfaced" contract -- see that method's doc comment above.
func (c *Client) CancelAccountLogin() {
	_ = c.do(http.MethodPost, "/token/cancel-account-login", nil, nil)
}

func (c *Client) RefreshAccountLicenses() {
	_ = c.do(http.MethodPost, "/token/refresh-account-licenses", nil, nil)
}

func (c *Client) RebindLicenseToThisDevice(oldIdentifier string) error {
	return c.do(http.MethodPost, "/token/rebind-license", map[string]string{"old_identifier": oldIdentifier}, nil)
}

func (c *Client) LogoutAccount() error {
	return c.do(http.MethodPost, "/token/logout-account", nil, nil)
}

// --- PermsBackend ---

func (c *Client) AccessibilityGranted() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/perms/accessibility", nil, &body)
	return body.Value
}

func (c *Client) ScreenRecordingGranted() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/perms/screen-recording", nil, &body)
	return body.Value
}

func (c *Client) PriorityGranted() bool {
	var body boolBody
	_ = c.do(http.MethodGet, "/perms/priority", nil, &body)
	return body.Value
}

func (c *Client) RequestAccessibility() bool {
	var body boolBody
	_ = c.do(http.MethodPost, "/perms/request-accessibility", nil, &body)
	return body.Value
}

func (c *Client) RequestScreenRecording() bool {
	var body boolBody
	_ = c.do(http.MethodPost, "/perms/request-screen-recording", nil, &body)
	return body.Value
}

func (c *Client) RequestPriority() bool {
	var body boolBody
	_ = c.do(http.MethodPost, "/perms/request-priority", nil, &body)
	return body.Value
}

func (c *Client) OpenPrivacySettings() error {
	return c.do(http.MethodPost, "/perms/open-privacy-settings", nil, nil)
}

func (c *Client) OpenScreenRecordingSettings() error {
	return c.do(http.MethodPost, "/perms/open-screen-recording-settings", nil, nil)
}

// --- TSBackend ---

func (c *Client) Status(ctx context.Context) (*tailscale.Status, error) {
	var status tailscale.Status
	err := c.do(http.MethodGet, "/ts/status", nil, &status)
	if err != nil {
		return nil, err
	}
	return &status, nil
}

func (c *Client) StartLogin(ctx context.Context) (string, error) {
	var body loginBody
	err := c.do(http.MethodPost, "/ts/login", nil, &body)
	return body.URL, err
}

func (c *Client) Logout(ctx context.Context) error {
	return c.do(http.MethodPost, "/ts/logout", nil, nil)
}

// SetAuthURLHandler stores fn and, on first call, starts a background
// goroutine reading the server's /ts/auth-stream so fn still gets invoked
// for AuthURL events even though a callback can't cross the socket by
// itself — see Server.handleTSAuthStream.
func (c *Client) SetAuthURLHandler(fn func(string)) {
	c.mu.Lock()
	c.authHandler = fn
	alreadyStreaming := c.streamStop != nil
	if !alreadyStreaming {
		c.streamStop = make(chan struct{})
	}
	stop := c.streamStop
	c.mu.Unlock()

	if alreadyStreaming {
		return
	}
	go c.runAuthStream(stop)
}

func (c *Client) runAuthStream(stop chan struct{}) {
	for {
		select {
		case <-stop:
			return
		default:
		}

		req, err := http.NewRequest(http.MethodGet, c.base+"/ts/auth-stream", nil)
		if err == nil {
			ctx, cancel := context.WithCancel(context.Background())
			req = req.WithContext(ctx)
			go func() {
				<-stop
				cancel()
			}()

			resp, err := c.httpClient.Do(req)
			if err == nil {
				scanner := bufio.NewScanner(resp.Body)
				for scanner.Scan() {
					line := scanner.Text()
					if line == "" {
						continue
					}
					c.mu.Lock()
					handler := c.authHandler
					c.mu.Unlock()
					if handler != nil {
						handler(line)
					}
				}
				resp.Body.Close()
			}
			cancel()
		}

		select {
		case <-stop:
			return
		case <-time.After(2 * time.Second):
		}
	}
}
