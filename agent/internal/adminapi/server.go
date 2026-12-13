package adminapi

import (
	"context"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"sync"
	"time"

	"github.com/sirupsen/logrus"

	"usbridge_agent/internal/account"
	"usbridge_agent/internal/config"
	"usbridge_agent/internal/guestauth"
	"usbridge_agent/internal/entitlement"
	"usbridge_agent/internal/streamhost"
	"usbridge_agent/internal/tailscale"
	"usbridge_agent/internal/tlshost"
	"usbridge_agent/internal/usbpass"
)

// TokenBackend mirrors the operations internal/ui.Window drives on the
// engine that owns the agent's config/Sunshine lifecycle (normally *app.App).
type TokenBackend interface {
	RegenerateMasterKey() (config.Config, error)
	SaveConfig(config.Config) error
	SunshineCaptureMode() string
	SetSunshineCaptureMode(mode string) error
	KMSCaptureGranted() bool
	RequestKMSCapture() bool
	KMSCaptureTargetPath() string
	RecheckKMSCapture() bool
	GPUClockLockSupported() bool
	NvidiaPowerPrefsSupported() bool
	LockGPUClocksEnabled() bool
	SetLockGPUClocksEnabled(enabled bool) error
	NvencTwoPassEnabled() bool
	SetNvencTwoPass(enabled bool) error
	AWDLDisableDuringStreamingSupported() bool
	AWDLDisableDuringStreamingEnabled() bool
	SetAWDLDisableDuringStreaming(enabled bool) error
	AWDLSudoersPreview() string
	NvidiaPowerMode() string
	SetNvidiaPowerMode(mode string) error
	GPUs() []config.GPUInfo
	StreamerAutoUpdateEnabled() bool
	SetStreamerAutoUpdate(enabled bool) error
	SnoozeStreamerUpdate(version string) error
	// Guest access: guests waiting for the person at this machine to allow
	// them in, and that person's answer.
	GuestPending() []guestauth.Session
	GuestDecide(shareID string, allow bool) error
	// Local access tokens, granular policy matrix, active restricted sessions, and Admin PIN.
	ListAccessTokens() []guestauth.Share
	GuestBudget() guestauth.Budget
	CreateLocalToken(adminPIN, label string, policy guestauth.Policy, expiresInSec int64, requireConsent bool) (*guestauth.Share, string, error)
	UpdateAccessPolicy(adminPIN, id, label string, policy guestauth.Policy, requireConsent bool, expiresAt int64) (*guestauth.Share, error)
	RevokeAccessToken(adminPIN, id string) error
	DeleteAccessToken(adminPIN, id string) error
	KickAccessSession(adminPIN, id string) error
	ActiveRestrictedSessions() []guestauth.Session
	AdminPINStatus() (configured, alwaysRequire, disableMasterRemote bool)
	VerifyAdminPIN(pin string) bool
	SetAdminPIN(currentPIN, newPIN string) error
	SetSecurityOptions(adminPIN string, alwaysRequirePIN, disableMasterKeyRemote bool) error
	RemoteWindowLockEnabled() bool
	SetRemoteWindowLock(enabled bool) error
	RestartSunshine() error
	SendSAS() error
	ListSunshineClients() ([]streamhost.Client, error)
	UnpairSunshineClient(uniqueID string) error
	HostApps() ([]streamhost.HostApp, error)
	SetHostApps(apps []streamhost.HostApp) (pending bool, err error)
	SubmitMoonlightPIN(pin string) error
	UpdateListenAddr(host string, port int) (config.Config, error)
	UpdateTLSAddr(port int, enabled bool) (config.Config, error)
	SetTailscaleControlURL(url string) (config.Config, error)
	UpdateSunshinePort(port int) (config.Config, error)
	UpdateSunshineStreamAddr(host string, streamPort int) (config.Config, error)
	AdminUser() string
	AdminPass() string
	SunshineStreamHost() string
	StreamerName() string
	DeviceHostname() string
	CertStatus() tlshost.CertStatus
	// RetryDeviceCert mirrors app.App's own doc comment -- re-runs device
	// cert issuance immediately instead of waiting for its normal poll
	// schedule, for the Status UI's cert-error retry button.
	RetryDeviceCert()
	StreamerRunning() bool
	SessionActive() bool

	// Hardware-bound RustShine entitlement (see internal/entitlement,
	// internal/hwid).
	EntitlementStatus() entitlement.Status
	StartFreeTrial() error
	StartPurchase(tier string) (string, error)
	CancelPurchase()
	ClearLicense() error
	DownloadRustShine(onProgress entitlement.ProgressFunc) error
	CheckRustShineUpdateNow() error
	CheckPunktfunkUpdateNow() error
	CheckSunshineUpdateNow() error
	CheckVibepolloUpdateNow() error
	CheckRubylightUpdateNow() error
	SetStreamBackend(kind string) error
	// Streamer release channel: "release" or "test" (config.StreamerChannel).
	StreamerChannel(kind string) string
	SetStreamerChannel(kind, channel string) error
	SetRustShineWebRTCEnabled(enabled bool) error
	SetRustShineWebTransportEnabled(enabled bool) error
	CaptureModeChoices(kind string) []string
	StreamCaptureMode(kind string) string
	SetStreamCaptureMode(kind, mode string) error

	// RelinquishEngine gracefully steps this instance down from owning the
	// engine (see app.App.RelinquishEngine's doc comment) -- called by
	// another process's evictEngineLockHolder as its first, cooperative
	// attempt at taking over engine ownership.
	RelinquishEngine() error

	// USB passthrough (see internal/usbpass) -- see
	// internal/ui.TokenProvider's own copy of this same doc comment.
	USBPassthroughStatus() usbpass.Status
	EnableUSBBroker(onProgress entitlement.ProgressFunc) error
	InstallUSBDriver() error
	GrantUSBAttach() error

	// Account login (see internal/account) -- see internal/ui.TokenProvider's
	// own copy of this same doc comment.
	AccountStatus() account.Status
	StartAccountLogin() (string, error)
	CancelAccountLogin()
	RefreshAccountLicenses()
	RebindLicenseToThisDevice(oldIdentifier string) error
	LogoutAccount() error
}

