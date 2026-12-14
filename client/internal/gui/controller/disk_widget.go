package controller

import (
	"net"
	"net/url"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"usbridge-client/internal/api"
	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/models"
	"usbridge-client/internal/platform"
	"usbridge-client/internal/service"
	"usbridge-client/internal/usbpass"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/widget"
	"github.com/sirupsen/logrus"
)

// DiskWidget is the widget for managing devices and ISOs
type DiskWidget struct {
	container   *fyne.Container
	devicesList *view.DevicesListView
	ui          *view.DiskWidgetUI
	mountBtn    *widget.Button
	unmountBtn  *widget.Button
	window      fyne.Window
	app         fyne.App

	// Compact buttons for the status bar
	compactMountBtn   *view.DeviceActionButton
	compactUnmountBtn *view.DeviceActionButton

	// Card-grid Devices tab (see disk_widget_dashboard.go) -- built lazily by
	// GetDashboardContainer, nil until then. refreshDashboard no-ops while
	// nil so the old list-based GetContainer keeps working untouched if the
	// dashboard is never requested.
	dashboardContainer   fyne.CanvasObject
	dashboardHID         *fyne.Container
	dashboardVideo       *fyne.Container
	// What the KVM shows the PC (disk_widget_identity.go); nil = no picker.
	edidStatus        *models.EDIDStatus
	edidWriteInFlight atomic.Bool
	edidProgressDlg   *view.EDIDProgressDialog
	usbIdentity       *models.USBIdentityStatus
	// Their pickers, in the Video and HID card headers.
	dashboardVideoHeaderPickers *fyne.Container
	dashboardHIDHeaderPickers   *fyne.Container
	dashboardAudio       *fyne.Container
	dashboardAudioCard   fyne.CanvasObject
	dashboardAudioGap    fyne.CanvasObject
	dashboardStorage     *fyne.Container
	dashboardEmulation   *fyne.Container
	dashboardNetworkRows *fyne.Container
	dashboardBackup      *fyne.Container
	// dashboardNetworkCard is only shown once a real RNDIS device exists --
	// see refreshDashboard -- so it's kept by reference to Show()/Hide().
	// dashboardBackupCard is the same for the MTP backup flash. Both sit
	// in one short row under Storage (dashboardPairSection), not stacked.
	dashboardNetworkCard fyne.CanvasObject
	dashboardBackupCard  fyne.CanvasObject
	// dashboardPairSection is the one-row Network+Backups pair under
	// USB Emulation (plus the gap above it) -- shown if either card has
	// rows, or on a software agent as a dismissible firmware promo.
	dashboardPairSection   fyne.CanvasObject
	dashboardPairRow       fyne.CanvasObject
	dashboardFirmwarePromo *view.DeviceFirmwarePromo
	firmwareChip           *view.FooterHardwareChip
	dashboardWideColumn    *fyne.Container
	// dashboardXHover is card X's own onHover cell (view.NewDeviceDashboardHoverCell),
	// created once in GetDashboardContainer and reused by every refreshDashboard
	// call so each rebuilt row's own buttons/toggles can still be wired to
	// the same card's hover-border logic (see NewDeviceDashboardCard's own
	// doc comment for why a stable cell is needed instead of wiring hover
	// directly).
	dashboardHIDHover       func(bool)
	dashboardVideoHover     func(bool)
	dashboardAudioHover     func(bool)
	dashboardStorageHover   func(bool)
	dashboardEmulationHover func(bool)
	dashboardNetworkHover   func(bool)
	dashboardBackupHover    func(bool)

	// dashboardAddImageBtn is Storage's own "Mount New ISO" header button --
	// kept so refreshDashboard can darken it (SetBusy) while its own file
	// picker is in flight, without rebuilding it every refresh. On a
	// software agent it is icon-only "+" next to the Hardware only plaque.
	dashboardAddImageBtn *view.DeviceDashboardHeaderButton

	// dashboardStorageHardwareBadge is Storage's "Hardware only" plaque,
	// shown while connected to a software agent (ISO gadget is KVM-only).
	dashboardStorageHardwareBadge *view.DeviceDashboardHeaderBadge

	// dashboardAddVirtualDisplayBtn is the dynamic header action for Video.
	dashboardAddVirtualDisplayBtn *view.DeviceDashboardHeaderButton

	// dashboardHIDConnectBtn is the "Connect USB" header action on the HID &
	// Input Hub card -- wasm-only (see disk_widget_hid_connect_wasm.go/
	// _other.go), nil on every native platform. Its Tapped is a no-op: the
	// real navigator.hid.requestDevice() call has to run from a genuine DOM
	// click, not a Go callback (see index.html's own doc comment on that
	// restriction), so a plain HTML button is overlaid exactly on top of
	// this widget's on-screen rect (disk_widget_hid_overlay_wasm.go) and is
	// what actually receives the click; this Fyne widget exists to draw the
	// label/pill in the app's own style and to give that overlay something
	// to track the position of.
	dashboardHIDConnectBtn *view.DeviceDashboardHeaderButton

	// dashboardFooterDisconnect is Devices' own footer "Disconnect All"
	// text action -- shown only while something is actually mounted.
	dashboardFooterDisconnect *view.DeviceDashboardFooterTextButton

	// dashboardBusySpinner is the lime footer spinner shown while a
	// mount/unmount is in flight (beginOperation/endOperation), with
	// "connecting device" next to the dots.
	dashboardBusySpinner *view.DeviceDashboardBusySpinner

	// dashboardScriptFooter is the shared script-run chip injected by
	// MainWindow so Devices can show the same running/error/done state
	// as the Scripts tab. May be nil until SetDashboardScriptFooter.
	dashboardScriptFooter *view.ScriptFooterStatus

	// connectingHints are extra "connecting device" spinners on Control /
	// Scripts / Snapshots so gadget mount/unmount is visible from every
	// connected-session tab, not only Devices.
	connectingHints []*view.DeviceDashboardBusySpinner

	// dashboardBackupSpace is the compact SD fill meter in the Backups
	// card header (used/total + a short teal bar). Hidden until
	// updateSDStorageInfo has a reading.
	dashboardBackupSpace *view.DeviceDashboardSpaceMeter

	// dashboardSnapshotCount is the number of snapshots last reported by
	// BackupWidget (via SetDashboardSnapshotCount). Shown as a plaque on
	// the Backups row; dashboardSnapshotKnown is false until the first
	// successful (or disconnected) report so we don't flash "0 snapshots"
	// before the list has loaded.
	dashboardSnapshotCount   int
	dashboardSnapshotKnown   bool
	dashboardSnapshotMounted bool

	// dashboardStorageScroll wraps dashboardStorage (the Storage card's own
	// row list) so it can become internally scrollable once there are more
	// rows than fit comfortably -- see refreshDashboard's own height cap.
	// dashboardScroll is the Devices tab's page scroll; its toggles hand
	// it a phone touch that moves past their slop (view.DeviceToggle.SetScroll).
	dashboardScroll          *container.Scroll
	dashboardStorageScroll   fyne.CanvasObject
	dashboardEmulationScroll fyne.CanvasObject

	// Data
	localDrives    []*models.LocalDrive
	localFiles     []*models.DiskInfo
	videoDevices   []models.SystemDevice
	audioDevices   []models.SystemDevice
	gamepadDevices []platform.GamepadDevice
	penTablets     []platform.PenTabletInfo
	usbPassDevices []models.USBPassthroughDevice
	// usbPassSessions is the latest /api/usb/passthrough/status Sessions
	// list from the agent (e.g. "24A9:205A 2-3"). Used with
	// usbpass.ActiveBusIDs for the green mounted marker.
	usbPassSessions []string
	sdSpaceInfo     *models.ISOSpaceInfo

	// Gamepad capture
	activeCaptures map[string]gamepadCaptureHandle
	// padHIDs are the HID report readers (*padHID) of the captured pads that
	// have one (DualShock 4-layout pads); read from their goroutines too.
	padHIDs sync.Map
	// padModes is each captured pad's effective mode (gamepadMode*), for
	// announcing it again on a new stream connection.
	padModes sync.Map
	// padAudios are the captured pads' sound devices (*padAudio), playing
	// the host's pad sound.
	padAudios sync.Map
	// padSlots gives every captured pad its Moonlight controller number; it is
	// safe from the Moonlight rumble callback thread, which must not touch
	// activeCaptures (UI-goroutine only).
	padSlots          gamepadSlots
	rumbleOnce        sync.Once
	moonlightProvider moonlightProvider
	// rawHIDSupportedByHost mirrors the paired agent's
	// MasterSyncResponse.RawHIDSupported, refreshed on every master sync --
	// see SetRawHIDSupported (disk_widget_rawhid.go).
	rawHIDSupportedByHost bool

	// Pen/tablet capture (macOS and the web build -- see platform.ListPenTablets)
	activePenCaptures map[string]penCaptureHandle

	// Microphone/MIDI inputs played on the host (disk_widget_uplink.go)
	midiInputs   []platform.MIDIInputInfo
	cameras      []platform.CameraInfo
	micDevices   []platform.MicDeviceInfo // the microphone picker's list; nil where none is offered
	activeUplink       map[string]platform.UplinkCapture
	micUplinkActive    atomic.Bool
	onMicUplinkChanged func(bool)
	micAsking          bool // the OS microphone prompt is up (micPermissionReady)
	camAsking          bool // the OS camera prompt is up (camPermissionReady)
	// uplinkRestore: the uplinks (microphone, MIDI, cameras) last switched
	// on for this device, switched on again as their rows appear after a
	// connect (savedUplinks); uplinkRestoreFor is the device they're for.
	uplinkRestore    map[string]bool
	uplinkRestoreFor string

	onStorageInfoUpdate func(usedPct float64, available, total int64)
	userImages          []*models.DiskInfo
	allDrives           []DriveItem
	mountedDevices      []*models.DeviceInfo
	selectedDrive       *DriveItem
	selectedItems       map[int]bool
	selectedItemsMu     sync.RWMutex
	devicesTraceBudget  int
	lastDrivesTraceSig  string
	// lastGamepadLogSig is the last logged EnumerateGamepads() result (see
	// loadGamepadDevices) -- logged only when it changes, since every build
	// polls this every second for the widget's whole lifetime
	// (gamepadPollInterval) and an unconditional log there spams
	// "gamepads found: 0 []" forever whenever nothing is plugged in.
	lastGamepadLogSig     string
	preferredMouseMode    string
	observedMouseMode     string
	preferredDisplayIndex int // 0-based display index for absolute mouse (0 = first)
	preferredDisplayCount int // total display count for absolute mouse (0/1 = single)

	loadingLocalDrives         atomic.Bool
	loadingLocalFiles          atomic.Bool
	loadingVideoDevices        atomic.Bool
	loadingAudioDevices        atomic.Bool
	loadingMountedInfo         atomic.Bool
	devicesRefreshPending      atomic.Bool
	devicesRefreshQueued       atomic.Bool
	userOperationInFlight      atomic.Bool
	apiMountInProgress         atomic.Bool
	audioAutoStarted           atomic.Bool
	audioConnectGen            atomic.Uint64 // incremented on every manual audio connect to cancel in-flight auto-start
	pendingAudioPath           atomic.Value  // string: effective audio path while switch is in-flight; cleared after onAudioConnect returns
	imagePickerInFlight        atomic.Bool
	virtualDisplaySupported    atomic.Bool
	videoCardHadVirtualDisplay bool
	// pendingCombine guards the scheduleCombine debounce timer.
	pendingCombine atomic.Bool
	// combineDeferred is set when Control skipped a combine so Devices can
	// flush it on tab select instead of waiting for the 10s poll.
	combineDeferred atomic.Bool
	isClosing       atomic.Bool

	refreshStop     chan struct{}
	stopRefreshOnce sync.Once

	refreshMu          sync.Mutex
	lastDevicesRefresh time.Time

	// UI cache — reused across refreshes to avoid recreating row widgets.
	rowsCache  map[string]fyne.CanvasObject
	cardsCache map[string]fyne.CanvasObject

	// Services
	nbdServersMu sync.Mutex
	nbdServers   map[string]service.NBDRunner
	usbClient    *api.USBClient
	updateStatus func()
	// tailscaleSvc, when set, lets mountUSBPassthrough route usbpass.Attach's
	// AES control-plane dial through the embedded tsnet stack for a tailnet
	// agent address -- see SetTailscaleService.
	tailscaleSvc *service.TailscaleService

	// peerConn opens a labeled DataChannel on the video/control WebRTC
	// PeerConnection (client/internal/webrtcweb.WebRTCClient.OpenDataChannel,
	// reached via WebRTCVideoClient's same-shaped wrapper) -- browser USB/IP
	// passthrough (gamepad/pen, see disk_widget_gamepad_start_wasm.go /
	// disk_widget_pen_start_wasm.go) rides this instead of a separate
	// ws://+ WebSocket, so that traffic is DTLS-encrypted end to end and
	// never subject to the browser's mixed-content blocking. nil on
	// platforms with no WebRTC video client, or before one has connected --
	// see SetPeerConnection.
	peerConn interface {
		OpenDataChannel(label string) (net.Conn, error)
	}

	// Configuration
	config         *models.AppConfig
	scanPaths      []string
	supportedTypes []string

	onMouseTypeChanged      func(mouseType string)
	onMouseModeReconfigured func()
	onVideoConfigRequested  func(devicePath string)
	onVideoConnect          func(devicePath string)
	onVideoDisconnect       func()
	onVideoDevicesChanged   func(devices []models.SystemDevice)
	onAudioConnect          func(devicePath string)
	onAudioDisconnect       func()
	onUSBAudioConnect       func(mode string)
	onButtonsChanged        func()
	onAgentProtocol         func(protocol string)

	safHelper *platform.SAFHelper

	agentOS       string
	agentProtocol string
	// agentUSBBroker: the KVM reports usb_broker (see virtualPads).
	agentUSBBroker bool
	// agentSetupNetwork: the KVM reports setup_network (rndisModes).
	agentSetupNetwork bool
	// usbEndpoints: the KVM's USB endpoint budget and its use
	// (disk_widget_usb_endpoints.go); nil when it reports none.
	usbEndpoints           *models.USBEndpointsInfo
	dashboardEndpointMeter *view.DeviceDashboardEndpointMeter
	// Device profile preset (disk_widget_profiles.go): "full", "custom", or
	// one of the corporate "high_emulate_*" presets.
	activeProfile       string
	highEmulateExpanded bool
	dashboardProfileBar *view.DeviceDashboardProfileBar

	// mediaStatus: the agent's video/audio state as of the last device poll
	// (loadMountedDevices). updateDevicesStatus reads it instead of asking
	// the agent: it runs on the UI goroutine, where a request freezes the
	// window (half a second per Devices tab switch in the browser).
	mediaStatus atomic.Pointer[diskMediaStatus]
}

