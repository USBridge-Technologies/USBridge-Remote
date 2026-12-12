package service

import (
	"context"
	"encoding/json"
	"fmt"
	"image"
	"net"
	"net/http"
	"net/netip"
	"os"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	usbapi "usbridge-client/internal/api"
	"usbridge-client/internal/guestclient"
	"usbridge-client/internal/api/moonlight"
	"usbridge-client/internal/models"

	"github.com/sirupsen/logrus"
)

// MoonlightService is an implementation of VideoClient for the GameStream/Moonlight protocol.
type MoonlightService struct {
	config *models.AppConfig

	onFrameReceived      func(image.Image)
	onStateChanged       func(string)
	onError              func(error)
	onPairingPINRequired func(pin string) // fired when the usbridge auto-pair endpoint isn't available (e.g. a stock Sunshine/GameStream host) and the user must enter the PIN on the host themselves
	onPairingPINResolved func()           // fired once Pair() returns (success or failure), so the UI can dismiss the PIN dialog raised via onPairingPINRequired

	mu         sync.Mutex    // protects isRunning, connecting, stopPlayerCh, activeWrapper, abort
	abort      chan struct{} // closed by Disconnect to cancel an in-progress ConnectToMoonlight
	isRunning  bool
	connecting bool // true for the duration of an in-flight ConnectToMoonlight call; see its doc comment
	// connGen identifies the "current" ConnectToMoonlight attempt. A fast
	// reconnect (e.g. right after a capture-device switch) can have a new
	// ConnectToMoonlight call start before a previous, failing one's
	// StartStream onStop callback has fired — that stale callback must not
	// clear isRunning / fire onStateChanged("disconnected") for a session
	// that has already moved on to (and possibly succeeded at) a newer
	// attempt. Mirrors the liStreamGen guard already used at the CGO layer
	// for the same reason.
	connGen    atomic.Uint64
	serverHost string
	videoMode  string
	// color444, set via SetColor444, requests RustShine Pro 4:4:4 chroma --
	// see moonlightVideoFormat's doc comment for how this changes the
	// VIDEO_FORMAT_* bit passed into do_li_start's STREAM_CONFIGURATION.
	color444 bool
	// hdr, set via SetHdr, requests RustShine HDR (HEVC Main10 + BT.2020/PQ)
	// -- independent of color444 (see docs/COLOR_MODES.md in rust-shine:
	// chroma and dynamic range are separate axes), same
	// moonlightVideoFormat wiring just a different VIDEO_FORMAT_* bit.
	hdr        bool
	width      int
	height     int
	fps        int // overrides config.VideoFPS when > 0; set via SetFPS before ConnectToMoonlight
	bitrate    int // kbps; overrides the 10 Mbps default when > 0; set via SetBitrate before ConnectToMoonlight
	audioMuted bool

	apiSecret []byte // master secret for HMAC-signed API requests

	client             *moonlight.Client
	guest              *guestclient.Session // set for a guest of the computer: requests carry its ticket, pairing is bound to its share
	pairingPIN         string               // retained across reconnects so the user only needs to enter one PIN
	pairCancel         context.CancelFunc   // cancels an in-flight Pair() HTTP wait (Sunshine holds getservercert until the PIN is entered)
	lastAppId          int                  // app ID from the last Launch(); used to quit before reconnect
	stopPlayerCh       chan struct{}        // closed to stop the active video/audio decoder goroutines
	activeWrapper      *MoonlightCgoWrapper // set while a stream is running, used for input routing
	tailscaleSvc       *TailscaleService    // optional; if set, Moonlight uses its dialer for Tailscale IPs
	stopMoonlightProxy func()               // non-nil when a tsnet proxy is active for internet streaming

	// The plain GameStream host case (no usbridge agent, see
	// SetGameStreamOnly and host_virtual_display.go).
	gameStreamOnly       atomic.Bool
	hostVirtualDisplay   atomic.Bool // its /serverinfo reports VirtualDisplayCapable
	hostVirtualDisplayOK atomic.Bool // ... and VirtualDisplayDriverReady

	launchAppID atomic.Int32 // the host app the next /launch starts (host_apps.go); 0 = Desktop
}

// SetAPISecret stores the master secret used to HMAC-sign requests to the usbridge API.
func (m *MoonlightService) SetAPISecret(secret []byte) {
	m.apiSecret = secret
}

// SetTailscaleService wires in the Tailscale service so that Moonlight can use
// the Tailscale-aware dialer when userspace Tailscale is active (Android).
// On kernel Tailscale or desktop, the standard OS dialer already routes correctly.
func (m *MoonlightService) SetTailscaleService(ts *TailscaleService) {
	m.tailscaleSvc = ts
}

// NewMoonlightService creates a new MoonlightService.
func NewMoonlightService(config *models.AppConfig) *MoonlightService {
	// On Android, point identity storage at the persistent files dir before loading.
	initMoonlightConfigDir()
	// Initialize Moonlight Identity and Client
	identity, err := moonlight.LoadOrGenerateIdentity()
	if err != nil {
		logrus.Panicf("❌ Failed to load or generate Moonlight identity: %v", err)
	}

	return &MoonlightService{
		config: config,
		// Standard GameStream ports: HTTP=47989, HTTPS=47984.
		// If usbridge_service exposes them differently, we need to pass the proxied ports.
		// For now, we try the standard ports, or the configured USBPort.
		client: moonlight.NewClient("", 47989, 47984, identity),
	}
}

// sunshineAdminPort is the Sunshine admin port the connected agent reports
// in /api/video/info (0: not reported -- a board, or an older agent).
var sunshineAdminPort atomic.Int32

// SetSunshineAdminPort tells Moonlight the agent's Sunshine admin port (its
// "Sunshine port" setting, 47990 by default): the NvHTTP port is one below,
// HTTPS five below that. 0 goes back to the defaults.
func SetSunshineAdminPort(port int) {
	if port < 7 || port > 65535 {
		port = 0
	}
	sunshineAdminPort.Store(int32(port))
}

// MoonlightPorts are the NvHTTP and HTTPS ports to reach Sunshine on.
func MoonlightPorts() (httpPort, httpsPort int) {
	if p := int(sunshineAdminPort.Load()); p > 0 {
		return p - 1, p - 6
	}
	return 47989, 47984
}

