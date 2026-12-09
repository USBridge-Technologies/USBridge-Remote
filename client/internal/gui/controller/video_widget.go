package controller

import (
	"fmt"
	"image"
	"sync"
	"sync/atomic"
	"time"

	"usbridge-client/internal/api"
	"usbridge-client/internal/gui/graphics"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/media"
	"usbridge-client/internal/models"
	"usbridge-client/internal/service"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/widget"
	"github.com/sirupsen/logrus"
)

// VideoWidget is the widget that controls video capture
type VideoWidget struct {
	// onAdoptKVMMouseMode: on connect the KVM's mouse differs from the
	// client's last mode and the client takes the KVM's (no rebuild); the
	// main window routes it through the Devices tab's mouse mode.
	onAdoptKVMMouseMode func(mode string)
	container        *fyne.Container
	videoCanvas      *canvas.Image
	touchpadWrapper  *TouchpadWrapper
	statusLabel      *widget.Label
	infoLabel        *widget.Label
	statsLabel       *widget.Label
	contentContainer *fyne.Container // legacy bottom slot (unused by mobile keyboard overlay)
	keyboardOverlay  *fyne.Container // transparent special-keys strip over video
	collapseFAB      *fyne.Container // dismiss keyboard stack
	ui               *view.VideoWidgetUI
	statsTickerStop  chan struct{}

	// spinnerStop/spinnerMu drive the connecting-spinner frame-cycling
	// goroutine -- see video_widget_spinner.go. Same stop-channel-swap
	// pattern HeaderActionButton.startSpinner already uses. spinnerIsKVM
	// tracks which color variant that goroutine is currently cycling
	// through (see showConnectingSpinner's own doc comment for why this
	// needs tracking at all, not just re-picking frames on every call).
	spinnerMu    sync.Mutex
	spinnerStop  chan struct{}
	spinnerIsKVM bool

	// clearVideoMu serializes clearVideo() (and therefore stopMetalVideo() /
	// the native overlay teardown). Needed because the native Android destroy
	// path (android_vk_destroy in vk_video_impl_android.c) only guards against
	// being called again *after* a prior call finished — it checks g_active
	// then acts, non-atomically — so two concurrent callers can both pass the
	// check and both run the teardown, double-freeing Vulkan/EGL resources.
	// This was hit in practice: the unexpected-termination handler (video_widget_ctor.go)
	// spawns clearVideo() in its own goroutine, which can race with a
	// concurrent explicit disconnect's synchronous clearVideo() call in
	// stopVideoInternal(), producing a SIGSEGV.
	clearVideoMu sync.Mutex

	// State
	isStreaming      bool
	isVideoConnected bool
	isMouseConnected bool // Flag for whether the mouse is connected
	enableVSync      bool // mirrors VideoStartRequest.EnableVSync; set in startVideoWithParamsInternal

	// Services
	usbClient             *api.USBClient
	videoClient           service.VideoClient
	tailscaleService      *service.TailscaleService
	tailscaleVideoEnabled bool   // false when connected via direct/LAN (disables Tailscale UDP routing for video)
	bridgeInternalHost    string // LAN/internal IP of bridge; used to detect same-subnet direct path
	updateStatus          func()
	onFPSChanged          func(float64)
	onResolutionChanged   func(width, height int)
	videoOpMu             sync.Mutex
	videoOpRunning        bool
	desiredStreaming      bool
	videoRestartPending   bool
	moveQueueMu           sync.Mutex
	bottomInset           float32 // Bottom inset (e.g. for the keyboard) that pushes the video upward
	// keyboardViewportLift allows extra upward pan while the keyboard stack
	// is open so a bottom-of-screen caret can sit above the system IME.
	// Also unlocks matching extra downward pan so top content can clear the
	// special-keys header (black gap above the picture, same idea as bottom).
	keyboardViewportLift bool
	// specialKeysHeaderReserve is the main-header band height (dp) while
	// special keys replace it. Vulkan must not start above this Y.
	specialKeysHeaderReserve float32

	pendingMoveX          int
	pendingMoveY          int
	moveWorkerStarted     bool
	videoOps              chan videoOperation
	videoReconcilePending atomic.Bool
	videoStartRetryMu     sync.Mutex
	videoStartRetry       *time.Timer

	// sendQueueMu/sendQueue/sendQueueWake/sendWorkerStarted back a small FIFO
	// worker (see video_widget_input_queue.go's enqueueSend) that moves every
	// synchronous cgo call into moonlight-common-c (mouse position/button/
	// scroll — an ENet reliable send that can block on socket/lock state) off
	// whichever goroutine calls it. Fyne invokes Dragged/Touch callbacks
	// synchronously on the UI goroutine, so without this a stalled ENet send
	// freezes the entire UI, including tab switches, until it returns.
	sendQueueMu       sync.Mutex
	sendQueue         []func()
	sendQueueWake     chan struct{}
	sendWorkerStarted bool

	// Video stream
	currentFrame         image.Image
	pendingFrame         atomic.Pointer[image.RGBA] // latest decoded frame, not yet displayed
	frameMutex           sync.RWMutex
	lastFrameTime        time.Time
	frameCount           int64
	frameDecoder         *media.FrameDecoder
	frameRenderScheduled atomic.Bool
	lastUIFrameRenderAt  atomic.Int64
	forceCanvasRefresh   atomic.Bool
	renderTickerStop     chan struct{}
	videoTraceSeq        atomic.Uint64
	videoTraceID         atomic.Uint64
	videoTraceStartedAt  atomic.Int64
	videoTraceFirstFrame atomic.Int64
	videoTraceFirstPaint atomic.Int64
	videoTraceLabel      atomic.Value
	// consecutiveStuckReconnects counts how many beginVideoTrace attempts in
	// a row have hit the no-frame timeout (see beginVideoTrace's own doc
	// comment on why this shrinks the timeout on retries). Reset to 0 the
	// instant a trace actually receives a frame.
	consecutiveStuckReconnects atomic.Int32
	// videoSilenceReconnectFired latches once checkVideoSilence has already
	// forced a reconnect for the current stall, so the 1s stats-loop tick
	// doesn't re-trigger (and re-log) it every second while the reconcile is
	// still in flight. beginVideoTrace clears it when the next connection
	// attempt starts.
	videoSilenceReconnectFired atomic.Bool
	fpsWindowStart             atomic.Int64    // for Go-level frame arrival FPS logging
	metalFPSWarned             atomic.Bool     // gates the one-shot Metal FPS mismatch warning
	wifiHintShown              atomic.Bool     // iOS: one Wi-Fi interference hint per stream
	isMetalFullscreen          atomic.Bool     // true while Metal overlay covers the full fullscreen window
	onNativeReady              func()          // one-shot: called on main thread when native overlay (Metal/GL) is first created
	lastVideoImgW              float32         // pixel width of the last decoded video frame (for resize recalc when frame=nil)
	lastVideoImgH              float32         // pixel height of the last decoded video frame
	hostDesktopW               float32         // native host monitor width (capture modes[0] / max)
	hostDesktopH               float32         // native host monitor height
	pictureShape               string          // models.VideoSourceInfo.PictureShape from the last /api/video/info
	pictureSource              models.VideoSourceSetting // the agent's source setting the picture shape follows
	agentProtocol              string          // agent tariff: opensource (Sunshine) or rustshine free/pro/enterprise
	hotkeyActions              HotkeyActions   // Ctrl+Alt+Shift hotkeys needing the main window (video_widget_hotkeys.go)
	hotkeysHeld                map[int16]bool  // hotkey keys whose KeyDown was consumed, so their KeyUp is too
	hostCursorShown            bool            // whether the host is drawing its cursor this session, as far as this client told it
	onAgentProtocolChanged     func(string)    // persist plaque when the live agent tariff changes
	frameContentX              float32         // normalized active frame area on X without black bars
	frameContentY              float32         // normalized active frame area on Y without black bars
	frameContentW              float32         // normalized width of the active frame area
	frameContentH              float32         // normalized height of the active frame area

	// Dialogs
	fullscreenDialog         *FullscreenDialog
	startDialog              *view.VideoStartDialog
	pairingPINDialog         *view.PairingPINDialog // shown by SetOnPairingPINRequired, dismissed by SetOnPairingPINResolved
	gameStreamOnly           atomic.Bool            // plain Sunshine/GameStream host, no usbridge agent API (see SetGameStreamOnly)
	parentWindow             fyne.Window
	virtualKeyboard          *graphics.VirtualKeyboard
	onKeyboardStackChanged   func()
	onKeyboardChromeSync     func()
	onKeyboardViewportSettle func()
	// viewportPanMode is armed by the mobile Control footer move button.
	// While true, one-finger drag pans the video instead of moving the cursor.
	// Stays armed until the button is tapped again (TouchUp/DragEnd must not
	// clear it — Android can deliver those mid-stroke).
	viewportPanMode          bool
	viewportPanDragActive    bool
	onViewportPanModeChanged func(bool)
	systemIMESticky          atomic.Bool
	// imeStackArmedAt is set when the sticky+special-keys stack opens; used to
	// ignore the brief IME-height=0 window while the soft keyboard is animating up.
	imeStackArmedAt time.Time
	// imeConfirmedOpen is set once Android reports a real IME height (>100dp).
	// Auto-collapse on height=navBar must not run until this is true, or a
	// delayed/aborted GBoard show looks like "opened and immediately skipped".
	imeConfirmedOpen      atomic.Bool
	imeShowRetryUsed      atomic.Bool
	keyboardModifierState atomic.Int32
	keyboardKeysMode      atomic.Bool // KeyboardInputModeKeys; see SetKeyboardInputMode
	keyboardClipboardMode atomic.Bool // KeyboardInputModeClipboard; see SetKeyboardInputMode
	remoteKeyboardLayout  atomic.Value // string; see SetRemoteKeyboardLayout
	suppressRuneUntilNS   atomic.Int64
	softIMEMu             sync.Mutex
	softIMELastRune       rune
	softIMELastAt         time.Time
	moonlightKeyMu        sync.Mutex
	moonlightHeldVKs      map[int16]bool // tracks VK codes currently held in Moonlight session

	// Mouse/touchpad
	lastMouseX         float32
	lastMouseY         float32
	currentMouseX      float32 // Current mouse position (for polling)
	currentMouseY      float32 // Current mouse position (for polling)
	relativeRemainderX float32 // accumulated fractional remainder of relative movement on X
	relativeRemainderY float32 // accumulated fractional remainder of relative movement on Y
	isDragging         bool
	dragButton         int
	// touchDrivenGesture is true for the duration of a TouchDown..TouchUp
	// sequence -- i.e. real device touch input, or (under wasm) our own
	// video_gestures_wasm.go bridge, which only ever calls TouchDown for a
	// non-"mouse" pointerType. Used by Dragged() to tell a genuine touch/
	// touch-like drag apart from a real desktop mouse drag on platforms
	// where fyne.CurrentDevice().IsMobile() alone isn't reliable for that
	// -- see Dragged()'s own doc comment on why.
	touchDrivenGesture bool
	touchStartX        float32
	touchStartY        float32
	touchStartTime     time.Time
	mousePollingQuit   chan bool          // Channel for stopping the polling goroutine
	mouseInputMode     string             // desired mode: "mouse" (touchpad), "touchscreen", "absolute" or "capture"
	observedMouseMode  string             // actual transport reported by the server via /api/device/info
	captureEngine      mouseCaptureEngine // active OS-level raw capture engine, non-nil only while mouseInputMode == capture
	showMouseCursor    bool               // show the mouse cursor in the captured video
	agentOS            string
	agentDisplay       string
	cursorOverlayX     float32
	cursorOverlayY     float32
	cursorOverlayShown bool
	lastMouseModeDiag  string  // last mouse-mode diagnostic string, to avoid spamming the log
	touchpadSizeW      float32 // Width of the input area (for conversion to absolute coordinates)
	touchpadSizeH      float32 // Height of the input area
	// When > 0: standalone VK fullscreen is active and the touchpad logical size is
	// fixed to the screen dp dimensions. updateFrameContentRect uses these instead of
	// the (wrong) main-window widget size so absolute mouse mapping covers the full screen.
	standaloneVKScreenDpW float32
	standaloneVKScreenDpH float32
	// Video rectangle within the input area (ImageFillContain): for correct coordinate translation into 0..4095
	contentRectX float32
	contentRectY float32
	contentRectW float32
	contentRectH float32
	// lastVideoCanvasOrigin is the last settled canvas position of the
	// video container. AbsolutePositionForObject reports (0,0) for a
	// frame when the overlay first starts, which would cover the header.
	lastVideoCanvasOrigin fyne.Position
	baseContentRectW      float32
	baseContentRectH      float32
	zoomScale             float32
	// zoomScaleResidual multiplies sub-deadzone per-frame pinch factors so a
	// slow continuous pinch is not discarded frame-by-frame (that felt like
	// zoom advancing in jerks then stalling). Reset when the two-finger
	// gesture ends.
	zoomScaleResidual float32
	panOffsetX        float32
	panOffsetY        float32
	// bottomAnchorContentVertically switches recalculateViewport's "content
	// shorter than available area" branch from vertically centering the
	// video to anchoring it flush against the bottom of the available
	// area. False (preserving the original centering behavior) on every
	// platform except wasm, which ties this directly to imeOpen -- true
	// only while the real IME is actually open (see
	// syncKeyboardWindowContent in video_widget_web.go) -- without it,
	// centering meant the video visibly jumped/re-centered every time the
	// available height changed (IME open/close swapping window content in
	// or out), since a fixed-size video centered in a small box sits in a
	// very different screen position than the same video centered in a
	// much taller one. Bottom-anchoring keeps the video's position stable
	// relative to the keyboard panel that's docked right below it while
	// it's open, so opening/closing the IME only ever reveals or hides
	// space above the video, never moves the video itself.
	//
	// Two bugs already found and fixed here, both confirmed live via the
	// opt-in on-screen HUD (video_widget_debug_overlay_wasm.go, ?debug=1):
	// (1) this used to be set unconditionally regardless of IME state,
	// silently staying true for an entire session with no keyboard ever
	// involved -- caused a pinch-zoomed video to bottom-anchor instead of
	// staying centered. (2) once tied to IME state, a since-reverted
	// `imeOpen || webKeyboardContentSwapped` variant (meant to cover the
	// gap until syncKeyboardWindowContent's own next poll tick finishes
	// swapping window content back) left one real visible frame of
	// bottom-anchoring against an already-shrunk bottomInset on IME close
	// -- SetBottomInset is driven by a separate, faster IME-height
	// callback not synchronized with that poll loop -- seen live as the
	// video jumping down and then, a tick later, snapping back to center.
	// Tying this straight to imeOpen (no OR clause) removes that race.
	bottomAnchorContentVertically bool
	multiTouchActive              bool
	lastMultiTouchAt              time.Time
	// viewportManualControl is set by two-finger pan/zoom or footer pan-drag.
	// While true, virtual-cursor auto-centering must not overwrite panOffset —
	// otherwise zoom-after-pan snaps to center and pan-after-zoom is impossible.
	// Cleared when the user moves the virtual cursor again.
	viewportManualControl bool
	scrollDragAxis        string
	scrollDragLastX       float32
	scrollDragLastY       float32
	lastTouchX            int // last sent touch coordinates (to avoid duplicating in MouseMoved)
	lastTouchY            int
	lastAbsX              int // last sent absolute (touch_position) coordinates, to avoid spamming
	lastAbsY              int
	lastAbsSentTime       time.Time // time of the last absolute send (for debounce)
	absSendMu             sync.Mutex
	absButtons            uint8 // bitmask of buttons for absolute mode
	// Throttled absolute moves are not dropped: the newest one is parked here
	// and a timer sends it, so the cursor always ends up where the pointer
	// stopped (absSendMu guards these).
	absPendingX, absPendingY int
	absPendingSet            bool
	// absFastActive: the Windows overlay's Raw Input goroutine sends absolute
	// moves itself (video_widget_windows.go), so Fyne's MouseMoved must not
	// send an older position on top.
	absFastActive atomic.Bool
	// mousePointerActive: a real mouse (DeX, Bluetooth) last moved the
	// pointer on a phone or tablet; the system draws its pointer, so the
	// Vulkan virtual cursor is hidden until a finger touches again (see
	// video_mouse_pointer.go).
	mousePointerActive atomic.Bool
	absFlushArmed            bool
	// Per-2s absolute-move diagnostics (see logAbsMoveStats).
	absStatRecv, absStatThrottled, absStatFlushed, absStatSent atomic.Int64
	absStatLagSumUs, absStatLagMaxUs, absStatCgoMaxUs          atomic.Int64
	absStatLogAt                                               atomic.Int64 // unix nanos of last stats line
	// Stats for periodic log (atomics — written from capture goroutine, read from log timer).
	statAbsMoonlight  atomic.Int64 // absolute events sent via Moonlight LiSendMousePositionEvent
	statAbsWS         atomic.Int64 // absolute events sent via WebSocket
	statRelMoonlight  atomic.Int64 // relative events sent via Moonlight SendMoonlightMouseMove
	statRelWS         atomic.Int64 // relative events sent via WebSocket SendMouseMove
	lastTouchDownTime time.Time    // time of the last SendTouch(_, _, true) — for deduplication
	touchDedupMu      sync.Mutex
	// Virtual cursor (Android "cursor" mouse mode): position in frame UV space (0..1).
	vcMu                      sync.Mutex
	virtualCursorU            float32
	virtualCursorV            float32
	lastVirtualCursorSentTime time.Time
	// touch(down) delay on MouseDown: if Tapped hasn't arrived within ~120ms — we treat it as a drag and send touch(true).
	// Tapped arrives on a full click on the widget; Fyne delivers MouseUp only to the widget under the cursor on release.
	touchDownDelayTimer *time.Timer
	touchDownDelayMu    sync.Mutex
	touchActive         bool // touch(true) has already been sent and touch(false) not yet; MouseMoved only sends while true
	// Tap-then-hold LMB drag for virtual cursor.
	// lastVirtualTapAt is set when a quick tap completes; second TouchDown within virtualTapHoldWindow holds LMB.
	lastVirtualTapAt time.Time
	lmbHeld          bool
	// Android LMB-hold gesture helpers:
	// lmbTapAt records when Down1 was sent (used to compute guard from Down1).
	// lmbUpTimer is non-nil while Up1 is pending (100ms cancel window after Down1).
	// lmbPendingHold is set when second finger is down but we haven't decided hold vs double-click yet.
	// lmbHoldTimer fires after 200ms of the second finger being held, committing to the hold.
	lmbTapAt              time.Time
	lmbUp1Sent            bool // true once Up1 has actually been sent
	lmbUpTimer            *time.Timer
	lmbPendingHold        bool
	lmbHoldTimer          *time.Timer
	// touchDragDX/DY sum the current touch's Dragged deltas (dp): a lift that ends
	// a drag only reaches DragEnd, which gets no position to measure from.
	touchDragDX, touchDragDY float32
	rmbHapticTimer        *time.Timer // fires at 1s hold to signal RMB long-press readiness
	isClosing             atomic.Bool

	// userStoppedVideo is set when the user explicitly presses stop/disconnect
	// and cleared on a fresh host connection (UpdateClient) or an explicit
	// start request. scheduleControlBootstrap's timers (main_window_lifecycle.go)
	// fire on a schedule tied to which tab is showing, not to user intent, and
	// used to unconditionally call setDesiredStreaming(true) — silently
	// reconnecting video/audio moments after the user asked to stop, since one
	// of those timers could still be pending when the stop happened.
	userStoppedVideo atomic.Bool

	// connectVirtualOffer gates the first stream start after a connect to a
	// Windows host on the virtual display offer (video_widget_virtual_offer.go).
	connectVirtualOffer atomic.Int32
}