// virtualPads: gamepads go to the host as virtual Xbox 360 / DualShock 4
// pads over the stream (Moonlight controller events), any number of them --
// on a software agent, and on a USBridge KVM that runs rust-shine's USB
// broker (the NanoKVM clones the virtual pad into its own USB gadget).
// Otherwise the KVM's own gadget modes (DirectInput / XInput, one pad).
func (dw *DiskWidget) virtualPads() bool {
	return IsSoftwareAgentOS(dw.agentOS) || dw.agentUSBBroker
}

// setAgentUSBBroker records the usb_broker flag from /api/device/info.
func (dw *DiskWidget) setAgentUSBBroker(v bool) {
	if dw != nil {
		dw.agentUSBBroker = v
	}
}

// HasSetupNetworkMode: the Network Card offers "usbsetup" (rndisModes).
func (dw *DiskWidget) HasSetupNetworkMode() bool {
	return dw != nil && dw.agentSetupNetwork
}

func (dw *DiskWidget) setAgentSetupNetwork(v bool) {
	if dw != nil {
		dw.agentSetupNetwork = v
	}
}

// rndisModes is rndisModeOptions, led by "usbsetup" on a KVM whose USB
// setup network (http://10.55.0.1) is the Network Card's own mode: picking
// it brings that network back after another mode or the card turned off.
func (dw *DiskWidget) rndisModes() []string {
	if dw != nil && dw.agentSetupNetwork {
		return append([]string{rndisModeUSBSetup}, rndisModeOptions...)
	}
	return rndisModeOptions
}