func (m *MoonlightService) ConnectToMoonlight() error {
	// Create a fresh abort channel for this connection attempt so Disconnect()
	// can interrupt any blocking HTTP call or post-connect setup.
	abort := make(chan struct{})
	m.mu.Lock()
	// Refuse to start a second attempt while one is still mid-flight instead
	// of just letting it run and sorting out the fallout with connGen
	// afterward. The abort channel above only gets checked at synchronous
	// checkpoints between stages — it does not cancel an HTTP request that's
	// already in flight. Two overlapping attempts can therefore both reach
	// Sunshine's /launch with two different rikeys close together; Sunshine
	// binds whichever /launch lands last as the pending session, so the
	// *other* attempt's RTSP/ENet handshake ends up keyed against a session
	// Sunshine has already replaced — a persistent "Failed to verify tag on
	// control packet" for that connection's whole lifetime, not just a
	// transient reordering blip. Reject the second attempt outright; the
	// existing reconcile "coalesced" retry picks it up once the first one
	// finishes.
	if m.connecting {
		m.mu.Unlock()
		return fmt.Errorf("connect already in progress")
	}
	m.connecting = true
	defer func() {
		m.mu.Lock()
		m.connecting = false
		m.mu.Unlock()
	}()
	myConnGen := m.connGen.Add(1)
	m.isRunning = true
	// Close any previous abort channel from a stale concurrent call.
	if m.abort != nil {
		select {
		case <-m.abort: // already closed
		default:
			close(m.abort)
		}
	}
	m.abort = abort
	m.mu.Unlock()

	aborted := func() bool {
		select {
		case <-abort:
			return true
		default:
			return false
		}
	}

	logrus.Info("🌕 Moonlight protocol: ConnectToMoonlight called")

	// 1. Setup client with the correct host (and dialer, see prepareGameStreamClient)
	m.prepareGameStreamClient()

	// A guest is let in by the person at the computer before anything else.
	if m.guest != nil {
		if err := m.awaitGuestConsent(abort); err != nil {
			m.isRunning = false
			return err
		}
	}

	tConnect := time.Now()

	// 2. Fetch Server Info
	serverInfo, err := m.client.GetServerInfo()
	logrus.Infof("⏱️ [Moonlight] serverinfo: %.0fms", float64(time.Since(tConnect).Milliseconds()))
	if err != nil {
		m.isRunning = false
		return fmt.Errorf("failed to fetch server info (Sunshine down?): %v", err)
	}

	if serverInfo.PairStatus == 0 {
		logrus.Info("🔒 Moonlight Host is NOT PAIRED. Starting pairing flow...")

		// Reuse the same PIN across reconnects so the user only needs to enter it once.
		if m.pairingPIN == "" {
			m.pairingPIN = moonlight.GeneratePIN()
		}
		pin := m.pairingPIN
		logrus.Infof("🔐 MOONLIGHT PAIRING REQUIRED. Auto-submitting PIN %s to usbridge service...", pin)

		// Pair() blocks in the getservercert stage until Sunshine receives the PIN via its web API.
		// Start it in a goroutine, then submit the PIN after giving Sunshine time to register the request.
		// pairCtx lets Disconnect() abort that wait when the human closes the PIN overlay
		// instead of leaving the UI stuck until Sunshine's 120s pairing timeout.
		pairCtx, pairCancel := context.WithCancel(context.Background())
		m.mu.Lock()
		m.pairCancel = pairCancel
		m.mu.Unlock()
		pairErrCh := make(chan error, 1)
		go func() { pairErrCh <- m.client.Pair(pairCtx, pin) }()

		time.Sleep(500 * time.Millisecond) // let Sunshine register the pending pairing
		if aborted() {
			pairCancel()
			<-pairErrCh
			m.mu.Lock()
			m.pairCancel = nil
			m.mu.Unlock()
			m.isRunning = false
			return fmt.Errorf("connect aborted by disconnect (pairing)")
		}

		if submitErr := m.submitPinToService(pin); submitErr != nil {
			// Not a usbridge agent (a stock Sunshine or real NVIDIA GameStream
			// host returns 404 here -- it has no such endpoint at all): fall
			// back to the standard Moonlight flow and let the human enter the
			// PIN on the host themselves. m.client.Pair's getservercert
			// request above is already blocked waiting for exactly that, so
			// once the host operator accepts the PIN, pairErrCh below
			// resolves and pairing completes with no further action here --
			// same as the official Moonlight client against a host it isn't
			// specially integrated with.
			logrus.Warnf("⚠️ [Moonlight] Auto-PIN failed (%v). Enter PIN manually on host: %s", submitErr, pin)
			if m.onPairingPINRequired != nil {
				m.onPairingPINRequired(pin)
			}
		}

		err = <-pairErrCh
		pairCancel()
		m.mu.Lock()
		m.pairCancel = nil
		m.mu.Unlock()
		if m.onPairingPINResolved != nil {
			m.onPairingPINResolved()
		}
		if aborted() {
			m.isRunning = false
			return fmt.Errorf("connect aborted by disconnect (pairing)")
		}
		if err != nil {
			errStr := fmt.Errorf("pairing failed: %v", err)
			logrus.Error(errStr)
			if m.onError != nil {
				m.onError(errStr)
			}
			m.isRunning = false
			return errStr
		}

		if aborted() {
			m.isRunning = false
			return fmt.Errorf("connect aborted by disconnect (post-pair)")
		}

		m.pairingPIN = "" // clear after success so future disconnects get a fresh PIN
		logrus.Info("✅ Moonlight pairing successful!")

		// Retry getting server info
		serverInfo, err = m.client.GetServerInfo()
		if err != nil {
			m.isRunning = false
			return fmt.Errorf("failed to get server info after pairing: %v", err)
		}
	}

	if aborted() {
		m.isRunning = false
		return fmt.Errorf("connect aborted by disconnect (post-serverinfo)")
	}

	logrus.Infof("🖥️ Sunshine Server Info: AppVersion=%s, GfeVersion=%s", serverInfo.AppVersion, serverInfo.GfeVersion)
	m.noteHostVirtualDisplay(serverInfo)

	// 3. Fetch App List to find 'Desktop'
	t1 := time.Now()
	apps, err := m.client.GetAppList()
	logrus.Infof("⏱️ [Moonlight] applist: %.0fms (total %.0fms)", float64(time.Since(t1).Milliseconds()), float64(time.Since(tConnect).Milliseconds()))
	if err != nil {
		m.isRunning = false
		return fmt.Errorf("failed to get app list: %v", err)
	}

	if aborted() {
		m.isRunning = false
		return fmt.Errorf("connect aborted by disconnect (post-applist)")
	}

	appId := m.pickLaunchApp(apps)
	if serverInfo.CurrentGame != 0 && serverInfo.CurrentGame != appId && m.launchAppID.Load() != 0 {
		// Another app is still running on the host: /launch would be refused
		// and /resume reattach to it, not start the chosen one.
		logrus.Infof("🎮 host runs app %d, ending it to start app %d", serverInfo.CurrentGame, appId)
		if err := m.client.Quit(serverInfo.CurrentGame); err != nil {
			logrus.Warnf("🎮 /cancel of app %d failed (non-fatal): %v", serverInfo.CurrentGame, err)
		}
	}

	// 4. Launch App
	fps := 30
	if m.fps > 0 {
		fps = m.fps
	} else if m.config.VideoFPS > 0 {
		fps = m.config.VideoFPS
	}
	if fps > maxSupportedFPS {
		fps = maxSupportedFPS
	}
	// Android: no more frames than the display can show (a 60 Hz Redmi A2
	// asked for 120 decoded ~100 fps to show 60, and its decoder fell
	// behind). 0 = unknown / not Android.
	if hz := displayMaxFPS(); hz > 0 && fps > hz {
		logrus.Infof("🌕 [Moonlight] %d fps is above this display's %d Hz; asking the host for %d", fps, hz, hz)
		fps = hz
	}
	bitrate := 10000 // 10 Mbps default, overridden by SetBitrate (wired to the video-start dialog's slider)
	if m.bitrate > 0 {
		bitrate = m.bitrate
	}

	// A decoder refuses to configure above its maximum size (Snapdragon 695:
	// 1920x1088), so a 4K request would launch a stream nothing can show.
	// Ask the host for the largest size this device decodes at the requested
	// fps instead (Pixel 4a: 4K only at 30, 1440p at 60), and never faster
	// than the decoder is rated for: an OMX decoder on a 90 Hz Snapdragon
	// 460 fed 1080p90 (rated 60) ran out of input buffers and fell to ~12
	// fps of IDR recoveries.
	if m.width > 0 && m.height > 0 {
		if fw, fh, maxFPS, ok := decoderFitSize(m.videoMode, m.width, m.height, fps); ok {
			if fw != m.width || fh != m.height {
				logrus.Infof("🌕 [Moonlight] %dx%d is beyond this device's %s decoder at the requested rate; asking the host for %dx%d (decoder rated up to %d fps there)",
					m.width, m.height, m.videoMode, fw, fh, maxFPS)
				m.width, m.height = fw, fh
			}
			if maxFPS >= 30 && fps > maxFPS {
				logrus.Infof("🌕 [Moonlight] %d fps is above this device's %s decoder rating at %dx%d; asking the host for %d",
					fps, m.videoMode, fw, fh, maxFPS)
				fps = maxFPS
			}
		}
	}

	t2 := time.Now()
	launchParams := m.stockHostLaunchParams()
	vrr := DisplaySupportsVRR()
	setVrrRequested(vrr)
	if vrr {
		if launchParams == nil {
			launchParams = map[string]string{}
		}
		launchParams["vrr"] = "1"
		if fn := phaseSyncApplyFn; fn != nil {
			fn(false)
		}
		logrus.Info("🎞️ [Moonlight] hardware VRR supported; requesting vrr=1 (phase lock disabled)")
	} else if fn := phaseSyncApplyFn; fn != nil {
		fn(!CurrentVideoRendererPrefs().PhaseSyncOff)
	}
	logrus.Infof("🎯 [CODEC-TRACE] ConnectToMoonlight: about to call client.Launch(appId=%d, videoMode=%q, %dx%d@%d, bitrate=%d) -- videoMode here is what m.SetVideoMode last set",
		appId, m.videoMode, m.width, m.height, fps, bitrate)
	sessionUrl, rikey, err := m.client.Launch(appId, m.videoMode, m.width, m.height, fps, bitrate, launchParams)
	logrus.Infof("⏱️ [Moonlight] launch/resume HTTP: %.0fms (total %.0fms)", float64(time.Since(t2).Milliseconds()), float64(time.Since(tConnect).Milliseconds()))
	if err != nil {
		m.isRunning = false
		return fmt.Errorf("failed to launch app: %v", err)
	}

	if aborted() {
		m.isRunning = false
		return fmt.Errorf("connect aborted by disconnect (post-launch)")
	}

	m.lastAppId = appId
	logrus.Infof("🚀 Moonlight App Launched! RTSP Session URL: %s", sessionUrl)

	// Stop any previous player goroutines before starting new ones.
	// Protected by mu to prevent concurrent close from Disconnect().
	m.mu.Lock()
	prevStopCh := m.stopPlayerCh
	newStopCh := make(chan struct{})
	m.stopPlayerCh = newStopCh
	m.mu.Unlock()

	if prevStopCh != nil {
		close(prevStopCh)
	}
	stopCh := newStopCh // capture for closures below

	width, height := m.width, m.height
	if width == 0 {
		width = 1920
	}
	if height == 0 {
		height = 1080
	}

	// Determine decode path once so closures below capture a stable value.
	vtPath := usesVideoToolbox()

	// 5a. Video pipe. Every platform now decodes in-process (VideoToolbox /
	//     libavcodec) via a direct frame callback and closes pipeRead
	//     immediately without reading from it — the pipe exists only to keep
	//     startMoonlightVideoDecoder's signature uniform across platforms.
	pipeRead, pipeWrite, err := os.Pipe()
	if err != nil {
		m.isRunning = false
		return fmt.Errorf("pipe: %v", err)
	}

	// 5aa. Audio pipe: ar_decode writes S16LE PCM for startMoonlightAudio to consume.
	var audioPipeWrite *os.File
	if audioPipeRead, apw, aerr := os.Pipe(); aerr != nil {
		logrus.Warnf("🔊 [Moonlight/Audio] failed to create audio pipe: %v — audio disabled", aerr)
	} else {
		audioPipeWrite = apw
		if aerr := startMoonlightAudio(audioPipeRead, stopCh, func(err error) {
			if err != nil {
				logrus.Warnf("🔊 [Moonlight/Audio] stopped: %v", err)
			} else {
				logrus.Info("🔊 [Moonlight/Audio] stopped cleanly")
			}
		}); aerr != nil {
			logrus.Warnf("🔊 [Moonlight/Audio] failed to start: %v — audio disabled", aerr)
			_ = audioPipeRead.Close()
			_ = audioPipeWrite.Close()
			audioPipeWrite = nil
		}
	}

	// 5b. Start video decode path (non-blocking). On every platform,
	//     startMoonlightVideoDecoder registers the in-process frame callback
	//     (VideoToolbox / libavcodec) and closes pipeRead; no subprocess is started.
	if err := startMoonlightVideoDecoder(pipeRead, width, height, stopCh,
		func(img image.Image) {
			if m.onFrameReceived != nil {
				m.onFrameReceived(img)
			}
		},
		func(playerErr error) {
			// This fires for the OLD decoder too: reconnecting closes
			// prevStopCh (below) to shut down whichever decoder the
			// previous ConnectToMoonlight call started, and that decoder's
			// own async stop lands here some time later — potentially
			// *after* this newer attempt has already run past its own
			// `m.isRunning = true` (top of this function) and is streaming
			// happily. Without this guard, the stale callback's
			// unconditional `m.isRunning = false` clobbers that back to
			// false with nothing left to ever set it true again, and
			// IsConnected() stays false for the rest of the session —
			// silently dropping every keyboard/mouse input send despite
			// video/audio still visibly working. Same fix, same reasoning
			// as the wrapper.StartStream callback's own connGen check
			// below; this one just didn't have it.
			if m.connGen.Load() != myConnGen {
				logrus.Debugf("🌕 [Moonlight/Player] stop callback for superseded connGen=%d (current=%d) ignored", myConnGen, m.connGen.Load())
				return
			}
			m.mu.Lock()
			m.isRunning = false
			m.mu.Unlock()
			if playerErr != nil {
				logrus.Errorf("🌕 [Moonlight/Player] stopped with error: %v", playerErr)
				if m.onError != nil {
					m.onError(fmt.Errorf("moonlight stream ended: %v", playerErr))
				}
			} else {
				logrus.Info("🌕 [Moonlight/Player] stopped cleanly")
			}
			if m.onStateChanged != nil {
				m.onStateChanged("disconnected")
			}
		},
	); err != nil {
		_ = pipeRead.Close()
		_ = pipeWrite.Close()
		if audioPipeWrite != nil {
			_ = audioPipeWrite.Close()
		}
		m.isRunning = false
		return fmt.Errorf("failed to start video decode path: %v", err)
	}

	// 5c. Start LiStartConnection in background goroutine.
	//   dr_submit feeds the platform decoder (VideoToolbox / libavcodec /
	//   AMediaCodec) directly on every platform; pipeWrite is passed through
	//   but its fd is unused by do_li_start.
	// On Android with userspace tsnet, C-level BSD sockets bypass the Go tsnet
	// stack and have no kernel route to a 100.x tailnet IP at all.
	// m.client.Host being a tailnet address is the user's explicit choice to
	// connect over Tailscale — always honor that and route the C-level
	// sockets through the local tsnet proxy. This used to opportunistically
	// probe for a same-LAN direct IP and silently switch to it instead,
	// which (a) meant "Tailscale" didn't actually mean Tailscale, and (b)
	// wasn't even the fix for the control-stream disconnects it was
	// suspected of — reconnects were reproduced on both paths.
	moonlightHost := m.client.Host
	if m.tailscaleSvc != nil && needsEmbeddedTailnet(m.client.Host) {
		rtspPort := 48010 // default; parse from sessionUrl for accuracy
		if _, portStr, splitErr := net.SplitHostPort(sessionUrl); splitErr == nil {
			if p, perr := strconv.Atoi(portStr); perr == nil && p > 0 {
				rtspPort = p
			}
		}
		stopProxy, localRTSPPort, proxyErr := startMoonlightProxy(m.tailscaleSvc, m.client.Host, rtspPort)
		if proxyErr != nil {
			logrus.Warnf("🌕 [Moonlight/tsnet] proxy failed (%v) — C sockets will use the Tailscale IP directly (needs system VPN)", proxyErr)
		} else {
			moonlightHost = "127.0.0.1"
			// Keep host:port format (no rtsp:// prefix; CGO wrapper handles that per-platform).
			sessionUrl = fmt.Sprintf("127.0.0.1:%d", localRTSPPort)
			m.stopMoonlightProxy = stopProxy
			logrus.Infof("🌕 [Moonlight/Proxy] ✅ tsnet proxy active: moonlightHost=127.0.0.1 rtspProxy=127.0.0.1:%d", localRTSPPort)
		}
	}
	t3 := time.Now()
	wrapper := NewMoonlightCgoWrapper(moonlightHost)
	wrapper.SetAudioMuted(m.audioMuted)

	m.mu.Lock()
	m.activeWrapper = wrapper
	m.mu.Unlock()

	// Diagnostic for HDR/4:4:4 negotiation debugging (2026-09-14): the
	// client's own request and the server's advertised support, logged
	// right before the C-level negotiation so a mismatch between "what we
	// think we're asking for" and "what the server says it supports" is
	// visible without needing to attach a debugger. Safe to leave in --
	// one line per connection attempt, not a hot path.
	// Only ask for HDR if this client can show it right now (the checkbox
	// may have been saved while Windows HDR was on, or on another monitor):
	// an HDR stream the display can't show would have to be tone-mapped
	// client-side, which is expensive. See HdrDisplaySupported.
	hdr := m.hdr
	if hdr && !HdrDisplaySupported() {
		hdr = false
		logrus.Infof("🌕 [Moonlight/HDR-debug] HDR requested but this display/decoder can't show it now -- asking the host for SDR")
	}
	// Same for 4:4:4: a saved checkbox must not ask the host for HEVC RExt
	// 4:4:4 a decoder here can't take -- Android's hardware HEVC decoders
	// fail on the first RExt SPS and the stream never shows a picture.
	color444 := m.color444
	if color444 && m.videoMode == models.VideoModeH265 && !Color444DecodeSupported() {
		color444 = false
		logrus.Infof("🌕 [Moonlight/HDR-debug] 4:4:4 requested but this device's decoder can't take HEVC 4:4:4 -- asking the host for 4:2:0")
	}
	requestedVideoFormat := moonlightVideoFormat(m.videoMode, color444, hdr)
	logrus.Infof("🌕 [Moonlight/HDR-debug] mode=%s color444=%v hdr=%v -> requestedVideoFormat=0x%04X, serverCodecModeSupport=0x%08X",
		m.videoMode, color444, hdr, requestedVideoFormat, serverInfo.ServerCodecModeSupport)
	logrus.Infof("🎯 [CODEC-TRACE] ConnectToMoonlight: about to call wrapper.StartStream with requestedVideoFormat=0x%04X (from videoMode=%q) -- this bitmask is what actually drives RTSP codec negotiation with the server, independent of /launch's \"mode\" param",
		requestedVideoFormat, m.videoMode)

	if err := wrapper.StartStream(
		sessionUrl, rikey,
		serverInfo.AppVersion, serverInfo.GfeVersion,
		serverInfo.ServerCodecModeSupport,
		requestedVideoFormat,
		width, height, fps, bitrate,
		pipeWrite, audioPipeWrite,
		func(cgoErr error) {
			// The tsnet proxy (if any) belongs to this specific connection
			// attempt. Whatever ends the stream — a clean stop or a mid-stream
			// C error like a failed RTSP handshake — this callback is the one
			// place guaranteed to fire for every path (vtPath and not), so it
			// owns the proxy teardown. Leaving it running past this point just
			// leaks its bound UDP port (127.0.0.1:47999), which fails the next
			// reconnect's proxy bind with "address already in use" and forces
			// it onto the unreliable direct-Tailscale-IP fallback instead.
			m.stopActiveProxy()

			// A newer ConnectToMoonlight attempt may already be running (or have
			// succeeded) by the time this callback fires for a stale/superseded
			// one — e.g. a fast reconnect where this attempt's own RTSP
			// handshake failed after a newer attempt had already started. Only
			// the current generation may report an error or flip isRunning /
			// onStateChanged, otherwise a late failure callback from the old
			// attempt clobbers state a newer, healthy connection already set,
			// leaving isRunning stuck false (and therefore IsConnected()==false,
			// silently dropping every input send) despite streaming happily.
			if m.connGen.Load() != myConnGen {
				logrus.Debugf("🌕 [Moonlight] stream callback for superseded connGen=%d (current=%d) ignored", myConnGen, m.connGen.Load())
				return
			}

			if cgoErr != nil {
				logrus.Errorf("🌕 [Moonlight/CGO] stream error: %v", cgoErr)
				if m.onError != nil {
					m.onError(cgoErr)
				}
			}
			// In-process decode path: there's no subprocess to signal stream
			// end, so we handle the state change here instead.
			if vtPath {
				m.mu.Lock()
				m.isRunning = false
				m.mu.Unlock()
				clearMoonlightStreamReadyHandler()
				if cgoErr == nil {
					logrus.Info("🌕 [Moonlight/VT] stream stopped cleanly")
				}
				if m.onStateChanged != nil {
					m.onStateChanged("disconnected")
				}
			}
		},
	); err != nil {
		_ = pipeWrite.Close()
		if audioPipeWrite != nil {
			_ = audioPipeWrite.Close()
		}
		m.mu.Lock()
		m.activeWrapper = nil
		m.isRunning = false
		m.mu.Unlock()
		clearMoonlightStreamReadyHandler()
		return fmt.Errorf("failed to start LiStartConnection: %v", err)
	}

	// Final abort check: if Disconnect was called while StartStream was setting up,
	// stop the stream now and return an error so the caller (VideoWidget) knows not
	// to mark the session as active.
	if aborted() {
		logrus.Info("🌕 [Moonlight] connect was aborted during stream setup — stopping immediately")
		wrapper.StopStream()
		m.mu.Lock()
		m.activeWrapper = nil
		m.isRunning = false
		m.mu.Unlock()
		clearMoonlightStreamReadyHandler()
		return fmt.Errorf("connect aborted by disconnect (post-start)")
	}

	logrus.Infof("⏱️ [Moonlight] LiStartConnection submitted: %.0fms (total %.0fms). Waiting for handshake...", float64(time.Since(t3).Milliseconds()), float64(time.Since(tConnect).Milliseconds()))

	// Do not fire "connected" here. LiStartConnection is async: at this point
	// we are typically still in control-stream-start (ENet on UDP 47999).
	// VideoWidget's 4s no-frame watchdog used to start on this callback and
	// LiStopConnection a live handshake (WSAEINTR / error 10004). The real
	// ready signal is goMoonlightConnected → notifyMoonlightStreamReady.
	m.armStreamReadyCallback()

	return nil
}