func (vw *VideoWidget) Close() {
	vw.isClosing.Store(true)
	vw.userStoppedVideo.Store(true)
	vw.setDesiredStreaming(false)
	vw.stopDelayedVideoRetry()
}

// MarkUserStopped records that the user explicitly asked to stop/disconnect,
// suppressing any pending scheduleControlBootstrap timer (main_window_lifecycle.go)
// that would otherwise silently restart video/audio moments later. Callers
// that disconnect from outside this widget (e.g. the main window's full
// host-disconnect flow) must call this synchronously, as early as possible —
// setting the same flag later from inside a background cleanup goroutine
// races against an already-pending bootstrap timer and can lose.
func (vw *VideoWidget) MarkUserStopped() {
	vw.userStoppedVideo.Store(true)
	vw.setDesiredStreaming(false)
	vw.stopDelayedVideoRetry()
}

func (vw *VideoWidget) setDesiredStreaming(streaming bool) {
	vw.videoOpMu.Lock()
	vw.desiredStreaming = streaming
	if !streaming {
		vw.videoRestartPending = false
	}
	vw.videoOpMu.Unlock()
}

func (vw *VideoWidget) ReconcileDesiredStreaming() {
	vw.scheduleVideoReconcile("reconcile-desired-streaming")
}

func (vw *VideoWidget) desiredStreamingState() bool {
	vw.videoOpMu.Lock()
	defer vw.videoOpMu.Unlock()
	return vw.desiredStreaming
}