// SetAgentIdentity records OS/tariff from connect verification (or the last
// saved connection row) before UpdateClient starts the Devices loaders, so
// the first dashboard paint is already software vs KVM instead of flashing
// KVM chrome while agentOS is still empty.
func (dw *DiskWidget) SetAgentIdentity(osName, protocol string) {
	if dw == nil {
		return
	}
	osName = strings.TrimSpace(osName)
	protocol = strings.TrimSpace(protocol)
	changed := false
	if osName != "" && dw.agentOS != osName {
		dw.agentOS = osName
		changed = true
	}
	if protocol != "" && dw.agentProtocol != protocol {
		dw.agentProtocol = protocol
		changed = true
	}
	if changed {
		dw.combineDeferred.Store(true)
	}
}

// applyLiveAgentIdentity updates OS/tariff from /api/device/info without
// wiping a reconnect seed when the live payload still has empty fields.
func (dw *DiskWidget) applyLiveAgentIdentity(osName, protocol string) {
	dw.SetAgentIdentity(osName, protocol)
}

// MaxDevicesToMount maximum number of devices that can be selected at once
const MaxDevicesToMount = 5

var rndisModeOptions = []string{"auto", "wifirouter", "etherouter", "etherbridge"}

// rndisModeUSBSetup: the KVM's USB setup network (usbridge's setupnet)
// instead of an RNDIS function of its own -- see DiskWidget.rndisModes.
const rndisModeUSBSetup = "usbsetup"

const (
	gamepadModeDirectInput = "directinput"
	gamepadModeXInput      = "xinput"
	// gamepadModeMapX360 maps the local gamepad to a virtual Xbox 360 pad on
	// the agent (Moonlight controller path). Software agents only; the
	// hardware KVM has no such mode.
	gamepadModeMapX360 = "mapx360"
	// gamepadModeDualShock4 maps the local gamepad to a virtual DualShock 4
	// pad on the agent instead of an Xbox 360 one -- same Moonlight
	// controller-event path as gamepadModeMapX360 (see
	// MoonlightInputSender.SendMoonlightControllerArrival's doc comment for
	// how the agent learns which shape to create), just a different virtual
	// pad. Software agents only: it replaces the DirectInput slot there,
	// since a software agent has no raw-HID-passthrough path for a
	// client-captured pad to begin with (unlike the hardware KVM, where
	// DirectInput is a real raw gadget mode) -- the virtual-pad shape is the
	// only choice that actually exists for it.
	gamepadModeDualShock4 = "dualshock4"
	// gamepadModeDualSense maps it to a virtual DualSense (a DualSense Edge
	// when the local pad is one): the mute button, adaptive triggers, and
	// the voice-coil haptics on top of what a DualShock 4 has. The host
	// tells the two apart by the mute button in the arrival's supported
	// buttons (MISC_FLAG), as Moonlight's own clients describe a DualSense.
	gamepadModeDualSense = "dualsense"
)

// isPlayStationMode reports whether a mode's virtual pad is a PlayStation one.
func isPlayStationMode(mode string) bool {
	return mode == gamepadModeDualShock4 || mode == gamepadModeDualSense
}

func normalizeGamepadMode(mode string) string {
	switch strings.ToLower(mode) {
	case gamepadModeXInput:
		return gamepadModeXInput
	case gamepadModeMapX360:
		return gamepadModeMapX360
	case gamepadModeDualShock4:
		return gamepadModeDualShock4
	case gamepadModeDualSense:
		return gamepadModeDualSense
	}
	return gamepadModeDirectInput
}

func gamepadModeLabel(mode string) string {
	switch mode {
	case gamepadModeXInput:
		return i18n.Current.DeviceXInput
	case gamepadModeMapX360:
		return i18n.Current.DeviceMapX360
	case gamepadModeDualShock4:
		return i18n.Current.DeviceDualShock4
	case gamepadModeDualSense:
		return i18n.Current.DeviceDualSense
	}
	return i18n.Current.DeviceDirectInput
}

// effectiveGamepadMode resolves a row's stored mode against the connected
// agent. An empty mode (the user has not picked one) defaults to Map Xbox 360
// on a software agent and to XInput on the KVM hardware; Map Xbox 360 and
// DualShock 4 are not available on the hardware, so both fall back to XInput
// there.
func (dw *DiskWidget) effectiveGamepadMode(mode string) string {
	software := dw.virtualPads()
	switch strings.ToLower(mode) {
	case gamepadModeMapX360:
		if software {
			return gamepadModeMapX360
		}
		return gamepadModeXInput
	case gamepadModeDualShock4, gamepadModeDualSense:
		if software {
			return strings.ToLower(mode)
		}
		return gamepadModeXInput
	case gamepadModeXInput, gamepadModeDirectInput:
		return normalizeGamepadMode(mode)
	}
	if software {
		return gamepadModeMapX360
	}
	return gamepadModeXInput
}

// gamepadModeOptions lists the mode picker's labels for the connected agent.
// A software agent has no raw-passthrough path for a client-captured pad, so
// DirectInput/XInput (the hardware KVM's two real USB gadget modes) are
// replaced there by the two virtual-pad shapes a software agent actually
// offers.
func (dw *DiskWidget) gamepadModeOptions() []string {
	if dw.virtualPads() {
		return []string{i18n.Current.DeviceMapX360, i18n.Current.DeviceDualShock4, i18n.Current.DeviceDualSense}
	}
	return []string{i18n.Current.DeviceDirectInput, i18n.Current.DeviceXInput}
}

// gamepadModeFromLabel is gamepadModeOptions' inverse.
func gamepadModeFromLabel(label string) string {
	switch label {
	case i18n.Current.DeviceXInput:
		return gamepadModeXInput
	case i18n.Current.DeviceMapX360:
		return gamepadModeMapX360
	case i18n.Current.DeviceDualShock4:
		return gamepadModeDualShock4
	case i18n.Current.DeviceDualSense:
		return gamepadModeDualSense
	}
	return gamepadModeDirectInput
}

func normalizeRNDISMode(mode string) string {
	switch strings.ToLower(mode) {
	case "auto", "wifirouter", "etherouter", "etherbridge", rndisModeUSBSetup:
		return strings.ToLower(mode)
	case "router":
		return "auto"
	case "bridge":
		return "etherbridge"
	default:
		return "auto"
	}
}