func (m *MoonlightService) ConnectToUDPViaPipe(pipeReader *os.File) error {
	return fmt.Errorf("ConnectToUDPViaPipe not supported by MoonlightService")
}

// stopActiveProxy stops and clears the tsnet proxy for the current connection
// attempt, if one is active. Safe to call multiple times (e.g. once from the
// stream-end callback and again from a later Disconnect()) since it's a no-op
// once m.stopMoonlightProxy has already been cleared.
func (m *MoonlightService) stopActiveProxy() {
	m.mu.Lock()
	stopProxy := m.stopMoonlightProxy
	m.stopMoonlightProxy = nil
	m.mu.Unlock()
	if stopProxy != nil {
		stopProxy()
	}
}

func (m *MoonlightService) Disconnect() error {
	logrus.Info("🌕 Moonlight protocol: Disconnect called")
	clearMoonlightStreamReadyHandler()

	// Take a snapshot of everything we need to clean up under the lock,
	// then do all blocking operations outside the lock.
	m.mu.Lock()
	m.isRunning = false

	// Signal any in-progress ConnectToMoonlight to abort.
	if m.abort != nil {
		select {
		case <-m.abort: // already closed
		default:
			close(m.abort)
		}
		m.abort = nil
	}
	if m.pairCancel != nil {
		m.pairCancel()
		m.pairCancel = nil
	}

	activeWrapper := m.activeWrapper
	m.activeWrapper = nil

	stopCh := m.stopPlayerCh
	m.stopPlayerCh = nil
	m.mu.Unlock()

	// LiStopConnection interrupts the LiStartConnection goroutine; the stream's
	// completion callback (registered in StartStream) then reports "disconnected".
	//
	// This must run BEFORE stopActiveProxy(), not after: moonlight-common-c's
	// control stream teardown attempts a *graceful* ENet disconnect --
	// send a disconnect packet, then wait up to CONTROL_STREAM_LINGER_TIMEOUT_SEC
	// (2s, fixed) for the peer to ACK it. Tearing down our local tsnet proxy
	// first closes the UDP relay that packet and its ACK would have to travel
	// through, so the ACK can never arrive and this always burns the full 2s
	// timeout ("Timed out waiting for ENet peer to acknowledge disconnection").
	// Every tailnet connection goes through this proxy now (see Connect()), so
	// this was adding a guaranteed ~2s stall to every disconnect+reconnect
	// (e.g. switching codecs) that a direct LAN connection never used to hit.
	if activeWrapper != nil {
		activeWrapper.StopStream()
	} else {
		NewMoonlightCgoWrapper(m.host()).StopStream()
	}

	m.stopActiveProxy()

	if stopCh != nil {
		close(stopCh)
	}
	if m.onStateChanged != nil {
		m.onStateChanged("disconnected")
	}

	// Tell Sunshine to end the app session on every disconnect, not just before
	// a Reconnect(). Without this, Sunshine keeps reporting "an app is already
	// running" on the *next* connect (even a clean one, e.g. a plain
	// disconnect+reconnect from the Control tab), forcing that connect down the
	// /resume path instead of /launch. Measured cost of that: ~5s HTTP round
	// trip before the Moonlight handshake even starts (tests/test_android_video_launch.sh),
	// vs the handshake itself completing in ~450ms once /resume returns.
	//
	// Bounded-waited here, not fully fire-and-forget: this used to be a bare
	// `go func()` that Disconnect() didn't wait on at all, racing the very next
	// ConnectToMoonlight's /launch call against this /cancel. When /launch lost
	// that race, Sunshine still reported the old app as running, so Launch()
	// silently fell back to /resume — which resumes the *existing* encoder
	// session verbatim and ignores every parameter in the new request,
	// including m.videoMode. That made a codec switch in the video settings
	// dialog (stop, then immediately restart with the new VideoMode — see
	// reconcileVideoState) look like it was never sent: the server kept
	// encoding with whatever codec the previous session had negotiated.
	// stopVideoInternal already bounds its own wait on Disconnect() at 3s, so
	// capping this well under that keeps the same "never block forever"
	// guarantee while making the common quick-restart case reliably land on
	// /launch instead of /resume.
	if m.lastAppId != 0 {
		appID := m.lastAppId
		m.lastAppId = 0
		client := m.client
		done := make(chan struct{})
		cancelStart := time.Now()
		logrus.Infof("🎯 [CODEC-TRACE] Disconnect: sending /cancel for appId=%d, waiting up to 1.5s before returning", appID)
		go func() {
			defer close(done)
			if err := client.Quit(appID); err != nil {
				logrus.Warnf("🌕 [Moonlight] /cancel on disconnect failed (non-fatal): %v", err)
			} else {
				logrus.Info("🌕 [Moonlight] /cancel sent on disconnect — Sunshine session reset for next connect")
			}
		}()
		select {
		case <-done:
			logrus.Infof("🎯 [CODEC-TRACE] Disconnect: /cancel completed after %v -- next Launch() should land on /launch, not /resume", time.Since(cancelStart))
		case <-time.After(1500 * time.Millisecond):
			logrus.Warnf("🎯 [CODEC-TRACE] Disconnect: /cancel did NOT complete within 1.5s (proceeding anyway) -- the next Launch() may still race into /resume and silently ignore the new codec/mode")
		}
	} else {
		logrus.Infof("🎯 [CODEC-TRACE] Disconnect: m.lastAppId == 0, no /cancel sent (no prior session to end)")
	}

	return nil
}