func (vw *VideoWidget) RecoverAfterControlDeviceRebuildAsync() {
	// The user requested to avoid restarting the video stream when the USB gadget is rebuilt
	// (e.g. when changing mouse modes or mounting/unmounting devices), because it is a heavy operation.
	// The video stream will now stay alive; Moonlight will keep sending input packets which
	// will be routed to the new HID device once the gadget is back online.
	logrus.Infof("Control device rebuilt; intentionally keeping video stream alive")
}

// videoTraceFirstAttemptTimeout is used for a trace that isn't already part
// of a stuck-reconnect streak (see consecutiveStuckReconnects) -- kept
// conservative so a *normal*, first-time connect (Sunshine's own launch/
// negotiate can itself take a couple of seconds) is never mistaken for the
// stuck-with-no-video case this watchdog exists to catch.
//
// This is the value every platform except wasm uses (see
// videoTraceFirstAttemptTimeout method's own per-platform override files,
// video_widget_trace_timeout_default.go / _wasm.go) -- unchanged from
// before that split existed.
const videoTraceFirstAttemptTimeout = 4 * time.Second

// videoTraceRetryTimeout is used once beginVideoTrace already knows (via
// consecutiveStuckReconnects) that the *previous* attempt hit the no-frame
// timeout -- i.e. this reconnect is itself a recovery retry, not a fresh
// connect. Confirmed live: retrying every videoTraceFirstAttemptTimeout
// (4s) during an SDDM login/logout transition on the host meant several
// missed cycles (each one racing whatever the host side was still doing
// with its own recovery -- see rust-shine's capture-kms/gamestream-server
// fixes) before one happened to land after the host was actually ready
// again, adding up to a genuinely user-visible ~10-15s of frozen video.
// Once a streak is confirmed stuck, there's no first-connect ambiguity left
// to protect against, so polling much faster only shortens the time to
// notice the host has recovered -- it can't misfire on a legitimately slow
// *first* connect, since that path always starts a streak at 0.
//
// Was 1500ms, but on an nvidia host the KMS-probe-then-X11-greeter-fallback
// handoff (capture-kms's run_capture -> x11_fallback::try_run, since nvidia
// won't report CRTC state to a non-DRM-master client at all) routinely takes
// 1.3-1.6s on its own -- confirmed live: that landed this retry right on top
// of the host's own setup time, so every retry killed the host's session
// before it ever got a frame out, forever (0 frames delivered across 65+
// consecutive reconnects). 10s gives that handoff enough headroom to
// actually land a frame before this watchdog fires again.
const videoTraceRetryTimeout = 10 * time.Second