// DriveItem merges local devices from the API, local files, and the keyboard
type DriveItem struct {
	Name             string
	Size             string
	Source           string // "api", "local", "user", "keyboard", "mouse", "rndis", "gamepad", "video", "audio", "usbaudio"
	IsMounted        bool
	LocalDrive       *models.LocalDrive
	DiskInfo         *models.DiskInfo
	IsKeyboard       bool
	IsMouse          bool
	MouseType        string
	IsRNDIS          bool
	RNDISMode        string
	IsVideo          bool
	VideoDevice      *models.SystemDevice
	IsGamepad        bool
	GamepadID        string
	GamepadMode      string
	GamepadVendorID  string
	GamepadProductID string
	// IsPenTablet/PenTabletID identify a platform.ListPenTablets() row (see
	// disk_widget_data.go's loadPenTabletDevices) -- distinct from
	// IsUSBPassthrough's own isWacomTablet case, which is a real tablet
	// attached to the *agent's* machine and forwarded raw, not one this
	// client itself captures (macOS IOKit natively, or WebHID on the web
	// build).
	IsPenTablet bool
	PenTabletID string
	// IsUplink/UplinkKey: this client's microphone ("mic"), one of its
	// MIDI inputs ("midi:<id>") or cameras ("cam:<id>"), played on the
	// streaming host (see
	// disk_widget_uplink.go).
	IsUplink         bool
	UplinkKey        string
	IsAudio          bool
	AudioDevice      *models.SystemDevice
	IsUSBAudio       bool
	USBAudioMode     string // "uac1" or "uac2"
	IsUSBPassthrough bool
	USBPassthrough   *models.USBPassthroughDevice
	DriveMode        string // "" = auto, "cdrom" = CD-ROM, "disk" = USB stick
	ReadOnly         bool
	UploadProgress   float64
	UploadSpeed      float64
	IsUploading      bool
	IsMounting       bool
}

// NewDiskWidget creates a new devices widget
func NewDiskWidget(usbClient *api.USBClient, updateStatus func(), app fyne.App, config *models.AppConfig) *DiskWidget {
	supportedTypes := []string{".iso", ".img", ".vmdk", ".vdi", ".qcow", ".qcow2", ".raw", ".vmi"}
	scanPaths := []string{"./isos", "/home/user/isos", "/mnt/isos"}
	if config != nil {
		if len(config.SupportedTypes) > 0 {
			supportedTypes = config.SupportedTypes
		}
		if len(config.ScanPaths) > 0 {
			scanPaths = config.ScanPaths
		}
	}
	dw := &DiskWidget{
		nbdServers:            make(map[string]service.NBDRunner),
		usbClient:             usbClient,
		updateStatus:          updateStatus,
		app:                   app,
		config:                config,
		localDrives:           make([]*models.LocalDrive, 0),
		localFiles:            make([]*models.DiskInfo, 0),
		videoDevices:          make([]models.SystemDevice, 0),
		audioDevices:          make([]models.SystemDevice, 0),
		userImages:            make([]*models.DiskInfo, 0),
		allDrives:             make([]DriveItem, 0),
		mountedDevices:        make([]*models.DeviceInfo, 0),
		selectedItems:         make(map[int]bool),
		devicesTraceBudget:    20,
		preferredMouseMode:    defaultMouseMode(),
		preferredDisplayCount: 1,
		scanPaths:             scanPaths,
		supportedTypes:        supportedTypes,
		safHelper:             platform.GetSAFHelper(app),
		rowsCache:             make(map[string]fyne.CanvasObject),
		cardsCache:            make(map[string]fyne.CanvasObject),
		refreshStop:           make(chan struct{}),
	}

	if runtime.GOOS == "android" && dw.safHelper != nil {
		logrus.Info("📱 [ANDROID-INIT] SAF global context will be initialized on window set")
	}

	dw.loadDisplayConfig()
	dw.createInterface()
	dw.startPeriodicRefresh()
	go dw.loadGamepadDevices()
	dw.startGamepadPolling()
	go dw.loadPenTabletDevices()
	go dw.loadUplinkDevices()
	dw.startPenTabletPolling()
	go dw.loadUSBPassthroughDevices()

	sharedPadSlots.Store(&dw.padSlots)
	return dw
}

// penTabletPollInterval matches gamepadPollInterval's own reasoning:
// platform.ListPenTablets() (macOS's IOKit enumeration, or the web build's
// WebHID grant list) can change at any time with no refresh trigger of its
// own -- a tablet plugged in mid-session, or a WebHID grant completing after
// the user picks it from the browser's own device chooser -- so this polls
// instead of only refreshing on an explicit Refresh click or a mount/unmount
// round-trip.
const penTabletPollInterval = 1 * time.Second

// gamepadPollInterval: platform.EnumerateGamepads() can change at any time
// with no refresh trigger of its own -- a pad plugged in (or unplugged)
// while the Devices tab just sits there open -- so this polls instead of
// relying on the explicit Refresh() call site (Devices tab select,
// mount/unmount round-trip) to ever run again. Previously this only polled
// on the web build (where the Gamepad API additionally needs a button press
// before a pad appears at all) and native platforms relied on that
// explicit-Refresh path alone; confirmed live that a pad plugged in while
// already sitting on the Devices screen then never appeared until the app
// was relaunched, so native platforms need the same ticker.
const gamepadPollInterval = 1 * time.Second

// startPenTabletPolling runs loadPenTabletDevices on a short ticker for the
// lifetime of the widget, same shutdown signal (dw.refreshStop) and busy
// guard (dw.isClosing) startGamepadPolling's own ticker goroutine uses. This
// needs no per-platform stub: ListPenTablets itself is already a no-op
// returning nil on platforms with no pen support (pen_capture_stub.go), so
// polling it everywhere is harmless.
func (dw *DiskWidget) startPenTabletPolling() {
	go func() {
		ticker := time.NewTicker(penTabletPollInterval)
		defer ticker.Stop()
		for {
			select {
			case <-dw.refreshStop:
				return
			case <-ticker.C:
				if dw.isClosing.Load() {
					continue
				}
				dw.loadPenTabletDevices()
				dw.loadUplinkDevices()
			}
		}
	}()
}

// startGamepadPolling runs loadGamepadDevices on a short ticker for the
// lifetime of the widget, same shutdown signal/busy guard as
// startPenTabletPolling. This needs no per-platform stub either:
// platform.EnumerateGamepads() is already a cheap no-op returning nil on
// platforms with no gamepad support (gamepad_stub.go), so polling it
// everywhere is harmless -- see gamepadPollInterval's doc comment for why
// native platforms need this too, not just the web build.
//
// Skipped entirely while the Control tab (video overlay) is the visible nav
// destination, same guard startPeriodicRefresh's own ticker already applies
// to its three HTTP round-trips: loadGamepadDevices ends in updateUIAsync,
// which hops onto the Fyne/AppKit main thread, and scheduleCombine's own doc
// comment already found that kind of per-tick main-thread work (there,
// combineDrives itself) stalling the Metal CADisplayLink tied to the same
// run loop during a stream. The Devices tab isn't visible then anyway, so
// there is nothing to refresh for -- FlushPendingCombine (Devices tab
// select) and the next off-video tick catch it up.
func (dw *DiskWidget) startGamepadPolling() {
	go func() {
		ticker := time.NewTicker(gamepadPollInterval)
		defer ticker.Stop()
		for {
			select {
			case <-dw.refreshStop:
				return
			case <-ticker.C:
				if dw.isClosing.Load() {
					continue
				}
				if !view.NavVideoHidden() {
					continue
				}
				dw.loadGamepadDevices()
			}
		}
	}()
}