// ── MoonlightInputSender implementation ──────────────────────────────────────

func (m *MoonlightService) SendMoonlightKey(vkCode int16, action int8, modifiers int8) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightKey(vkCode, action, modifiers)
	}
}

func (m *MoonlightService) SendMoonlightMouseMove(dx, dy int16) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightMouseMove(dx, dy)
	}
}

func (m *MoonlightService) SendMoonlightMousePosition(x, y, refW, refH int16) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightMousePosition(x, y, refW, refH)
	}
}

func (m *MoonlightService) SendMoonlightMouseButton(action int8, button int) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightMouseButton(action, button)
	}
}

func (m *MoonlightService) SendMoonlightScroll(clicks int8) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightScroll(clicks)
	}
}

func (m *MoonlightService) SendMoonlightHScroll(clicks int8) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightHScroll(clicks)
	}
}

func (m *MoonlightService) SendMoonlightControllerEvent(controllerNumber uint16, activeGamepadMask uint16, buttons uint32, leftTrigger uint8, rightTrigger uint8, leftStickX int16, leftStickY int16, rightStickX int16, rightStickY int16) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightControllerEvent(controllerNumber, activeGamepadMask, buttons, leftTrigger, rightTrigger, leftStickX, leftStickY, rightStickX, rightStickY)
	}
}