// PermsBackend mirrors internal/permissions.Service's methods.
type PermsBackend interface {
	AccessibilityGranted() bool
	ScreenRecordingGranted() bool
	RequestAccessibility() bool
	RequestScreenRecording() bool
	OpenPrivacySettings() error
	OpenScreenRecordingSettings() error
	PriorityGranted() bool
	RequestPriority() bool
}

// TSBackend mirrors internal/tailscale.Service's methods used by the GUI.
type TSBackend interface {
	Status(context.Context) (*tailscale.Status, error)
	StartLogin(context.Context) (string, error)
	Logout(context.Context) error
	SetAuthURLHandler(func(string))
}

// Server exposes TokenBackend/PermsBackend/TSBackend over a local unix
// socket (a named pipe on Windows, see transport_windows.go) so a GUI
// process can attach to an already-running headless agent instead of
// starting a second engine. Never listens on any network interface —
// socketPath is a filesystem path under the agent's StateDir, permissioned
// 0600 so only the owning user can connect.
type Server struct {
	socketPath string
	token      TokenBackend
	perms      PermsBackend
	ts         TSBackend
	cfgFn      func() config.Config

	listener net.Listener
	httpSrv  *http.Server

	mu      sync.Mutex
	subs    map[int]chan string
	nextSub int
}

// NewServer builds the socket listener and route table but does not start
// serving — call Serve (typically in its own goroutine) to do that.
func NewServer(socketPath string, token TokenBackend, perms PermsBackend, ts TSBackend, cfgFn func() config.Config) (*Server, error) {
	ln, err := listen(socketPath)
	if err != nil {
		return nil, fmt.Errorf("listen admin socket: %w", err)
	}

	s := &Server{
		socketPath: socketPath,
		token:      token,
		perms:      perms,
		ts:         ts,
		cfgFn:      cfgFn,
		listener:   ln,
		subs:       make(map[int]chan string),
	}

	if ts != nil {
		ts.SetAuthURLHandler(s.broadcastAuthURL)
	}

	s.httpSrv = &http.Server{Handler: s.routes()}
	return s, nil
}

// Serve blocks, accepting connections until Close is called. Run it in its
// own goroutine.
func (s *Server) Serve() error {
	err := s.httpSrv.Serve(s.listener)
	if err == http.ErrServerClosed {
		return nil
	}
	return err
}

// Close shuts down the listener and removes the socket file.
func (s *Server) Close() error {
	err := s.httpSrv.Close()
	cleanup(s.socketPath)
	return err
}