// videoMidStreamSilenceTimeout guards an *already-established* stream (one
// that already delivered at least one frame, so beginVideoTrace's own
// no-frame timeout has long since fired and gone dormant) going silent
// mid-session -- e.g. the host process dying/restarting under it. Confirmed
// live: after the host side recovers almost instantly (rust-shine's own
// capture-kms/gamestream-server crash fixes), the client still sat frozen
// for ~18-20s, because nothing client-side was watching for silence during
// an established session -- the only thing that eventually noticed was
// moonlight-common-c's own ENet control-channel peer timeout
// (enet_peer_timeout in ControlStream.c, deliberately set to 20s to tolerate
// relay/DERP jitter on the control path -- see the comment there). Checked
// via the existing 1s stats-loop tick (see startStatsLoop/checkVideoSilence),
// so worst-case detection is this timeout plus videoSilenceGracePeriod plus
// ~1s.
const videoMidStreamSilenceTimeout = 2 * time.Second

func (vw *VideoWidget) beginVideoTrace(reason string) uint64 {
	vw.showConnectingSpinner()
	traceID := vw.videoTraceSeq.Add(1)
	startedAt := time.Now()
	vw.videoTraceID.Store(traceID)
	vw.videoTraceStartedAt.Store(startedAt.UnixNano())
	vw.videoTraceFirstFrame.Store(0)
	vw.videoTraceFirstPaint.Store(0)
	// A new session starts with the host cursor exactly as /launch asked
	// (usbridgeDisplayCursor, see SetShowMouseCursor).
	vw.hostCursorShown = vw.showMouseCursor
	vw.videoSilenceReconnectFired.Store(false)
	// Do not zero lastVideoImgW/H here. Native GPU paths deliver frame=nil, so
	// updateFrameContentRect never runs; wiping the size made contentRect fill
	// the whole widget (including letterbox/pillarbox bars) and absolute mouse
	// lagged toward the edges. Stream size is set from the start request and
	// refreshed from NativeFrameSize / decoded frames.
	label := fmt.Sprintf("vt-%d", traceID)
	vw.videoTraceLabel.Store(label)
	timeout := vw.videoTraceFirstAttemptTimeout()
	if vw.consecutiveStuckReconnects.Load() > 0 {
		timeout = videoTraceRetryTimeout
	}
	logrus.Infof("🎯 [VideoTrace #%d] start label=%s reason=%s timeout=%s", traceID, label, reason, timeout)

	time.AfterFunc(timeout, func() {
		if vw.videoTraceID.Load() != traceID {
			return
		}
		startNs := vw.videoTraceStartedAt.Load()
		if startNs == 0 {
			return
		}
		start := time.Unix(0, startNs)
		firstFrameNs := vw.videoTraceFirstFrame.Load()
		firstPaintNs := vw.videoTraceFirstPaint.Load()

		switch {
		case firstFrameNs == 0:
			streak := vw.consecutiveStuckReconnects.Add(1)
			logrus.Warnf("⚠️ [VideoTrace #%d] no frames reached client after %s (streak=%d) video_stats=%v relay=%s — forcing reconnect", traceID, time.Since(start).Round(time.Millisecond), streak, vw.safeVideoStats(), vw.safeRelayDebugInfo())
			vw.forceReconnectStuckStream(reason)
		case firstPaintNs == 0:
			// Native Vulkan/Metal path never goes through the Fyne canvas
			// renderer, so firstPaint stays 0 even while the overlay is
			// presenting. Treat an active overlay as painted, then nudge
			// HWND z-order the same way a Control-tab switch does — that
			// is what made the picture appear after switching tabs.
			if vw.isNativeVideoActive() {
				vw.noteVideoTraceFirstPaint(vw.frameCount)
				vw.revealNativeVideoOverlay()
				logrus.Infof("🖼️ [VideoTrace #%d] native overlay already rendering — marked paint and nudged visibility", traceID)
				break
			}
			logrus.Warnf("⚠️ [VideoTrace #%d] client receives frames but UI has not painted after %s", traceID, time.Since(start).Round(time.Millisecond))
			vw.RefreshViewportGeometry()
		default:
			logrus.Infof("✅ [VideoTrace #%d] startup path complete frame=%s paint=%s", traceID, time.Unix(0, firstFrameNs).Sub(start).Round(time.Millisecond), time.Unix(0, firstPaintNs).Sub(start).Round(time.Millisecond))
		}
	})

	return traceID
}