// SetWindow sets the window used for dialogs
func (dw *DiskWidget) SetWindow(window fyne.Window) {
	dw.window = window
	if runtime.GOOS == "android" && dw.safHelper != nil {
		go func() {
			logrus.Info("📱 [ANDROID-INIT] Initializing SAF global context and loading saved images")
			dw.safHelper.SetContext()

			dw.updateUIAsync(func() {
				dw.loadUserImagesFromPreferences()
				dw.loadLocalDrives()
				dw.loadLocalFiles()
				dw.loadVideoDevices()
				dw.combineDrives()
				dw.loadMountedDevices()
			})
		}()
	} else {
		dw.loadUserImagesFromPreferences()
		dw.scheduleCombine()
	}
}

// createInterface creates the widget's interface
func (dw *DiskWidget) createInterface() {
	dw.ui = view.NewDiskWidgetUI(nil, dw.buildDeviceCards, nil)
	dw.devicesList = dw.ui.DevicesList

	dw.mountBtn = widget.NewButton(i18n.Current.MountButton, dw.handleMount)
	dw.unmountBtn = widget.NewButton(i18n.Current.UnmountButton, dw.handleUnmount)
}

func (dw *DiskWidget) openQuickStartDocs() {
	const docsURL = "https://www.usbridge.io/docs/getting-started/quick-start-guide/"

	uri, err := url.Parse(docsURL)
	if err != nil {
		logrus.Errorf("failed to parse docs URL %q: %v", docsURL, err)
		return
	}

	app := dw.app
	if app == nil {
		app = fyne.CurrentApp()
	}
	if app == nil {
		logrus.Errorf("failed to open docs URL: fyne app is nil")
		return
	}

	go func() {
		if err := openExternalURL(app, uri); err != nil {
			logrus.Errorf("failed to open docs URL %q: %v", docsURL, err)
		}
	}()
}

func (dw *DiskWidget) getDriveUniqueID(drive DriveItem) string {
	switch {
	case drive.IsKeyboard:
		return "keyboard"
	case drive.IsMouse:
		return "mouse"
	case drive.IsRNDIS:
		return "rndis"
	case drive.IsGamepad:
		if drive.GamepadID != "" {
			return "gamepad:" + drive.GamepadID
		}
		return "gamepad"
	case drive.IsVideo && drive.VideoDevice != nil:
		return "video:" + drive.VideoDevice.Path
	case drive.IsAudio && drive.AudioDevice != nil:
		return "audio:" + drive.AudioDevice.Path
	case drive.IsUSBAudio:
		return "usbaudio"
	case drive.IsUSBPassthrough && drive.USBPassthrough != nil:
		return "usbpass:" + drive.USBPassthrough.BusID
	case drive.LocalDrive != nil:
		return "api:" + drive.LocalDrive.Name + ":" + drive.LocalDrive.SourceType
	case drive.DiskInfo != nil:
		return drive.Source + ":" + drive.DiskInfo.Path
	default:
		return "raw:" + drive.Name
	}
}

// SetOnStorageInfoUpdate sets the callback for updating the progress bar in the main window
func (dw *DiskWidget) SetOnStorageInfoUpdate(fn func(usedPct float64, available, total int64)) {
	dw.onStorageInfoUpdate = fn
}

func (dw *DiskWidget) GetISODirectory() string {
	if dw.sdSpaceInfo == nil {
		return ""
	}
	return dw.sdSpaceInfo.ISODirectory
}

// SetOnMouseTypeChanged sets the callback fired when the pointer type changes after a device starts.
func (dw *DiskWidget) SetOnMouseTypeChanged(fn func(mouseType string)) {
	dw.onMouseTypeChanged = fn
}

func (dw *DiskWidget) SetOnMouseModeReconfigured(fn func()) {
	dw.onMouseModeReconfigured = fn
}

// GetMouseMode returns the currently selected pointer mode.
func (dw *DiskWidget) GetMouseMode() string {
	if mode := normalizeMouseMode(dw.preferredMouseMode); mode != "" {
		return mode
	}
	for _, drive := range dw.allDrives {
		if drive.IsMouse {
			return normalizeMouseMode(drive.MouseType)
		}
	}
	return defaultMouseMode()
}

// GetDisplayConfig returns the current display configuration for absolute mouse mode.
func (dw *DiskWidget) GetDisplayConfig() (displayIndex, displayCount int) {
	idx := dw.preferredDisplayIndex
	cnt := dw.preferredDisplayCount
	if cnt < 1 {
		cnt = 1
	}
	return idx, cnt
}

// SetDisplayConfig saves the display configuration and writes it to preferences.
func (dw *DiskWidget) SetDisplayConfig(displayIndex, displayCount int) {
	if displayCount < 1 {
		displayCount = 1
	}
	dw.preferredDisplayIndex = displayIndex
	dw.preferredDisplayCount = displayCount
	if dw.app != nil {
		dw.app.Preferences().SetInt("mouse.display.index", displayIndex)
		dw.app.Preferences().SetInt("mouse.display.count", displayCount)
	}
}

// loadDisplayConfig loads the display configuration from preferences.
func (dw *DiskWidget) loadDisplayConfig() {
	if dw.app == nil {
		return
	}
	dw.preferredDisplayIndex = dw.app.Preferences().IntWithFallback("mouse.display.index", 0)
	dw.preferredDisplayCount = dw.app.Preferences().IntWithFallback("mouse.display.count", 1)
}

// GetRNDISMode returns the currently selected RNDIS mode.
func (dw *DiskWidget) GetRNDISMode() string {
	for _, drive := range dw.allDrives {
		if drive.IsRNDIS {
			return normalizeRNDISMode(drive.RNDISMode)
		}
	}
	return normalizeRNDISMode("auto")
}

// SetMouseMode applies the pointer mode using the same logic as the devices screen.
func (dw *DiskWidget) SetMouseMode(mode string) {
	if dw == nil || dw.controlsLocked() {
		return
	}
	mode = normalizeMouseMode(mode)
	for i := range dw.allDrives {
		if dw.allDrives[i].IsMouse {
			dw.applyMouseModeSelection(i, mode)
			return
		}
	}
	dw.combineDrives()
	for i := range dw.allDrives {
		if dw.allDrives[i].IsMouse {
			dw.applyMouseModeSelection(i, mode)
			return
		}
	}
}

// SetRNDISMode applies the network card mode the same way as in the device card.
func (dw *DiskWidget) SetRNDISMode(mode string) {
	if dw == nil || dw.controlsLocked() {
		return
	}
	mode = normalizeRNDISMode(mode)
	updated := false
	for i := range dw.allDrives {
		if dw.allDrives[i].IsRNDIS {
			dw.allDrives[i].RNDISMode = mode
			updated = true
		}
	}
	if updated {
		dw.requestDevicesRefresh()
	}
}

func (dw *DiskWidget) SetOnVideoConfigRequested(fn func(devicePath string)) {
	dw.onVideoConfigRequested = fn
}

func (dw *DiskWidget) SetOnVideoConnect(fn func(devicePath string)) {
	dw.onVideoConnect = fn
}

func (dw *DiskWidget) SetOnVideoDevicesChanged(fn func(devices []models.SystemDevice)) {
	dw.onVideoDevicesChanged = fn
}

func (dw *DiskWidget) SetOnVideoDisconnect(fn func()) {
	dw.onVideoDisconnect = fn
}

func (dw *DiskWidget) SetOnAudioConnect(fn func(devicePath string)) {
	dw.onAudioConnect = fn
}

func (dw *DiskWidget) SetOnAudioDisconnect(fn func()) {
	dw.onAudioDisconnect = fn
}