func (m *MoonlightService) SendMoonlightControllerArrival(controllerNumber uint16, activeGamepadMask uint16, controllerType uint8, supportedButtonFlags uint32, capabilities uint16) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightControllerArrival(controllerNumber, activeGamepadMask, controllerType, supportedButtonFlags, capabilities)
	}
}

func (m *MoonlightService) SendMoonlightPenEvent(
	eventType, toolType, penButtons uint8,
	x, y, pressureOrDistance float32,
	rotation uint16, tilt uint8,
) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightPenEvent(eventType, toolType, penButtons, x, y, pressureOrDistance, rotation, tilt)
	}
}

func (m *MoonlightService) IsInputActive() bool {
	return m.activeWrapper != nil && m.activeWrapper.IsInputActive()
}

// NegotiatedVideoCodecName returns the codec moonlight-common-c actually
// negotiated with the server for the current session, straight from
// dr_setup's NegotiatedVideoFormat — see MoonlightCgoWrapper.NegotiatedVideoCodecName.
func (m *MoonlightService) NegotiatedVideoCodecName() (string, bool) {
	if m.activeWrapper == nil {
		return "", false
	}
	return m.activeWrapper.NegotiatedVideoCodecName()
}

func (m *MoonlightService) SendMoonlightUtf8Text(text string) {
	if m.activeWrapper != nil {
		m.activeWrapper.SendMoonlightUtf8Text(text)
	}
}