func (s *Server) routes() http.Handler {
	mux := http.NewServeMux()

	mux.HandleFunc("GET /ping", func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusOK)
		_, _ = w.Write([]byte("ok"))
	})

	mux.HandleFunc("GET /config", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, s.cfgFn())
	})

	mux.HandleFunc("POST /token/regenerate-master-key", s.handleRegenerateMasterKey)
	mux.HandleFunc("POST /token/save-config", s.handleSaveConfig)
	mux.HandleFunc("GET /token/capture-mode", s.handleGetCaptureMode)
	mux.HandleFunc("POST /token/capture-mode", s.handleSetCaptureMode)
	mux.HandleFunc("GET /token/kms-granted", s.handleKMSGranted)
	mux.HandleFunc("POST /token/request-kms", s.handleRequestKMS)
	mux.HandleFunc("GET /token/kms-capexec-path", s.handleKMSCapExecPath)
	mux.HandleFunc("POST /token/kms-recheck", s.handleKMSRecheck)
	mux.HandleFunc("GET /token/gpu-clock-lock-supported", s.handleGPUClockLockSupported)
	mux.HandleFunc("GET /token/nvidia-power-prefs-supported", s.boolGetter(func() bool { return s.token.NvidiaPowerPrefsSupported() }))
	mux.HandleFunc("GET /token/gpu-clock-lock-enabled", s.handleGPUClockLockEnabled)
	mux.HandleFunc("POST /token/gpu-clock-lock-enabled", s.handleSetGPUClockLockEnabled)
	mux.HandleFunc("GET /token/nvenc-two-pass", s.boolGetter(func() bool { return s.token.NvencTwoPassEnabled() }))
	mux.HandleFunc("POST /token/nvenc-two-pass", s.boolSetter(func(v bool) error { return s.token.SetNvencTwoPass(v) }))
	mux.HandleFunc("GET /token/gpus", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, s.token.GPUs())
	})
	mux.HandleFunc("GET /token/awdl-disable-supported", s.boolGetter(func() bool { return s.token.AWDLDisableDuringStreamingSupported() }))
	mux.HandleFunc("GET /token/awdl-disable-enabled", s.boolGetter(func() bool { return s.token.AWDLDisableDuringStreamingEnabled() }))
	mux.HandleFunc("POST /token/awdl-disable-enabled", s.boolSetter(func(v bool) error { return s.token.SetAWDLDisableDuringStreaming(v) }))
	mux.HandleFunc("GET /token/awdl-sudoers-preview", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, stringBody{Value: s.token.AWDLSudoersPreview()})
	})
	mux.HandleFunc("GET /token/nvidia-power-mode", func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, stringBody{Value: s.token.NvidiaPowerMode()})
	})
	mux.HandleFunc("POST /token/nvidia-power-mode", func(w http.ResponseWriter, r *http.Request) {
		var body stringBody
		if err := readJSON(r, &body); err != nil {
			writeError(w, err)
			return
		}
		if err := s.token.SetNvidiaPowerMode(body.Value); err != nil {
			writeError(w, err)
			return
		}
		writeJSON(w, http.StatusOK, struct{}{})
	})
	mux.HandleFunc("GET /token/streamer-auto-update", s.handleStreamerAutoUpdate)
	mux.HandleFunc("POST /token/streamer-auto-update", s.handleSetStreamerAutoUpdate)
	mux.HandleFunc("POST /token/snooze-streamer-update", s.handleSnoozeStreamerUpdate)
	mux.HandleFunc("GET /token/guest-pending", s.handleGuestPending)
	mux.HandleFunc("POST /token/guest-decide", s.handleGuestDecide)
	s.registerAccessRoutes(mux)
	mux.HandleFunc("GET /token/remote-window-lock", s.handleRemoteWindowLock)
	mux.HandleFunc("POST /token/remote-window-lock", s.handleSetRemoteWindowLock)
	mux.HandleFunc("POST /token/restart-sunshine", s.handleRestartSunshine)
	mux.HandleFunc("POST /token/send-sas", s.handleSendSAS)
	mux.HandleFunc("GET /token/clients", s.handleListClients)
	mux.HandleFunc("POST /token/unpair", s.handleUnpair)
	mux.HandleFunc("GET /token/apps", s.handleHostApps)
	mux.HandleFunc("POST /token/apps", s.handleSetHostApps)
	mux.HandleFunc("POST /token/pin", s.handlePIN)
	mux.HandleFunc("POST /engine/relinquish", s.handleRelinquishEngine)
	mux.HandleFunc("POST /token/listen-addr", s.handleListenAddr)
	mux.HandleFunc("POST /token/tls-addr", s.handleTLSAddr)
	mux.HandleFunc("POST /token/tailscale-control-url", s.handleTailscaleControlURL)
	mux.HandleFunc("POST /token/sunshine-port", s.handleSunshinePort)
	mux.HandleFunc("POST /token/sunshine-stream-addr", s.handleSunshineStreamAddr)
	mux.HandleFunc("GET /token/admin-credentials", s.handleAdminCredentials)
	mux.HandleFunc("GET /token/sunshine-stream-host", s.handleSunshineStreamHost)
	mux.HandleFunc("GET /token/streamer-name", s.handleStreamerName)
	mux.HandleFunc("GET /token/device-hostname", s.handleDeviceHostname)
	mux.HandleFunc("GET /token/cert-status", s.handleCertStatus)
	mux.HandleFunc("GET /token/streamer-running", s.handleStreamerRunning)
	mux.HandleFunc("GET /token/session-active", s.handleSessionActive)
	mux.HandleFunc("GET /token/entitlement-status", s.handleEntitlementStatus)
	mux.HandleFunc("POST /token/start-trial", s.handleStartTrial)
	mux.HandleFunc("POST /token/start-purchase", s.handleStartPurchase)
	mux.HandleFunc("POST /token/cancel-purchase", s.handleCancelPurchase)
	mux.HandleFunc("POST /token/retry-device-cert", s.handleRetryDeviceCert)
	mux.HandleFunc("POST /token/clear-license", s.handleClearLicense)
	mux.HandleFunc("POST /token/download-rustshine", s.handleDownloadRustShine)
	mux.HandleFunc("POST /token/check-rustshine-update", s.handleCheckRustShineUpdateNow)
	s.registerAgentUpdate(mux)
	mux.HandleFunc("POST /token/check-punktfunk-update", s.handleCheckPunktfunkUpdateNow)
	mux.HandleFunc("POST /token/check-sunshine-update", s.handleCheckSunshineUpdateNow)
	mux.HandleFunc("POST /token/check-vibepollo-update", s.handleCheckVibepolloUpdateNow)
	mux.HandleFunc("POST /token/check-rubylight-update", s.handleCheckRubylightUpdateNow)
	mux.HandleFunc("POST /token/set-stream-backend", s.handleSetStreamBackend)
	mux.HandleFunc("GET /token/streamer-channel", s.handleStreamerChannel)
	mux.HandleFunc("POST /token/set-streamer-channel", s.handleSetStreamerChannel)
	mux.HandleFunc("POST /token/set-rustshine-webrtc-enabled", s.handleSetRustShineWebRTCEnabled)
	mux.HandleFunc("POST /token/set-rustshine-webtransport-enabled", s.handleSetRustShineWebTransportEnabled)
	mux.HandleFunc("POST /token/stream-capture-mode", s.handleStreamCaptureMode)
	mux.HandleFunc("POST /token/set-stream-capture-mode", s.handleSetStreamCaptureMode)
	mux.HandleFunc("GET /token/usb-driver-status", s.handleUSBPassthroughStatus)
	mux.HandleFunc("POST /token/enable-usb-broker", s.handleEnableUSBBroker)
	mux.HandleFunc("POST /token/install-usb-driver", s.handleInstallUSBDriver)
	mux.HandleFunc("POST /token/grant-usb-attach", s.handleGrantUSBAttach)
	mux.HandleFunc("GET /token/account-status", s.handleAccountStatus)
	mux.HandleFunc("POST /token/start-account-login", s.handleStartAccountLogin)
	mux.HandleFunc("POST /token/cancel-account-login", s.handleCancelAccountLogin)
	mux.HandleFunc("POST /token/refresh-account-licenses", s.handleRefreshAccountLicenses)
	mux.HandleFunc("POST /token/rebind-license", s.handleRebindLicense)
	mux.HandleFunc("POST /token/logout-account", s.handleLogoutAccount)

	mux.HandleFunc("GET /perms/accessibility", s.handlePermsBool(func() bool { return s.perms.AccessibilityGranted() }))
	mux.HandleFunc("GET /perms/screen-recording", s.handlePermsBool(func() bool { return s.perms.ScreenRecordingGranted() }))
	mux.HandleFunc("GET /perms/priority", s.handlePermsBool(func() bool { return s.perms.PriorityGranted() }))
	mux.HandleFunc("POST /perms/request-accessibility", s.handlePermsBool(func() bool { return s.perms.RequestAccessibility() }))
	mux.HandleFunc("POST /perms/request-screen-recording", s.handlePermsBool(func() bool { return s.perms.RequestScreenRecording() }))
	mux.HandleFunc("POST /perms/request-priority", s.handlePermsBool(func() bool { return s.perms.RequestPriority() }))
	mux.HandleFunc("POST /perms/open-privacy-settings", s.handlePermsErr(func() error { return s.perms.OpenPrivacySettings() }))
	mux.HandleFunc("POST /perms/open-screen-recording-settings", s.handlePermsErr(func() error { return s.perms.OpenScreenRecordingSettings() }))

	mux.HandleFunc("GET /ts/status", s.handleTSStatus)
	mux.HandleFunc("POST /ts/login", s.handleTSLogin)
	mux.HandleFunc("POST /ts/logout", s.handleTSLogout)
	mux.HandleFunc("GET /ts/auth-stream", s.handleTSAuthStream)

	return mux
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}