func (dw *DiskWidget) SetOnUSBAudioConnect(fn func(mode string)) {
	dw.onUSBAudioConnect = fn
}

func (dw *DiskWidget) SetOnAgentProtocol(fn func(protocol string)) {
	dw.onAgentProtocol = fn
}

func (dw *DiskWidget) setPreferredAudioDevice(device models.SystemDevice) {
	if strings.TrimSpace(device.Path) == "" || dw.controlsLocked() {
		return
	}
	already := false
	switchingFromUSBAudio := false
	for _, d := range dw.allDrives {
		if d.IsUSBAudio && d.IsMounted {
			switchingFromUSBAudio = true
		}
		if d.IsAudio && d.AudioDevice != nil && d.IsMounted && d.AudioDevice.Path == device.Path {
			already = true
		}
	}
	if already && !switchingFromUSBAudio {
		return
	}

	dw.audioConnectGen.Add(1) // cancel any in-flight auto-start goroutine
	dw.beginOperation()
	go func() {
		defer dw.endOperation()
		// Set pending path before fyne.Do to close the race window where combineDrives
		// could fire between the optimistic UI update and the pending path being set,
		// causing the inference block to re-select UAC from stale server state.
		dw.pendingAudioPath.Store(device.Path)
		usbAudioWasMounted := false
		fyne.Do(func() {
			for i := range dw.allDrives {
				if dw.allDrives[i].IsAudio && dw.allDrives[i].AudioDevice != nil {
					dw.allDrives[i].IsMounted = dw.allDrives[i].AudioDevice.Path == device.Path
				}
				if dw.allDrives[i].IsUSBAudio && dw.allDrives[i].IsMounted {
					usbAudioWasMounted = true
					dw.allDrives[i].IsMounted = false
				}
			}
			dw.requestDevicesRefresh()
		})
		logrus.Infof("💾 [AUDIO-PREFS] Selected device: %s (%s)", device.Name, device.Path)
		if usbAudioWasMounted {
			dw.disconnectUSBAudioGadget()
		}
		// A board stops its loopback before starting the next one. A PC
		// agent's stop is "back to the system default sink" with a streamer
		// restart of its own, so there it would cost a second restart (and
		// a second stream reconnect) on the way to the device picked.
		if dw.onAudioDisconnect != nil && (knownUSBridgeHardware(dw.agentOS) || usbAudioWasMounted) {
			dw.onAudioDisconnect()
		}
		if dw.onAudioConnect != nil {
			dw.onAudioConnect(device.Path)
		}
		dw.pendingAudioPath.Store("")
	}()
}

func (dw *DiskWidget) selectUSBAudio(mode string) {
	if dw.controlsLocked() {
		return
	}
	if !dw.profileAllowsDrive(DriveItem{IsUSBAudio: true}) {
		return
	}
	// Switching UAC1 <-> UAC2 gives the running function's endpoints back.
	if dw.refuseForEndpoints(DriveItem{IsUSBAudio: true, USBAudioMode: mode}, "usbaudio") {
		return
	}
	alreadySame := false
	for _, d := range dw.allDrives {
		if d.IsUSBAudio && d.IsMounted {
			current := d.USBAudioMode
			if current == "" {
				current = "uac1"
			}
			if current == mode {
				alreadySame = true
			}
		}
	}
	if alreadySame {
		return
	}

	dw.audioConnectGen.Add(1) // cancel any in-flight auto-start goroutine
	dw.beginOperation()
	go func() {
		defer dw.endOperation()
		// Set pending path before fyne.Do to close the race window (same as setPreferredAudioDevice).
		dw.pendingAudioPath.Store("uac")
		fyne.Do(func() {
			for i := range dw.allDrives {
				if dw.allDrives[i].IsAudio && dw.allDrives[i].AudioDevice != nil {
					dw.allDrives[i].IsMounted = false
				}
				if dw.allDrives[i].IsUSBAudio {
					dw.allDrives[i].IsMounted = true
				}
			}
			dw.requestDevicesRefresh()
		})
		logrus.Infof("💾 [USB-AUDIO] Selecting USB Audio Codec mode=%s", mode)
		if dw.onAudioDisconnect != nil {
			dw.onAudioDisconnect()
		}
		if dw.onUSBAudioConnect != nil {
			// Blocks until USB gadget teardown+rebuild completes (synchronous handler).
			dw.onUSBAudioConnect(mode)
		}
		// Brief wait for PulseAudio's udev-detect to register the recreated UAC card.
		time.Sleep(400 * time.Millisecond)
		// Start capturing audio from the UAC gadget so Sunshine streams it.
		if dw.onAudioConnect != nil {
			dw.onAudioConnect("uac")
		}
		dw.pendingAudioPath.Store("")
	}()
}

// disconnectUSBAudioGadget sends a batch-start without the usbaudio item,
// effectively removing the USB audio gadget from the host while keeping other devices.
// Must be called from a goroutine (not the Fyne event thread).
func (dw *DiskWidget) disconnectUSBAudioGadget() {
	if dw.usbClient == nil {
		return
	}
	var keepDrives []DriveItem
	fyne.Do(func() {
		for _, drive := range dw.allDrives {
			if drive.IsMounted && !drive.IsUSBAudio && !drive.IsVideo && !drive.IsAudio {
				keepDrives = append(keepDrives, drive)
			}
		}
	})
	var keepRequests []models.DeviceStartRequest
	for _, drive := range keepDrives {
		req, err := dw.buildDeviceRequestForDrive(drive, true)
		if err != nil || req == nil {
			logrus.Warnf("⚠️ [USB-AUDIO-DISC] Skip %s: %v", drive.Name, err)
			continue
		}
		keepRequests = append(keepRequests, *req)
	}
	if len(keepRequests) == 0 {
		// No other gadget devices remain — stop the gadget entirely instead of
		// sending {"devices":null} which the server rejects with 400.
		if err := dw.usbClient.StopAllDevices(); err != nil {
			logrus.Errorf("⚠️ [USB-AUDIO-DISC] Failed to stop USB gadget: %v", err)
		}
		return
	}
	if _, err := dw.startDevicesWithRetry(models.DeviceStartBatchRequest(keepRequests), false); err != nil {
		logrus.Errorf("⚠️ [USB-AUDIO-DISC] Failed to disconnect USB audio gadget: %v", err)
	}
}

func (dw *DiskWidget) isPreferredAudioDrive(drive DriveItem) bool {
	if drive.AudioDevice == nil {
		return false
	}
	for _, candidate := range dw.allDrives {
		if candidate.IsAudio && candidate.AudioDevice != nil && candidate.IsMounted {
			return candidate.AudioDevice.Path == drive.AudioDevice.Path
		}
	}
	return false
}

func (dw *DiskWidget) SetOnButtonsChanged(fn func()) {
	dw.onButtonsChanged = fn
}

func (dw *DiskWidget) controlsLocked() bool {
	return dw.userOperationInFlight.Load() || dw.apiMountInProgress.Load() || dw.edidWriteInFlight.Load()
}

func (dw *DiskWidget) setUserOperationInFlight(inFlight bool) {
	dw.userOperationInFlight.Store(inFlight)
	dw.updateButtons()
	dw.requestDevicesRefresh()
}

func (dw *DiskWidget) setAPIMountInProgress(inFlight bool) {
	dw.apiMountInProgress.Store(inFlight)
	dw.updateButtons()
	dw.requestDevicesRefresh()
}