var _ MoonlightInputSender = (*MoonlightService)(nil)

// ── Audio mute ────────────────────────────────────────────────────────────────

func (m *MoonlightService) SetAudioMuted(muted bool) {
	m.audioMuted = muted
	if m.activeWrapper != nil {
		m.activeWrapper.SetAudioMuted(muted)
	}
}

func (m *MoonlightService) GetAudioMuted() bool {
	return m.audioMuted
}

func (m *MoonlightService) host() string {
	if m.serverHost != "" {
		return m.serverHost
	}
	return m.client.Host
}

func (m *MoonlightService) Reconnect() error {
	_ = m.Disconnect()
	// Tell Sunshine to end the current session before reconnecting. This resets
	// Sunshine's internal session state so the next Launch() gets a fresh session
	// instead of resuming a potentially-corrupted one (which causes code=60 / ETIMEDOUT).
	if m.lastAppId != 0 {
		if err := m.client.Quit(m.lastAppId); err != nil {
			logrus.Warnf("🌕 [Moonlight] /cancel failed (non-fatal): %v", err)
		} else {
			logrus.Info("🌕 [Moonlight] /cancel sent — Sunshine session reset")
		}
	}
	return m.ConnectToMoonlight()
}

// prepareGameStreamClient points m.client at the current serverHost and picks
// the dialer for it. Shared by ConnectToMoonlight and ProbeGameStreamHost.
func (m *MoonlightService) prepareGameStreamClient() {
	m.client.Host = m.serverHost
	if m.client.Host == "0.0.0.0" || m.client.Host == "" {
		m.client.Host = "127.0.0.1" // Default to localhost if unbound
	}
	m.client.Port, m.client.HTTPSPort = MoonlightPorts()

	// Use the tsnet-aware dialer for Moonlight HTTP only when the target host is
	// actually a Tailscale peer. tsnet's userspace netstack does not route plain LAN
	// addresses (e.g. a "protocol=direct" 192.168.x.x host) reliably — when tsnet has
	// no login/tailnet session, dialing such a host through it hangs indefinitely
	// (srv.HTTPClient() has no request timeout), which looked like a silent black
	// screen: GetServerInfo() below never returned and never logged an error.
	if m.tailscaleSvc != nil && needsEmbeddedTailnet(m.client.Host) {
		if tsHTTP, err := m.tailscaleSvc.HTTPClient(); err == nil && tsHTTP.Transport != nil {
			if tr, ok := tsHTTP.Transport.(*http.Transport); ok && tr.DialContext != nil {
				m.client.SetDialTransport(tr.DialContext)
				logrus.Info("🌕 [Moonlight] using Tailscale tsnet dialer for Sunshine HTTP")
			}
		}
		// Confirm the data path to Sunshine's HTTP port is actually usable
		// before firing the first real request -- see WaitForPeerReachable's
		// doc comment for why a real dial (not just Status()) matters here,
		// e.g. after a DERP relay change.
		m.tailscaleSvc.WaitForPeerReachable(context.Background(), m.client.Host, strconv.Itoa(m.client.Port), 8*time.Second)
	} else {
		// A previous Tailscale host left the tsnet dialer in m.client.
		m.client.SetDialTransport(nil)
	}
}

// ProbeGameStreamHost checks that serverHost answers the GameStream
// /serverinfo endpoint (HTTP 47989, the same request Moonlight's host
// discovery makes; it needs no pairing). Used by the GUI's connect flow when
// no master key was entered: the target is then treated as a plain
// Sunshine/GameStream host with no usbridge agent API to verify against, so
// reachability of the streamer itself is the only meaningful check. Pairing
// happens later, on the first ConnectToMoonlight, with the PIN shown to the
// user via onPairingPINRequired.
func (m *MoonlightService) ProbeGameStreamHost(ctx context.Context) error {
	m.prepareGameStreamClient()
	done := make(chan error, 1)
	go func() {
		info, err := m.client.GetServerInfo()
		if err == nil {
			m.noteHostVirtualDisplay(info)
		}
		done <- err
	}()
	select {
	case err := <-done:
		return err
	case <-ctx.Done():
		return ctx.Err()
	}
}