// forceReconnectStuckStream recovers a session that negotiated successfully
// (Sunshine accepted the connection; RTSP/control/audio/input all reported
// success) but never actually delivered a video frame — reproduced
// intermittently after switching the captured monitor on a multi-GPU
// Windows machine, where Sunshine hands its capture/encode pipeline off to a
// *different* physical GPU (e.g. one monitor wired to an NVIDIA dGPU, the
// other to an AMD/Intel iGPU) and that handoff can silently fail with no
// error surfaced anywhere, client or server side.
//
// moonlight-common-c's own watchdogs (ML_ERROR_NO_VIDEO_TRAFFIC /
// ML_ERROR_NO_VIDEO_FRAME, both 10s — see VideoStream.c) don't reliably
// catch this: receivedDataFromPeer latches true forever after a single
// packet (even a runt/duplicate one), permanently disabling the "no
// traffic" timer, while the "no full frame yet" timer is only re-evaluated
// on receipt of the *next* packet — so if traffic stops completely after
// that one packet, neither ever fires again and the session hangs
// indefinitely. Confirmed live: a stuck session sat "connected" with zero
// frames for 3+ minutes with no self-recovery.
//
// Manually forcing a codec change or an explicit reconnect was found to
// reliably clear it, so this automates exactly that: reuse the same
// "stop, then restart with the current config" path already used for an
// explicit device switch (videoRestartPending), rather than teaching this
// watchdog its own separate recovery mechanism.
func (vw *VideoWidget) forceReconnectStuckStream(reason string) {
	vw.videoOpMu.Lock()
	if !vw.desiredStreaming || !vw.isStreaming {
		vw.videoOpMu.Unlock()
		return
	}
	vw.videoRestartPending = true
	vw.videoOpMu.Unlock()
	vw.scheduleVideoReconcile("stuck-no-frame:" + reason)
}