func (dw *DiskWidget) setPreferredVideoDevice(device models.SystemDevice) {
	if strings.TrimSpace(device.Path) == "" {
		return
	}
	go func() {
		cfg := loadSavedVideoDeviceConfig(device.Path, device.Name)
		cfg.DevicePath = device.Path
		cfg.DeviceName = device.Name
		saveVideoDeviceConfig(cfg)
		logrus.Infof("💾 [VIDEO-PREFS] Saved preferred device: %s (%s)", device.Name, device.Path)
	}()
}

// selectVideoDevice saves the preferred device and reconnects the pipeline
// to it — only when this is a different capture than the one already
// selected. Tapping the already-active radio used to bounce
// disconnect→connect on the same device; with a single screen that just
// looked broken. Switching between two+ captures still goes through here.
func (dw *DiskWidget) selectVideoDevice(device models.SystemDevice) {
	path := strings.TrimSpace(device.Path)
	if path == "" || dw.controlsLocked() {
		return
	}
	if path == strings.TrimSpace(selectedVideoDevicePath()) {
		return
	}
	// Same lock as keyboard/mouse/audio: radios stay disabled until the
	// new capture actually comes up. Rapid taps used to stack Sunshine
	// restarts and Moonlight reconnects until the whole session died.
	dw.beginOperation()
	go func() {
		defer dw.endOperation()
		// Optimistic UI: mark the selected device as mounted, clear others.
		fyne.Do(func() {
			for i := range dw.allDrives {
				if dw.allDrives[i].IsVideo && dw.allDrives[i].VideoDevice != nil {
					dw.allDrives[i].IsMounted = dw.allDrives[i].VideoDevice.Path == path
				}
			}
			dw.requestDevicesRefresh()
		})
		cfg := loadSavedVideoDeviceConfig(path, device.Name)
		cfg.DevicePath = path
		cfg.DeviceName = device.Name
		saveVideoDeviceConfig(cfg)
		logrus.Infof("💾 [VIDEO-SELECT] Selected device: %s (%s)", device.Name, path)
		// Do not StopVideoAsync here: StartVideoDevice already restarts the
		// stream. A stop+start pair raced (desired=false then immediately
		// true) and left the previous handshake running while the next
		// switch began.
		if dw.onVideoConnect != nil {
			dw.onVideoConnect(path)
		}
	}()
}

// availableVideoDriveCount is how many Video Pipe rows can actually be
// switched to (connected, or a software-agent desktop capture). The radio
// is only clickable when this is more than one — a single screen has
// nothing to switch to.
func (dw *DiskWidget) availableVideoDriveCount() int {
	n := 0
	for _, drive := range dw.allDrives {
		if !drive.IsVideo || drive.VideoDevice == nil {
			continue
		}
		unavailable := !drive.VideoDevice.Connected && !drive.IsMounted && isUSBridgeAgentOS(dw.agentOS)
		if unavailable {
			continue
		}
		n++
	}
	return n
}

func (dw *DiskWidget) isPreferredVideoDrive(drive DriveItem) bool {
	if drive.VideoDevice == nil {
		return false
	}
	selectedPath := strings.TrimSpace(selectedVideoDevicePath())
	if selectedPath != "" {
		return selectedPath == drive.VideoDevice.Path
	}
	for _, candidate := range dw.allDrives {
		if candidate.IsVideo && candidate.VideoDevice != nil {
			return candidate.VideoDevice.Path == drive.VideoDevice.Path
		}
	}
	return false
}

func (dw *DiskWidget) applyMouseModeSelection(rowID int, newMode string) {
	if dw.controlsLocked() || rowID < 0 || rowID >= len(dw.allDrives) {
		return
	}
	newMode = normalizeMouseMode(newMode)
	drive := &dw.allDrives[rowID]
	if !drive.IsMouse {
		return
	}
	// What the gadget really runs, not what the row shows: the row can
	// already say Capture (preferred mode) while the KVM is still absolute,
	// and then neither this early return nor the same-transport shortcut
	// below may skip the rebuild, or the pointer never turns relative.
	actualTransport, gadgetKnown := dw.actualMouseTransport()
	if drive.MouseType == newMode && (!gadgetKnown || actualTransport == mouseTransportType(newMode)) {
		return
	}

	previousMode := drive.MouseType
	previousPreferredMode := dw.preferredMouseMode
	dw.preferredMouseMode = newMode
	drive.MouseType = newMode
	if dw.onMouseTypeChanged != nil {
		dw.onMouseTypeChanged(newMode)
	}

	// Capture is a client-only overlay on touchpad's own relative wire path
	// (same mouseTransportType) -- switching to/from it must be instant, like
	// Moonlight's own Ctrl+Alt+Shift+Z, not gated behind the "rebuild gadget"
	// confirmation that an actual transport change (touchpad<->absolute) needs.
	sameTransport := mouseTransportType(previousMode) == mouseTransportType(newMode)
	if gadgetKnown {
		sameTransport = actualTransport == mouseTransportType(newMode)
	}
	if sameTransport {
		dw.requestDevicesRefresh()
		return
	}

	if !dw.isMouseMountedActual() {
		dw.requestDevicesRefresh()
		return
	}

	if dw.hasMountedStorageDevicesActual() {
		message := "Changing mouse mode will rebuild the USB gadget and reconnect mounted disks. Continue?"
		view.ShowConfirmYesLeftDanger(i18n.Current.Confirmation, message, func(ok bool) {
			if !ok {
				dw.preferredMouseMode = previousPreferredMode
				if rowID < len(dw.allDrives) && dw.allDrives[rowID].IsMouse {
					dw.allDrives[rowID].MouseType = previousMode
					dw.requestDevicesRefresh()
				}
				if dw.onMouseTypeChanged != nil {
					dw.onMouseTypeChanged(previousPreferredMode)
				}
				return
			}
			dw.reconfigureMountedDevicesForMouseMode(newMode)
		}, dw.window)
		return
	}

	dw.reconfigureMountedDevicesForMouseMode(newMode)
}

// actualMouseTransport is the wire type ("mouse" or "absolute") of the mouse
// the device reports as connected; known is false while none is mounted.
func (dw *DiskWidget) actualMouseTransport() (transport string, known bool) {
	for _, device := range dw.mountedDevices {
		if device.Status != "connected" || !isMouseDeviceType(device.Type) {
			continue
		}
		return mouseTransportType(mouseModeFromDeviceType(device.Type)), true
	}
	return "", false
}

func (dw *DiskWidget) isMouseMountedActual() bool {
	for _, device := range dw.mountedDevices {
		if device.Status != "connected" {
			continue
		}
		if isMouseDeviceType(device.Type) {
			return true
		}
	}
	return false
}

func (dw *DiskWidget) hasMountedStorageDevicesActual() bool {
	for _, device := range dw.mountedDevices {
		if device.Status != "connected" {
			continue
		}
		switch device.Type {
		case "local", "nbd", "mtp":
			return true
		}
	}
	return false
}

func (dw *DiskWidget) hasMountedStorageDevices() bool {
	for _, drive := range dw.allDrives {
		if !drive.IsMounted || drive.IsVideo || drive.IsAudio || drive.IsKeyboard || drive.IsMouse || drive.IsRNDIS {
			continue
		}
		return true
	}
	return false
}

// Refresh clears the UI cache and reruns all the data loaders.
func (dw *DiskWidget) Refresh() {
	dw.refreshMu.Lock()
	dw.rowsCache = make(map[string]fyne.CanvasObject)
	dw.cardsCache = make(map[string]fyne.CanvasObject)
	dw.refreshMu.Unlock()

	dw.loadLocalDrives()
	dw.loadLocalFiles()
	dw.loadVideoDevices()
	dw.loadAudioDevices()
	dw.loadMountedDevices()
	go dw.loadGamepadDevices()
	go dw.loadUSBPassthroughDevices()
	go dw.loadIdentityOptions()
}