// submitPinToService sends the pairing PIN to the usbridge service, which forwards it
// to Sunshine's local web API so the getservercert handshake can complete automatically.
func (m *MoonlightService) submitPinToService(pin string) error {
	// The agent only relays a signed PIN (agent/internal/api/security.go's
	// LimitPIN): an unsigned one would let anyone on the network pair
	// themselves. Without the master key the user enters the PIN on the
	// host (agent window's Moonlight "+", or the streamer's own pairing page).
	if len(m.apiSecret) == 0 && m.guest == nil {
		return fmt.Errorf("no master key: PIN must be entered on the host")
	}
	if m.guest != nil {
		// A guest's PIN goes through the client that signs with the guest's
		// ticket (and dials over the guest network).
		return m.submitGuestPin(m.guestAPI(), pin)
	}
	host := m.serverHost
	if host == "" {
		host = "127.0.0.1"
	}
	port := m.config.USBPort
	if port == 0 {
		port = 8080
	}
	// See usbapi.BrowserIsHTTPS's doc comment: the wasm/browser build must
	// use the agent's HTTPS listener when this page itself was loaded over
	// https, or the pairing POST below gets silently blocked as mixed
	// content (never reaches the network at all, not even a failed
	// request). Always false on desktop-native builds -- port/scheme are
	// unchanged there.
	scheme := "http"
	if usbapi.BrowserIsHTTPS() {
		scheme = "https"
		port = m.config.USBTLSPort
		if port == 0 {
			port = 8443
		}
	}

	body, _ := json.Marshal(map[string]string{"pin": pin})

	// Signed requests to an actual Tailscale peer must go through the tsnet dialer —
	// the OS dialer can't reach Tailscale IPs. But for a plain LAN host
	// (protocol=direct), tsnet's netstack can't route there either (when
	// unauthenticated it black-holes the connection), so this must only apply
	// when the target is actually a tailnet address — see isLikelyTailnetHost.
	tsHTTPClient := (*http.Client)(nil)
	if m.tailscaleSvc != nil && needsEmbeddedTailnet(host) {
		if c, err := m.tailscaleSvc.HTTPClient(); err == nil {
			tsHTTPClient = c
		}
	}

	var usbClient *usbapi.USBClient
	if tsHTTPClient != nil {
		usbClient = usbapi.NewUSBClientWithHTTPClient(host, port, 10, tsHTTPClient)
	} else {
		usbClient = usbapi.NewUSBClientWithScheme(scheme, host, port, 10, nil)
	}
	usbClient.SetAPISecretV2(m.apiSecret)
	if _, _, isLocal := usbapi.ParseLocalToken([]byte(m.apiSecret)); isLocal {
		// Scoped local tokens pair through /api/guest/moonlight-pair so the
		// agent binds the client certificate to the share and clamps its
		// Moonlight permissions to the token's Policy matrix.
		return m.submitGuestPin(usbClient, pin)
	}
	_, err := usbClient.PostRaw("/api/moonlight/pin", body)
	return err
}

func (m *MoonlightService) SetOnFrameReceived(callback func(image.Image)) {
	m.onFrameReceived = callback
}

func (m *MoonlightService) SetOnStateChanged(callback func(string)) {
	m.onStateChanged = callback
}

var (
	moonlightReadyMu sync.Mutex
	moonlightReadyFn func()
)

func setMoonlightStreamReadyHandler(fn func()) {
	moonlightReadyMu.Lock()
	moonlightReadyFn = fn
	moonlightReadyMu.Unlock()
}

func clearMoonlightStreamReadyHandler() {
	setMoonlightStreamReadyHandler(nil)
}

// notifyMoonlightStreamReady is called from goMoonlightConnected once
// moonlight-common-c has finished RTSP/control/video/audio/input start.
// That is the earliest moment VideoWidget's no-frame watchdog is allowed
// to start — not LiStartConnection-submitted.
func notifyMoonlightStreamReady() {
	moonlightReadyMu.Lock()
	fn := moonlightReadyFn
	moonlightReadyMu.Unlock()
	if fn != nil {
		fn()
	}
}

func (m *MoonlightService) armStreamReadyCallback() {
	setMoonlightStreamReadyHandler(func() {
		clearMoonlightStreamReadyHandler()
		m.mu.Lock()
		running := m.isRunning
		cb := m.onStateChanged
		m.mu.Unlock()
		if !running || cb == nil {
			return
		}
		logrus.Info("🌕 [Moonlight] handshake complete — signaling connected")
		cb("connected")
	})
}

func (m *MoonlightService) SetOnError(callback func(error)) {
	m.onError = callback
}

// SetOnPairingPINRequired registers a callback fired when this client's PIN
// could not be auto-submitted to the host (the usbridge admin API's
// /api/moonlight/pin endpoint returned an error -- e.g. HTTP 404 from a stock
// Sunshine or real NVIDIA GameStream host, which has no such endpoint at
// all). The callback receives the PIN so the UI can display it for the user
// to type into the host's own pairing page, same as the official Moonlight
// client against a host it isn't specially integrated with.
func (m *MoonlightService) SetOnPairingPINRequired(callback func(pin string)) {
	m.onPairingPINRequired = callback
}

// SetOnPairingPINResolved registers a callback fired once Pair() returns,
// success or failure, so a PIN dialog raised via SetOnPairingPINRequired can
// be dismissed. Always fires after onPairingPINRequired when pairing was
// needed at all; never fires otherwise (already-paired hosts skip pairing
// entirely).
func (m *MoonlightService) SetOnPairingPINResolved(callback func()) {
	m.onPairingPINResolved = callback
}

func (m *MoonlightService) IsConnected() bool {
	m.mu.Lock()
	defer m.mu.Unlock()
	return m.isRunning
}

func (m *MoonlightService) GetStats() map[string]interface{} {
	return map[string]interface{}{
		"protocol": "moonlight (stub)",
	}
}

func (m *MoonlightService) GetConfig() *models.AppConfig {
	return m.config
}

func (m *MoonlightService) GetBindHost() string {
	return m.serverHost
}

func (m *MoonlightService) UpdateHost(host string) {
	m.serverHost = host
}

func (m *MoonlightService) UpdateVideoPort(port int) {
	// Moonlight handles its own ports for NVST
}

func (m *MoonlightService) UpdateVideoUDPPort(port int) {
}

func (m *MoonlightService) SetVideoMode(mode string) {
	logrus.Infof("🎯 [CODEC-TRACE] MoonlightService.SetVideoMode: %q -> %q", m.videoMode, mode)
	m.videoMode = mode
}

// SetColor444 requests RustShine Pro 4:4:4 chroma for the next
// ConnectToMoonlight -- see moonlightVideoFormat's doc comment.
func (m *MoonlightService) SetColor444(enabled bool) {
	m.color444 = enabled
}

// SetHdr requests RustShine HDR (HEVC Main10, BT.2020 + PQ) for the next
// ConnectToMoonlight -- see moonlightVideoFormat's doc comment. Independent
// of SetColor444: chroma and dynamic range are separate axes (see
// rust-shine's docs/COLOR_MODES.md) -- today's backends never implement
// both at once (VAAPI has 4:4:4 but not HDR, VideoToolbox has HDR but not
// 4:4:4), but the request itself doesn't assume that, same as
// moonlightVideoFormat not assuming which platform the connected server is.
func (m *MoonlightService) SetHdr(enabled bool) {
	m.hdr = enabled
}