// videoSilenceGracePeriod is how much longer checkVideoSilence waits, once
// the stream has first crossed videoMidStreamSilenceTimeout, before actually
// forcing a reconnect. A brief network stall (wifi handoff, DERP jitter) is
// exactly the kind of gap moonlight-common-c's own loss recovery already
// handles on its own via LiRequestIdrFrame -- confirmed live, a keyframe
// landed ~150ms after the old immediate-fire version of this watchdog had
// already torn the session down, so the reconnect it forced was pure waste:
// it discarded recovery that was already in flight and paid for a brand-new
// RTSP handshake plus that reconnect's own ~500ms first-keyframe cost
// instead of just waiting a moment longer for the keyframe already on its
// way. Worst case this adds ~1.5-2.5s to detecting a genuinely dead stream,
// which is cheap compared to an unnecessary full reconnect.
const videoSilenceGracePeriod = 1500 * time.Millisecond

// videoSilenceThreshold returns how long checkVideoSilence tolerates zero
// new frames during an established stream before forcing a reconnect --
// implemented per-platform (video_widget_silence_default.go for every
// platform except wasm, video_widget_silence_wasm.go for wasm) rather than
// as a single shared constant here; see either file's own doc comment for
// why wasm needs a longer tolerance than the rest.

// checkVideoSilence is polled once a second (see startStatsLoop) while
// streaming. It only looks at *established* streams -- lastFrameTime is zero
// until the very first frame arrives, which is deliberately left to
// beginVideoTrace's own no-frame timeout so the two watchdogs don't race
// each other on a fresh/slow-starting connect.
func (vw *VideoWidget) checkVideoSilence() {
	vw.frameMutex.RLock()
	last := vw.lastFrameTime
	vw.frameMutex.RUnlock()

	if last.IsZero() {
		return
	}
	silence := time.Since(last)
	if silence < vw.videoSilenceThreshold() {
		return
	}
	if !vw.videoSilenceReconnectFired.CompareAndSwap(false, true) {
		return
	}
	logrus.Warnf("⚠️ [VideoWidget] no video frame for %s during an established stream — forcing reconnect", silence.Round(time.Millisecond))
	vw.forceReconnectStuckStream("mid-stream-silence")
}