// GetContainer returns the widget's container
func (dw *DiskWidget) GetContainer() fyne.CanvasObject {
	return dw.ui.Container
}

// GetButtons returns the compact control buttons for placement in the statusBar
func (dw *DiskWidget) GetButtons() (mount, unmount, addImage fyne.CanvasObject) {
	if dw.compactMountBtn == nil {
		dw.compactMountBtn = view.NewDeviceActionButton(i18n.Current.ConnectButton, nil, dw.handleMount)
		dw.compactMountBtn.SetColors(design.ColorAccent, design.ColorAccentHover, design.ColorBackground, design.ColorBackground)
		dw.compactUnmountBtn = view.NewDeviceActionButton(i18n.Current.DisconnectButton, nil, dw.handleUnmount)
		dw.updateButtons()
	}
	addImageBtn := widget.NewButton(i18n.Current.AddImageButton, dw.handleAddImage)
	return dw.compactMountBtn, dw.compactUnmountBtn, addImageBtn
}

// setButtonsEnabled enables/disables the control buttons during operations
func (dw *DiskWidget) setButtonsEnabled(enabled bool) {
	if enabled {
		dw.updateButtons()
	} else {
		fyne.Do(func() {
			dw.mountBtn.Disable()
			dw.unmountBtn.Disable()
			if dw.compactMountBtn != nil {
				dw.compactMountBtn.Disable()
			}
			if dw.compactUnmountBtn != nil {
				dw.compactUnmountBtn.Disable()
			}
		})
	}
}

// markSelectedDrivesMounting flips IsMounting on the drives about to be
// mounted so their Connect buttons darken on the next dashboard rebuild --
// including API/MTP drives that never get an NBD export name for
// setMountingStateByExportNames. Called on the Fyne thread immediately
// before beginOperation, which rebuilds the dashboard while locked.
// endOperation clears the flags when done.
func (dw *DiskWidget) markSelectedDrivesMounting() {
	dw.selectedItemsMu.RLock()
	for id, selected := range dw.selectedItems {
		if selected && id < len(dw.allDrives) {
			d := dw.allDrives[id]
			if !d.IsMounted && !d.IsVideo && !d.IsAudio {
				dw.allDrives[id].IsMounting = true
			}
		}
	}
	dw.selectedItemsMu.RUnlock()
}

// setMountingStateByExportNames sets IsMounting for devices matching the given export names
func (dw *DiskWidget) setMountingStateByExportNames(exportNames map[string]bool, mounting bool) {
	for i := range dw.allDrives {
		name := ""
		if dw.allDrives[i].DiskInfo != nil {
			name = dw.allDrives[i].DiskInfo.Name
		} else if dw.allDrives[i].LocalDrive != nil {
			name = dw.allDrives[i].LocalDrive.Name
		} else {
			name = dw.allDrives[i].Name
		}
		if exportNames[name] || exportNames[filepath.Base(name)] {
			dw.allDrives[i].IsMounting = mounting
		}
	}
}

// updateUIAsync safely updates the UI from a goroutine
func (dw *DiskWidget) updateUIAsync(updateFunc func()) {
	if dw.isClosing.Load() {
		return
	}
	fyne.Do(updateFunc)
}

// updateStatusAsync logs a status message
func (dw *DiskWidget) updateStatusAsync(status string) {
	logrus.Info(status)
}

// showErrorAsync shows an error from a goroutine
func (dw *DiskWidget) showErrorAsync(err error) {
	logrus.Errorf("Error: %v", err)
	dw.updateUIAsync(func() {
		if dw.window != nil {
			view.ShowErrorDialog(err, dw.window)
		}
	})
}

// showUSBPassthroughErrorAsync shows a USB-passthrough claim error from a
// goroutine. On macOS, when the underlying cause is missing Input
// Monitoring access (hidbridge_darwin.go's IOHIDDeviceOpen -- the only way
// a HID-class device like a mouse/keyboard dongle can be tapped there), it
// adds a button that takes the user straight to the System Settings pane
// instead of leaving them to puzzle out a raw libusb/hidbridge error string.
func (dw *DiskWidget) showUSBPassthroughErrorAsync(err error) {
	logrus.Errorf("Error: %v", err)
	needsInputMonitoring := !usbpass.InputMonitoringGranted()
	dw.updateUIAsync(func() {
		if dw.window == nil {
			return
		}
		if needsInputMonitoring {
			view.ShowErrorDialogWithAction(err, i18n.Current.USBPassthroughOpenSettingsButton, usbpass.OpenInputMonitoringSettingsPane, dw.window)
			return
		}
		view.ShowErrorDialog(err, dw.window)
	})
}

// showWarningAsync shows a warning from a goroutine
func (dw *DiskWidget) showWarningAsync(title, message string) {
	dw.updateUIAsync(func() {
		if dw.window != nil {
			view.ShowInfoDialog(title, message, dw.window)
		}
	})
}

// SetPeerConnection wires the video/control WebRTC PeerConnection's
// DataChannel opener into this widget -- called once from main_window.go via
// an optional-interface probe on the platform's VideoClient (same pattern as
// SetAPISecret/SetTailscaleService), since not every platform has a WebRTC
// video client at all (nil pc is fine: browser USB passthrough attach then
// fails with a clear "connect video/control first" error instead of the old
// direct-WebSocket path it used to have as a fallback).
func (dw *DiskWidget) SetPeerConnection(pc interface {
	OpenDataChannel(label string) (net.Conn, error)
}) {
	dw.peerConn = pc
}

// SetTailscaleService wires in the Tailscale service so mountUSBPassthrough
// can dial a tailnet agent address through tsnet -- same pattern as
// VideoWidget.SetTailscaleService.
func (dw *DiskWidget) SetTailscaleService(ts *service.TailscaleService) {
	dw.tailscaleSvc = ts
}

// UpdateClient updates the USB client. On disconnect — immediately clears the data;
// on connect — kicks off the full load cycle.
func (dw *DiskWidget) UpdateClient(usbClient *api.USBClient) {
	dw.usbClient = usbClient
	dw.audioAutoStarted.Store(false)
	if usbClient == nil {
		dw.agentOS = ""
		dw.agentProtocol = ""
		fyne.Do(func() {
			dw.edidStatus = nil
			dw.edidWriteInFlight.Store(false)
			if dw.edidProgressDlg != nil {
				dw.edidProgressDlg.Close()
				dw.edidProgressDlg = nil
			}
			dw.usbIdentity = nil
			dw.localDrives = nil
			dw.mountedDevices = nil
			dw.audioDevices = nil
			dw.sdSpaceInfo = nil
			dw.dashboardSnapshotCount = 0
			dw.dashboardSnapshotKnown = false
			dw.dashboardSnapshotMounted = false
			dw.updateSDStorageInfo()
			dw.stopAllGamepadCaptures()
			dw.stopAllPenCaptures()
			dw.stopAllUplinkCaptures()
			dw.uplinkRestore, dw.uplinkRestoreFor = nil, ""
			dw.activeProfile = ""
			dw.highEmulateExpanded = false
			dw.syncDashboardProfileBar()
			dw.combineDrives()
			dw.requestDevicesRefresh()
		})
		return
	}
	if key := usbClient.DeviceKey(); key != "" {
		fyne.Do(func() {
			if dw.uplinkRestoreFor != key {
				dw.uplinkRestoreFor = key
				dw.uplinkRestore = dw.savedUplinks(key)
			}
			dw.loadDeviceProfile(key)
			dw.restoreSavedUplinksNow()
		})
	}
	dw.Refresh()
}