// moonlightVideoFormat maps a video mode string plus the RustShine color
// checkboxes (4:4:4 chroma, HDR dynamic range -- see SetColor444/SetHdr) to
// the VIDEO_FORMAT_* value passed to moonlight-common-c as
// cfg.supportedVideoFormats (matches Limelight.h defines).
//
// This is NOT a single exclusive format request -- RtspConnection.c's
// performRtspHandshake treats it as a bitmask of every format the client
// would accept, and walks its own fixed priority cascade
// (REXT10_444 -> MAIN10 -> REXT8_444, see RtspConnection.c:1111-1118)
// testing each candidate bit against the server's advertised
// ServerCodecModeSupport, taking the first one both sides have. Returning
// only the single "ideal" bit for the color444&&hdr case used to break this:
// no backend implements the combined REXT10_444 profile (see
// docs/COLOR_MODES.md), so serverCodecModeSupport never has that bit, and
// since supportedVideoFormats had *only* 0x0800 set, the MAIN10/REXT8_444
// fallback checks in the cascade (which AND against supportedVideoFormats
// too) also failed -- negotiation silently dropped to bare
// VIDEO_FORMAT_H265, losing HDR AND 4:4:4 both, confirmed live via the
// serverCodecModeSupport=0x80301 (SCM_HEVC_MAIN10|SCM_HEVC_REXT8_444, no
// SCM_HEVC_REXT10_444) / negotiated 0x0100 log pairing (2026-09-14).
//
// Fix: OR in every acceptable fallback bit alongside the ideal one, so the
// C cascade can actually degrade to whichever single feature the server
// does support instead of degrading to neither. moonlight-common-c's own
// cascade order (HDR before 4:4:4) picks the deprioritized feature when
// only one can be had -- not configurable from here without patching
// RtspConnection.c, and matches upstream Moonlight's own preference.
//
// 4:4:4 only changes anything for VideoModeH265 (no backend has an H.264 or
// AV1 4:4:4 profile wired up); HDR applies to H.265 (Main10) and AV1 (Main10,
// falling back to Main8). Both are ignored for H.264 rather than requesting
// a format the server could never satisfy.
func moonlightVideoFormat(mode string, color444, hdr bool) int {
	switch mode {
	case models.VideoModeH265:
		switch {
		case color444 && hdr:
			// Ideal: VIDEO_FORMAT_H265_REXT10_444 (0x0800). Fallbacks the
			// server might actually support instead: VIDEO_FORMAT_H265_MAIN10
			// (0x0200) or VIDEO_FORMAT_H265_REXT8_444 (0x0400) -- see doc
			// comment above for why all three must be OR'd together.
			return 0x0800 | 0x0200 | 0x0400
		case color444:
			return 0x0400 // VIDEO_FORMAT_H265_REXT8_444
		case hdr:
			return 0x0200 // VIDEO_FORMAT_H265_MAIN10
		default:
			return 0x0100 // VIDEO_FORMAT_H265
		}
	case models.VideoModeAV1:
		if hdr {
			// VIDEO_FORMAT_AV1_MAIN10, with VIDEO_FORMAT_AV1_MAIN8 for
			// RtspConnection.c to fall back to against a host that doesn't
			// advertise SCM_AV1_MAIN10.
			return 0x2000 | 0x1000
		}
		return 0x1000 // VIDEO_FORMAT_AV1_MAIN8
	case models.VideoModePyroWave:
		// A saved "pyrowave" on a client that cannot decode it streams H.264.
		if !PyroWaveDecodeSupported() {
			return 0x0001
		}
		// VIDEO_FORMAT_PYROWAVE (USBridge extension), with H.264 as what
		// RtspConnection.c falls back to against a host that does not offer it.
		format := 0x10000 | 0x0001
		// The color upgrades as extra PyroWave bits; RtspConnection.c takes the
		// best one the host's DESCRIBE also offers (4:4:4 is license-gated
		// there), down to plain PyroWave.
		if color444 && PyroWaveColorDecodeSupported(true, false) {
			format |= 0x20000 // VIDEO_FORMAT_PYROWAVE_444
		}
		if hdr && PyroWaveColorDecodeSupported(false, true) {
			format |= 0x40000 // VIDEO_FORMAT_PYROWAVE_HDR
		}
		if color444 && hdr && PyroWaveColorDecodeSupported(true, true) {
			format |= 0x80000 // VIDEO_FORMAT_PYROWAVE_444_HDR
		}
		return format
	default:
		return 0x0001 // VIDEO_FORMAT_H264
	}
}

func (m *MoonlightService) SetExpectedVideoSize(width, height int) {
	m.width = width
	m.height = height
}

// StreamPixelSize is the encode size last passed to SetExpectedVideoSize.
// GetConfig() still returns AppConfig's default 1280×720, which is the wrong
// aspect for a 5:4 / 16:10 / etc. stream and would letterbox the mouse on the
// opposite axis from the picture.
func (m *MoonlightService) StreamPixelSize() (int, int) {
	if m == nil {
		return 0, 0
	}
	if m.width > 0 && m.height > 0 {
		return m.width, m.height
	}
	if m.config != nil && m.config.VideoWidth > 0 && m.config.VideoHeight > 0 {
		return m.config.VideoWidth, m.config.VideoHeight
	}
	return 0, 0
}

// maxSupportedFPS caps what this client will ever request from the encode
// pipeline. Requesting more than the hardware encoder can sustain at the
// negotiated resolution/bitrate causes multi-hundred-ms keyframe stalls and
// IDR-request storms that can drive the session into a disconnect/reconnect
// loop it never recovers from, since every automatic retry re-requests the
// same unsustainable rate. Clamped here (not just in the start dialog's
// dropdown) so a stale saved config or a leftover value from an earlier
// session can't slip through on an automatic reconnect, which never
// re-reads the dialog.
const maxSupportedFPS = 120

func (m *MoonlightService) SetFPS(fps int) {
	if fps > maxSupportedFPS {
		fps = maxSupportedFPS
	}
	m.fps = fps
}

func (m *MoonlightService) SetBitrate(kbps int) {
	m.bitrate = kbps
}

func (m *MoonlightService) SupportsNativeFullscreen() bool {
	return false
}

func (m *MoonlightService) IsNativeFullscreenActive() bool {
	return false
}

func (m *MoonlightService) StartNativeFullscreen() error {
	return nil
}

func (m *MoonlightService) StopNativeFullscreen() error {
	return nil
}

func (m *MoonlightService) ResetRuntimeDecoderFallback() {
}

func (m *MoonlightService) SetAutoReconnect(enabled bool) {
}

func (m *MoonlightService) SetMaxReconnectAttempts(max int) {
}

// IsLikelyTailnetHost is isLikelyTailnetHost, exported for other client-side
// dialers (e.g. usbpass.Attach's tsnet wiring in disk_widget_mount.go) that
// need the same "is this host actually reachable via tsnet" check.
func IsLikelyTailnetHost(host string) bool {
	return isLikelyTailnetHost(host)
}

// isLikelyTailnetHost reports whether host is a Tailscale address (100.64.0.0/10
// CGNAT range or a *.ts.net MagicDNS name), mirroring the same check the deep
// link handler uses to pick internal_host vs tailscale_host.
func isLikelyTailnetHost(host string) bool {
	host = strings.TrimSpace(host)
	if host == "" {
		return false
	}
	if strings.HasSuffix(strings.ToLower(host), ".ts.net") {
		return true
	}
	addr, err := netip.ParseAddr(host)
	if err != nil {
		return false
	}
	return netip.MustParsePrefix("100.64.0.0/10").Contains(addr)
}