func writeError(w http.ResponseWriter, err error) {
	writeJSON(w, http.StatusInternalServerError, errorBody{Error: err.Error()})
}

func readJSON(r *http.Request, v any) error {
	defer r.Body.Close()
	return json.NewDecoder(r.Body).Decode(v)
}

func (s *Server) handleRegenerateMasterKey(w http.ResponseWriter, r *http.Request) {
	cfg, err := s.token.RegenerateMasterKey()
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, cfg)
}

func (s *Server) handleSaveConfig(w http.ResponseWriter, r *http.Request) {
	var cfg config.Config
	if err := readJSON(r, &cfg); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SaveConfig(cfg); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleGetCaptureMode(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, captureModeBody{Mode: s.token.SunshineCaptureMode()})
}

func (s *Server) handleSetCaptureMode(w http.ResponseWriter, r *http.Request) {
	var body captureModeBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetSunshineCaptureMode(body.Mode); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleKMSGranted(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.KMSCaptureGranted()})
}

func (s *Server) handleRequestKMS(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.RequestKMSCapture()})
}

// handleKMSCapExecPath exposes the file the KMS grant targets for the
// active backend (sunshine_capexec, or RustShine's root-owned launcher
// install path -- see App.kmsCaptureTarget) so a GUI
// thin client can run the pkexec setcap grant itself, in its own session,
// instead of asking this (headless, session-less) instance to do it — see
// RecheckKMSCapture and cmd/usbridge_agent's runThinClientGUI.
func (s *Server) handleKMSCapExecPath(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, stringBody{Value: s.token.KMSCaptureTargetPath()})
}