func (vw *VideoWidget) currentVideoTraceLabel() string {
	if value, ok := vw.videoTraceLabel.Load().(string); ok {
		return value
	}
	return ""
}

func (vw *VideoWidget) safeVideoStats() map[string]interface{} {
	if vw.videoClient == nil {
		return nil
	}
	return vw.videoClient.GetStats()
}

func (vw *VideoWidget) safeRelayDebugInfo() string {
	if vw.tailscaleService == nil {
		return "tailscale=disabled"
	}
	return vw.tailscaleService.VideoRelayDebugInfo("")
}

// videoSwitchReadyTimeout is how long a monitor switch keeps Devices
// controls locked while waiting for the first frame of the new capture.
// Covers Sunshine picking up the new output plus one Moonlight handshake
// (and one stuck-no-frame retry) without leaving the UI stuck forever.
const videoSwitchReadyTimeout = 20 * time.Second

// waitForNextFirstFrame blocks until a video trace newer than prevTrace
// has delivered a frame, the widget is closing, or timeout elapses.
func (vw *VideoWidget) waitForNextFirstFrame(prevTrace uint64, timeout time.Duration) {
	deadline := time.After(timeout)
	ticker := time.NewTicker(50 * time.Millisecond)
	defer ticker.Stop()
	for {
		select {
		case <-deadline:
			logrus.Warnf("⚠️ [VIDEO-SELECT] timed out waiting for first frame after monitor switch")
			return
		case <-ticker.C:
			if vw.isClosing.Load() {
				return
			}
			id := vw.videoTraceID.Load()
			if id > prevTrace && vw.videoTraceFirstFrame.Load() != 0 {
				return
			}
		}
	}
}