// handleKMSRecheck re-syncs the capexec launcher's capability from its
// current on-disk state and restarts Sunshine if it's now granted. Used
// after a GUI thin client grants CAP_SYS_ADMIN itself (via its own local
// pkexec) so this instance picks up the change.
func (s *Server) handleKMSRecheck(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.RecheckKMSCapture()})
}

func (s *Server) handleGPUClockLockSupported(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.GPUClockLockSupported()})
}

func (s *Server) handleGPUClockLockEnabled(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.LockGPUClocksEnabled()})
}

func (s *Server) handleSetGPUClockLockEnabled(w http.ResponseWriter, r *http.Request) {
	var body boolBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetLockGPUClocksEnabled(body.Value); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

// boolGetter/boolSetter serve a plain on/off setting.
func (s *Server) boolGetter(get func() bool) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, boolBody{Value: get()})
	}
}

func (s *Server) boolSetter(set func(bool) error) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		var body boolBody
		if err := readJSON(r, &body); err != nil {
			writeError(w, err)
			return
		}
		if err := set(body.Value); err != nil {
			writeError(w, err)
			return
		}
		writeJSON(w, http.StatusOK, struct{}{})
	}
}

func (s *Server) handleStreamerAutoUpdate(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.StreamerAutoUpdateEnabled()})
}

func (s *Server) handleSetStreamerAutoUpdate(w http.ResponseWriter, r *http.Request) {
	var body boolBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetStreamerAutoUpdate(body.Value); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleRemoteWindowLock(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.RemoteWindowLockEnabled()})
}

func (s *Server) handleSetRemoteWindowLock(w http.ResponseWriter, r *http.Request) {
	var body boolBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetRemoteWindowLock(body.Value); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleSnoozeStreamerUpdate(w http.ResponseWriter, r *http.Request) {
	var body stringBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SnoozeStreamerUpdate(body.Value); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleGuestPending(w http.ResponseWriter, r *http.Request) {
	list := s.token.GuestPending()
	if list == nil {
		list = []guestauth.Session{}
	}
	writeJSON(w, http.StatusOK, list)
}

func (s *Server) handleGuestDecide(w http.ResponseWriter, r *http.Request) {
	var body struct {
		ShareID string `json:"share_id"`
		Allow   bool   `json:"allow"`
	}
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.GuestDecide(body.ShareID, body.Allow); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleRestartSunshine(w http.ResponseWriter, r *http.Request) {
	if err := s.token.RestartSunshine(); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleSendSAS(w http.ResponseWriter, r *http.Request) {
	if err := s.token.SendSAS(); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleListClients(w http.ResponseWriter, r *http.Request) {
	clients, err := s.token.ListSunshineClients()
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, clients)
}

func (s *Server) handleUnpair(w http.ResponseWriter, r *http.Request) {
	var body unpairBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.UnpairSunshineClient(body.UniqueID); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleHostApps(w http.ResponseWriter, r *http.Request) {
	apps, err := s.token.HostApps()
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, apps)
}

func (s *Server) handleSetHostApps(w http.ResponseWriter, r *http.Request) {
	var apps []streamhost.HostApp
	if err := readJSON(r, &apps); err != nil {
		writeError(w, err)
		return
	}
	pending, err := s.token.SetHostApps(apps)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, hostAppsResult{Pending: pending})
}

// handleRelinquishEngine asks this instance to gracefully step down from
// owning the engine -- see app.App.RelinquishEngine's doc comment. The
// response is written (and this handler returns) before the token's own
// implementation actually exits the process, so the caller reliably sees
// this 200 rather than a connection reset racing process teardown.
func (s *Server) handleRelinquishEngine(w http.ResponseWriter, r *http.Request) {
	if err := s.token.RelinquishEngine(); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handlePIN(w http.ResponseWriter, r *http.Request) {
	var body pinBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SubmitMoonlightPIN(body.PIN); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleListenAddr(w http.ResponseWriter, r *http.Request) {
	var body listenAddrBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	cfg, err := s.token.UpdateListenAddr(body.Host, body.Port)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, cfg)
}

func (s *Server) handleTLSAddr(w http.ResponseWriter, r *http.Request) {
	var body tlsAddrBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	cfg, err := s.token.UpdateTLSAddr(body.Port, body.Enabled)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, cfg)
}

func (s *Server) handleTailscaleControlURL(w http.ResponseWriter, r *http.Request) {
	var body controlURLBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	cfg, err := s.token.SetTailscaleControlURL(body.URL)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, cfg)
}

func (s *Server) handleSunshinePort(w http.ResponseWriter, r *http.Request) {
	var body sunshinePortBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	cfg, err := s.token.UpdateSunshinePort(body.Port)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, cfg)
}

func (s *Server) handleSunshineStreamAddr(w http.ResponseWriter, r *http.Request) {
	var body sunshineStreamAddrBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	cfg, err := s.token.UpdateSunshineStreamAddr(body.Host, body.StreamPort)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, cfg)
}

func (s *Server) handleAdminCredentials(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, adminCredentialsBody{User: s.token.AdminUser(), Pass: s.token.AdminPass()})
}

func (s *Server) handleSunshineStreamHost(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, stringBody{Value: s.token.SunshineStreamHost()})
}

func (s *Server) handleStreamerName(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, stringBody{Value: s.token.StreamerName()})
}

func (s *Server) handleDeviceHostname(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, stringBody{Value: s.token.DeviceHostname()})
}

func (s *Server) handleCertStatus(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.token.CertStatus())
}

func (s *Server) handleStreamerRunning(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.StreamerRunning()})
}

func (s *Server) handleSessionActive(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, boolBody{Value: s.token.SessionActive()})
}

func (s *Server) handleEntitlementStatus(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.token.EntitlementStatus())
}

func (s *Server) handleStartTrial(w http.ResponseWriter, r *http.Request) {
	if err := s.token.StartFreeTrial(); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleStartPurchase(w http.ResponseWriter, r *http.Request) {
	var body stringBody // Value = tier ("pro"/"enterprise")
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	url, err := s.token.StartPurchase(body.Value)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, stringBody{Value: url})
}