func (vw *VideoWidget) noteVideoTraceFirstFrame(frameNum int64) {
	now := time.Now().UnixNano()
	if !vw.videoTraceFirstFrame.CompareAndSwap(0, now) {
		return
	}
	vw.hideConnectingSpinner()
	// A frame actually arrived -- whatever server-side transition this
	// client might have been retrying through (see beginVideoTrace's doc
	// comment) is over, so the *next* trace (a genuinely fresh connect)
	// should get the conservative first-attempt timeout again, not
	// inherit a short one from a streak that just ended.
	vw.consecutiveStuckReconnects.Store(0)
	traceID := vw.videoTraceID.Load()
	startNs := vw.videoTraceStartedAt.Load()
	if startNs == 0 {
		logrus.Infof("🧩 [VideoTrace #%d] first client frame received frame=%d", traceID, frameNum)
		return
	}
	logrus.Infof("🧩 [VideoTrace #%d] first client frame received frame=%d after %s", traceID, frameNum, time.Unix(0, now).Sub(time.Unix(0, startNs)).Round(time.Millisecond))
}

func (vw *VideoWidget) noteVideoTraceFirstPaint(frameNum int64) {
	now := time.Now().UnixNano()
	if !vw.videoTraceFirstPaint.CompareAndSwap(0, now) {
		return
	}
	traceID := vw.videoTraceID.Load()
	startNs := vw.videoTraceStartedAt.Load()
	if startNs == 0 {
		logrus.Infof("🖼️ [VideoTrace #%d] first UI paint frame=%d", traceID, frameNum)
		return
	}
	logrus.Infof("🖼️ [VideoTrace #%d] first UI paint frame=%d after %s", traceID, frameNum, time.Unix(0, now).Sub(time.Unix(0, startNs)).Round(time.Millisecond))
}

type videoOperation struct {
	name string
	fn   func()
	done chan struct{}
}

// SetBottomInset sets the bottom inset and recalculates the viewport.
func (vw *VideoWidget) SetBottomInset(inset float32) {
	logrus.Infof("📐 SetBottomInset: %.1f", inset)
	vw.bottomInset = inset
	vw.recalculateViewport()
}

// SetOnAdoptKVMMouseMode sets what takes the KVM's mouse mode on connect.
func (vw *VideoWidget) SetOnAdoptKVMMouseMode(fn func(mode string)) {
	vw.onAdoptKVMMouseMode = fn
}