func (s *Server) handleRetryDeviceCert(w http.ResponseWriter, r *http.Request) {
	s.token.RetryDeviceCert()
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleCancelPurchase(w http.ResponseWriter, r *http.Request) {
	s.token.CancelPurchase()
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleClearLicense(w http.ResponseWriter, r *http.Request) {
	if err := s.token.ClearLicense(); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleAccountStatus(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.token.AccountStatus())
}

func (s *Server) handleStartAccountLogin(w http.ResponseWriter, r *http.Request) {
	url, err := s.token.StartAccountLogin()
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, stringBody{Value: url})
}

func (s *Server) handleCancelAccountLogin(w http.ResponseWriter, r *http.Request) {
	s.token.CancelAccountLogin()
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleRefreshAccountLicenses(w http.ResponseWriter, r *http.Request) {
	s.token.RefreshAccountLicenses()
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleRebindLicense(w http.ResponseWriter, r *http.Request) {
	var body struct {
		OldIdentifier string `json:"old_identifier"`
	}
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.RebindLicenseToThisDevice(body.OldIdentifier); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleLogoutAccount(w http.ResponseWriter, r *http.Request) {
	if err := s.token.LogoutAccount(); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleDownloadRustShine kicks the download off in the engine process and
// returns immediately -- it can take tens of seconds to minutes, far longer
// than this HTTP request should stay open, especially over a thin client's
// connection to a separate engine process. Callers (both an engine-owning
// and a thin-client GUI) poll /token/entitlement-status for
// DownloadInProgress/Progress/RustShineStaged instead of waiting on this
// response. 200 (not 202) so this fits adminapi.Client.do's existing
// strict-200 success check without needing a special case there.
func (s *Server) handleDownloadRustShine(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.DownloadRustShine(nil); err != nil {
			logrus.WithError(err).Warn("rustshine download failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleCheckRustShineUpdateNow mirrors handleDownloadRustShine's own
// fire-and-forget shape and doc comment -- the GUI's "Check for updates"
// button polls /token/entitlement-status for RustShineUpdateInProgress/
// RustShineVersion/LastError instead of waiting on this response.
// handleCheckPunktfunkUpdateNow: the same fire-and-forget shape for the
// Punktfunk card (PunktfunkUpdateInProgress/PunktfunkVersion/LastError).
func (s *Server) handleCheckPunktfunkUpdateNow(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.CheckPunktfunkUpdateNow(); err != nil {
			logrus.WithError(err).Warn("punktfunk update check failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleCheckSunshineUpdateNow: the same for the Sunshine card
// (SunshineUpdateInProgress/SunshineVersion/LastError).
func (s *Server) handleCheckSunshineUpdateNow(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.CheckSunshineUpdateNow(); err != nil {
			logrus.WithError(err).Warn("sunshine update check failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleCheckVibepolloUpdateNow: the same for the Vibepollo card
// (VibepolloUpdateInProgress/VibepolloVersion/LastError).
func (s *Server) handleCheckVibepolloUpdateNow(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.CheckVibepolloUpdateNow(); err != nil {
			logrus.WithError(err).Warn("vibepollo update check failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleCheckRubylightUpdateNow: the same for the Rubylight card
// (RubylightUpdateInProgress/RubylightVersion/LastError).
func (s *Server) handleCheckRubylightUpdateNow(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.CheckRubylightUpdateNow(); err != nil {
			logrus.WithError(err).Warn("rubylight update check failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleCheckRustShineUpdateNow(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.CheckRustShineUpdateNow(); err != nil {
			logrus.WithError(err).Warn("rustshine update check failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleUSBPassthroughStatus(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, s.token.USBPassthroughStatus())
}

// handleEnableUSBBroker mirrors handleDownloadRustShine's own fire-and-forget
// shape -- the GUI polls /token/usb-driver-status for ConsentGiven/
// BrokerAlive instead of waiting on this response, since staging the
// broker's release archive can take a while.
func (s *Server) handleEnableUSBBroker(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.EnableUSBBroker(nil); err != nil {
			logrus.WithError(err).Warn("usb broker enable failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleInstallUSBDriver mirrors handleDownloadRustShine's own
// fire-and-forget shape and doc comment -- installing the Linux usbip
// package (see usbpass.driver_linux.go's pkexec call) blocks on a
// graphical polkit prompt, far longer than this HTTP request should stay
// open. The GUI polls /token/usb-driver-status for VhciDriver instead of
// waiting on this response.
func (s *Server) handleInstallUSBDriver(w http.ResponseWriter, r *http.Request) {
	go func() {
		if err := s.token.InstallUSBDriver(); err != nil {
			logrus.WithError(err).Warn("usb driver install failed")
		}
	}()
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleGrantUSBAttach is synchronous (unlike the driver install) so the GUI
// can show the failure reason; the client's 90s timeout covers the prompt.
func (s *Server) handleGrantUSBAttach(w http.ResponseWriter, r *http.Request) {
	if err := s.token.GrantUSBAttach(); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleSetStreamBackend(w http.ResponseWriter, r *http.Request) {
	var body struct {
		Kind string `json:"kind"`
	}
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetStreamBackend(body.Kind); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleStreamerChannel reports one streamer's release channel (?kind=sunshine).
func (s *Server) handleStreamerChannel(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, map[string]string{"channel": s.token.StreamerChannel(r.URL.Query().Get("kind"))})
}

// handleSetStreamerChannel changes it (and checks the streamer in use for an update).
func (s *Server) handleSetStreamerChannel(w http.ResponseWriter, r *http.Request) {
	var body struct {
		Kind    string `json:"kind"`
		Channel string `json:"channel"`
	}
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetStreamerChannel(body.Kind, body.Channel); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleStreamCaptureMode: one stream host card's capture pick and its choices.
func (s *Server) handleStreamCaptureMode(w http.ResponseWriter, r *http.Request) {
	var body streamCaptureBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, streamCaptureBody{
		Kind:    body.Kind,
		Mode:    s.token.StreamCaptureMode(body.Kind),
		Choices: s.token.CaptureModeChoices(body.Kind),
	})
}

func (s *Server) handleSetStreamCaptureMode(w http.ResponseWriter, r *http.Request) {
	var body streamCaptureBody
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetStreamCaptureMode(body.Kind, body.Mode); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleSetRustShineWebRTCEnabled(w http.ResponseWriter, r *http.Request) {
	var body struct {
		Enabled bool `json:"enabled"`
	}
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetRustShineWebRTCEnabled(body.Enabled); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handleSetRustShineWebTransportEnabled(w http.ResponseWriter, r *http.Request) {
	var body struct {
		Enabled bool `json:"enabled"`
	}
	if err := readJSON(r, &body); err != nil {
		writeError(w, err)
		return
	}
	if err := s.token.SetRustShineWebTransportEnabled(body.Enabled); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

func (s *Server) handlePermsBool(fn func() bool) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		writeJSON(w, http.StatusOK, boolBody{Value: fn()})
	}
}

func (s *Server) handlePermsErr(fn func() error) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if err := fn(); err != nil {
			writeError(w, err)
			return
		}
		writeJSON(w, http.StatusOK, struct{}{})
	}
}

func (s *Server) handleTSStatus(w http.ResponseWriter, r *http.Request) {
	status, err := s.ts.Status(r.Context())
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, status)
}

func (s *Server) handleTSLogin(w http.ResponseWriter, r *http.Request) {
	ctx, cancel := context.WithTimeout(r.Context(), 60*time.Second)
	defer cancel()
	url, err := s.ts.StartLogin(ctx)
	if err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, loginBody{URL: url})
}

func (s *Server) handleTSLogout(w http.ResponseWriter, r *http.Request) {
	if err := s.ts.Logout(r.Context()); err != nil {
		writeError(w, err)
		return
	}
	writeJSON(w, http.StatusOK, struct{}{})
}

// handleTSAuthStream holds the connection open and pushes one line per
// AuthURL event (see broadcastAuthURL) for as long as the client stays
// connected — the RPC equivalent of tailscale.Service.SetAuthURLHandler,
// since a callback can't cross the socket.
func (s *Server) handleTSAuthStream(w http.ResponseWriter, r *http.Request) {
	flusher, ok := w.(http.Flusher)
	if !ok {
		http.Error(w, "streaming unsupported", http.StatusInternalServerError)
		return
	}
	ch := make(chan string, 4)
	id := s.subscribe(ch)
	defer s.unsubscribe(id)

	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	w.WriteHeader(http.StatusOK)
	flusher.Flush()

	for {
		select {
		case <-r.Context().Done():
			return
		case url := <-ch:
			if _, err := fmt.Fprintln(w, url); err != nil {
				return
			}
			flusher.Flush()
		}
	}
}

func (s *Server) subscribe(ch chan string) int {
	s.mu.Lock()
	defer s.mu.Unlock()
	id := s.nextSub
	s.nextSub++
	s.subs[id] = ch
	return id
}

func (s *Server) unsubscribe(id int) {
	s.mu.Lock()
	defer s.mu.Unlock()
	delete(s.subs, id)
}

func (s *Server) broadcastAuthURL(url string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, ch := range s.subs {
		select {
		case ch <- url:
		default:
			logrus.Warn("[adminapi] auth-stream subscriber too slow, dropping event")
		}
	}
}
