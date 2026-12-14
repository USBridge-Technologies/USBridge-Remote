package i18n

// LocalizedStrings contains all UI text strings
type LocalizedStrings struct {
	// Main Window
	AppTitle                string
	ServerAddress           string
	Token                   string
	ConnectButton           string
	DisconnectButton        string
	DisconnectAllButton     string
	VideoStreamActiveButton string
	TabDevices              string
	TabControl              string
	TabSnapshots            string
	TabScripts              string

	// Connection Manager
	ConnectionManager         string
	SavedConnections          string
	ConnectionManagement      string
	AddressAndTokenHint       string
	ConnectionHeroEyebrow     string
	ConnectionPanelHint       string
	ConnectionNameLabel       string
	ConnectionNamePlaceholder string
	SaveButton                string
	DeleteButton              string
	EditButton                string
	QRScannerButton           string
	EditConnectionTitle       string
	AddConnectionTitle        string
	AddNewDeviceTitle         string
	NoSavedConnections        string
	NoSavedConnectionsHint    string
	OnboardingStepConnect     string
	OnboardingStepIP          string
	OnboardingStepScan        string
	DeleteConnectionTitle     string
	DeleteConnectionConfirm   string
	TailscaleRegisterLabel    string
	// ConnectingToConnection is the bottom toast's message while a Connect
	// attempt is in flight (view.ShowConnectingToast) -- %s is the
	// connection's own saved name.
	ConnectingToConnection string

	// Connections screen copy. Technical labels (LAN, TS, Token, QR, KVM,
	// Agent, OS, USBridge, Firmware, master key, IP) stay in English.
	ConnectionsHeaderSubtitle       string
	ConnectionsHeaderSubtitleMobile string
	ViewModeGrid                    string
	ViewModeList                    string
	AddNewConnectTitle              string
	AddConnectHintLine1             string
	AddConnectHintLine2             string
	ScanQR                          string
	ScanQRShort                     string
	PasteLink                       string
	AddOverUSB                      string
	AddOverUSBSearching             string
	AddOverUSBDone                  string
	AddressViaEthernet              string
	AddressViaUSB                   string
	AddressOtherChoices             string
	AddOverUSBNotFound              string
	AddOverUSBClaimed               string
	AddOverUSBWindowClosed          string
	AddOverUSBBrowserHTTP           string
	AddOverUSBForbidden             string
	ManualEntry                     string
	OrEnterManually                 string
	AddConnectionSubtitle           string
	AddVirtualDisplayTitle          string
	AddVirtualDisplaySubtitle       string
	DeleteVirtualDisplayConfirm     string
	VirtualDisplayPrimary           string
	VirtualDisplayPrimaryHint       string
	VirtualDisplayPrimaryToggle     string
	VirtualDisplayPrimaryFailed     string
	MonitorPowerToggle              string
	MonitorPowerFailed              string
	MonitorPowerLastDisplay         string
	VirtualDisplayExclusive         string
	VirtualDisplayExclusiveHint     string
	VirtualDisplayOfferTitle        string
	VirtualDisplayOfferSubtitle     string
	VirtualDisplayOfferCreate       string
	VirtualDisplayOfferMode         string
	VirtualDisplayOfferRefresh      string
	VirtualDisplayOfferSkip         string
	VirtualDisplayOfferAsIsSubtitle string
	VirtualDisplayOfferNote         string
	HostAppOfferTitle               string
	HostAppOfferSubtitle            string
	HostAppOfferApp                 string
	HostAppOfferStart               string
	TailscaleRedirectHint           string
	AutoRegistrationBadge           string
	ConnectionBadgeUnknown          string
	ConnectionBadgeUnknownShort     string
	MenuPowerReset                  string
	MenuInfo                        string
	MenuCommunity                   string
	MenuAccount                     string
	MenuBenchmark                   string
	MenuKVMSettings                 string
	MenuClientSettings              string
	// Right click / long press on the Tailscale chip: Tailscale or the
	// user's own Headscale.
	TailscaleServerTitle              string
	TailscaleServerTailscale          string
	TailscaleServerHeadscale          string
	TailscaleServerAddress            string
	TailscaleServerHint               string
	TailscaleServerNeedURL            string
	KVMNetEthernet                    string
	KVMNetWiFi                        string
	KVMEventLog                       string
	KVMTailscaleSignIn                string
	KVMTailscaleKey                   string
	KVMTailscaleLogout                string
	KVMTailscaleOff                   string
	KVMTailscaleWaiting               string
	KVMNetSection                     string
	KVMNetConnected                   string
	KVMNetNoCable                     string
	KVMNetNotConnected                string
	KVMNetConnecting                  string
	KVMNetAddressMode                 string
	KVMNetDHCP                        string
	KVMNetStatic                      string
	KVMNetIP                          string
	KVMNetNetmask                     string
	KVMNetGateway                     string
	KVMNetDNS                         string
	KVMNetApply                       string
	KVMNetApplied                     string
	KVMNetNoEthernet                  string
	KVMNetNoWiFi                      string
	KVMWiFiScan                       string
	KVMWiFiScanning                   string
	KVMWiFiNetwork                    string
	KVMWiFiPassword                   string
	KVMWiFiConnect                    string
	KVMWiFiDisconnect                 string
	KVMWiFiForget                     string
	KVMWiFiNoNetworks                 string
	KVMWiFiPickNetwork                string
	KVMEventsRefresh                  string
	KVMEventsEmpty                    string
	KVMPower                          string
	KVMInfo                           string
	KVMPowerNone                      string
	KVMPowerStock                     string
	KVMUpdates                        string
	KVMUpdateVersion                  string
	KVMUpdateCheck                    string
	KVMUpdateCommit                   string
	KVMUpdateHint                     string
	KVMSDCard                         string
	KVMSDNone                         string
	KVMSDUsage                        string
	KVMSDFormat                       string
	KVMSDFormatConfirm                string
	KVMReboot                         string
	KVMRebootConfirm                  string
	KVMRebooting                      string
	KVMSDFormatBlocked                string
	KVMSDFormatting                   string
	KVMSnapQuiet                      string
	KVMSnapMaxInterval                string
	KVMSave                           string
	MenuHotkeys                       string
	HotkeysTitle                      string
	HotkeyQuit                        string
	HotkeyFullscreen                  string
	HotkeyStats                       string
	HotkeyMouseMode                   string
	HotkeyMouseRelease                string
	HotkeyCursor                      string
	HotkeyPaste                       string
	HotkeyMic                         string
	HotkeyMicToastOn                  string
	HotkeyMicToastOff                 string
	HotkeyDisplays                    string
	HotkeysNote                       string
	HotkeyLeaveFullscreen             string // hotkeys dialog row for F11 / Ctrl+Esc
	HotkeyFKeysMac                    string // hotkeys dialog row (macOS): F keys to the host
	FullscreenExitHint                string // shown over the video on entering fullscreen
	FullscreenExitHintMac             string // the same on macOS (F11 is a media key there)
	FullscreenExitSwipe               string // the same on iOS, which has no Back key
	BenchTitle                        string
	BenchHint                         string
	BenchDuration                     string
	BenchMonitor                      string // label of the benchmark's host monitor pick
	BenchCodec                        string // label of the benchmark's codec pick
	BenchCodecSaved                   string // codec pick entry: keep the saved codec
	BenchFPS                          string // label of the benchmark's frame rate pick
	BenchFPSSaved                     string // frame rate pick entry: keep the saved fps
	BenchResolution                   string // label of the benchmark's resolution pick
	BenchResolutionSaved              string // resolution pick entry: keep the saved resolution
	BenchMonitorPrimary               string // suffix marking the host's primary monitor
	BenchDisplay                      string // label of the benchmark's real/virtual display pick
	BenchDisplayAsIs                  string // display pick entry: the host's monitor as is
	BenchDisplayVirtual               string // display pick entry: the agent's virtual display
	BenchNotInstalled                 string
	BenchNeedOne                      string
	BenchStart                        string
	BenchStepStatus                   string
	BenchStepPrepare                  string
	BenchStepSwitch                   string
	BenchStepStart                    string
	BenchStepVideo                    string
	BenchStepRecord                   string
	BenchStepRestore                  string
	BenchFailed                       string
	BenchResultsTitle                 string
	BenchSavedTo                      string
	BenchSaveResults                  string
	BenchSaveResultsDone              string
	BenchSaveResultsFailed            string
	BenchShareResults                 string
	BenchStalls                       string
	BenchNoStalls                     string
	BenchFooterBusy                   string
	MenuWebsite                       string
	TabLabelControl                   string
	TabLabelDevices                   string
	TabLabelSnapshots                 string
	TabLabelScripts                   string
	AccountTitle                      string
	AccountWaitingGoogle              string
	AccountSignedInAs                 string
	AccountForgotPassphrase           string
	AccountResetIt                    string
	AccountLogOut                     string
	AccountDelete                     string
	AccountDeleteConfirmTitle         string
	AccountDeleteConfirmMsg           string
	AccountDeleting                   string
	AccountDeleteFailed               string
	AccountLicenseManager             string
	AccountLicenseManagerShort        string
	AccountLicenseManagerHint         string
	AccountLoginIntro                 string
	AccountLoginGoogle                string
	AccountConnectionsSync            string
	AccountSyncOn                     string
	AccountSyncOff                    string
	AccountSyncOnDesc                 string
	AccountAutoSyncNew                string
	AccountResetWarn                  string
	AccountNewPassphrase              string
	AccountResetOverwrite             string
	AccountResetting                  string
	AccountResetFailed                string
	AccountCheckingPassphrase         string
	AccountWrongPassphrase            string
	AccountSetPassphraseHint          string
	AccountPassphrasePlaceholder      string
	AccountSetPassphrase              string
	AccountLoginTimeout               string
	AccountSessionExpired             string
	AccountSyncFailed                 string
	AccountLoginExpired               string
	TailscaleSignInGoogle             string
	TailscaleSignOut                  string
	AgentCatalogSubtitle              string
	AgentCatalogFooterHint            string
	AgentFeatLowLatency               string
	AgentFeatClipboard                string
	AgentFeatMultiMonitor             string
	AgentFeatVirtualDisplay           string
	AgentFeatWebClient                string
	AgentFeatPreLogin                 string
	AgentFeatFastConnect              string
	AgentFeat444                      string
	AgentFeatUSB                      string
	AgentFeatWacom                    string
	AgentFeatRecording                string
	AgentFeatCompanyRollout           string
	AgentChipBasic                    string
	AgentChipPro                      string
	VideoCodec                        string
	VideoLowLatencyFmt                string
	VideoHighFidelityFmt              string
	DevicesMountNewISO                string
	DevicesMount                      string
	DevicesEmptyAudio                 string
	UplinkMicrophone                  string
	UplinkMIDIPrefix                  string
	UplinkCameraPrefix                string
	UplinkMicFailed                   string
	UplinkMicAuto                     string
	UplinkMicAccessOff                string
	UplinkMicAccessOffMacOS           string
	UplinkMicAccessOffIOS             string
	UplinkMicAccessOffAndroid         string
	UplinkMicOpenSettings             string
	DevicesEmptyStorage               string
	DevicesEmptyUSB                   string
	DevicesCardUSBPassthrough         string
	DevicesHardwareOnly               string
	DevicesZadigTitle                 string
	DevicesZadigMessage               string
	DevicesZadigDownload              string
	DevicesUSBHelpTitle               string
	DevicesUSBHelpText                string
	DevicesUSBHelpOpenZadig           string
	DevicesEmptyNetwork               string
	DevicesEmptyBackup                string
	DevicesCardNetwork                string
	DevicesCardBackups                string
	SnapshotsTitle                    string
	SnapshotsHeaderSubtitle           string
	SnapshotsHeaderSubtitleMobile     string
	SnapshotsCountFmt                 string
	SnapshotsColDate                  string
	SnapshotsColSize                  string
	SnapshotsMountBackupFlash         string
	SnapshotsStatusAvailable          string
	SnapshotsStatusMounted            string
	ScriptsMCPSubtitle                string
	ScriptsAutomationTitle            string
	ScriptsAutomationSubtitle         string
	ScriptsCountFmt                   string
	ScriptsColSource                  string
	ScriptsNewEMMC                    string
	ScriptsNewSD                      string
	ScriptsNewEMMCMobile              string
	ScriptsNewSDMobile                string
	PCPanelPowerControls              string
	PCPanelPowerHardwareOnly          string
	PCPanelAction                     string
	PCPanelHoldToConfirm              string
	PCPanelDuration                   string
	PCPanelShortHold                  string
	PCPanelLongHold                   string
	PCPanelPowerOff                   string
	ConnectingDevice                  string
	SnapshotsEmpty                    string
	ScriptsEmpty                      string
	ScriptsLocalEndpoint              string
	ScriptsLocalModels                string
	ScriptsDownloadModels             string
	ScriptsDownloadingModels          string
	ScriptsStateIdle                  string
	ScriptsStateStopped               string
	ScriptsStateRunning               string
	QRScanSuccess                     string
	ConnectionColOS                   string
	ConnectionColName                 string
	ConnectionColInfo                 string
	ConnectionColState                string
	ConnectionColNetwork              string
	ConnectionColSync                 string
	ConnectionColRouteBridge          string
	ConnectionColActions              string
	ConnectionSyncLocal               string
	ConnectionSyncCloud               string
	MobileColAction                   string
	ConnectionNameField               string
	ConnectionLANPlaceholder          string
	ConnectionTSPlaceholder           string
	AwaitingConnection                string
	FirmwarePromoTitle                string
	FirmwarePromoSubtitle             string
	FirmwarePromoTrial                string // "Download"
	FirmwarePromoFeatureBIOS          string
	FirmwarePromoFeatureLatency       string
	FirmwarePromoFeatureLatencyMobile string
	FirmwarePromoFeatureScripts       string
	FirmwarePromoFeatureSnapshot      string
	FirmwarePromoFeatureL0            string
	FirmwarePromoSDCardOnly           string
	FirmwarePromoSDCardEMMC           string

	// Video Widget
	VideoNotStarted      string
	StartVideoButton     string
	StopVideoButton      string
	FullscreenButton     string
	StartingVideoCapture string
	WaitingServerStart   string
	VideoActive          string
	StoppingVideoCapture string
	VideoStopped         string
	ErrorNoConnection    string
	ErrorWindowNotInit   string

	// Backup Widget
	BackupFlash              string
	CurrentFlashAndSnapshots string
	CurrentFlash             string
	ReadyToWork              string
	LoadingSnapshots         string
	WaitingConnection        string
	ErrorLoadingSnapshots    string
	LoadedSnapshots          string
	MountingFlash            string
	MountingSnapshot         string
	FlashMounted             string
	SnapshotMounted          string
	ErrorMounting            string
	ErrorNotConnected        string
	ErrorFlashNotFound       string
	FreeDeviceSlotRequired   string // "Free up one device slot to mount a backup/snapshot"
	ErrorLoadingLocalDevices string
	ErrorMountingFlashMsg    string
	ErrorMountingSnapshotMsg string
	ErrorStatusFormat        string

	// Snapshot details dialog
	SnapshotDetailsTitle   string // "Snapshot: %s"
	SnapshotDetailsDate    string // "Date: %s"
	SnapshotDetailsSize    string // "Size: %s"
	SnapshotChangelogTitle string // "Changes (changelog)"
	SnapshotChangelogEmpty string // "No changelog available"
	SnapshotTempFile       string // "temporary file"
	OK                     string // "OK"
	Copy                   string // "Copy"

	// Changelog operations (btrfs)
	ChangelogOpSnapshot string
	ChangelogOpUtimes   string
	ChangelogOpMkfile   string
	ChangelogOpRename   string
	ChangelogOpTruncate string
	ChangelogOpClone    string
	ChangelogOpChown    string
	ChangelogOpChmod    string

	// Disk Widget
	Devices                           string
	AllAvailableDevices               string
	DevicesSectionStorage             string
	DevicesSectionStorageEyebrow      string
	DevicesSectionStorageHint         string
	DevicesSectionBackup              string
	DevicesSectionBackupEyebrow       string
	DevicesSectionBackupHint          string
	DevicesSectionControl             string
	DevicesSectionControlEyebrow      string
	DevicesSectionControlHint         string
	DevicesSectionConnectivity        string
	DevicesSectionConnectivityEyebrow string
	DevicesSectionConnectivityHint    string
	DevicesSectionAudio               string
	DevicesSectionAudioHint           string
	DevicesSectionPassthrough         string
	DevicesSectionPassthroughHint     string
	USBPassthroughProHint             string
	USBPassthroughProtected           string
	USBPassthroughInputMonitoring     string
	USBPassthroughOpenSettingsButton  string
	LocalDrives                       string
	NetworkDrives                     string
	MountButton                       string
	MountButtonCompact                string
	UnmountButton                     string
	UnmountButtonCompact              string
	AddImageButton                    string
	RefreshButton                     string
	LoadingFromCloud                  string
	CloudFilesDetected                string
	AndroidBuffering                  string // "Android is buffering cloud files"
	PreparingToMount                  string // "Preparing to mount"
	MayTake30Seconds                  string
	PleaseWait                        string
	MaxDevicesReached                 string // "Maximum of 5 devices selected"
	UnmountAllConfirm                 string // "Disconnect all mounted devices?"
	UnmountSelectedConfirm            string // "Disconnect selected devices?"
	NoMountedDevices                  string // "No mounted devices to unmount"
	SelectDevicesToMount              string // "Select devices to mount"
	StoppingAllDevices                string // "Stopping all devices..."
	StoppingNBDServers                string // "Stopping NBD servers..."
	AllDevicesUnmounted               string // "All devices disconnected"

	// Status Messages
	StatusConnected    string
	StatusDisconnected string
	StatusConnecting   string
	StatusError        string

	// QR Scanner
	QRCodeScanned           string
	Apply                   string
	Cancel                  string
	ServerAddressLabel      string
	TokenLabel              string
	ScanSuccess             string
	ErrorOpeningFile        string
	ErrorDecodingImage      string
	ErrorProcessingImage    string
	ErrorLaunchingQRScanner string
	ImageNotLoaded          string
	QRCodeNotFound          string
	InvalidQRFormat         string
	HostCannotBeEmpty       string
	QRExampleText           string
	CopyText                string
	TextCopiedToClipboard   string
	TestQRCode              string
	QRCodeForConnection     string
	QRCodeLabel             string
	PointCameraAtQR         string
	QRScanning              string
	ErrorStartingCamera     string
	ErrorSunshineNoWebRTC   string

	// Dialogs
	Yes                          string
	No                           string
	Error                        string
	WiFiInterferenceTitle        string // iOS stream: AWDL burst-arrival hint title
	WiFiInterferenceHint         string // iOS stream: AWDL burst-arrival hint body
	Information                  string
	Confirmation                 string
	TailscaleLogoutConfirm       string
	Done                         string
	Success                      string
	Close                        string
	VideoSettingsApplied         string
	StoragePermissionRequired    string
	StoragePermissionMessage     string
	StoragePermissionSteps       string
	ErrorSelectingFile           string
	UnsupportedFileFormat        string
	FileAlreadyAdded             string
	SelectDiskImage              string
	DeleteImageTitle             string
	DeleteImageConfirm           string
	DeleteImageFromDeviceConfirm string
	UploadImageTitle             string
	UploadImageConfirm           string
	ImageUploadedSuccess         string
	ImageDeletedSuccess          string
	ErrorOpeningFileForUpload    string
	ErrorUploadingImage          string
	ErrorDeletingImage           string
	ConnectViaLink               string
	DeepLinkError                string
	ConnectionLost               string
	SAFFilePicker                string
	SAFInstructions              string
	FileSelected                 string
	NBDImageSelectedGB           string
	NBDAllowLAN                  string
	NBDStarted                   string
	NBDStartedInstructions       string
	NBDStopped                   string
	NBDStoppedSuccess            string
	NBDStatusStopped             string
	NBDStatusRunning             string
	NBDStatusError               string
	NBDInstructions              string
	NBDStartFailed               string
	NBDStopError                 string
	ConnectionTitle              string

	// Auto-update
	UpdateAvailableTitle     string
	UpdateAvailableMessage   string // %s = new version, %s = current version
	UpdateNowButton          string
	UpdateLaterButton        string
	UpdateDownloadingTitle   string
	UpdateDownloadingMessage string // %s = new version
	WhatsNewTitle            string
	WhatsNewSubtitle         string
	WhatsNewGitHub           string
	WhatsNewGotIt            string
	UpdatesLink              string
	UpdatesTitle             string
	UpdatesCurrent           string // %s = running version
	UpdatesChannelStable     string
	UpdatesChannelTest       string
	UpdatesChannelHint       string
	UpdatesChecking          string
	UpdatesUpToDate          string
	UpdatesAvailable         string // %s = new version
	UpdatesCheckFailed       string // %s = error
	UpdatesCheckAgain        string
	UpdatesChannelLabel      string
	UpdatesOlderVersions     string
	UpdatesOlderLoading      string
	UpdatesOlderEmpty        string
	UpdatesInstallVersion    string
	UpdatesCurrentBadge      string

	// Video Settings/Dialogs
	VideoQualitySettings string
	Width                string
	Height               string
	FPS                  string
	FramesPerSecond      string
	Quality              string
	Bitrate              string
	InvalidWidth         string
	InvalidHeight        string
	InvalidFPS           string
	InvalidQuality       string
	InvalidBitrate       string
	WidthRange           string
	HeightRange          string
	FPSRange             string
	QualityRange         string
	BitrateRange         string

	// Video Start Dialog
	VideoParameters             string
	Resolution                  string
	FrameRate                   string
	StreamMode                  string
	StartVideo                  string
	Starting                    string
	SwitchingDevice             string
	ConnectingRTP               string
	VideoLaunchFailed           string
	CancelVideoStart            string
	CaptureDevice               string
	VideoDevicesNotFound        string
	VideoDeviceEmpty            string
	VideoDeviceSelected         string
	VideoDeviceUnavailable      string
	VideoDeviceCurrent          string
	SettingsAction              string
	FullscreenAction            string
	VideoJPEGRTPHint            string
	VideoRawYUYVHint            string
	VideoModeH264Name           string
	VideoModeH264Description    string
	VideoModeH265Name           string
	VideoModeH265Description    string
	VideoModeAV1Name            string
	VideoModeAV1Description     string
	VideoModeJPEGName           string
	VideoModeJPEGDescription    string
	VideoModeRawYUYVName        string
	VideoModeRawYUYVDescription string

	FramesDropped  string
	LowLatencyMode string

	// Language
	Language          string
	LanguageEnglish   string
	LanguageSpanish   string
	LanguageUkrainian string

	// Connection names
	ConnectionNumber         string // "Connection %d"
	BackupFlashName          string // "Backup Flash"
	PromoBenefitsTitle       string
	PromoFeatureBIOS         string
	PromoFeatureSnapshots    string
	PromoFeaturePowerControl string
	PromoFeatureL0Control    string

	// NBD Server (Android)
	NBDServerManagement string // "NBD Server - Management"
	NBDServerForAndroid string // "NBD Server for Android"
	NBDImageNotSelected string // "Image not selected"
	NBDImageSelected    string // "Selected: %s\nSize: %d MB"
	NBDSelectImage      string // "Select image (.iso/.img)"
	NBDStartServer      string // "Start NBD server"
	NBDStopServer       string // "Stop NBD server"
	NBDRefreshStatus    string // "Refresh status"
	NBDListenAddress    string // "Listen address:"

	// Virtual keyboard
	VirtualKeyboard string // "Virtual keyboard"

	// Window size (desktop vs compact widget)
	WindowSizeChip     string
	WindowSizeDesktop  string
	WindowSizeCompact  string
	WindowSizeScale    string
	WindowSizeScaleOff string

	// Device names
	DeviceKeyboard                       string // "Keyboard"
	DeviceTouchPad                       string // "TouchPad" (relative touchpad mode)
	DeviceMouse                          string // "Mouse" (USB pointer device name)
	DeviceTouch                          string // "Touch" (touchscreen mode)
	DeviceAbsolute                       string // "Absolute" (absolute pointing mode)
	DeviceAbsoluteLeft2                  string // "Abs L/2" (absolute, left display of 2)
	DeviceAbsoluteRight2                 string // "Abs R/2" (absolute, right display of 2)
	DeviceVirtualCursor                  string // "Cursor" (virtual cursor mode, Android only)
	DeviceGyroMouse                      string // "GyroMouse" (gyroscope cursor mode, Android only)
	DeviceCapture                        string // "Capture" (desktop-only raw relative mouse capture mode)
	DeviceNetworkCard                    string // "Network Card (RNDIS)"
	DeviceGamepad                        string // "Gamepad"
	DeviceDirectInput                    string // "DirectInput"
	DeviceXInput                         string // "XInput"
	DeviceMapX360                        string // software agent: gamepad mapped to a virtual Xbox 360 pad
	DeviceDualShock4                     string // software agent: gamepad mapped to a virtual DualShock 4 pad
	DeviceDualSense                      string // software agent: gamepad mapped to a virtual DualSense pad
	XInputIncompatibleWithHID            string // error: XInput + keyboard/mouse
	GamepadDisconnectHIDConfirm          string // toast: connecting XInput gamepad will drop keyboard/mouse
	HIDDisconnectGamepadConfirm          string // toast: connecting keyboard/mouse will drop the XInput gamepad
	BackupFlashDisconnectSnapshotConfirm string // toast: mounting backup flash will unmount the snapshot
	ShowMouseCursor                      string // "Show Mouse" (show cursor in captured video)
	ClipboardSyncEnabled                 string // "Shared Clipboard" (toggle clipboard sync with the agent)
	AWDLDisableDuringStreaming           string // "Disable AWDL While Streaming" (macOS footer icon menu toggle)
	AWDLDisableDuringStreamingHint       string // subtitle under the AWDL toggle explaining what it does
	WLANStreamingMode                    string // "Wi-Fi Streaming Mode" (Windows footer icon menu toggle)
	WLANStreamingModeHint                string // subtitle under the Wi-Fi streaming mode toggle
	WiFiTune                             string // Wi-Fi footer menu: one-time admin tune (driver scans / power saving off)
	WiFiTuneHint                         string // subtitle while the tune is still needed
	WiFiTuneDoneHint                     string // subtitle once the tune is in place
	// Android Wi-Fi tips dialog (controller/wifi_tips.go): settings no app can change.
	WiFiTipsMenu                     string
	WiFiTipsTitle                    string
	WiFiTipsSubtitle                 string
	WiFiTipsNowOn                    string
	WiFiTipsNowOff                   string
	WiFiTipScanTitle                 string
	WiFiTipScanWhere                 string
	WiFiTipAdaptiveTitle             string
	WiFiTipAdaptiveWhere             string
	WiFiTipMobileDataTitle           string
	WiFiTipMobileDataWhere           string
	WiFiTipThrottleTitle             string
	WiFiTipThrottleWhere             string
	WiFiTipsAppNote                  string
	WiFiTipsOpen                     string
	WiFiTipsOK                       string
	WiFiTipsDontShow                 string
	AWDLGrantAccess                  string // prominent header button label: grant the one-time AWDL sudoers permission
	UDPBufferGrantAccess             string // header button label (Linux): raise the kernel's UDP receive-buffer cap once
	UDPBufferRunCommand              string // that button's dialog where the app can't raise it itself (snap): the command follows
	SnapConnectDevices               string // header button label (snap): interfaces snapd didn't connect
	SnapConnectRunCommand            string // that button's dialog: the commands follow
	CopyCommand                      string // button copying a terminal command
	ClipboardSend                    string // clipboard menu: push the local clipboard to the host now
	ClipboardReceive                 string // clipboard menu: pull the host clipboard to this device now
	ClipboardAutoSync                string // clipboard menu: automatic two-way sync toggle
	ClipboardNotConnected            string // clipboard menu error: sync channel not connected
	ClipboardEmpty                   string // clipboard menu error: nothing to transfer
	KeyboardInputKeys                string // keyboard input mode: raw keys, host layout decides
	KeyboardInputText                string // keyboard input mode: characters typed with the client layout
	KeyboardInputClipboard           string // keyboard input mode: text pasted through the host clipboard
	RemoteKeyboardLayout             string // hardware KVM: the target's keyboard layout, "%s" = its name
	RemoteKeyboardLayoutAuto         string // hardware KVM: target layout = this computer's
	EnableVSync                      string // "VSync (Vertical Sync)" checkbox title, video parameters dialog
	EnableVSyncHint                  string // description shown under the VSync checkbox
	EnableVSyncBadge                 string // small badge next to the VSync title, e.g. "RECOMMENDED"
	AMDFSR                           string // "Upscale Quality" picker title, video parameters dialog (macOS: bilinear/bicubic/lanczos/AMD FSR 1.0)
	AMDFSRHint                       string // description shown under the upscale quality picker
	AMDFSRBadge                      string // small badge next to the upscale quality title, e.g. "NEW"
	UpscaleBilinear                  string // upscale quality picker option: "Off" -- fast default, no extra GPU cost, bypasses the Metal upscale path entirely (see UPSCALE_MODE_BILINEAR's own comment)
	UpscaleBicubic                   string // upscale quality picker option: smoother than bilinear
	UpscaleLanczos                   string // upscale quality picker option: sharper than bicubic
	UpscaleFSR1                      string // upscale quality picker option: AMD FSR 1.0 (EASU+RCAS), sharpest, macOS only for now
	AIVision                         string // "AI Vision overlay" switch title, AI & Scripts tab (debugging view)
	AIVisionHint                     string // hint under the AI Vision switch
	AIVisionBadge                    string // small badge next to the AI Vision title ("Debug")
	Color444                         string // "4:4:4 Color (RustShine)" checkbox -- always shown, grayed out when it doesn't currently apply. Doesn't say "Pro" itself -- that's Color444Badge's job, right next to it
	Color444Hint                     string // hint under the checkbox when 4:4:4 is available (checked or not)
	Color444UnavailableHint          string // hint when agent reports color_444_available=false (GPU/encoder cannot do HEVC 4:4:4)
	Color444UnavailableMessage       string // info dialog body when tapping the 4:4:4 warning triangle
	Color444DecodeUnavailableHint    string // hint when the host can encode 4:4:4 but this device's decoder can't take it (service.Color444DecodeSupported)
	Color444DecodeUnavailableMessage string // info dialog body for the same case
	Color444RequiresH265Hint         string
	Color444Badge                    string    // badge next to the 4:4:4 title, always shown regardless of codec/availability, e.g. "PRO"
	Hdr                              string    // "HDR Color (RustShine)" checkbox -- mirrors Color444 exactly, independent axis (see rust-shine's docs/COLOR_MODES.md)
	HdrHint                          string    // hint under the checkbox when HDR is available (checked or not)
	HdrUnavailableHint               string    // hint when agent reports hdr_available=false
	HdrUnavailableMessage            string    // info dialog body when tapping the HDR warning triangle
	HdrClientUnsupportedHint         string    // hint when the agent offers HDR but this client can't display it (service.HdrDisplaySupported)
	HdrRequiresH265Hint              string    // hint under the (disabled, unchecked) checkbox when the selected codec isn't H.265
	HdrBadge                         string    // badge next to the HDR title -- empty: HDR is free-tier (unlike 4:4:4's "PRO"), see newVideoDialogBadge's caller
	NetGraph                         string    // "Net Graph" checkbox title, video parameters dialog -- live network/render HUD, pure local overlay like AI Vision
	NetGraphHint                     string    // hint shown under the Net Graph checkbox
	NetGraphBadge                    string    // small badge next to the Net Graph title, e.g. "MAC"
	NetGraphSize                     string    // Connections footer metrics-settings panel: HUD size slider label
	NetGraphBackground               string    // Connections footer metrics-settings panel: HUD wash opacity slider label
	FrameSmoothing                   string    // "Smooth Motion" checkbox title, video parameters dialog -- motion-extrapolated stall concealment, pure local rendering fallback like AI Vision
	FrameSmoothingHint               string    // hint shown under the Smooth Motion checkbox
	FrameSmoothingBadge              string    // small badge next to the Smooth Motion title, e.g. "BETA"
	PlayoutBuffer                    string    // "Jitter Buffer" slider title, video parameters dialog -- moonlight-common-c fork's FramePacer.h; off by default
	PlayoutBufferHint                string    // hint shown under the Jitter Buffer slider
	PlayoutBufferLevelNames          [5]string // the slider's levels, 0 = off .. 4 = smoothest (service.PlayoutBufferLevel)
	PlayoutBufferLowEnd              string    // hint under the slider's left end
	PlayoutBufferSmoothEnd           string    // hint under the slider's right end
	PlayoutBufferBadge               string    // small platform badge next to the Jitter Buffer title
	ScrollSpeed                      string    // two-finger scroll speed slider title, video parameters dialog (touch screens)
	VideoRenderer                    string    // Client settings: video renderer picker title
	DisplayServer                    string    // Client settings: display server picker title (Linux)
	RendererAuto                     string    // renderer / display server picker: automatic choice
	RendererSoftware                 string    // renderer picker: drawn by the UI toolkit on the CPU
	RendererGDI                      string    // renderer picker: Windows GDI
	RendererHintLinux                string    // Client settings: when the Linux choices apply
	PhaseSync                        string    // Client settings: phase lock switch
	PhaseSyncHint                    string    // Client settings: what it does
	SwapWinAlt                       string    // Client settings: Win <-> Alt switch
	SwapWinAltHint                   string    // Client settings: what it does
	KeepAwakeMouse                   string    // Control footer keep-awake menu: mouse switch
	KeepAwakeShift                   string    // Control footer keep-awake menu: Shift switch
	KeepAwakeAfterSeconds            string    // keep-awake idle wait, %d seconds
	KeepAwakeAfterMinutes            string    // keep-awake idle wait, %d minutes
	RendererHintWindows              string    // Client settings: when the Windows choice applies
	RendererHintMac                  string    // Client settings: when the macOS choice applies
	Fec                              string    // FEC slider caption in the bitrate card (agent POST /api/video/fec)
	FecAuto                          string    // the FEC slider's auto position
	VideoSource                      string    // "Video source" picker caption, video parameters dialog (agent POST /api/video/source)
	VideoSourceWholeFrame            string    // video source: the capture card's whole frame
	VideoSourceCustom                string    // video source: a resolution typed in
	VideoSourceAuto                  string    // video source: the agent finds the screen in the frame
	VideoSourceAutoDetail            string    // video source picker: what Auto does
	VideoSourceWholeFrameDetail      string    // video source picker: what the whole frame is
	VideoSourceWidth                 string    // custom source resolution: width field placeholder
	VideoSourceHeight                string    // custom source resolution: height field placeholder
	VideoSourceRect                  string    // custom source: optional exact area field placeholder
	VideoSourceHint                  string    // hint under the video source picker
	HostVirtualDisplay               string    // "Virtual display" checkbox title, video parameters dialog -- only against a plain Apollo/Vibepollo host
	HostVirtualDisplayHint           string    // hint shown under the host Virtual display checkbox
	OtherSettings                    string    // labeled divider above the video-parameters toggle list, same style as OrEnterManually
	MuteAudio                        string    // "Mute Audio"
	UnmuteAudio                      string    // "Unmute Audio"
	DeviceAudio                      string    // "Audio"
	DeviceUSBAudio                   string    // "USB Audio Codec"
	AudioDeviceUAC1                  string    // "UAC1"
	AudioDeviceUAC2                  string    // "UAC2"
	DriveModeDisk                    string    // "USB Stick"
	DriveModeCDROM                   string    // "CD-ROM"

	// Deep link handler
	DeepLinkServerAddress string // "Server address:"
	DeepLinkToken         string // "Master Key:"

	// Guest access (sharing a computer with other people)
	ShareTitle            string
	ShareHint             string
	ShareEmailLabel       string
	ShareEmailPlaceholder string
	ShareRoleLabel        string
	ShareRoleViewer       string
	ShareRoleOperator     string
	ShareRoleTechnician   string
	ShareRoleVFX          string
	ShareRightsLabel      string
	ShareRightsGroups     [4]string
	ShareRights           [16]string
	ShareExpiryLabel      string
	ShareExpiry1h         string
	ShareExpiry1d         string
	ShareExpiry7d         string
	ShareExpiry30d        string
	ShareExpiryNever      string
	ShareAskConsent       string
	ShareAskConsentDesc   string
	ShareInvite           string
	ShareClose            string
	ShareGuestsLabel      string
	ShareNoGuests         string
	ShareRevoke           string
	ShareDisconnect       string
	ShareAllow            string
	ShareDeny             string
	ShareStatusInvited    string
	ShareStatusActive     string
	ShareStatusWaiting    string
	ShareStatusIdle       string
	ShareStatusEnded      string
	ShareInvitedOK        string
	ShareSending          string
	ShareInvitedNoMail    string
	ShareErrFree          string
	// Guest allowance (local keys and e-mail invitations share it) and how
	// each guest gets in.
	ShareBudgetFree       string // "%d of %d"
	ShareBudgetFull       string // "%d of %d"
	ShareBudgetPro        string // "%d"
	ShareProHint          string
	ShareGetPro           string
	ShareAccessHeadscale  string
	ShareAccessTailscale  string
	ShareAccessLocal      string
	ShareErrCloud         string
	ShareErrRate          string
	ShareErrNetwork       string
	ShareErrUnsupported   string
	ShareErrEmail         string
	ShareLoading          string
	ShareBadgeTip         string
	DeepLinkConnectPrompt string // "Do you want to connect to this server?\n\nChoose action:"
	DeepLinkConnect       string // "Connect"
	DeepLinkSave          string // "Save"

	// Error messages
	ErrorMessage               string // "Error: %v"
	ErrorNotConnectedShort     string // "Error: not connected to USBridge"
	ErrorVideoStart            string // "Error starting video: %v"
	ErrorVideoInfo             string // "Error getting video information"
	VideoWaitingConnection     string // "Waiting for connection..."
	VideoTakenOver             string // the stream was opened elsewhere
	VideoInfoReceived          string // "Video information received"
	VideoInfoUnavailable       string // "Video information unavailable"
	VirtualKeyboardClickToType string // "click to type"
	UnitPx                     string // "px"
	UnitPercent                string // "%"
	UnitKbps                   string // "kbps"
	UnitMbps                   string // "Mbps"
	DeviceRowTemplateName      string // placeholder for device list row
	DeviceRowTemplateStatus    string // placeholder for device list row
	FullscreenWindowTitle      string // "USBridge - Fullscreen"
	SnapshotRowTemplateSize    string // placeholder for snapshot list row
	SnapshotRowTemplateDate    string // placeholder for snapshot list row

	// Time formats
	TimeFormat     string
	DateFormat     string
	DateTimeFormat string

	// PC Panel (Power/Reset buttons, LED indicators)
	PCPanelPowerTitle            string // "Power"
	PCPanelPowerConfirm          string // "Press Power button?"
	PCPanelActionConfirm         string // "Confirm action?"
	PCPanelPowerExecuteConfirm   string // "Execute Power Off?"
	PCPanelPowerHoldTime         string // "Hold time (seconds):"
	PCPanelPowerShortPress       string // "Short press"
	PCPanelPowerLongPress        string // "Long press (%d s)"
	PCPanelResetTitle            string // "Reset"
	PCPanelResetConfirm          string // "Press Reset button?"
	PCPanelResetExecuteConfirm   string // "Execute Reset?"
	PCPanelPowerLED              string // "Power LED"
	PCPanelHDDLED                string // "HDD LED"
	PCPanelLongPressNotSupported string // "Long press: will be supported in future"

	// Moonlight manual pairing (shown when the host has no usbridge auto-pair
	// endpoint -- a stock Sunshine or real NVIDIA GameStream host)
	PairingPINTitle   string // "Pairing Required"
	PairingPINMessage string // "Enter this PIN on your host's pairing page:"
	PairingPINWaiting string // "Waiting for the host to accept it..."

	// USB endpoint budget of a KVM's gadget (view.DeviceDashboardEndpointMeter).
	DevicesUSBEndpoints            string
	DevicesUSBEndpointsFree        string // "%d IN · %d OUT free"
	DevicesUSBEndpointsFull        string
	DevicesUSBEndpointsHelp        string
	DevicesUSBEndpointsNoRoomTitle string
	DevicesUSBEndpointsNoRoom      string // device, needs, free, in-use list
	DevicesUSBEndpointKinds        map[string]string
	DevicesUSBEndpointsChipTip     string // cost, budget IN, budget OUT, free
	DevicesUSBEndpointsChipNoRoom  string // cost, free, in-use list
	DevicesUSBEndpointsChipShared  string

	// Device profiles / presets (Full, High Emulate anti-cheat friendly modes).
	DevicesProfileTitle                   string
	DevicesProfileFull                    string
	DevicesProfileHighEmulate             string
	DevicesProfileFullDesc                string
	DevicesProfileHighEmulateKBM          string
	DevicesProfileHighEmulateKBMDesc      string
	DevicesProfileHighEmulateTablet       string
	DevicesProfileHighEmulateTabletDesc   string
	DevicesProfileHighEmulateKBMAudio     string
	DevicesProfileHighEmulateKBMAudioDesc string
	DevicesProfileAvailable               string
	DevicesProfileWarnNoAudio             string
	DevicesProfileWarnAudio               string
	DevicesProfileLinuxTabletHint         string
	DevicesProfileMacOSAccessoryHint      string
	DevicesProfileUSBIdentityLabel        string
	DevicesProfileEDIDLabel               string
	DevicesProfileLockedBadge             string
	DevicesProfileLockedHint              string

	// Game controls overlay (controller/touch_overlay*.go).
	TouchOverlayTitle         string
	TouchOverlayShow          string
	TouchOverlayEdit          string
	TouchOverlayCopyCode      string
	TouchOverlayImport        string
	TouchOverlayDelete        string
	TouchOverlayImported      string
	TouchOverlayImportFailed  string
	TouchOverlayCodeCopied    string
	TouchOverlayAddButton     string
	TouchOverlayAddStick      string
	TouchOverlayAddLook       string
	TouchOverlayAddPad        string
	TouchOverlayFreeArea      string
	TouchOverlayFreePointer   string
	TouchOverlayFreeRMBDrag   string
	TouchOverlayFreeMouseLook string
	TouchOverlayFreeNone      string
	TouchOverlayOpacity       string
	TouchOverlaySize          string
	TouchOverlayKey           string
	TouchOverlayChangeKey     string
	TouchOverlayMode          string
	TouchOverlayModeHold      string
	TouchOverlayModeTap       string
	TouchOverlayModeToggle    string
	TouchOverlayModeTurbo     string
	TouchOverlayTurboRate     string
	TouchOverlayLock2Tap      string
	TouchOverlayLook          string
	TouchOverlayLabel         string
	TouchOverlayKeys          string
	TouchOverlayDiagonals     string
	TouchOverlayFloating      string
	TouchOverlaySprint        string
	TouchOverlaySensitivity   string
	TouchOverlayHoldWhileDrag string
	TouchOverlayStick         string
	TouchOverlayPadButton     string
	TouchOverlayRemove        string
	TouchOverlayName          string
	TouchOverlayNone          string
	TouchOverlayPickKey       string
	TouchOverlayEditorHint    string
	TouchOverlaySave          string
	TouchOverlayKBM           string
	TouchOverlayPad           string
}

// EN returns English localization
func EN() *LocalizedStrings {
	return &LocalizedStrings{
		// Main Window
		AppTitle:                "USBridge Client",
		ServerAddress:           "Server Address",
		Token:                   "Master Key",
		ConnectButton:           "Connect",
		DisconnectButton:        "Disconnect",
		DisconnectAllButton:     "Disconnect All",
		VideoStreamActiveButton: "Open Control",
		TabDevices:              "💽 Device",
		TabControl:              "📺 Control",
		TabSnapshots:            "💾 Snapshots",
		TabScripts:              "AI & Scripts",

		// Connection Manager
		ConnectionManager:                 "🔌 Connection Manager",
		SavedConnections:                  "Connections",
		ConnectionManagement:              "💾 Connection Management",
		AddressAndTokenHint:               "💡 Address and Master Key are entered in the bar above",
		ConnectionHeroEyebrow:             "USBRIDGE ACCESS",
		ConnectionPanelHint:               "Launch a saved profile or create a new one.",
		ConnectionNameLabel:               "Name for saving:",
		ConnectionNamePlaceholder:         "Connection name (e.g.: My PC)",
		SaveButton:                        "💾 Save",
		DeleteButton:                      "Delete",
		EditButton:                        "✏️",
		QRScannerButton:                   "📷 QR",
		EditConnectionTitle:               "Edit connection",
		AddConnectionTitle:                "Add connection",
		AddNewDeviceTitle:                 "Add a new device",
		NoSavedConnections:                "No saved connections yet",
		NoSavedConnectionsHint:            "Use QR or add a connection below to get started.",
		OnboardingStepConnect:             "Plug usb-c into target host for power and hid. Connect video path from target hdmi to capture dongle.",
		OnboardingStepIP:                  "Navigate to settings -> internet to connect your network.",
		OnboardingStepScan:                "Navigate to the Master Key section and scan the QR code. You can also enter the IP and Master Key manually.",
		DeleteConnectionTitle:             "Delete connection",
		DeleteConnectionConfirm:           "Are you sure you want to delete connection \"%s\"?",
		TailscaleRegisterLabel:            "Register in Tailscale",
		ConnectingToConnection:            "Connecting to \"%s\"…",
		ConnectionsHeaderSubtitle:         "Your remote desktop and hardware control sessions.",
		ConnectionsHeaderSubtitleMobile:   "Your remote desktop and hardware control sessions.",
		ViewModeGrid:                      "Grid",
		ViewModeList:                      "List",
		AddNewConnectTitle:                "Add New Connect",
		AddConnectHintLine1:               "Scan a QR code or paste a link",
		AddConnectHintLine2:               "to add a hardware or software agent",
		ScanQR:                            "Scan QR",
		ScanQRShort:                       "QR",
		PasteLink:                         "Paste Link",
		AddOverUSB:                        "Over USB",
		AddOverUSBSearching:               "Looking for the KVM over USB...",
		AddOverUSBDone:                    "Got it from the KVM over USB",
		AddressViaEthernet:                "Ethernet",
		AddressViaUSB:                     "USB cable",
		AddressOtherChoices:               "Other addresses",
		AddOverUSBNotFound:                "No KVM found over USB.\n\nConnect the KVM's USB cable to this computer and wait a few seconds after it powers on: a new network adapter appears (no driver needed on Windows 10/11, macOS or Linux).\n\nA KVM that's already set up doesn't offer this any more: connect to it over the network, or reset it to factory settings.",
		AddOverUSBClaimed:                 "this KVM was already set up and its master key handed out. If that wasn't you, reset the KVM to factory settings.",
		AddOverUSBWindowClosed:            "The KVM hands out its key only during the first 30 minutes after it powers on. Power it off and on again, then try once more.",
		AddOverUSBBrowserHTTP:             "In the browser, Over USB works in the client the KVM itself serves over its USB cable.\n\nOn the computer the KVM is plugged into, open http://10.55.0.1:8080/ (plain http, not https) and try again there.",
		AddOverUSBForbidden:               "The KVM refused the request: it hands its key only to this computer over the USB cable, and only to the app or to the client page the KVM itself serves.\n\nOpen the web client from the KVM (http://10.55.0.1:8080/ or http://<KVM address>:8080/) or use the desktop app on the computer the KVM's USB cable is plugged into.",
		ManualEntry:                       "Manual",
		OrEnterManually:                   "OR ENTER MANUALLY",
		AddConnectionSubtitle:             "Pair a hardware or software agent using its IP address and master key.",
		AddVirtualDisplayTitle:            "Add virtual display",
		AddVirtualDisplaySubtitle:         "Pick a preset or enter a custom resolution for the video pipe.",
		DeleteVirtualDisplayConfirm:       "Remove this virtual display?",
		VirtualDisplayPrimary:             "Make it the main display",
		VirtualDisplayPrimaryHint:         "The taskbar and new windows open on it. Turn it off any time with the display's Main switch.",
		VirtualDisplayPrimaryToggle:       "Main",
		VirtualDisplayPrimaryFailed:       "Couldn't switch the main display: %v",
		MonitorPowerToggle:                "On",
		MonitorPowerFailed:                "Couldn't switch the monitor: %v",
		MonitorPowerLastDisplay:           "This is the remote computer's only active screen -- switch another one on first.",
		VirtualDisplayExclusive:           "Turn the other monitors off",
		VirtualDisplayExclusiveHint:       "While a 60 Hz monitor stays on, Windows keeps the whole desktop at 60 Hz. They come back on when the virtual display goes away.",
		VirtualDisplayOfferTitle:          "Virtual display for %d FPS",
		VirtualDisplayOfferSubtitle:       "On Windows a physical monitor caps capture at its own refresh rate. A virtual display at %[2]dx%[3]d@%[1]d streams the full %[1]d FPS.",
		VirtualDisplayOfferCreate:         "Virtual",
		VirtualDisplayOfferMode:           "Mode",
		VirtualDisplayOfferRefresh:        "Refresh",
		VirtualDisplayOfferSkip:           "Stream as is",
		VirtualDisplayOfferAsIsSubtitle:   "Streams the host's screen as is. A virtual display at %[2]dx%[3]d@%[1]d can be made for the session instead.",
		VirtualDisplayOfferNote:           "A virtual display mostly matters for the Sunshine-based forks (Sunshine, Vibepollo), where a physical monitor caps the refresh rate. USBridge Streamer captures the real monitors at full speed, so most likely you don't need one there.",
		HostAppOfferTitle:                 "Start streaming",
		HostAppOfferSubtitle:              "The host has several apps. Pick the one to stream.",
		HostAppOfferApp:                   "App",
		HostAppOfferStart:                 "Start",
		TailscaleRedirectHint:             "After connection, the redirect will open on the web.",
		AutoRegistrationBadge:             "AUTO-REGISTRATION",
		ConnectionBadgeUnknown:            "Unknown",
		ConnectionBadgeUnknownShort:       "Unk",
		MenuPowerReset:                    "Power Reset",
		MenuInfo:                          "Info",
		MenuCommunity:                     "Community",
		MenuAccount:                       "Account",
		MenuBenchmark:                     "Run benchmark",
		MenuKVMSettings:                   "KVM settings",
		MenuClientSettings:                "Client settings",
		TailscaleServerTitle:              "Tailscale server",
		TailscaleServerTailscale:          "Tailscale",
		TailscaleServerHeadscale:          "My own Headscale",
		TailscaleServerAddress:            "Server address",
		TailscaleServerHint:               "Each server keeps its own sign-in: after switching, sign in once; switching back resumes the old login. Agents on your Headscale serve HTTPS with a self-signed certificate on their IP addresses.",
		TailscaleServerNeedURL:            "Enter your Headscale's address.",
		KVMNetEthernet:                    "Ethernet",
		KVMNetWiFi:                        "Wi-Fi",
		KVMEventLog:                       "Event log",
		KVMTailscaleSignIn:                "Sign in",
		KVMTailscaleKey:                   "Auth key (optional)",
		KVMTailscaleLogout:                "Log out",
		KVMTailscaleOff:                   "Not signed in",
		KVMTailscaleWaiting:               "Finish signing in in the browser",
		KVMNetSection:                     "Section",
		KVMNetConnected:                   "Connected",
		KVMNetNoCable:                     "No cable",
		KVMNetNotConnected:                "Not connected",
		KVMNetConnecting:                  "Connecting...",
		KVMNetAddressMode:                 "Address",
		KVMNetDHCP:                        "Automatic (DHCP)",
		KVMNetStatic:                      "Static",
		KVMNetIP:                          "IP address",
		KVMNetNetmask:                     "Netmask",
		KVMNetGateway:                     "Gateway",
		KVMNetDNS:                         "DNS",
		KVMNetApply:                       "Apply",
		KVMNetApplied:                     "Saved and applied. If the KVM's address changed, reconnect to it at the new one.",
		KVMNetNoEthernet:                  "This board has no Ethernet port.",
		KVMNetNoWiFi:                      "This board has no Wi-Fi.",
		KVMWiFiScan:                       "Scan",
		KVMWiFiScanning:                   "Scanning...",
		KVMWiFiNetwork:                    "Network",
		KVMWiFiPassword:                   "Password",
		KVMWiFiConnect:                    "Connect",
		KVMWiFiDisconnect:                 "Disconnect",
		KVMWiFiForget:                     "Forget",
		KVMWiFiNoNetworks:                 "No networks found",
		KVMWiFiPickNetwork:                "Scan and pick a network first",
		KVMEventsRefresh:                  "Refresh",
		KVMPower:                          "Power & performance",
		KVMInfo:                           "Info",
		KVMPowerNone:                      "This board has no power settings.",
		KVMPowerStock:                     "stock",
		KVMUpdates:                        "Updates",
		KVMUpdateVersion:                  "Installed",
		KVMUpdateCheck:                    "Check for updates",
		KVMUpdateCommit:                   "Commit update",
		KVMUpdateHint:                     "The KVM downloads and installs an update it finds, then restarts into it (A/B, with rollback).",
		KVMSDCard:                         "SD card",
		KVMSDNone:                         "No SD card in the slot",
		KVMSDUsage:                        "Used %s of %s (%s)",
		KVMSDFormat:                       "Format SD card",
		KVMSDFormatConfirm:                "Erase everything on the SD card and prepare it as backup storage (btrfs with snapshots)?",
		KVMReboot:                         "Reboot KVM",
		KVMRebootConfirm:                  "Reboot the KVM? Video, keyboard, mouse and drives are gone for about a minute. The target PC keeps running.",
		KVMRebooting:                      "Rebooting… reconnect in about a minute.",
		KVMSDFormatBlocked:                "Formatting isn't allowed: %s",
		KVMSDFormatting:                   "Formatting: %s",
		KVMSnapQuiet:                      "Snapshot after this many seconds without writes",
		KVMSnapMaxInterval:                "Snapshot at least every N minutes while writing",
		KVMSave:                           "Save",
		KVMEventsEmpty:                    "No events yet",
		MenuHotkeys:                       "Hotkeys",
		HotkeysTitle:                      "Ctrl+Alt+Shift + key",
		HotkeyQuit:                        "Stop the stream",
		HotkeyFullscreen:                  "Toggle fullscreen",
		HotkeyStats:                       "Show / hide the Net Graph statistics",
		HotkeyMouseMode:                   "Switch mouse mode (absolute / capture)",
		HotkeyMouseRelease:                "Release Capture mode back to absolute (only does anything while captured)",
		HotkeyCursor:                      "Show / hide the host's mouse cursor",
		HotkeyPaste:                       "Type the clipboard text into the host",
		HotkeyMic:                         "Toggle microphone → remote PC",
		HotkeyMicToastOn:                  "Microphone → remote PC: ON",
		HotkeyMicToastOff:                 "Microphone → remote PC: OFF",
		HotkeyDisplays:                    "Switch the host monitor (Sunshine)",
		HotkeysNote:                       "Keys are matched by position, so they work in any keyboard layout.",
		HotkeyLeaveFullscreen:             "Leave fullscreen (Esc alone goes to the host)",
		HotkeyFKeysMac:                    "F1 … F12 to the host",
		FullscreenExitHint:                "Ctrl+Alt+Shift+X, F11 or Ctrl+Esc: leave fullscreen",
		FullscreenExitSwipe:               "Swipe in from the left edge to leave fullscreen",
		FullscreenExitHintMac:             "Ctrl+Option+Shift+X or Ctrl+Esc: leave fullscreen",
		BenchTitle:                        "Streamer benchmark",
		BenchHint:                         "Each selected streamer is switched on the host, started from scratch and shown the same fast-moving video with the Net Graph on. Startup is timed separately; the video starts only once the stream is up.",
		BenchDuration:                     "Measure each streamer for",
		BenchMonitor:                      "Host monitor (capture + test video)",
		BenchCodec:                        "Codec",
		BenchCodecSaved:                   "As in video settings",
		BenchFPS:                          "Frame rate",
		BenchFPSSaved:                     "As in video settings",
		BenchResolution:                   "Resolution",
		BenchResolutionSaved:              "As in video settings",
		BenchMonitorPrimary:               "primary",
		BenchDisplay:                      "Display",
		BenchDisplayAsIs:                  "As is (real monitor)",
		BenchDisplayVirtual:               "Virtual display",
		BenchNotInstalled:                 "not installed on the host",
		BenchNeedOne:                      "Select at least one streamer.",
		BenchStart:                        "Start",
		BenchStepStatus:                   "Asking the host…",
		BenchStepPrepare:                  "Preparing the test video on the host…",
		BenchStepSwitch:                   "%s: switching the host streamer…",
		BenchStepStart:                    "%s: starting the stream…",
		BenchStepVideo:                    "%s: starting the test video…",
		BenchStepRecord:                   "%s: measuring, %d s left",
		BenchStepRestore:                  "Restoring the previous streamer…",
		BenchFailed:                       "Benchmark failed",
		BenchResultsTitle:                 "Benchmark results",
		BenchSavedTo:                      "Saved to %s",
		BenchSaveResults:                  "Download results…",
		BenchSaveResultsDone:              "Results saved to %s",
		BenchSaveResultsFailed:            "Couldn't save results: %v",
		BenchShareResults:                 "Share results…",
		BenchStalls:                       "Every stall",
		BenchNoStalls:                     "no stalls",
		BenchFooterBusy:                   "measuring streamers",
		MenuWebsite:                       "Website",
		TabLabelControl:                   "Control",
		TabLabelDevices:                   "Devices",
		TabLabelSnapshots:                 "Snapshots",
		TabLabelScripts:                   "AI & Scripts",
		AccountTitle:                      "Account",
		AccountWaitingGoogle:              "Waiting for Google login to complete in your browser...",
		AccountSignedInAs:                 "Signed in as",
		AccountForgotPassphrase:           "Forgot passphrase? ",
		AccountResetIt:                    "Reset it",
		AccountLogOut:                     "Log out",
		AccountDelete:                     "Delete account",
		AccountDeleteConfirmTitle:         "Delete Account?",
		AccountDeleteConfirmMsg:           "Permanently delete your account, synced connections, and cloud profile data? This action cannot be undone.",
		AccountDeleting:                   "Deleting...",
		AccountDeleteFailed:               "Failed to delete account: %v",
		AccountLicenseManager:             "License Manager",
		AccountLicenseManagerShort:        "License",
		AccountLicenseManagerHint:         "Rebind a license or check payment dates.",
		AccountLoginIntro:                 "Log in to sync your saved connections across devices.",
		AccountLoginGoogle:                "Log in with Google",
		AccountConnectionsSync:            "Connections sync",
		AccountSyncOn:                     "on",
		AccountSyncOff:                    "off",
		AccountSyncOnDesc:                 "End-to-end encrypted sync of your saved connections across devices.",
		AccountAutoSyncNew:                "Sync new connections to the cloud automatically",
		AccountResetWarn:                  "Resetting starts fresh: this device's own saved connections will overwrite whatever is currently synced on this account under the old passphrase -- that old synced data becomes permanently unreadable the moment you do this. Enter a new passphrase:",
		AccountNewPassphrase:              "New sync passphrase",
		AccountResetOverwrite:             "Reset & overwrite",
		AccountResetting:                  "Resetting...",
		AccountResetFailed:                "Reset failed: %v",
		AccountCheckingPassphrase:         "Checking passphrase...",
		AccountWrongPassphrase:            "Wrong passphrase: it does not decrypt this account's synced connections.",
		AccountSetPassphraseHint:          "Set a sync passphrase to sync your saved connections across devices (never sent to our servers):",
		AccountPassphrasePlaceholder:      "Sync passphrase",
		AccountSetPassphrase:              "Set passphrase",
		AccountLoginTimeout:               "Didn't detect a completed login yet — try \"Log in\" again.",
		AccountSessionExpired:             "Session expired — connections are not syncing. Log out and log in again.",
		AccountSyncFailed:                 "Connections sync failed, will retry: %s",
		AccountLoginExpired:               "Login link expired — click \"Log in\" again.",
		TailscaleSignInGoogle:             "Sign In With Google",
		TailscaleSignOut:                  "Sign Out",
		AgentCatalogSubtitle:              "Install the host service on the machine you want to control.",
		AgentCatalogFooterHint:            "The Agent is installed on the target machine, not this client.",
		AgentFeatLowLatency:               "Ultra-low latency streaming",
		AgentFeatClipboard:                "Shared clipboard",
		AgentFeatMultiMonitor:             "Multi-monitor support",
		AgentFeatVirtualDisplay:           "Virtual display",
		AgentFeatWebClient:                "Browser web client",
		AgentFeatPreLogin:                 "Windows pre-login access",
		AgentFeatFastConnect:              "Fast connect",
		AgentFeat444:                      "4:4:4 color fidelity",
		AgentFeatUSB:                      "USB device emulation",
		AgentFeatWacom:                    "Wacom tablet support",
		AgentFeatRecording:                "Session recording and audit logs",
		AgentFeatCompanyRollout:           "Built for company-wide rollout",
		AgentChipBasic:                    "+ Basic",
		AgentChipPro:                      "+ Pro",
		VideoCodec:                        "Codec",
		VideoLowLatencyFmt:                "Low Latency (%.1f %s)",
		VideoHighFidelityFmt:              "High Fidelity (%.1f %s)",
		DevicesMountNewISO:                "Mount New ISO",
		DevicesMount:                      "Mount",
		DevicesEmptyAudio:                 "No audio devices",
		UplinkMicrophone:                  "Microphone → remote PC",
		UplinkMIDIPrefix:                  "MIDI → remote PC: ",
		UplinkCameraPrefix:                "Camera → remote PC: ",
		UplinkMicFailed:                   "The microphone could not be opened: %s",
		UplinkMicAuto:                     "Auto",
		UplinkMicAccessOff:                "Windows does not let apps use the microphone. Turn on Microphone access (and \"Let desktop apps access your microphone\") in Settings → Privacy & security → Microphone, then switch the microphone on again.",
		UplinkMicAccessOffMacOS:           "macOS does not let USBridge use the microphone. Turn USBridge on in System Settings → Privacy & Security → Microphone, then switch the microphone on again.",
		UplinkMicAccessOffIOS:             "USBridge is not allowed to use the microphone. Turn on Microphone in this app's page in Settings, then switch the microphone on again.",
		UplinkMicAccessOffAndroid:         "USBridge is not allowed to use the microphone. Allow Microphone in App info → Permissions, then switch the microphone on again.",
		UplinkMicOpenSettings:             "Open Settings",
		DevicesEmptyStorage:               "No storage or ISO media",
		DevicesEmptyUSB:                   "No USB devices",
		DevicesCardUSBPassthrough:         "USB-Passthrough",
		DevicesHardwareOnly:               "Hardware only",
		DevicesZadigTitle:                 "Can't find your device?",
		DevicesZadigMessage:               "If the USB device does not appear in this list, install Zadig and bind the WinUSB driver to it. After you replug the device, it will show up here.",
		DevicesZadigDownload:              "Download Zadig",
		DevicesUSBHelpTitle:               "USB-Passthrough on Windows",
		DevicesUSBHelpText:                "Keyboards, mice, pens and other HID devices, as well as Xbox gamepads, are passed through with no extra setup.\n\nTo pass any other device through raw (storage, adapters, custom hardware), Windows must use the WinUSB driver for it. Replace the device's driver with WinUSB using Zadig: open Options → List All Devices first (Zadig hides devices that already have a driver by default, so most raw-USB candidates won't show up otherwise), then select the device, choose WinUSB as the target driver and click Replace Driver. If the device was a HID device, it will disappear from the HID list once WinUSB is bound and show up as a raw USB device instead — that's expected, but it also means Windows itself can no longer use it normally until you switch the driver back.\n\nReinstall the original driver in Device Manager to return the device to normal use.",
		DevicesUSBHelpOpenZadig:           "Open Zadig website",
		DevicesEmptyNetwork:               "No network bridge devices",
		DevicesEmptyBackup:                "No backup devices",
		DevicesCardNetwork:                "Network",
		DevicesCardBackups:                "Backups",
		SnapshotsTitle:                    "Snapshots",
		SnapshotsHeaderSubtitle:           "Immutable restore points of your data. Mount one without changing the original.",
		SnapshotsHeaderSubtitleMobile:     "Restore points. Mount without changing the original.",
		SnapshotsCountFmt:                 "%d Snapshots",
		SnapshotsColDate:                  "DATE",
		SnapshotsColSize:                  "SIZE",
		SnapshotsMountBackupFlash:         "Mount backup flash",
		SnapshotsStatusAvailable:          "Available",
		SnapshotsStatusMounted:            "Mounted",
		ScriptsMCPSubtitle:                "Local signed MCP endpoint.",
		ScriptsAutomationTitle:            "Automation Scripts",
		ScriptsAutomationSubtitle:         "Starlark jobs on the device.",
		ScriptsCountFmt:                   "%d Scripts",
		ScriptsColSource:                  "SOURCE",
		ScriptsNewEMMC:                    "New (eMMC)",
		ScriptsNewSD:                      "New (SD Card)",
		ScriptsNewEMMCMobile:              "eMMC",
		ScriptsNewSDMobile:                "SD",
		PCPanelPowerControls:              "Power controls",
		PCPanelPowerHardwareOnly:          "Power controls are available on USBridge hardware only.",
		PCPanelAction:                     "Action",
		PCPanelHoldToConfirm:              "Hold to Confirm",
		PCPanelDuration:                   "Duration",
		PCPanelShortHold:                  "Short (0s)",
		PCPanelLongHold:                   "Long (10s)",
		PCPanelPowerOff:                   "Power Off",
		ConnectingDevice:                  "connecting device",
		SnapshotsEmpty:                    "No snapshots yet",
		ScriptsEmpty:                      "No scripts yet",
		ScriptsLocalEndpoint:              "Local endpoint",
		ScriptsLocalModels:                "Local models",
		ScriptsDownloadModels:             "Download models (~88 MB)",
		ScriptsDownloadingModels:          "Downloading models…",
		ScriptsStateIdle:                  "Idle",
		ScriptsStateStopped:               "Stopped",
		ScriptsStateRunning:               "Running",
		QRScanSuccess:                     "QR code successfully scanned",
		ConnectionColOS:                   "OS",
		ConnectionColName:                 "NAME",
		ConnectionColInfo:                 "INFO",
		ConnectionColState:                "STATE",
		ConnectionColNetwork:              "NETWORK",
		ConnectionColSync:                 "SYNC",
		ConnectionColRouteBridge:          "ROUTE BRIDGE",
		ConnectionColActions:              "ACTIONS",
		ConnectionSyncLocal:               "Local",
		ConnectionSyncCloud:               "Cloud",
		MobileColAction:                   "ACTION",
		ConnectionNameField:               "Name",
		ConnectionLANPlaceholder:          "LAN address",
		ConnectionTSPlaceholder:           "Tailscale address",
		AwaitingConnection:                "Awaiting connection...",
		FirmwarePromoTitle:                "USBridge Firmware",
		FirmwarePromoSubtitle:             "Turn your board into a hardware KVM",
		FirmwarePromoTrial:                "Download",
		FirmwarePromoFeatureBIOS:          "BIOS-in-terminal (OCR)",
		FirmwarePromoFeatureLatency:       "Ultra-low latency video",
		FirmwarePromoFeatureLatencyMobile: "Ultra-low latency video",
		FirmwarePromoFeatureScripts:       "Automation scripts",
		FirmwarePromoFeatureSnapshot:      "Immutable snapshot",
		FirmwarePromoFeatureL0:            "0-layer host access",
		FirmwarePromoSDCardOnly:           "SD Card only",
		FirmwarePromoSDCardEMMC:           "SD Card / eMMC",

		// Video Widget
		VideoNotStarted:      "Video not started",
		StartVideoButton:     "▶️",
		StopVideoButton:      "⏹️",
		FullscreenButton:     "🔍",
		StartingVideoCapture: "Starting video capture...",
		WaitingServerStart:   "Waiting for server to start...",
		VideoActive:          "✅ Video capture active",
		StoppingVideoCapture: "Stopping video capture...",
		VideoStopped:         "🛑 Video capture stopped",
		ErrorNoConnection:    "Error: not connected to USBridge",
		ErrorWindowNotInit:   "Error: window not initialized",

		// Backup Widget
		BackupFlash:              "💾 Backup Flash",
		CurrentFlashAndSnapshots: "Current flash and available snapshots",
		CurrentFlash:             "Current Flash",
		ReadyToWork:              "Ready to work",
		LoadingSnapshots:         "Loading snapshots...",
		WaitingConnection:        "Waiting for connection...",
		ErrorLoadingSnapshots:    "Error loading snapshots",
		LoadedSnapshots:          "Loaded %d snapshots",
		MountingFlash:            "Mounting flash %s...",
		MountingSnapshot:         "Mounting snapshot %s...",
		FlashMounted:             "Flash %s mounted",
		SnapshotMounted:          "Snapshot %s mounted",
		ErrorMounting:            "Mounting error: %v",
		ErrorNotConnected:        "not connected to USBridge",
		ErrorFlashNotFound:       "current flash not found",
		FreeDeviceSlotRequired:   "To connect backup or snapshot, free one device slot first (on device screen)",
		ErrorLoadingLocalDevices: "Error loading local devices: %v",
		ErrorMountingFlashMsg:    "Error mounting current flash: %v",
		ErrorMountingSnapshotMsg: "Error mounting snapshot: %v",
		ErrorStatusFormat:        "Error: %v",

		SnapshotDetailsTitle:   "Snapshot: %s",
		SnapshotDetailsDate:    "Date: %s",
		SnapshotDetailsSize:    "Size: %s",
		SnapshotChangelogTitle: "Changes (changelog)",
		SnapshotChangelogEmpty: "Changelog unavailable",
		SnapshotTempFile:       "temporary file",
		OK:                     "OK",
		Copy:                   "Copy",

		ChangelogOpSnapshot: "snapshot creation",
		ChangelogOpUtimes:   "time update",
		ChangelogOpMkfile:   "file creation",
		ChangelogOpRename:   "rename",
		ChangelogOpTruncate: "file truncation",
		ChangelogOpClone:    "clone",
		ChangelogOpChown:    "owner change",
		ChangelogOpChmod:    "permissions change",

		// Disk Widget
		Devices:                           "💽 Devices",
		AllAvailableDevices:               "Organized into storage, console control, and connectivity.",
		DevicesSectionStorage:             "Storage",
		DevicesSectionStorageEyebrow:      "VIRTUAL DISK",
		DevicesSectionStorageHint:         "ISO and IMG media for upload, swapping, and on-demand mounting.",
		DevicesSectionBackup:              "Backup Device",
		DevicesSectionBackupEyebrow:       "BACKUP + MTP",
		DevicesSectionBackupHint:          "MTP-connected backup storage exposed by the device service.",
		DevicesSectionControl:             "Control Console",
		DevicesSectionControlEyebrow:      "VIDEO + INPUT",
		DevicesSectionControlHint:         "Capture, keyboard, and pointer devices that operate together as the KVM console.",
		DevicesSectionConnectivity:        "Connectivity",
		DevicesSectionConnectivityEyebrow: "NETWORK",
		DevicesSectionConnectivityHint:    "RNDIS bridge and channel infrastructure used to link the remote host.",
		DevicesSectionAudio:               "Audio",
		DevicesSectionAudioHint:           "Audio capture sources and USB Audio Codec gadget.",
		DevicesSectionPassthrough:         "USB-Passthrough",
		DevicesSectionPassthroughHint:     "Redirect a local USB device into the remote Windows session.",
		USBPassthroughProHint:             "Requires Pro on the Windows agent.",
		USBPassthroughProtected:           "Protected (session input / capture)",
		USBPassthroughInputMonitoring:     "USB passthrough for this device needs Input Monitoring access on macOS.",
		USBPassthroughOpenSettingsButton:  "Open Input Monitoring Settings",
		LocalDrives:                       "Local Drives",
		NetworkDrives:                     "Network Drives",
		MountButton:                       "🔌 Mount",
		MountButtonCompact:                "🔌 Mount",
		UnmountButton:                     "🔴 Unmount",
		UnmountButtonCompact:              "❌",
		AddImageButton:                    "➕",
		RefreshButton:                     "🔄",
		LoadingFromCloud:                  "Loading from cloud",
		CloudFilesDetected:                "Google Drive files detected among selected files.",
		AndroidBuffering:                  "Android is buffering cloud files to the device.",
		PreparingToMount:                  "Preparing to mount",
		MayTake30Seconds:                  "This may take up to 30 seconds per file.",
		PleaseWait:                        "Please wait...",
		MaxDevicesReached:                 "Maximum 5 devices can be selected",
		UnmountAllConfirm:                 "Unmount all connected devices?",
		UnmountSelectedConfirm:            "Unmount selected devices?",
		NoMountedDevices:                  "No connected devices to unmount",
		SelectDevicesToMount:              "Select devices to connect",
		StoppingAllDevices:                "Stopping all devices...",
		StoppingNBDServers:                "Stopping NBD servers...",
		AllDevicesUnmounted:               "All devices unmounted",

		// Status Messages
		StatusConnected:    "Connected",
		StatusDisconnected: "Disconnected",
		StatusConnecting:   "Connecting...",
		StatusError:        "Error",

		// QR Scanner
		QRCodeScanned:           "✓ QR code scanned",
		Apply:                   "Apply",
		Cancel:                  "Cancel",
		ServerAddressLabel:      "Server address:",
		TokenLabel:              "Master Key:",
		ScanSuccess:             "✓ QR code successfully scanned!\n\nCheck the data and press 'Apply' to fill in the fields.",
		ErrorOpeningFile:        "Error opening file: %v",
		ErrorDecodingImage:      "Error decoding image: %v",
		ErrorProcessingImage:    "Error processing image: %v",
		ErrorLaunchingQRScanner: "Error launching QR scanner: %v",
		ImageNotLoaded:          "Image not loaded",
		QRCodeNotFound:          "QR code not found in image.\n\nMake sure that:\n• Image contains QR code\n• QR code is clear and visible\n• Image has sufficient resolution",
		InvalidQRFormat:         "Invalid QR code format.\nExpected: host:master_key\nReceived: %s",
		HostCannotBeEmpty:       "Host address cannot be empty",
		QRExampleText:           "QR code example:\n\n%s\n\nUse a QR code generator to create an image with this text.",
		CopyText:                "📋 Copy text",
		TextCopiedToClipboard:   "Text copied to clipboard!",
		TestQRCode:              "📱 Test QR code",
		QRCodeForConnection:     "QR code for connection:",
		QRCodeLabel:             "QR code: %s",
		PointCameraAtQR:         "Point the camera at QR code...",
		QRScanning:              "QR code scanning",
		ErrorStartingCamera:     "Failed to start camera: %v",
		ErrorSunshineNoWebRTC:   "This device is running Sunshine, which doesn't support WebRTC video in the browser. Switch it to USBridge Streamer (available with a subscription) to watch and control it from the web client.",

		// Dialogs
		Yes:                          "Yes",
		No:                           "No",
		Error:                        "Error",
		WiFiInterferenceTitle:        "Wi-Fi interference",
		WiFiInterferenceHint:         "Video stutters because Wi-Fi keeps switching to AirDrop/Continuity for nearby Apple devices. Turn off Bluetooth on this iPhone (Settings → Bluetooth), or Handoff and AirDrop on nearby Macs and Apple TVs.",
		Information:                  "Information",
		Confirmation:                 "Confirmation",
		TailscaleLogoutConfirm:       "Do you want to sign out of Tailscale?",
		Done:                         "Done",
		Success:                      "Success",
		Close:                        "Close",
		VideoSettingsApplied:         "Video quality settings applied",
		StoragePermissionRequired:    "Storage permission required",
		StoragePermissionMessage:     "To select files, storage permission is required.",
		StoragePermissionSteps:       "Please:\n1. Open Android Settings\n2. Apps → USBridge Client\n3. Permissions → Storage\n4. Allow access\n\nThen try again.",
		ErrorSelectingFile:           "Error selecting file: %v",
		UnsupportedFileFormat:        "Unsupported file format. Supported: %s",
		FileAlreadyAdded:             "This file is already in the list",
		SelectDiskImage:              "Select disk image (ISO, IMG, VMDK, VDI)",
		DeleteImageTitle:             "Delete image",
		DeleteImageConfirm:           "Are you sure you want to delete the image:\n%s\n\nThe file on disk will not be deleted.",
		DeleteImageFromDeviceConfirm: "Are you sure you want to delete the image from the device?\n%s\n\nThis action cannot be undone.",
		UploadImageTitle:             "Upload image",
		UploadImageConfirm:           "Do you want to upload the image to the device?\n%s\n\nThis may take some time.",
		ImageUploadedSuccess:         "Image %s successfully uploaded to device",
		ImageDeletedSuccess:          "Image %s successfully deleted from device",
		ErrorOpeningFileForUpload:    "Failed to open file: %v",
		ErrorUploadingImage:          "Error uploading image: %v",
		ErrorDeletingImage:           "Error deleting image: %v",
		ConnectViaLink:               "Connect via link",
		DeepLinkError:                "Error processing link: %v",
		ConnectionLost:               "Connection lost: %v",
		SAFFilePicker:                "SAF File Picker",
		SAFInstructions:              "To select file:\n\n1. Press OK\n2. In Android file manager select .iso/.img file\n3. The app will receive fd and call callback\n\nAfter selecting the file you will see its info here.",
		FileSelected:                 "File selected",
		NBDImageSelectedGB:           "Image: %s\nSize: %.2f GB",
		NBDAllowLAN:                  "Allow LAN access (0.0.0.0)",
		NBDStarted:                   "NBD started",
		NBDStartedInstructions:       "NBD server started on %s\n\nConnect from computer:\nsudo nbd-client PHONE_IP 10809 /dev/nbd0 -read-only\n\nPhone IP can be found in: Settings → Network → Wi-Fi",
		NBDStopped:                   "NBD stopped",
		NBDStoppedSuccess:            "NBD server successfully stopped",
		NBDStatusStopped:             "Status: Stopped",
		NBDStatusRunning:             "Status: Running on %s",
		NBDStatusError:               "Status: Error - %s",
		NBDInstructions:              "Instructions:\n\n1. Select image file (.iso/.img) from microSD via SAF\n2. Configure address (default 127.0.0.1:10809)\n3. Press 'Start NBD server'\n4. On computer connect:\n   sudo nbd-client PHONE_IP 10809 /dev/nbd0 -read-only\n\nSecurity:\n• Default: local access only (127.0.0.1)\n• For network access enable 'LAN mode'\n• Image is mounted read-only\n\nServer runs in background even when screen is off",
		NBDStartFailed:               "Failed to start NBD backend: %v",
		NBDStopError:                 "Error stopping: %v",
		ConnectionTitle:              "Connection",

		// Auto-update
		UpdateAvailableTitle:     "Update Available",
		UpdateAvailableMessage:   "Version %s is ready to install. You're on %s.",
		UpdateNowButton:          "Update",
		UpdateLaterButton:        "Not Now",
		UpdateDownloadingTitle:   "Updating…",
		UpdateDownloadingMessage: "Downloading version %s…",
		WhatsNewTitle:            "What's new",
		WhatsNewSubtitle:         "Explore the latest features, hardware passthrough capabilities, and performance optimizations.",
		WhatsNewGitHub:           "View Full Changelog on GitHub",
		WhatsNewGotIt:            "Got it",
		UpdatesLink:              "Updates",
		UpdatesTitle:             "Updates",
		UpdatesCurrent:           "Installed version: %s",
		UpdatesChannelStable:     "Release",
		UpdatesChannelTest:       "Test",
		UpdatesChannelHint:       "Test installs the newest pre-release build from GitHub. Switch back to Release to follow stable versions.",
		UpdatesChecking:          "Checking for updates…",
		UpdatesUpToDate:          "You're up to date.",
		UpdatesAvailable:         "Version %s is available.",
		UpdatesCheckFailed:       "Update check failed: %s",
		UpdatesCheckAgain:        "Check again",
		UpdatesChannelLabel:      "Update channel",
		UpdatesOlderVersions:     "Older versions",
		UpdatesOlderLoading:      "Loading versions…",
		UpdatesOlderEmpty:        "No other versions found.",
		UpdatesInstallVersion:    "Install",
		UpdatesCurrentBadge:      "current",

		// Video Settings/Dialogs
		VideoQualitySettings: "Video Quality Settings",
		Width:                "Width:",
		Height:               "Height:",
		FPS:                  "FPS:",
		FramesPerSecond:      "frames/sec",
		Quality:              "Quality:",
		Bitrate:              "Bitrate:",
		InvalidWidth:         "invalid width value: %v",
		InvalidHeight:        "invalid height value: %v",
		InvalidFPS:           "invalid FPS value: %v",
		InvalidQuality:       "invalid quality value: %v",
		InvalidBitrate:       "invalid bitrate value: %v",
		WidthRange:           "width must be from 320 to 1920 pixels",
		HeightRange:          "height must be from 240 to 1080 pixels",
		FPSRange:             "FPS must be from 1 to 120",
		QualityRange:         "quality must be from 1 to 100 percent",
		BitrateRange:         "bitrate must be from 100 to 150000 kbps",

		// Video Start Dialog
		VideoParameters:             "Video Parameters",
		Resolution:                  "Resolution",
		FrameRate:                   "Frame Rate",
		StreamMode:                  "Streaming Mode",
		StartVideo:                  "Start",
		Starting:                    "Starting...",
		SwitchingDevice:             "Switching device...",
		ConnectingRTP:               "Connecting to RTP/UDP (%d/%d)...",
		VideoLaunchFailed:           "Failed to connect after %d attempts",
		CancelVideoStart:            "Cancel video start",
		CaptureDevice:               "Capture device",
		VideoDevicesNotFound:        "Capture video devices not found",
		VideoDeviceEmpty:            "Video device is empty",
		VideoDeviceSelected:         "Selected",
		VideoDeviceUnavailable:      "Unavailable",
		VideoDeviceCurrent:          "Current",
		SettingsAction:              "Settings",
		FullscreenAction:            "Fullscreen",
		VideoJPEGRTPHint:            "JPEG RTP: for MJPEG sources the server forwards JPEG directly; for YUYV sources it encodes JPEG before sending.",
		VideoRawYUYVHint:            "RAW YUYV: uncompressed video over RTP. Very high bandwidth, use only on fast local links.",
		VideoModeH264Name:           "H.264",
		VideoModeH264Description:    "UVC capture → H.264 encode → RTP/UDP",
		VideoModeH265Name:           "H.265",
		VideoModeH265Description:    "HEVC hardware encode — better quality at lower bitrate",
		VideoModeAV1Name:            "AV1",
		VideoModeAV1Description:     "AV1 hardware encode — best compression (requires Apple Silicon)",
		VideoModeJPEGName:           "JPEG RTP",
		VideoModeJPEGDescription:    "MJPEG direct / YUYV encode → RTP",
		VideoModeRawYUYVName:        "RAW YUYV",
		VideoModeRawYUYVDescription: "YUYV (Uncompressed) → RTP → Direct Render",

		FramesDropped:  "Dropped",
		LowLatencyMode: "Low latency mode",

		// Language
		Language:          "Language",
		LanguageEnglish:   "English",
		LanguageSpanish:   "Spanish",
		LanguageUkrainian: "Ukrainian",

		// Connection names
		ConnectionNumber:         "Connection %d",
		BackupFlashName:          "Backup Flash",
		PromoBenefitsTitle:       "Benefits you'll get",
		PromoFeatureBIOS:         "BIOS-in-Terminal",
		PromoFeatureSnapshots:    "Snapshots",
		PromoFeaturePowerControl: "Power Control",
		PromoFeatureL0Control:    "L0 Control",

		// NBD Server (Android)
		NBDServerManagement: "NBD Server - Management",
		NBDServerForAndroid: "NBD Server for Android",
		NBDImageNotSelected: "Image not selected",
		NBDImageSelected:    "Selected: %s\nSize: %d MB",
		NBDSelectImage:      "Select image (.iso/.img)",
		NBDStartServer:      "Start NBD server",
		NBDStopServer:       "Stop NBD server",
		NBDRefreshStatus:    "Refresh status",
		NBDListenAddress:    "Listen address:",

		// Virtual keyboard
		VirtualKeyboard: "Virtual keyboard",

		WindowSizeChip:     "Size",
		WindowSizeDesktop:  "Desktop",
		WindowSizeCompact:  "Compact",
		WindowSizeScale:    "Scale",
		WindowSizeScaleOff: "On in Compact",

		// Device names
		DeviceKeyboard:                       "Keyboard",
		DeviceTouchPad:                       "TouchPad",
		DeviceMouse:                          "Mouse",
		DeviceTouch:                          "TouchScreen",
		DeviceAbsolute:                       "Absolute",
		DeviceAbsoluteLeft2:                  "Abs L/2",
		DeviceAbsoluteRight2:                 "Abs R/2",
		DeviceVirtualCursor:                  "Cursor",
		DeviceGyroMouse:                      "GyroMouse",
		DeviceCapture:                        "Capture",
		DeviceNetworkCard:                    "Network Card (RNDIS)",
		DeviceGamepad:                        "Gamepad",
		DeviceDirectInput:                    "DirectInput",
		DeviceXInput:                         "XInput",
		DeviceMapX360:                        "Map Xbox 360",
		DeviceDualShock4:                     "DualShock 4",
		DeviceDualSense:                      "DualSense",
		XInputIncompatibleWithHID:            "XInput gamepad cannot be used together with keyboard or mouse. Connect gamepad separately.",
		GamepadDisconnectHIDConfirm:          "Connecting the gamepad will disconnect the keyboard and mouse.",
		HIDDisconnectGamepadConfirm:          "Connecting the keyboard or mouse will disconnect the gamepad.",
		BackupFlashDisconnectSnapshotConfirm: "A snapshot is mounted. Mounting the backup flash will unmount it.",
		ShowMouseCursor:                      "Show Mouse",
		ClipboardSyncEnabled:                 "Shared Clipboard",
		AWDLDisableDuringStreaming:           "Disable AWDL While Streaming",
		AWDLDisableDuringStreamingHint:       "Reduces Wi-Fi interference from AirDrop/Handoff during a stream",
		AWDLGrantAccess:                      "Improve Wi-Fi Streaming",
		WLANStreamingMode:                    "Wi-Fi Streaming Mode",
		WLANStreamingModeHint:                "No background Wi-Fi scans during a stream: removes periodic stutters",
		WiFiTune:                             "Turn Off Wi-Fi Driver Scans",
		WiFiTuneHint:                         "Needed: the driver still scans every 30-60 s. Admin rights once; Wi-Fi reconnects for a few seconds",
		WiFiTuneDoneHint:                     "Done: the Wi-Fi driver no longer scans in the background",
		WiFiTipsMenu:                         "Wi-Fi tips for streaming",
		WiFiTipsTitle:                        "Smooth streaming over Wi-Fi",
		WiFiTipsSubtitle:                     "Every background Wi-Fi scan is a stutter on the stream. These settings only you can change:",
		WiFiTipsNowOn:                        "Now: on",
		WiFiTipsNowOff:                       "Now: off -- all good",
		WiFiTipScanTitle:                     "Wi-Fi scanning: Off",
		WiFiTipScanWhere:                     "Settings → Location → Location services → Wi-Fi scanning. Apps and Google services scan for your location every 30-60 s even while connected.",
		WiFiTipAdaptiveTitle:                 "Adaptive connectivity: Off",
		WiFiTipAdaptiveWhere:                 "Pixel / stock Android: Settings → Network & internet → Adaptive connectivity. It retunes the Wi-Fi during a session.",
		WiFiTipMobileDataTitle:               "Switch to mobile data: Off",
		WiFiTipMobileDataWhere:               "Samsung: Wi-Fi → ⋮ → Intelligent Wi-Fi → Switch to mobile data. Xiaomi: Wi-Fi → Wi-Fi assistant → Auto-select best network. Otherwise a ping spike can move the stream to LTE.",
		WiFiTipThrottleTitle:                 "Wi-Fi scan throttling: On",
		WiFiTipThrottleWhere:                 "Developer options (tap Build number 7 times in About phone) → Wi-Fi scan throttling. On by default; keep it on so apps cannot scan more than a few times per 2 minutes.",
		WiFiTipsAppNote:                      "While streaming, USBridge itself holds the Wi-Fi in high performance / low latency mode (as Moonlight does): no power saving, no scans by the system.",
		WiFiTipsOpen:                         "Open",
		WiFiTipsOK:                           "OK",
		WiFiTipsDontShow:                     "Don't show again",
		UDPBufferGrantAccess:                 "Fix Video Packet Loss",
		UDPBufferRunCommand:                  "The system limits the UDP receive buffer, so whole video frames don't fit and packets are lost. The snap can't change system settings itself: run this once in a terminal (it asks for your password), then reconnect.",
		SnapConnectDevices:                   "Connect Devices",
		SnapConnectRunCommand:                "Some snap interfaces are off, so the features that need them don't work. Run this once in a terminal (it asks for your password):",
		CopyCommand:                          "Copy command",
		ClipboardSend:                        "Send Clipboard",
		ClipboardReceive:                     "Get Clipboard",
		ClipboardAutoSync:                    "Auto Sync (Both Ways)",
		ClipboardNotConnected:                "Clipboard sync is not connected",
		ClipboardEmpty:                       "Clipboard is empty",
		KeyboardInputKeys:                    "Keys (Host Layout)",
		KeyboardInputText:                    "Characters (Local Layout)",
		KeyboardInputClipboard:               "Clipboard (Paste Text)",
		RemoteKeyboardLayout:                 "Target layout: %s",
		RemoteKeyboardLayoutAuto:             "Same as this computer",
		EnableVSync:                          "VSync (Vertical Sync)",
		EnableVSyncHint:                      "Synchronizes frame delivery with the host display's refresh rate to eliminate tearing during fast motion.",
		EnableVSyncBadge:                     "Recommended",
		AMDFSR:                               "Upscale Quality",
		AMDFSRHint:                           "Improves picture sharpness when the stream is at a lower resolution than the window.",
		AMDFSRBadge:                          "New",
		UpscaleBilinear:                      "Off",
		UpscaleBicubic:                       "Bicubic",
		UpscaleLanczos:                       "Lanczos",
		UpscaleFSR1:                          "AMD FSR 1.0",
		AIVision:                             "AI Vision overlay",
		AIVisionHint:                         "Draws what ui.parse() detects (boxes + hex IDs) over the video. A debugging view: scripts and AI agents work without it.",
		AIVisionBadge:                        "Debug",
		Color444:                             "4:4:4 Color (USBridge)",
		Color444Hint:                         "Captures full-resolution chroma instead of the usual 4:2:0 subsampling -- sharper on-screen text and fine detail, at a higher bitrate cost.",
		Color444UnavailableHint:              "The remote GPU cannot encode HEVC 4:4:4 — requires 4:4:4 GPU hardware or the PyroWave codec.",
		Color444UnavailableMessage:           "This remote GPU cannot encode HEVC 4:4:4. Requires 4:4:4 GPU hardware or the PyroWave codec.",
		Color444DecodeUnavailableHint:        "This device's video decoder cannot play HEVC 4:4:4 — the stream stays 4:2:0.",
		Color444DecodeUnavailableMessage:     "The host can encode HEVC 4:4:4, but this device's hardware video decoder cannot decode it. That is a limit of this device.",
		Color444RequiresH265Hint:             "Not available for this codec — requires H.265 (with 4:4:4 GPU hardware) or the PyroWave codec.",
		Color444Badge:                        "Pro",
		Hdr:                                  "HDR Color (USBridge)",
		HdrHint:                              "Captures and streams high dynamic range video (BT.2020 color, PQ curve) instead of standard SDR -- brighter highlights and a wider color range on an HDR-capable display, at a higher bitrate cost.",
		HdrUnavailableHint:                   "HDR encode is not offered on this remote host. Requires HEVC Main10 hardware (Apple Silicon Mac or NVIDIA GPU) or the PyroWave codec.",
		HdrUnavailableMessage:                "HDR is a separate encode path from 4:4:4: the remote host must report HDR encode. Today that is an Apple Silicon Mac (VideoToolbox) or a Windows/Linux PC with an NVIDIA GPU (NVENC), or the PyroWave codec. That is a hardware limit, not a license issue -- HDR is free.",
		HdrClientUnsupportedHint:             "The host can stream HDR, but this device or display doesn't support HDR10 output right now.",
		HdrRequiresH265Hint:                  "Not available for this codec — requires H.265 (with 10-bit GPU hardware) or the PyroWave codec.",
		HdrBadge:                             "",
		NetGraph:                             "Net Graph",
		NetGraphHint:                         "Shows a live TF2-style HUD in the corner of the video: latency, packet loss, FEC recovery, and render/decode timing.",
		NetGraphBadge:                        "Mac",
		NetGraphSize:                         "Size",
		NetGraphBackground:                   "Background",
		FrameSmoothing:                       "Smooth Motion",
		FrameSmoothingHint:                   "When the network stalls, fills the gap with a motion-extrapolated frame instead of freezing -- never delays real frames, only bridges a late/lost one.",
		FrameSmoothingBadge:                  "Beta",
		PlayoutBuffer:                        "Jitter Buffer",
		PlayoutBufferHint:                    "Holds each frame just long enough that frames reach the screen as evenly as the host captured them. Adapts to the network; further right keeps more frames on time on bad Wi-Fi or cellular, at more latency.",
		PlayoutBufferLevelNames:              [5]string{"Off", "Low", "Balanced", "Smooth", "Smoothest"},
		PlayoutBufferLowEnd:                  "Lowest latency",
		PlayoutBufferSmoothEnd:               "Smoothest",
		PlayoutBufferBadge:                   "Beta",
		ScrollSpeed:                          "Two-finger scroll",
		VideoRenderer:                        "Video renderer",
		DisplayServer:                        "Display server",
		RendererAuto:                         "Auto",
		RendererSoftware:                     "Software (CPU)",
		RendererGDI:                          "GDI (software)",
		RendererHintLinux:                    "The renderer applies to the next stream, the display server after restarting the client.",
		PhaseSync:                            "Sync frames to this display",
		SwapWinAlt:                           "Swap Win and Alt",
		SwapWinAltHint:                       "Win acts as Alt on the host, and Alt as Win. For a PC keyboard on a Mac host this puts Command (Win) next to the space bar, as on a Mac keyboard.",
		KeepAwakeMouse:                       "Keep awake: move the mouse",
		KeepAwakeShift:                       "Keep awake: press Shift",
		KeepAwakeAfterSeconds:                "After %d s idle",
		KeepAwakeAfterMinutes:                "After %d min idle",
		PhaseSyncHint:                        "Lower latency: the host times each frame to arrive just before this screen refreshes. Works when the host has a fast source, such as a virtual display at 240 Hz or more. No effect with VSync off or on Linux X11.",
		RendererHintWindows:                  "Applies after restarting the client.",
		RendererHintMac:                      "Applies to the next stream.",
		Fec:                                  "FEC",
		FecAuto:                              "Auto",
		VideoSource:                          "Screen",
		VideoSourceWholeFrame:                "Whole frame",
		VideoSourceCustom:                    "Custom…",
		VideoSourceAuto:                      "Auto",
		VideoSourceAutoDetail:                "crops the black bars around the screen",
		VideoSourceWholeFrameDetail:          "no crop",
		VideoSourceWidth:                     "Width",
		VideoSourceHeight:                    "Height",
		VideoSourceRect:                      "Exact area, % of frame: x, y, w, h (optional)",
		VideoSourceHint:                      "The monitor's own resolution, or the exact area in % of the frame.",
		HostVirtualDisplay:                   "Virtual display",
		HostVirtualDisplayHint:               "The host streams its own virtual monitor in this resolution and refresh rate instead of a physical screen. Turn off to stream the host's monitor as it is.",
		OtherSettings:                        "OTHER SETTINGS",
		MuteAudio:                            "Mute Audio",
		UnmuteAudio:                          "Unmute Audio",
		DeviceAudio:                          "Audio",
		DeviceUSBAudio:                       "USB Audio Codec",
		AudioDeviceUAC1:                      "UAC1",
		AudioDeviceUAC2:                      "UAC2",
		DriveModeDisk:                        "USB Stick",
		DriveModeCDROM:                       "CD-ROM",

		// Deep link handler
		DeepLinkServerAddress: "Server address:",
		DeepLinkToken:         "Master Key:",
		ShareTitle:            "Share access",
		ShareHint:             "Guests sign in with their e-mail and get an invitation by mail. Your master key is never shared.",
		ShareEmailLabel:       "Guest e-mail",
		ShareEmailPlaceholder: "name@company.com",
		ShareRoleLabel:        "Role",
		ShareRoleViewer:       "Viewer: watch only",
		ShareRoleOperator:     "Operator: mouse, keyboard, clipboard",
		ShareRoleTechnician:   "Technician: plus USB, disks, displays",
		ShareRoleVFX:          "VFX / TPN",
		ShareRightsLabel:      "Rights",
		ShareRightsGroups:     [4]string{"Session", "Clipboard and files", "USB devices", "Displays"},
		ShareRights: [16]string{
			"View screen", "Audio", "Mouse and keyboard", "Pen tablet (Wacom)", "Gamepads",
			"Clipboard: client to host", "Clipboard: host to client", "File transfer",
			"USB: keyboards, mice, SpaceMouse", "USB: pen tablets", "USB: audio", "USB: mass storage", "USB: other classes",
			"Virtual displays", "Make virtual display main", "Turn other monitors off",
		},
		ShareExpiryLabel:      "Access for",
		ShareExpiry1h:         "1 hour",
		ShareExpiry1d:         "1 day",
		ShareExpiry7d:         "7 days",
		ShareExpiry30d:        "30 days",
		ShareExpiryNever:      "No end date",
		ShareAskConsent:       "Ask me before they connect",
		ShareAskConsentDesc:   "Switch off for computers nobody sits at.",
		ShareInvite:           "Send invitation",
		ShareClose:            "Close",
		ShareGuestsLabel:      "People with access",
		ShareNoGuests:         "No one yet.",
		ShareRevoke:           "Revoke",
		ShareDisconnect:       "Disconnect",
		ShareAllow:            "Allow",
		ShareDeny:             "Deny",
		ShareStatusInvited:    "Invited",
		ShareStatusActive:     "Connected",
		ShareStatusWaiting:    "Waiting for your OK",
		ShareStatusIdle:       "Has access",
		ShareStatusEnded:      "Ended",
		ShareInvitedOK:        "Invitation sent to %s",
		ShareSending:          "Sending the invitation to %s… The computer is setting up its guest network, this can take up to a minute.",
		ShareInvitedNoMail:    "Access created for %s, but the e-mail could not be sent. Send them this link: %s",
		ShareErrFree:          "The free plan allows one guest at a time: a local key or an e-mail invitation. Pro has no limit.",
		ShareBudgetFree:       "Guests: %d of %d · Free plan",
		ShareBudgetFull:       "Guests: %d of %d · Free plan limit reached",
		ShareBudgetPro:        "Guests: %d · Pro, unlimited",
		ShareProHint:          "Pro has no limit on guests, local keys and e-mail invitations alike.",
		ShareGetPro:           "Get Pro",
		ShareAccessHeadscale:  "Invited by e-mail · over Headscale (USBridge guest network)",
		ShareAccessTailscale:  "Invited by e-mail · over the owner's Tailscale",
		ShareAccessLocal:      "Local key · LAN or the owner's Tailscale only, no Headscale",
		ShareErrCloud:         "Cannot reach the USBridge cloud to send the invitation.",
		ShareErrRate:          "Too many invitations, try again later.",
		ShareErrNetwork:       "This computer could not set up the guest network. Check its internet connection and try again.",
		ShareErrUnsupported:   "This computer does not support guest access. Update its agent.",
		ShareErrEmail:         "Enter a valid e-mail address.",
		ShareLoading:          "Loading...",
		ShareBadgeTip:         "%d with access",
		DeepLinkConnectPrompt: "Do you want to connect to this server?\n\nChoose action:",
		DeepLinkConnect:       "Connect",
		DeepLinkSave:          "Save",

		// Error messages
		ErrorMessage:               "Error: %v",
		ErrorNotConnectedShort:     "Error: not connected to USBridge",
		ErrorVideoStart:            "Error starting video: %v",
		ErrorVideoInfo:             "Error getting video information",
		VideoWaitingConnection:     "Waiting for connection...",
		VideoTakenOver:             "Video opened in another window. Press Start to bring it back here.",
		VideoInfoReceived:          "Video information received",
		VideoInfoUnavailable:       "Video information unavailable",
		VirtualKeyboardClickToType: "click to type",
		UnitPx:                     "px",
		UnitPercent:                "%",
		UnitKbps:                   "kbps",
		UnitMbps:                   "Mbps",
		DeviceRowTemplateName:      "—",
		DeviceRowTemplateStatus:    "—",
		FullscreenWindowTitle:      "USBridge - Fullscreen",
		SnapshotRowTemplateSize:    "—",
		SnapshotRowTemplateDate:    "—",

		// Time formats
		TimeFormat:     "15:04:05",
		DateFormat:     "02.01.2006",
		DateTimeFormat: "02.01.2006 15:04",

		// PC Panel
		PCPanelPowerTitle:            "Power",
		PCPanelPowerConfirm:          "Press Power button?",
		PCPanelActionConfirm:         "Confirm action?",
		PCPanelPowerExecuteConfirm:   "Execute Power Off?",
		PCPanelPowerHoldTime:         "Hold time (seconds):",
		PCPanelPowerShortPress:       "Short press",
		PCPanelPowerLongPress:        "Long press (%d s)",
		PCPanelResetTitle:            "Reset",
		PCPanelResetConfirm:          "Press Reset button?",
		PCPanelResetExecuteConfirm:   "Execute Reset?",
		PCPanelPowerLED:              "Power LED",
		PCPanelHDDLED:                "HDD LED",
		PCPanelLongPressNotSupported: "Long press: will be supported in future",

		// Moonlight manual pairing
		PairingPINTitle:   "Pairing Required",
		PairingPINMessage: "Enter this PIN on the host: in the USBridge agent window press + next to Moonlight, or on the streamer's pairing page.",
		PairingPINWaiting: "Waiting for the host to accept it...",

		// USB endpoint budget
		DevicesUSBEndpoints:            "USB endpoints",
		DevicesUSBEndpointsFree:        "Free: %d IN · %d OUT",
		DevicesUSBEndpointsFull:        "Limit reached",
		DevicesUSBEndpointsHelp:        "A KVM's USB port has a fixed number of hardware endpoints (IN: KVM → PC, OUT: PC → KVM). Each active USB device uses 1–2 endpoints. If the limit is reached, turn off another device first.",
		DevicesUSBEndpointsNoRoomTitle: "Not enough USB endpoints",
		DevicesUSBEndpointsNoRoom:      "%s needs %s, but only %s is free on this KVM's USB port.\n\nIn use now:\n%s\n\nTurn one of them off to make room.",
		DevicesUSBEndpointKinds: map[string]string{
			"keyboard": "Keyboard", "mouse_relative": "Mouse", "mouse_absolute": "Mouse",
			"gamepad": "Gamepad", "rndis": "Network Card", "setup_net": "Network Card (setup)",
			"drive": "Drive", "mtp": "Backups (MTP)", "usbaudio": "USB sound", "midi": "MIDI",
			"microphone": "Microphone", "uvc": "Camera", "serial": "Serial console", "clone": "Cloned device", "other": "Other",
		},
		DevicesUSBEndpointsChipTip:    "Takes %s of the KVM's USB endpoints. The KVM has %d IN + %d OUT in all; free now: %s.",
		DevicesUSBEndpointsChipNoRoom: "Needs %s, but only %s is free on the KVM's USB port. Turn one of these off first: %s.",
		DevicesUSBEndpointsChipShared: "Shares the MIDI port already on the USB bus: takes no more endpoints.",

		// Device profiles / presets
		DevicesProfileTitle:                   "Device Profile",
		DevicesProfileFull:                    "Full",
		DevicesProfileHighEmulate:             "High Emulate",
		DevicesProfileFullDesc:                "All KVM functions unlocked: HID, USB audio, storage/ISO, network (RNDIS), MTP backups & snapshots.",
		DevicesProfileHighEmulateKBM:          "Keyboard + Touchpad",
		DevicesProfileHighEmulateKBMDesc:      "Capture (relative) mouse + keyboard only. Pure composite HID — no USB audio, disks, network, or MTP (HDMI audio available with a matching monitor EDID on non-NanoKVM).",
		DevicesProfileHighEmulateTablet:       "Tablet / Digitizer",
		DevicesProfileHighEmulateTabletDesc:   "Absolute pointer (HID Digitizer / PTP) + keyboard only. Pure HID — no USB audio, disks, network, or MTP (HDMI audio available with a matching monitor EDID on non-NanoKVM).",
		DevicesProfileHighEmulateKBMAudio:     "Keyboard + Mouse + Audio",
		DevicesProfileHighEmulateKBMAudioDesc: "Capture (relative) mouse + keyboard + USB audio (2.4 GHz composite dongle style). No disks, network, or MTP.",
		DevicesProfileAvailable:               "Available:",
		DevicesProfileWarnNoAudio:             "Anti-cheat friendly profile: USB audio, microphone, MIDI, storage/ISO, network (RNDIS), MTP backups & snapshots are locked. Switch to Full to use them.",
		DevicesProfileWarnAudio:               "Anti-cheat friendly profile: storage/ISO, network (RNDIS), MTP backups & snapshots are locked. Switch to Full to use them.",
		DevicesProfileLinuxTabletHint:         "Note: Wacom/Huion VIDs can trigger vendor drivers on Linux hosts; Perixx PERIPAD works driverless on Windows, macOS, and Linux.",
		DevicesProfileMacOSAccessoryHint:      "macOS (Apple Silicon): switching USB IDs while away triggers the 'Allow accessory to connect?' prompt, which cannot be clicked remotely. Disable first in System Settings → Privacy & Security → Allow accessories to connect → Always.",
		DevicesProfileUSBIdentityLabel:        "USB ID",
		DevicesProfileEDIDLabel:               "Monitor EDID",
		DevicesProfileLockedBadge:             "Profile locked",
		DevicesProfileLockedHint:              "Locked by active High Emulate profile. Switch to Full to enable this device.",
		TouchOverlayTitle:                     "Game controls",
		TouchOverlayShow:                      "Show game controls",
		TouchOverlayEdit:                      "Edit layout…",
		TouchOverlayCopyCode:                  "Copy layout code",
		TouchOverlayImport:                    "Import layout from clipboard",
		TouchOverlayDelete:                    "Delete this layout",
		TouchOverlayImported:                  "Layout imported",
		TouchOverlayImportFailed:              "No layout code in the clipboard",
		TouchOverlayCodeCopied:                "Layout code copied",
		TouchOverlayAddButton:                 "+ Button",
		TouchOverlayAddStick:                  "+ Stick",
		TouchOverlayAddLook:                   "+ Camera",
		TouchOverlayAddPad:                    "+ Gamepad",
		TouchOverlayFreeArea:                  "Free area",
		TouchOverlayFreePointer:               "Tap = click",
		TouchOverlayFreeRMBDrag:               "Tap = click, drag = camera (RMB)",
		TouchOverlayFreeMouseLook:             "Mouse look",
		TouchOverlayFreeNone:                  "Ignore",
		TouchOverlayOpacity:                   "Opacity",
		TouchOverlaySize:                      "Size",
		TouchOverlayKey:                       "Key",
		TouchOverlayChangeKey:                 "Change…",
		TouchOverlayMode:                      "Mode",
		TouchOverlayModeHold:                  "Hold",
		TouchOverlayModeTap:                   "Tap",
		TouchOverlayModeToggle:                "Toggle",
		TouchOverlayModeTurbo:                 "Turbo",
		TouchOverlayTurboRate:                 "Repeat, ms",
		TouchOverlayLock2Tap:                  "Double tap locks",
		TouchOverlayLook:                      "Drag moves camera",
		TouchOverlayLabel:                     "Label",
		TouchOverlayKeys:                      "Keys",
		TouchOverlayDiagonals:                 "Diagonals",
		TouchOverlayFloating:                  "Floating",
		TouchOverlaySprint:                    "Key at full tilt",
		TouchOverlaySensitivity:               "Sensitivity",
		TouchOverlayHoldWhileDrag:             "Hold while dragging",
		TouchOverlayStick:                     "Stick",
		TouchOverlayPadButton:                 "Button",
		TouchOverlayRemove:                    "Remove",
		TouchOverlayName:                      "Name",
		TouchOverlayNone:                      "None",
		TouchOverlayPickKey:                   "Choose key",
		TouchOverlayEditorHint:                "Drag to move · tap to edit",
		TouchOverlaySave:                      "Save",
		TouchOverlayKBM:                       "Keyboard + mouse",
		TouchOverlayPad:                       "Gamepad",
	}
}

// ES returns the Spanish locale.
func ES() *LocalizedStrings {
	locale := EN()
	locale.AppTitle = "Cliente USBridge"
	locale.WiFiInterferenceTitle = "Interferencia Wi-Fi"
	locale.WiFiInterferenceHint = "El video se entrecorta porque el Wi-Fi cambia continuamente a AirDrop/Continuidad para dispositivos Apple cercanos. Desactiva el Bluetooth de este iPhone (Ajustes → Bluetooth), o Handoff y AirDrop en los Mac y Apple TV cercanos."
	locale.ServerAddress = "Direccion del servidor"
	locale.Token = "Master Key"
	locale.ConnectButton = "Conectar"
	locale.DisconnectButton = "Desconectar"
	locale.DisconnectAllButton = "Desconectar todo"
	locale.VideoStreamActiveButton = "Abrir control"
	locale.TabDevices = "Dispositivos"
	locale.TabControl = "Control"
	locale.TabSnapshots = "Instantaneas"
	locale.ConnectionManager = "Administrador de conexiones"
	locale.SavedConnections = "Conexiones"
	locale.ConnectionManagement = "Gestion de conexiones"
	locale.ConnectionHeroEyebrow = "ACCESO USBRIDGE"
	locale.ConnectionPanelHint = "Inicia un perfil guardado o crea uno nuevo."
	locale.EditConnectionTitle = "Editar conexion"
	locale.AddConnectionTitle = "Agregar conexion"
	locale.AddNewDeviceTitle = "Agregar un nuevo dispositivo"
	locale.NoSavedConnections = "Todavia no hay conexiones guardadas"
	locale.NoSavedConnectionsHint = "Usa QR o agrega una conexion para comenzar."
	locale.PromoBenefitsTitle = "Beneficios que recibiras"
	locale.PromoFeatureBIOS = "BIOS-in-Terminal"
	locale.PromoFeatureSnapshots = "Snapshots"
	locale.PromoFeaturePowerControl = "Power Control"
	locale.PromoFeatureL0Control = "L0 Control"
	locale.OnboardingStepConnect = "Conecta USB-C al host de destino para energia y HID. Conecta la salida HDMI al capturador."
	locale.OnboardingStepIP = "Abre configuracion de red y conecta el dispositivo a tu red."
	locale.OnboardingStepScan = "Escanea el codigo QR del Master Key o introduce IP y Master Key manualmente."
	locale.SaveButton = "Guardar"
	locale.DeleteButton = "Eliminar"
	locale.DeleteConnectionTitle = "Eliminar conexion"
	locale.DeleteConnectionConfirm = "Seguro que deseas eliminar la conexion \"%s\"?"
	locale.ConnectingToConnection = "Conectando a \"%s\"…"
	locale.ConnectionsHeaderSubtitle = "Tus sesiones de escritorio remoto y control de hardware."
	locale.ConnectionsHeaderSubtitleMobile = "Tus sesiones de escritorio remoto y control de hardware."
	locale.ViewModeGrid = "Grid"
	locale.ViewModeList = "Lista"
	locale.AddNewConnectTitle = "Nueva conexion"
	locale.AddConnectHintLine1 = "Escanea un codigo QR o pega un enlace"
	locale.AddConnectHintLine2 = "para agregar un agent de hardware o software"
	locale.ScanQR = "Escanear QR"
	locale.PasteLink = "Pegar enlace"
	locale.AddOverUSB = "Por USB"
	locale.AddOverUSBSearching = "Buscando el KVM por USB..."
	locale.AddOverUSBDone = "Recibido del KVM por USB"
	locale.AddressViaEthernet = "Ethernet"
	locale.AddressViaUSB = "Cable USB"
	locale.AddressOtherChoices = "Otras direcciones"
	locale.AddOverUSBNotFound = "No se encontró ningún KVM por USB.\n\nConecta el cable USB del KVM a este ordenador y espera unos segundos tras encenderlo: aparece un nuevo adaptador de red (sin drivers en Windows 10/11, macOS o Linux).\n\nUn KVM ya configurado deja de ofrecerlo: conéctate por la red o restablécelo de fábrica."
	locale.AddOverUSBClaimed = "este KVM ya se configuró y entregó su clave maestra. Si no fuiste tú, restablece el KVM de fábrica."
	locale.AddOverUSBWindowClosed = "El KVM entrega su clave solo durante los primeros 30 minutos tras encenderse. Apágalo y enciéndelo de nuevo y vuelve a intentarlo."
	locale.AddOverUSBBrowserHTTP = "En el navegador, «Por USB» funciona en el cliente que sirve el propio KVM por su cable USB.\n\nEn el ordenador al que está conectado el KVM, abre http://10.55.0.1:8080/ (http, no https) y vuelve a intentarlo allí."
	locale.AddOverUSBForbidden = "El KVM rechazó la petición: entrega su clave solo a este ordenador por el cable USB, y solo a la aplicación o a la página del cliente que sirve el propio KVM.\n\nAbre el cliente web desde el KVM (http://10.55.0.1:8080/ o http://<dirección del KVM>:8080/) o usa la aplicación de escritorio en el ordenador al que está conectado el cable USB del KVM."
	locale.ManualEntry = "Manual"
	locale.OrEnterManually = "O INTRODUCIR MANUALMENTE"
	locale.AddConnectionSubtitle = "Empareja un agent de hardware o software con su IP y master key."
	locale.AddVirtualDisplayTitle = "Agregar display virtual"
	locale.AddVirtualDisplaySubtitle = "Elige un preset o una resolucion personalizada para el video pipe."
	locale.DeleteVirtualDisplayConfirm = "Quitar este display virtual?"
	locale.VirtualDisplayPrimary = "Hacerla la pantalla principal"
	locale.HostVirtualDisplay = "Pantalla virtual"
	locale.HostVirtualDisplayHint = "El host transmite su propio monitor virtual con esta resolucion y frecuencia en lugar de una pantalla fisica. Desactivalo para transmitir el monitor del host tal cual."
	locale.VirtualDisplayPrimaryHint = "La barra de tareas y las ventanas nuevas se abren en ella. Desactivalo cuando quieras con el interruptor Principal."
	locale.VirtualDisplayPrimaryToggle = "Principal"
	locale.VirtualDisplayPrimaryFailed = "No se pudo cambiar la pantalla principal: %v"
	locale.MonitorPowerToggle = "Encendido"
	locale.MonitorPowerFailed = "No se pudo cambiar el monitor: %v"
	locale.MonitorPowerLastDisplay = "Es la única pantalla activa del equipo remoto: enciende otra primero."
	locale.VirtualDisplayExclusive = "Apagar los otros monitores"
	locale.VirtualDisplayExclusiveHint = "Mientras un monitor de 60 Hz siga encendido, Windows mantiene todo el escritorio a 60 Hz. Se vuelven a encender cuando se quita la pantalla virtual."
	locale.VirtualDisplayOfferTitle = "Pantalla virtual para %d FPS"
	locale.VirtualDisplayOfferSubtitle = "En Windows un monitor fisico limita la captura a su propia frecuencia. Una pantalla virtual a %[2]dx%[3]d@%[1]d transmite los %[1]d FPS completos."
	locale.VirtualDisplayOfferCreate = "Virtual"
	locale.VirtualDisplayOfferMode = "Modo"
	locale.VirtualDisplayOfferRefresh = "Frecuencia"
	locale.VirtualDisplayOfferSkip = "Transmitir asi"
	locale.VirtualDisplayOfferAsIsSubtitle = "Transmite la pantalla del host tal cual. En su lugar se puede crear una pantalla virtual a %[2]dx%[3]d@%[1]d para la sesion."
	locale.VirtualDisplayOfferNote = "Una pantalla virtual importa sobre todo en los forks basados en Sunshine (Sunshine, Vibepollo), donde un monitor fisico limita la frecuencia. USBridge Streamer captura los monitores reales a toda velocidad, asi que lo mas probable es que alli no la necesites."
	locale.HostAppOfferTitle = "Iniciar transmision"
	locale.HostAppOfferSubtitle = "El host tiene varias aplicaciones. Elige la que quieres transmitir."
	locale.HostAppOfferApp = "App"
	locale.HostAppOfferStart = "Iniciar"
	locale.WLANStreamingMode = "Modo streaming de Wi-Fi"
	locale.WLANStreamingModeHint = "Sin escaneos Wi-Fi en segundo plano durante la transmision: elimina los tirones periodicos"
	locale.WiFiTune = "Desactivar escaneos del driver Wi-Fi"
	locale.WiFiTuneHint = "Necesario: el driver aun escanea cada 30-60 s. Permisos de administrador una vez; el Wi-Fi se reconecta unos segundos"
	locale.WiFiTuneDoneHint = "Hecho: el driver Wi-Fi ya no escanea en segundo plano"
	locale.UDPBufferRunCommand = "El sistema limita el búfer de recepción UDP, así que los fotogramas de video no caben y se pierden paquetes. El snap no puede cambiar la configuración del sistema: ejecuta esto una vez en una terminal (pide tu contraseña) y vuelve a conectar."
	locale.SnapConnectDevices = "Conectar dispositivos"
	locale.SnapConnectRunCommand = "Algunas interfaces del snap están desactivadas, así que las funciones que las necesitan no funcionan. Ejecuta esto una vez en una terminal (pide tu contraseña):"
	locale.CopyCommand = "Copiar comando"
	locale.WiFiTipsMenu = "Consejos Wi-Fi para streaming"
	locale.WiFiTipsTitle = "Streaming fluido por Wi-Fi"
	locale.WiFiTipsSubtitle = "Cada escaneo Wi-Fi en segundo plano es un tiron en el stream. Estos ajustes solo los puedes cambiar tu:"
	locale.WiFiTipsNowOn = "Ahora: activado"
	locale.WiFiTipsNowOff = "Ahora: desactivado -- todo bien"
	locale.WiFiTipScanTitle = "Busqueda de redes Wi-Fi: desactivada"
	locale.WiFiTipScanWhere = "Ajustes → Ubicacion → Servicios de ubicacion → Busqueda de redes Wi-Fi. Las apps y los servicios de Google escanean tu ubicacion cada 30-60 s incluso conectado."
	locale.WiFiTipAdaptiveTitle = "Conectividad adaptativa: desactivada"
	locale.WiFiTipAdaptiveWhere = "Pixel / Android puro: Ajustes → Redes e Internet → Conectividad adaptativa. Reajusta el Wi-Fi durante la sesion."
	locale.WiFiTipMobileDataTitle = "Cambiar a datos moviles: desactivado"
	locale.WiFiTipMobileDataWhere = "Samsung: Wi-Fi → ⋮ → Wi-Fi inteligente → Cambiar a datos moviles. Xiaomi: Wi-Fi → Asistente Wi-Fi → Elegir la mejor red. Si no, un pico de ping puede pasar el stream a LTE."
	locale.WiFiTipThrottleTitle = "Limitacion de busqueda de Wi-Fi: activada"
	locale.WiFiTipThrottleWhere = "Opciones de desarrollador (toca 7 veces Numero de compilacion en Acerca del telefono) → Limitacion de busqueda de Wi-Fi. Activada por defecto; dejala asi para que las apps no escaneen mas de unas pocas veces cada 2 minutos."
	locale.WiFiTipsAppNote = "Durante el stream, USBridge mantiene el Wi-Fi en modo de alto rendimiento / baja latencia (como Moonlight): sin ahorro de energia ni escaneos del sistema."
	locale.WiFiTipsOpen = "Abrir"
	locale.WiFiTipsDontShow = "No volver a mostrar"
	locale.TailscaleRedirectHint = "Tras conectar, la redireccion se abrira en el navegador."
	locale.AutoRegistrationBadge = "AUTO-REGISTRO"
	locale.QRScanSuccess = "Codigo QR escaneado"
	locale.ConnectionColOS = "OS"
	locale.ConnectionColName = "NOMBRE"
	locale.ConnectionColInfo = "INFO"
	locale.ConnectionColState = "ESTADO"
	locale.ConnectionColNetwork = "RED"
	locale.ConnectionColSync = "SYNC"
	locale.ConnectionColRouteBridge = "RUTA"
	locale.ConnectionColActions = "ACCIONES"
	locale.ConnectionSyncLocal = "Local"
	locale.ConnectionSyncCloud = "Nube"
	locale.MobileColAction = "ACCION"
	locale.ConnectionNameField = "Nombre"
	locale.ConnectionLANPlaceholder = "Direccion LAN"
	locale.ConnectionTSPlaceholder = "Direccion Tailscale"
	locale.AwaitingConnection = "Esperando conexion..."
	locale.FirmwarePromoTitle = "USBridge Firmware"
	locale.FirmwarePromoSubtitle = "Convierte tu placa en un KVM de hardware"
	locale.FirmwarePromoTrial = "Descargar"
	locale.FirmwarePromoFeatureBIOS = "BIOS-in-terminal (OCR)"
	locale.FirmwarePromoFeatureLatency = "Video de ultra baja latencia"
	locale.FirmwarePromoFeatureLatencyMobile = "Video de ultra baja latencia"
	locale.FirmwarePromoFeatureScripts = "Scripts de automatizacion"
	locale.FirmwarePromoFeatureSnapshot = "Snapshot inmutable"
	locale.FirmwarePromoFeatureL0 = "Acceso host de capa 0"
	locale.FirmwarePromoSDCardOnly = "Solo SD Card"
	locale.FirmwarePromoSDCardEMMC = "SD Card / eMMC"
	locale.Devices = "Dispositivos"
	locale.DevicesSectionStorage = "Almacenamiento"
	locale.DevicesSectionBackup = "Dispositivo de respaldo"
	locale.DevicesSectionControl = "Consola de control"
	locale.DevicesSectionConnectivity = "Conectividad"
	locale.LocalDrives = "Unidades locales"
	locale.NetworkDrives = "Unidades de red"
	locale.MountButton = "Montar"
	locale.UnmountButton = "Desmontar"
	locale.RefreshButton = "Actualizar"
	locale.LoadingFromCloud = "Cargando desde la nube"
	locale.StatusConnected = "Conectado"
	locale.StatusDisconnected = "Desconectado"
	locale.StatusConnecting = "Conectando..."
	locale.StatusError = "Error"
	locale.Apply = "Aplicar"
	locale.Cancel = "Cancelar"
	locale.Yes = "Si"
	locale.No = "No"
	locale.Error = "Error"
	locale.Information = "Informacion"
	locale.Confirmation = "Confirmacion"
	locale.TailscaleLogoutConfirm = "Deseas cerrar sesion en Tailscale?"
	locale.TailscaleRegisterLabel = "Registrar en Tailscale"
	locale.Success = "Exito"
	locale.Done = "Hecho"
	locale.Close = "Cerrar"
	locale.ConnectionTitle = "Conexion"
	locale.UpdateAvailableTitle = "Actualizacion disponible"
	locale.UpdateAvailableMessage = "La version %s esta lista para instalar. Tienes %s."
	locale.UpdateNowButton = "Actualizar"
	locale.UpdateLaterButton = "Ahora no"
	locale.UpdateDownloadingTitle = "Actualizando…"
	locale.UpdateDownloadingMessage = "Descargando la version %s…"
	locale.WhatsNewTitle = "Novedades"
	locale.WhatsNewSubtitle = "Las ultimas funciones, passthrough de hardware y mejoras de rendimiento."
	locale.WhatsNewGitHub = "Ver changelog completo en GitHub"
	locale.WhatsNewGotIt = "Entendido"
	locale.VideoQualitySettings = "Configuracion de calidad de video"
	locale.Resolution = "Resolucion"
	locale.FrameRate = "Frecuencia"
	locale.StreamMode = "Modo de transmision"
	locale.StartVideo = "Iniciar"
	locale.SettingsAction = "Configuracion"
	locale.FullscreenAction = "Pantalla completa"
	locale.Language = "Idioma"
	locale.LanguageEnglish = "English"
	locale.LanguageSpanish = "Spanish"
	locale.LanguageUkrainian = "Ukrainian"
	locale.DeviceKeyboard = "Teclado"
	locale.DeviceTouchPad = "TouchPad"
	locale.DeviceMouse = "Raton"
	locale.DeviceTouch = "Tactil"
	locale.DeviceAbsolute = "Absoluto"
	locale.DeviceAbsoluteLeft2 = "Abs I/2"
	locale.DeviceVirtualCursor = "Cursor"
	locale.DeviceGyroMouse = "GyroMouse"
	locale.DeviceAbsoluteRight2 = "Abs D/2"
	locale.DeviceNetworkCard = "Tarjeta de red (RNDIS)"
	locale.ShowMouseCursor = "Mostrar ratón"
	locale.ClipboardSyncEnabled = "Portapapeles compartido"
	locale.ClipboardSend = "Enviar portapapeles"
	locale.ClipboardReceive = "Obtener portapapeles"
	locale.ClipboardAutoSync = "Sincronización automática"
	locale.ClipboardNotConnected = "El portapapeles no está conectado"
	locale.ClipboardEmpty = "El portapapeles está vacío"
	locale.KeyboardInputKeys = "Teclas (distribución del host)"
	locale.KeyboardInputText = "Caracteres (distribución local)"
	locale.KeyboardInputClipboard = "Portapapeles (pegar texto)"
	locale.RemoteKeyboardLayout = "Distribución del equipo: %s"
	locale.RemoteKeyboardLayoutAuto = "Igual que este equipo"
	locale.DeepLinkServerAddress = "Direccion del servidor:"
	locale.DeepLinkToken = "Master Key:"
	locale.DeepLinkConnectPrompt = "Deseas conectarte a este servidor?\n\nElige una accion:"
	locale.DeepLinkConnect = "Conectar"
	locale.DeepLinkSave = "Guardar"
	locale.VirtualKeyboard = "Teclado virtual"
	locale.WindowSizeChip = "Tamano"
	locale.WindowSizeDesktop = "Desktop"
	locale.WindowSizeCompact = "Compacto"
	locale.WindowSizeScale = "Escala"
	locale.WindowSizeScaleOff = "En Compacto"
	locale.FullscreenWindowTitle = "USBridge - Pantalla completa"
	locale.PCPanelPowerTitle = "Encendido"
	locale.PCPanelResetTitle = "Reinicio"
	locale.BackupFlashDisconnectSnapshotConfirm = "Hay un snapshot montado. Al montar el backup flash se desmontara."
	locale.ConnectionBadgeUnknown = "Otro"
	locale.ConnectionBadgeUnknownShort = "Otro"
	locale.MenuPowerReset = "Energia"
	locale.MenuInfo = "Info"
	locale.MenuCommunity = "Comunidad"
	locale.MenuAccount = "Cuenta"
	locale.MenuWebsite = "Sitio"
	locale.TabLabelControl = "Control"
	locale.TabLabelDevices = "Devices"
	locale.TabLabelSnapshots = "Snapshots"
	locale.TabLabelScripts = "AI y Scripts"
	locale.TabScripts = "AI y Scripts"
	locale.AccountTitle = "Cuenta"
	locale.AccountWaitingGoogle = "Espera el login de Google en tu navegador..."
	locale.AccountSignedInAs = "Sesion de"
	locale.AccountForgotPassphrase = "Olvidaste passphrase? "
	locale.AccountResetIt = "Resetear"
	locale.AccountLogOut = "Salir"
	locale.AccountDelete = "Eliminar cuenta"
	locale.AccountDeleteConfirmTitle = "Eliminar cuenta?"
	locale.AccountDeleteConfirmMsg = "Eliminar permanentemente tu cuenta, conexiones sincronizadas y datos en la nube? Esta accion no se puede deshacer."
	locale.AccountDeleting = "Eliminando..."
	locale.AccountDeleteFailed = "Fallo al eliminar cuenta: %v"
	locale.AccountLicenseManager = "Gestor de licencias"
	locale.AccountLicenseManagerShort = "Licencia"
	locale.AccountLicenseManagerHint = "Reasigna una licencia o consulta las fechas de pago."
	locale.AccountLoginIntro = "Entra para sincronizar tus conexiones guardadas entre dispositivos."
	locale.AccountLoginGoogle = "Entrar con Google"
	locale.AccountConnectionsSync = "Sync de conexiones"
	locale.AccountSyncOn = "on"
	locale.AccountSyncOff = "off"
	locale.AccountSyncOnDesc = "Sync cifrado de extremo a extremo de tus conexiones entre devices."
	locale.AccountAutoSyncNew = "Sincronizar conexiones nuevas a la nube automaticamente"
	locale.AccountResetWarn = "El reset empieza de cero: las conexiones de este device pisan lo sincronizado con el passphrase viejo -- esos datos quedan ilegibles. Introduce uno nuevo:"
	locale.AccountNewPassphrase = "Nuevo sync passphrase"
	locale.AccountResetOverwrite = "Reset y reemplazar"
	locale.AccountResetting = "Reseteando..."
	locale.AccountResetFailed = "Reset fallido: %v"
	locale.AccountCheckingPassphrase = "Comprobando passphrase..."
	locale.AccountWrongPassphrase = "Passphrase incorrecta: no descifra las conexiones sincronizadas de esta cuenta."
	locale.AccountSetPassphraseHint = "Pon un sync passphrase para sincronizar conexiones entre devices (no se envia a servidores):"
	locale.AccountPassphrasePlaceholder = "Sync passphrase"
	locale.AccountSetPassphrase = "Poner passphrase"
	locale.AccountLoginTimeout = "No se completo el login — prueba \"Entrar\" otra vez."
	locale.AccountSessionExpired = "La sesion expiro — las conexiones no se sincronizan. Sal y vuelve a entrar."
	locale.AccountSyncFailed = "Fallo la sincronizacion de conexiones, se reintentara: %s"
	locale.AccountLoginExpired = "El enlace de login expiro — pulsa \"Entrar\" otra vez."
	locale.TailscaleSignInGoogle = "Entrar con Google"
	locale.TailscaleSignOut = "Salir"
	locale.AgentCatalogSubtitle = "Instala el host service en la maquina que quieres controlar."
	locale.AgentCatalogFooterHint = "El Agent se instala en la maquina objetivo, no en este client."
	locale.AgentFeatLowLatency = "Streaming de ultra baja latencia"
	locale.AgentFeatClipboard = "Portapapeles compartido"
	locale.AgentFeatMultiMonitor = "Soporte multi-monitor"
	locale.AgentFeatVirtualDisplay = "Display virtual"
	locale.AgentFeatWebClient = "Cliente web en el browser"
	locale.AgentFeatPreLogin = "Acceso Windows pre-login"
	locale.AgentFeatFastConnect = "Fast connect"
	locale.AgentFeat444 = "Fidelidad de color 4:4:4"
	locale.AgentFeatUSB = "Emulacion USB"
	locale.AgentFeatWacom = "Soporte de tablet Wacom"
	locale.AgentFeatRecording = "Grabacion de sesion y audit logs"
	locale.AgentFeatCompanyRollout = "Pensado para rollout en la empresa"
	locale.AgentChipBasic = "+ Basic"
	locale.AgentChipPro = "+ Pro"
	locale.VideoCodec = "Codec"
	locale.VideoLowLatencyFmt = "Baja latencia (%.1f %s)"
	locale.VideoHighFidelityFmt = "Alta fidelidad (%.1f %s)"
	locale.VideoParameters = "Parametros de video"
	locale.PairingPINTitle = "Emparejamiento"
	locale.PairingPINMessage = "Introduce este PIN en el host: en la ventana del agente USBridge pulsa + junto a Moonlight, o en la página de emparejamiento del streamer."
	locale.PairingPINWaiting = "Esperando a que el host lo acepte..."
	locale.OtherSettings = "OTROS AJUSTES"
	locale.NetGraphSize = "Tamano"
	locale.NetGraphBackground = "Fondo"
	locale.EnableVSync = "VSync"
	locale.EnableVSyncHint = "Sincroniza los fotogramas con la pantalla para evitar tearing en movimiento rapido."
	locale.EnableVSyncBadge = "Recomendado"
	locale.AMDFSR = "AMD FSR 1.0 Upscaler"
	locale.AMDFSRHint = "Mejora la nitidez de la imagen cuando la transmision va a baja resolucion."
	locale.AMDFSRBadge = "Nuevo"
	locale.AIVision = "Overlay AI Vision"
	locale.AIVisionHint = "Muestra sobre el video lo que detecta ui.parse() (cajas + IDs hex). Es para depurar: scripts y agentes de IA funcionan sin el."
	locale.AIVisionBadge = "Debug"
	locale.Color444Hint = "Croma 4:4:4 completa en vez de 4:2:0: texto mas nitido, mas bitrate."
	locale.Color444UnavailableHint = "La GPU remota no puede codificar HEVC 4:4:4 — requiere hardware GPU 4:4:4 o el codec PyroWave."
	locale.Color444UnavailableMessage = "Esta GPU remota no puede codificar HEVC 4:4:4. Requiere hardware GPU 4:4:4 o el codec PyroWave."
	locale.Color444DecodeUnavailableHint = "El decodificador de este dispositivo no reproduce HEVC 4:4:4 — se usa 4:2:0."
	locale.Color444DecodeUnavailableMessage = "El host puede codificar HEVC 4:4:4, pero el decodificador de video de este dispositivo no. Es un limite de este dispositivo."
	locale.Color444RequiresH265Hint = "No disponible para este codec — requiere H.265 (con hardware GPU 4:4:4) o el codec PyroWave."
	locale.HdrHint = "Flujo HDR (BT.2020, PQ) en vez de SDR: luces mas brillantes en pantalla HDR."
	locale.HdrUnavailableHint = "Este host remoto no ofrece encode HDR. Requiere hardware HEVC Main10 o el codec PyroWave."
	locale.HdrUnavailableMessage = "HDR es un camino de encode distinto de 4:4:4: el host remoto debe ofrecer HDR. Hoy: Mac Apple Silicon (VideoToolbox), PC Windows/Linux con GPU NVIDIA (NVENC) o el codec PyroWave. Es un limite de hardware, no de licencia -- HDR es gratis."
	locale.HdrClientUnsupportedHint = "El host puede enviar HDR, pero este dispositivo o pantalla no admite salida HDR10 ahora mismo."
	locale.HdrRequiresH265Hint = "No disponible para este codec — requiere H.265 (con hardware 10-bit) o el codec PyroWave."
	locale.VideoJPEGRTPHint = "JPEG RTP: MJPEG se reenvia; YUYV se codifica a JPEG antes de enviar."
	locale.VideoRawYUYVHint = "RAW YUYV: video sin comprimir por RTP. Solo en enlaces locales rapidos."
	locale.VideoModeH264Description = "UVC capture → H.264 encode → RTP/UDP"
	locale.VideoModeH265Description = "Encode HEVC hardware -- mejor calidad a menor bitrate"
	locale.VideoModeAV1Description = "Encode AV1 hardware -- mejor compresion (Apple Silicon)"
	locale.VideoModeJPEGDescription = "MJPEG directo / YUYV encode → RTP"
	locale.VideoModeRawYUYVDescription = "YUYV (sin comprimir) → RTP → Direct Render"
	locale.DevicesMountNewISO = "Montar ISO"
	locale.DevicesMount = "Montar"
	locale.DevicesEmptyAudio = "Sin audio"
	locale.UplinkMicrophone = "Micrófono → PC remoto"
	locale.UplinkMIDIPrefix = "MIDI → PC remoto: "
	locale.UplinkCameraPrefix = "Cámara → PC remoto: "
	locale.UplinkMicFailed = "No se pudo abrir el micrófono: %s"
	locale.UplinkMicAuto = "Auto"
	locale.UplinkMicAccessOff = "Windows no permite que las aplicaciones usen el micrófono. Activa el acceso al micrófono (y \"Permitir que las aplicaciones de escritorio accedan al micrófono\") en Configuración → Privacidad y seguridad → Micrófono y vuelve a activar el micrófono."
	locale.UplinkMicAccessOffMacOS = "macOS no permite que USBridge use el micrófono. Activa USBridge en Ajustes del Sistema → Privacidad y seguridad → Micrófono y vuelve a activar el micrófono."
	locale.UplinkMicAccessOffIOS = "USBridge no tiene permiso para usar el micrófono. Activa Micrófono en la página de esta app en Ajustes y vuelve a activar el micrófono."
	locale.UplinkMicAccessOffAndroid = "USBridge no tiene permiso para usar el micrófono. Permite Micrófono en Información de la app → Permisos y vuelve a activar el micrófono."
	locale.UplinkMicOpenSettings = "Abrir Configuración"
	locale.DevicesEmptyStorage = "Sin storage ni ISO"
	locale.DevicesEmptyUSB = "Sin USB"
	locale.DevicesCardUSBPassthrough = "USB-Passthrough"
	locale.DevicesHardwareOnly = "Solo hardware"
	locale.DevicesUSBEndpoints = "Endpoints USB"
	locale.DevicesUSBEndpointsFree = "%d IN · %d OUT libres"
	locale.DevicesUSBEndpointsNoRoomTitle = "No hay endpoints USB suficientes"
	locale.DevicesUSBEndpointsNoRoom = "%s necesita %s, pero en el puerto USB de este KVM solo quedan %s.\n\nEn uso ahora:\n%s\n\nApaga alguno para hacer sitio."
	locale.DevicesUSBEndpointKinds = map[string]string{
		"keyboard": "Teclado", "mouse_relative": "Raton", "mouse_absolute": "Raton",
		"gamepad": "Mando", "rndis": "Tarjeta de red", "setup_net": "Tarjeta de red (configuracion)",
		"drive": "Disco", "mtp": "Copias (MTP)", "usbaudio": "Sonido USB", "midi": "MIDI",
		"microphone": "Microfono", "uvc": "Cámara", "serial": "Consola serie", "clone": "Dispositivo clonado", "other": "Otro",
	}
	locale.DevicesUSBEndpointsChipTip = "Ocupa %s de los endpoints USB del KVM. El KVM tiene %d IN + %d OUT en total; libres ahora: %s."
	locale.DevicesUSBEndpointsChipNoRoom = "Necesita %s, pero en el puerto USB del KVM solo quedan %s. Apaga antes uno de estos: %s."
	locale.DevicesUSBEndpointsChipShared = "Comparte el puerto MIDI que ya esta en el bus USB: no ocupa mas endpoints."
	locale.DevicesZadigTitle = "No aparece tu dispositivo?"
	locale.DevicesZadigMessage = "Si el dispositivo USB no esta en esta lista, instala Zadig y asignale el controlador WinUSB. Al volver a conectarlo, aparecera aqui."
	locale.DevicesZadigDownload = "Descargar Zadig"
	locale.DevicesUSBHelpTitle = "USB-Passthrough en Windows"
	locale.DevicesUSBHelpText = "Teclados, ratones, lápices y otros dispositivos HID, así como los mandos Xbox, se reenvían sin configuración adicional.\n\nPara reenviar en bruto cualquier otro dispositivo (almacenamiento, adaptadores, hardware propio), Windows debe usar para él el controlador WinUSB. Sustituye el controlador del dispositivo por WinUSB con Zadig: primero abre Options → List All Devices (Zadig oculta por defecto los dispositivos que ya tienen un controlador, así que la mayoría de candidatos a USB en bruto no aparecerán si no lo haces), luego selecciona el dispositivo, elige WinUSB como controlador de destino y pulsa Replace Driver. Si el dispositivo era un dispositivo HID, desaparecerá de la lista HID en cuanto se asigne WinUSB y pasará a aparecer como dispositivo USB en bruto — es normal, pero también significa que Windows ya no podrá usarlo con normalidad hasta que vuelvas a asignar el controlador original.\n\nReinstala el controlador original en el Administrador de dispositivos para volver al uso normal."
	locale.DevicesUSBHelpOpenZadig = "Abrir sitio de Zadig"
	locale.DevicesEmptyNetwork = "Sin bridge de red"
	locale.DevicesEmptyBackup = "Sin backup"
	locale.DevicesCardNetwork = "Network"
	locale.DevicesCardBackups = "Backups"
	locale.SnapshotsTitle = "Snapshots"
	locale.SnapshotsHeaderSubtitle = "Puntos de restore inmutables. Monta uno sin cambiar el original."
	locale.SnapshotsHeaderSubtitleMobile = "Puntos de restore. Monta sin cambiar el original."
	locale.SnapshotsCountFmt = "%d Snapshots"
	locale.SnapshotsColDate = "FECHA"
	locale.SnapshotsColSize = "TAM."
	locale.SnapshotsMountBackupFlash = "Montar backup flash"
	locale.SnapshotsStatusAvailable = "Disponible"
	locale.SnapshotsStatusMounted = "Montado"
	locale.ScriptsMCPSubtitle = "Endpoint MCP firmado local."
	locale.ScriptsAutomationTitle = "Scripts"
	locale.ScriptsAutomationSubtitle = "Jobs Starlark en el device."
	locale.ScriptsCountFmt = "%d Scripts"
	locale.ScriptsColSource = "ORIGEN"
	locale.ScriptsNewEMMC = "Nuevo (eMMC)"
	locale.ScriptsNewSD = "Nuevo (SD Card)"
	locale.PCPanelPowerControls = "Power controls"
	locale.PCPanelPowerHardwareOnly = "Power controls solo en hardware USBridge."
	locale.PCPanelAction = "Accion"
	locale.PCPanelHoldToConfirm = "Mantener"
	locale.PCPanelDuration = "Duracion"
	locale.PCPanelShortHold = "Corto (0s)"
	locale.PCPanelLongHold = "Largo (10s)"
	locale.PCPanelPowerOff = "Apagar"
	locale.ConnectingDevice = "conectando"
	locale.SnapshotsEmpty = "Sin snapshots"
	locale.ScriptsEmpty = "Sin scripts"
	locale.ScriptsLocalEndpoint = "Local endpoint"
	locale.ScriptsLocalModels = "Modelos local"
	locale.ScriptsDownloadModels = "Descargar modelos (~88 MB)"
	locale.ScriptsDownloadingModels = "Descargando modelos…"
	locale.ScriptsStateIdle = "Idle"
	locale.ScriptsStateStopped = "Parado"
	locale.ScriptsStateRunning = "Activo"
	locale.MenuBenchmark = "Ejecutar benchmark"
	locale.MenuKVMSettings = "Ajustes del KVM"
	locale.MenuClientSettings = "Ajustes del cliente"
	locale.TailscaleServerTitle = "Servidor de Tailscale"
	locale.TailscaleServerTailscale = "Tailscale"
	locale.TailscaleServerHeadscale = "Mi propio Headscale"
	locale.TailscaleServerAddress = "Direccion del servidor"
	locale.TailscaleServerHint = "Cada servidor guarda su propio inicio de sesion: tras cambiar, inicia sesion una vez; al volver se recupera el anterior. Los agentes en tu Headscale sirven HTTPS con un certificado autofirmado en sus direcciones IP."
	locale.TailscaleServerNeedURL = "Introduce la direccion de tu Headscale."
	locale.ScrollSpeed = "Desplazamiento con dos dedos"
	locale.VideoRenderer = "Renderizador de vídeo"
	locale.DisplayServer = "Servidor gráfico"
	locale.RendererAuto = "Automático"
	locale.RendererSoftware = "Software (CPU)"
	locale.RendererGDI = "GDI (software)"
	locale.RendererHintLinux = "El renderizador se aplica a la próxima transmisión; el servidor gráfico, al reiniciar el cliente."
	locale.PhaseSync = "Sincronizar los fotogramas con esta pantalla"
	locale.SwapWinAlt = "Intercambiar Win y Alt"
	locale.SwapWinAltHint = "Win actúa como Alt en el host, y Alt como Win. Con un teclado de PC y un host Mac, Command (Win) queda junto a la barra espaciadora, como en un teclado Mac."
	locale.KeepAwakeMouse = "Mantener activo: mover el ratón"
	locale.KeepAwakeShift = "Mantener activo: pulsar Mayús"
	locale.KeepAwakeAfterSeconds = "Tras %d s de inactividad"
	locale.KeepAwakeAfterMinutes = "Tras %d min de inactividad"
	locale.PhaseSyncHint = "Menor latencia: el host programa cada fotograma para que llegue justo antes de que esta pantalla se actualice. Funciona cuando el host tiene una fuente rápida, como una pantalla virtual de 240 Hz o más. Sin efecto con VSync desactivado o en X11 de Linux."
	locale.RendererHintWindows = "Se aplica al reiniciar el cliente."
	locale.RendererHintMac = "Se aplica a la próxima transmisión."
	locale.KVMNetEthernet = "Ethernet"
	locale.KVMNetWiFi = "Wi-Fi"
	locale.KVMEventLog = "Registro de eventos"
	locale.KVMTailscaleSignIn = "Iniciar sesión"
	locale.KVMTailscaleKey = "Clave de autenticación (opcional)"
	locale.KVMTailscaleLogout = "Cerrar sesión"
	locale.KVMTailscaleOff = "Sin sesión"
	locale.KVMTailscaleWaiting = "Termina el inicio de sesión en el navegador"
	locale.KVMNetSection = "Sección"
	locale.KVMNetConnected = "Conectado"
	locale.KVMNetNoCable = "Sin cable"
	locale.KVMNetNotConnected = "No conectado"
	locale.KVMNetConnecting = "Conectando..."
	locale.KVMNetAddressMode = "Dirección"
	locale.KVMNetDHCP = "Automática (DHCP)"
	locale.KVMNetStatic = "Estática"
	locale.KVMNetIP = "Dirección IP"
	locale.KVMNetNetmask = "Máscara de red"
	locale.KVMNetGateway = "Puerta de enlace"
	locale.KVMNetDNS = "DNS"
	locale.KVMNetApply = "Aplicar"
	locale.KVMNetApplied = "Guardado y aplicado. Si cambió la dirección del KVM, vuelve a conectarte a la nueva."
	locale.KVMNetNoEthernet = "Esta placa no tiene puerto Ethernet."
	locale.KVMNetNoWiFi = "Esta placa no tiene Wi-Fi."
	locale.KVMWiFiScan = "Buscar"
	locale.KVMWiFiScanning = "Buscando..."
	locale.KVMWiFiNetwork = "Red"
	locale.KVMWiFiPassword = "Contraseña"
	locale.KVMWiFiConnect = "Conectar"
	locale.KVMWiFiDisconnect = "Desconectar"
	locale.KVMWiFiForget = "Olvidar"
	locale.KVMWiFiNoNetworks = "No se encontraron redes"
	locale.KVMWiFiPickNetwork = "Primero busca y elige una red"
	locale.KVMEventsRefresh = "Actualizar"
	locale.KVMEventsEmpty = "Aún no hay eventos"
	locale.KVMPower = "Energía y rendimiento"
	locale.KVMInfo = "Información"
	locale.KVMPowerNone = "Esta placa no tiene ajustes de energía."
	locale.KVMPowerStock = "de fábrica"
	locale.KVMUpdates = "Actualizaciones"
	locale.KVMUpdateVersion = "Instalado"
	locale.KVMUpdateCheck = "Buscar actualizaciones"
	locale.KVMUpdateCommit = "Confirmar actualización"
	locale.KVMUpdateHint = "El KVM descarga e instala la actualización que encuentre y se reinicia en ella (A/B, con reversión)."
	locale.KVMSDCard = "Tarjeta SD"
	locale.KVMSDNone = "No hay tarjeta SD en la ranura"
	locale.KVMSDUsage = "Usado %s de %s (%s)"
	locale.KVMSDFormat = "Formatear tarjeta SD"
	locale.KVMSDFormatConfirm = "¿Borrar todo en la tarjeta SD y prepararla como almacenamiento de copias (btrfs con instantáneas)?"
	locale.KVMReboot = "Reiniciar KVM"
	locale.KVMRebootConfirm = "¿Reiniciar el KVM? Vídeo, teclado, ratón y discos se pierden durante un minuto. El PC sigue funcionando."
	locale.KVMRebooting = "Reiniciando… vuelve a conectar en un minuto."
	locale.KVMSDFormatBlocked = "No se permite formatear: %s"
	locale.KVMSDFormatting = "Formateando: %s"
	locale.KVMSnapQuiet = "Instantánea tras estos segundos sin escrituras"
	locale.KVMSnapMaxInterval = "Instantánea al menos cada N minutos mientras se escribe"
	locale.KVMSave = "Guardar"
	locale.BenchTitle = "Benchmark de streamers"
	locale.BenchHint = "Cada streamer seleccionado se activa en el host, se inicia desde cero y muestra el mismo vídeo dinámico con el Net Graph activo. El arranque se mide aparte; el vídeo empieza cuando el stream ya está en marcha."
	locale.BenchDuration = "Medir cada streamer durante"
	locale.BenchMonitor = "Monitor del host (captura + vídeo de prueba)"
	locale.BenchCodec = "Códec"
	locale.BenchCodecSaved = "Como en los ajustes de vídeo"
	locale.BenchFPS = "Frecuencia de fotogramas"
	locale.BenchFPSSaved = "Como en los ajustes de vídeo"
	locale.BenchResolution = "Resolución"
	locale.BenchResolutionSaved = "Como en los ajustes de vídeo"
	locale.BenchMonitorPrimary = "principal"
	locale.BenchDisplay = "Pantalla"
	locale.BenchDisplayAsIs = "Tal cual (monitor real)"
	locale.BenchDisplayVirtual = "Pantalla virtual"
	locale.BenchNotInstalled = "no instalado en el host"
	locale.BenchNeedOne = "Selecciona al menos un streamer."
	locale.BenchStart = "Iniciar"
	locale.BenchFooterBusy = "midiendo streamers"
	locale.BenchStepStatus = "Consultando al host…"
	locale.BenchStepPrepare = "Preparando el vídeo de prueba en el host…"
	locale.BenchStepSwitch = "%s: cambiando el streamer del host…"
	locale.BenchStepStart = "%s: iniciando el stream…"
	locale.BenchStepVideo = "%s: iniciando el vídeo de prueba…"
	locale.BenchStepRecord = "%s: midiendo, quedan %d s"
	locale.BenchStepRestore = "Restaurando el streamer anterior…"
	locale.BenchFailed = "El benchmark falló"
	locale.BenchResultsTitle = "Resultados del benchmark"
	locale.BenchSavedTo = "Guardado en %s"
	locale.BenchSaveResults = "Descargar resultados…"
	locale.BenchSaveResultsDone = "Resultados guardados en %s"
	locale.BenchSaveResultsFailed = "No se pudieron guardar los resultados: %v"
	locale.BenchShareResults = "Compartir resultados…"
	locale.BenchStalls = "Todas las congelaciones"
	locale.BenchNoStalls = "sin congelaciones"
	locale.MenuHotkeys = "Atajos de teclado"
	locale.HotkeysTitle = "Ctrl+Alt+Shift + tecla"
	locale.HotkeyQuit = "Detener la transmisión"
	locale.HotkeyFullscreen = "Pantalla completa"
	locale.HotkeyStats = "Mostrar / ocultar estadísticas (Net Graph)"
	locale.HotkeyMouseMode = "Cambiar modo de ratón (absoluto / captura)"
	locale.HotkeyMouseRelease = "Liberar el modo Captura al modo absoluto (solo hace algo si está capturado)"
	locale.HotkeyCursor = "Mostrar / ocultar el cursor del host"
	locale.HotkeyPaste = "Escribir el texto del portapapeles en el host"
	locale.HotkeyMic = "Activar / desactivar micrófono → PC remoto"
	locale.HotkeyMicToastOn = "Micrófono → PC remoto: ACTIVADO"
	locale.HotkeyMicToastOff = "Micrófono → PC remoto: DESACTIVADO"
	locale.HotkeyDisplays = "Cambiar el monitor del host (Sunshine)"
	locale.HotkeysNote = "Las teclas se reconocen por posición: funcionan con cualquier distribución."
	locale.HotkeyLeaveFullscreen = "Salir de pantalla completa (Esc solo va al host)"
	locale.HotkeyFKeysMac = "F1 … F12 al host"
	locale.FullscreenExitHint = "Ctrl+Alt+Shift+X, F11 o Ctrl+Esc: salir de pantalla completa"
	locale.FullscreenExitSwipe = "Desliza desde el borde izquierdo para salir de pantalla completa"
	locale.FullscreenExitHintMac = "Ctrl+Option+Shift+X o Ctrl+Esc: salir de pantalla completa"
	return locale
}

// UK returns the Ukrainian locale.
func UK() *LocalizedStrings {
	locale := EN()
	locale.SavedConnections = "З'єднання"
	locale.EditConnectionTitle = "Редагувати з'єднання"
	locale.AddConnectionTitle = "Додати з'єднання"
	locale.AddNewDeviceTitle = "Додати новий пристрій"
	locale.PromoBenefitsTitle = "Переваги, які ви отримаєте"
	locale.PromoFeatureBIOS = "BIOS-in-Terminal"
	locale.PromoFeatureSnapshots = "Snapshots"
	locale.PromoFeaturePowerControl = "Power Control"
	locale.PromoFeatureL0Control = "L0 Control"
	locale.DeleteButton = "Видалити"
	locale.DeepLinkConnect = "Підключити"
	locale.DeepLinkSave = "Зберегти"
	locale.DeleteConnectionTitle = "Видалити з'єднання"
	locale.Language = "Мова"
	locale.LanguageEnglish = "Англійська"
	locale.LanguageSpanish = "Іспанська"
	locale.LanguageUkrainian = "Українська"
	locale.SettingsAction = "Налаштування"
	locale.FullscreenAction = "На весь екран"
	locale.DeviceKeyboard = "Клавіатура"
	locale.DeviceMouse = "Миша"
	locale.DeviceTouch = "Дотик"
	locale.DeviceAbsolute = "Абсолютний"
	locale.DeviceAbsoluteLeft2 = "Абс Л/2"
	locale.DeviceAbsoluteRight2 = "Абс П/2"
	locale.DeviceVirtualCursor = "Курсор"
	locale.DeviceGyroMouse = "ГіроМиша"
	locale.Close = "Закрити"
	locale.Cancel = "Скасувати"
	locale.Yes = "Так"
	locale.No = "Ні"
	locale.TailscaleLogoutConfirm = "Вийти з Tailscale?"
	return locale
}

// UKProper returns the Ukrainian locale.
func UKProper() *LocalizedStrings {
	locale := EN()
	locale.AppTitle = "Клієнт USBridge"
	locale.PlayoutBufferHint = "Притримує кожен кадр рівно настільки, щоб кадри доходили на екран так само рівно, як хост їх захопив. Підлаштовується під мережу; правіше -- більше кадрів вчасно на поганому Wi-Fi чи мобільному, ціною затримки."
	locale.PlayoutBufferLevelNames = [5]string{"Вимк.", "Низька", "Баланс", "Плавно", "Найплавніше"}
	locale.PlayoutBufferLowEnd = "Мінімальна затримка"
	locale.PlayoutBufferSmoothEnd = "Найплавніше"
	locale.FecAuto = "Авто"
	locale.VideoSource = "Екран"
	locale.VideoSourceWholeFrame = "Весь кадр"
	locale.VideoSourceCustom = "Інший…"
	locale.VideoSourceAuto = "Авто"
	locale.VideoSourceAutoDetail = "обрізає чорні смуги навколо екрана"
	locale.VideoSourceWholeFrameDetail = "без обрізання"
	locale.VideoSourceWidth = "Ширина"
	locale.VideoSourceHeight = "Висота"
	locale.VideoSourceRect = "Точна область, % кадру: x, y, w, h (необов'язково)"
	locale.VideoSourceHint = "Власна роздільність монітора або точна область у % кадру."
	locale.WiFiInterferenceTitle = "Перешкоди Wi-Fi"
	locale.WiFiInterferenceHint = "Відео смикається, бо Wi-Fi постійно перемикається на AirDrop/Continuity для пристроїв Apple поруч. Вимкніть Bluetooth на цьому iPhone (Параметри → Bluetooth) або Handoff і AirDrop на Mac і Apple TV поруч."
	locale.ServerAddress = "Адреса сервера"
	locale.Token = "Master Key"
	locale.ConnectButton = "Підключити"
	locale.DisconnectButton = "Відключити"
	locale.DisconnectAllButton = "Відключити все"
	locale.VideoStreamActiveButton = "Відкрити керування"
	locale.TabDevices = "Пристрої"
	locale.TabControl = "Керування"
	locale.TabSnapshots = "Знімки"
	locale.ConnectionManager = "Менеджер з'єднань"
	locale.SavedConnections = "З'єднання"
	locale.ConnectionManagement = "Керування з'єднаннями"
	locale.ConnectionHeroEyebrow = "ДОСТУП USBRIDGE"
	locale.ConnectionPanelHint = "Запустіть збережений профіль або створіть новий."
	locale.EditConnectionTitle = "Редагувати з'єднання"
	locale.AddConnectionTitle = "Додати з'єднання"
	locale.AddNewDeviceTitle = "Додати новий пристрій"
	locale.NoSavedConnections = "Ще немає збережених з'єднань"
	locale.NoSavedConnectionsHint = "Скористайтеся QR або додайте з'єднання вручну."
	locale.PromoBenefitsTitle = "Переваги, які ви отримаєте"
	locale.PromoFeatureBIOS = "BIOS-in-Terminal"
	locale.PromoFeatureSnapshots = "Snapshots"
	locale.PromoFeaturePowerControl = "Power Control"
	locale.PromoFeatureL0Control = "L0 Control"
	locale.OnboardingStepConnect = "Підключіть USB-C до цільового хоста для живлення та HID. Підключіть HDMI до пристрою захоплення."
	locale.OnboardingStepIP = "Відкрийте налаштування мережі та підключіть пристрій до вашої мережі."
	locale.OnboardingStepScan = "Відскануйте QR-код Master Key або введіть IP і Master Key вручну."
	locale.SaveButton = "Зберегти"
	locale.DeleteButton = "Видалити"
	locale.DeleteConnectionTitle = "Видалити з'єднання"
	locale.DeleteConnectionConfirm = "Ви впевнені, що хочете видалити з'єднання \"%s\"?"
	locale.ConnectingToConnection = "Підключення до \"%s\"…"
	locale.ConnectionsHeaderSubtitle = "Ваші сесії віддаленого робочого столу та керування обладнанням."
	locale.ConnectionsHeaderSubtitleMobile = "Ваші сесії віддаленого керування."
	locale.ViewModeGrid = "Сітка"
	locale.ViewModeList = "Список"
	locale.AddNewConnectTitle = "Нове з'єднання"
	locale.AddConnectHintLine1 = "Відскануйте QR-код або вставте посилання"
	locale.AddConnectHintLine2 = "щоб додати hardware або software agent"
	locale.ScanQR = "Сканувати QR"
	locale.PasteLink = "Посилання"
	locale.AddOverUSB = "Через USB"
	locale.AddOverUSBSearching = "Шукаю KVM через USB..."
	locale.AddOverUSBDone = "Отримано від KVM через USB"
	locale.AddressViaEthernet = "Ethernet"
	locale.AddressViaUSB = "USB-кабель"
	locale.AddressOtherChoices = "Інші адреси"
	locale.AddOverUSBNotFound = "KVM через USB не знайдено.\n\nПідключіть USB-кабель KVM до цього комп'ютера й зачекайте кілька секунд після ввімкнення: з'явиться новий мережевий адаптер (без драйверів у Windows 10/11, macOS і Linux).\n\nВже налаштований KVM цього більше не пропонує: підключайтеся через мережу або скиньте його до заводських налаштувань."
	locale.AddOverUSBClaimed = "цей KVM вже налаштовано, його майстер-ключ видано. Якщо це були не ви, скиньте KVM до заводських налаштувань."
	locale.AddOverUSBWindowClosed = "KVM видає ключ лише протягом перших 30 хвилин після ввімкнення. Вимкніть і ввімкніть його знову й спробуйте ще раз."
	locale.AddOverUSBBrowserHTTP = "У браузері «Через USB» працює в клієнті, який віддає сам KVM через свій USB-кабель.\n\nНа комп'ютері, до якого підключено KVM, відкрийте http://10.55.0.1:8080/ (саме http, не https) і спробуйте там."
	locale.AddOverUSBForbidden = "KVM відхилив запит: він віддає ключ лише цьому комп'ютеру через USB-кабель і лише застосунку або сторінці клієнта, яку віддає сам KVM.\n\nВідкрийте веб-клієнт з KVM (http://10.55.0.1:8080/ або http://<адреса KVM>:8080/) або скористайтеся настільним застосунком на комп'ютері, до якого підключено USB-кабель KVM."
	locale.ManualEntry = "Вручну"
	locale.OrEnterManually = "АБО ВВЕСТИ ВРУЧНУ"
	locale.AddConnectionSubtitle = "Прив'яжіть hardware або software agent за IP та master key."
	locale.AddVirtualDisplayTitle = "Додати віртуальний дисплей"
	locale.AddVirtualDisplaySubtitle = "Оберіть пресет або свою роздільність для video pipe."
	locale.DeleteVirtualDisplayConfirm = "Прибрати цей віртуальний дисплей?"
	locale.VirtualDisplayPrimary = "Зробити основним дисплеєм"
	locale.HostVirtualDisplay = "Віртуальний дисплей"
	locale.HostVirtualDisplayHint = "Хост транслює власний віртуальний монітор у цій роздільній здатності й частоті замість фізичного екрана. Вимкніть, щоб транслювати монітор хоста як є."
	locale.VirtualDisplayPrimaryHint = "Панель завдань і нові вікна відкриваються на ньому. Вимкнути можна будь-коли перемикачем «Основний»."
	locale.VirtualDisplayPrimaryToggle = "Основний"
	locale.VirtualDisplayPrimaryFailed = "Не вдалося змінити основний дисплей: %v"
	locale.MonitorPowerToggle = "Увімк."
	locale.MonitorPowerFailed = "Не вдалося перемкнути монітор: %v"
	locale.MonitorPowerLastDisplay = "Це єдиний активний екран віддаленого комп'ютера -- спершу увімкніть інший."
	locale.VirtualDisplayExclusive = "Вимкнути інші монітори"
	locale.VirtualDisplayExclusiveHint = "Поки ввімкнений монітор на 60 Гц, Windows тримає весь робочий стіл на 60 Гц. Інші увімкнуться знову, коли віртуальний дисплей приберуть."
	locale.VirtualDisplayOfferTitle = "Віртуальний дисплей для %d FPS"
	locale.VirtualDisplayOfferSubtitle = "У Windows фізичний монітор обмежує захоплення своєю частотою оновлення. Віртуальний дисплей %[2]dx%[3]d@%[1]d дає повні %[1]d FPS."
	locale.VirtualDisplayOfferCreate = "Віртуальний"
	locale.VirtualDisplayOfferMode = "Режим"
	locale.VirtualDisplayOfferRefresh = "Частота"
	locale.VirtualDisplayOfferSkip = "Як є"
	locale.VirtualDisplayOfferAsIsSubtitle = "Транслюється екран хоста як є. Замість нього можна створити на сеанс віртуальний дисплей %[2]dx%[3]d@%[1]d."
	locale.VirtualDisplayOfferNote = "Віртуальний дисплей потрібен здебільшого форкам на базі Sunshine (Sunshine, Vibepollo), де фізичний монітор обмежує частоту. USBridge Streamer захоплює справжні монітори на повній швидкості, тож там він, найімовірніше, не потрібен."
	locale.HostAppOfferTitle = "Почати трансляцію"
	locale.HostAppOfferSubtitle = "На хості кілька застосунків. Оберіть, який транслювати."
	locale.HostAppOfferApp = "Застосунок"
	locale.HostAppOfferStart = "Почати"
	locale.WLANStreamingMode = "Режим стрімінгу Wi-Fi"
	locale.WLANStreamingModeHint = "Без фонових сканувань Wi-Fi під час стріму: прибирає періодичні ривки"
	locale.WiFiTune = "Вимкнути сканування драйвера Wi-Fi"
	locale.WiFiTuneHint = "Потрібно: драйвер досі сканує кожні 30-60 с. Права адміністратора один раз; Wi-Fi перепідключиться на кілька секунд"
	locale.WiFiTuneDoneHint = "Готово: драйвер Wi-Fi більше не сканує у фоні"
	locale.UDPBufferRunCommand = "Система обмежує буфер прийому UDP, тому відеокадри не вміщуються і пакети губляться. Snap не може сам змінити системні налаштування: виконайте це один раз у терміналі (попросить пароль) і перепідключіться."
	locale.SnapConnectDevices = "Підключити пристрої"
	locale.SnapConnectRunCommand = "Деякі інтерфейси snap вимкнені, тому функції, яким вони потрібні, не працюють. Виконайте це один раз у терміналі (попросить пароль):"
	locale.CopyCommand = "Скопіювати команду"
	locale.WiFiTipsMenu = "Поради щодо Wi-Fi для стріму"
	locale.WiFiTipsTitle = "Плавний стрім через Wi-Fi"
	locale.WiFiTipsSubtitle = "Кожне фонове сканування Wi-Fi -- це ривок на стрімі. Ці налаштування можете змінити лише ви:"
	locale.WiFiTipsNowOn = "Зараз: увімкнено"
	locale.WiFiTipsNowOff = "Зараз: вимкнено -- все добре"
	locale.WiFiTipScanTitle = "Пошук мереж Wi-Fi: вимкнути"
	locale.WiFiTipScanWhere = "Налаштування → Місцезнаходження → Служби визначення місцезнаходження → Пошук мереж Wi-Fi. Додатки й сервіси Google сканують ефір кожні 30-60 с навіть під час підключення."
	locale.WiFiTipAdaptiveTitle = "Адаптивне підключення: вимкнути"
	locale.WiFiTipAdaptiveWhere = "Pixel / чистий Android: Налаштування → Мережа й інтернет → Адаптивне підключення. Воно переналаштовує Wi-Fi під час сеансу."
	locale.WiFiTipMobileDataTitle = "Перемикання на мобільні дані: вимкнути"
	locale.WiFiTipMobileDataWhere = "Samsung: Wi-Fi → ⋮ → Інтелектуальний Wi-Fi → Перемикатися на мобільні дані. Xiaomi: Wi-Fi → Помічник Wi-Fi → Автовибір найкращої мережі. Інакше стрибок пінгу може перекинути стрім на LTE."
	locale.WiFiTipThrottleTitle = "Обмеження пошуку Wi-Fi: увімкнено"
	locale.WiFiTipThrottleWhere = "Параметри розробника (7 разів торкніться Номер збірки в Про телефон) → Обмеження пошуку Wi-Fi. Увімкнено за замовчуванням; не вимикайте, щоб додатки не сканували частіше кількох разів на 2 хвилини."
	locale.WiFiTipsAppNote = "Під час стріму USBridge сам тримає Wi-Fi у режимі високої продуктивності / низької затримки (як Moonlight): без енергозбереження й системних сканувань."
	locale.WiFiTipsOpen = "Відкрити"
	locale.WiFiTipsDontShow = "Більше не показувати"
	locale.TailscaleRedirectHint = "Після конекту редірект відкриється в браузері."
	locale.AutoRegistrationBadge = "АВТОРЕЄСТРАЦІЯ"
	locale.QRScanSuccess = "QR-код відскановано"
	locale.ConnectionColOS = "OS"
	locale.ConnectionColName = "НАЗВА"
	locale.ConnectionColInfo = "ІНФО"
	locale.ConnectionColState = "СТАН"
	locale.ConnectionColNetwork = "МЕРЕЖА"
	locale.ConnectionColSync = "СИНК"
	locale.ConnectionColRouteBridge = "МАРШРУТ"
	locale.ConnectionColActions = "ДІЇ"
	locale.ConnectionSyncLocal = "Локально"
	locale.ConnectionSyncCloud = "Хмара"
	locale.MobileColAction = "ДІЯ"
	locale.ConnectionNameField = "Назва"
	locale.ConnectionLANPlaceholder = "Адреса LAN"
	locale.ConnectionTSPlaceholder = "Адреса Tailscale"
	locale.AwaitingConnection = "Очікування з'єднання..."
	locale.FirmwarePromoTitle = "USBridge Firmware"
	locale.FirmwarePromoSubtitle = "Перетворіть плату на апаратний KVM"
	locale.FirmwarePromoTrial = "Завантажити"
	locale.FirmwarePromoFeatureBIOS = "BIOS-in-terminal (OCR)"
	locale.FirmwarePromoFeatureLatency = "Відео з ультранизькою затримкою"
	locale.FirmwarePromoFeatureLatencyMobile = "Ультранизька затримка"
	locale.FirmwarePromoFeatureScripts = "Скрипти автоматизації"
	locale.FirmwarePromoFeatureSnapshot = "Незмінний snapshot"
	locale.FirmwarePromoFeatureL0 = "Доступ host на шарі 0"
	locale.FirmwarePromoSDCardOnly = "Лише SD Card"
	locale.FirmwarePromoSDCardEMMC = "SD Card / eMMC"
	locale.Devices = "Пристрої"
	locale.DevicesSectionStorage = "Сховище"
	locale.DevicesSectionBackup = "Резервний пристрій"
	locale.DevicesSectionControl = "Консоль керування"
	locale.DevicesSectionConnectivity = "Мережа"
	locale.LocalDrives = "Локальні диски"
	locale.NetworkDrives = "Мережеві диски"
	locale.MountButton = "Підключити"
	locale.UnmountButton = "Відключити"
	locale.RefreshButton = "Оновити"
	locale.LoadingFromCloud = "Завантаження з хмари"
	locale.StatusConnected = "Підключено"
	locale.StatusDisconnected = "Відключено"
	locale.StatusConnecting = "Підключення..."
	locale.StatusError = "Помилка"
	locale.Apply = "Застосувати"
	locale.Cancel = "Скасувати"
	locale.Yes = "Так"
	locale.No = "Ні"
	locale.Error = "Помилка"
	locale.Information = "Інформація"
	locale.Confirmation = "Підтвердження"
	locale.TailscaleLogoutConfirm = "Вийти з Tailscale?"
	locale.TailscaleRegisterLabel = "Зареєструвати в Tailscale"
	locale.Success = "Успіх"
	locale.Done = "Готово"
	locale.Close = "Закрити"
	locale.ConnectionTitle = "З'єднання"
	locale.UpdateAvailableTitle = "Доступне оновлення"
	locale.UpdateAvailableMessage = "Версія %s готова до встановлення. У вас %s."
	locale.UpdateNowButton = "Оновити"
	locale.UpdateLaterButton = "Не зараз"
	locale.UpdateDownloadingTitle = "Оновлення…"
	locale.UpdateDownloadingMessage = "Завантаження версії %s…"
	locale.WhatsNewTitle = "Що нового"
	locale.WhatsNewSubtitle = "Нові функції, проброс периферії та оптимізації продуктивності."
	locale.WhatsNewGitHub = "Повний changelog на GitHub"
	locale.WhatsNewGotIt = "Зрозуміло"
	locale.UpdatesLink = "Оновлення"
	locale.UpdatesTitle = "Оновлення"
	locale.UpdatesCurrent = "Встановлена версія: %s"
	locale.UpdatesChannelStable = "Реліз"
	locale.UpdatesChannelTest = "Тест"
	locale.UpdatesChannelHint = "Тест ставить найновішу пре-релізну збірку з GitHub. Поверніться на Реліз, щоб отримувати стабільні версії."
	locale.UpdatesChecking = "Перевірка оновлень…"
	locale.UpdatesUpToDate = "Встановлена остання версія."
	locale.UpdatesAvailable = "Доступна версія %s."
	locale.UpdatesCheckFailed = "Не вдалося перевірити оновлення: %s"
	locale.UpdatesCheckAgain = "Перевірити ще раз"
	locale.UpdatesChannelLabel = "Канал оновлень"
	locale.UpdatesOlderVersions = "Старі версії"
	locale.UpdatesOlderLoading = "Завантаження версій…"
	locale.UpdatesOlderEmpty = "Інших версій не знайдено."
	locale.UpdatesInstallVersion = "Встановити"
	locale.UpdatesCurrentBadge = "поточна"
	locale.VideoQualitySettings = "Налаштування якості відео"
	locale.Resolution = "Роздільна здатність"
	locale.FrameRate = "Частота кадрів"
	locale.StreamMode = "Режим потоку"
	locale.StartVideo = "Запустити"
	locale.SettingsAction = "Налаштування"
	locale.FullscreenAction = "На весь екран"
	locale.Language = "Мова"
	locale.LanguageEnglish = "English"
	locale.LanguageSpanish = "Spanish"
	locale.LanguageUkrainian = "Ukrainian"
	locale.DeviceKeyboard = "Клавіатура"
	locale.DeviceTouchPad = "TouchPad"
	locale.DeviceMouse = "Миша"
	locale.DeviceTouch = "Дотик"
	locale.DeviceAbsolute = "Абсолютний"
	locale.DeviceAbsoluteLeft2 = "Абс Л/2"
	locale.DeviceAbsoluteRight2 = "Абс П/2"
	locale.DeviceVirtualCursor = "Курсор"
	locale.DeviceGyroMouse = "ГіроМиша"
	locale.DeviceNetworkCard = "Мережева карта (RNDIS)"
	locale.ShowMouseCursor = "Показувати курсор"
	locale.ClipboardSyncEnabled = "Спільний буфер обміну"
	locale.ClipboardSend = "Передати буфер"
	locale.ClipboardReceive = "Отримати буфер"
	locale.ClipboardAutoSync = "Автосинхронізація (в обидва боки)"
	locale.ClipboardNotConnected = "Буфер обміну не підключено"
	locale.ClipboardEmpty = "Буфер обміну порожній"
	locale.KeyboardInputKeys = "Клавіші (розкладка хоста)"
	locale.KeyboardInputText = "Символи (локальна розкладка)"
	locale.KeyboardInputClipboard = "Буфер обміну (вставка тексту)"
	locale.RemoteKeyboardLayout = "Розкладка цільового ПК: %s"
	locale.RemoteKeyboardLayoutAuto = "Як на цьому комп'ютері"
	locale.DeepLinkServerAddress = "Адреса сервера:"
	locale.DeepLinkToken = "Master Key:"
	locale.DeepLinkConnectPrompt = "Хочете підключитися до цього сервера?\n\nВиберіть дію:"
	locale.DeepLinkConnect = "Підключити"
	locale.DeepLinkSave = "Зберегти"
	locale.VirtualKeyboard = "Віртуальна клавіатура"
	locale.WindowSizeChip = "Розмір"
	locale.WindowSizeDesktop = "Десктоп"
	locale.WindowSizeCompact = "Компакт"
	locale.WindowSizeScale = "Масштаб"
	locale.WindowSizeScaleOff = "У Compact"
	locale.FullscreenWindowTitle = "USBridge - Повний екран"
	locale.PCPanelPowerTitle = "Живлення"
	locale.PCPanelResetTitle = "Скидання"
	locale.BackupFlashDisconnectSnapshotConfirm = "Змонтовано знімок. Підключення backup-флешки його розмонтує."
	locale.ConnectionBadgeUnknown = "Інше"
	locale.ConnectionBadgeUnknownShort = "Інше"
	locale.MenuPowerReset = "Живлення"
	locale.MenuInfo = "Інфо"
	locale.MenuCommunity = "Спільнота"
	locale.MenuAccount = "Акаунт"
	locale.MenuWebsite = "Сайт"
	locale.TabLabelControl = "Контроль"
	locale.TabLabelDevices = "Девайси"
	locale.TabLabelSnapshots = "Знімки"
	locale.TabLabelScripts = "AI і скрипти"
	locale.TabScripts = "AI і скрипти"
	locale.AccountTitle = "Акаунт"
	locale.AccountWaitingGoogle = "Чекаємо Google login у браузері..."
	locale.AccountSignedInAs = "Вхід як"
	locale.AccountForgotPassphrase = "Забули passphrase? "
	locale.AccountResetIt = "Скинути"
	locale.AccountLogOut = "Вийти"
	locale.AccountDelete = "Видалити акаунт"
	locale.AccountDeleteConfirmTitle = "Видалити акаунт?"
	locale.AccountDeleteConfirmMsg = "Назавжди видалити ваш акаунт, синхронізовані з'єднання та дані у хмарі? Цю дію неможливо скасувати."
	locale.AccountDeleting = "Видалення..."
	locale.AccountDeleteFailed = "Не вдалося видалити акаунт: %v"
	locale.AccountLicenseManager = "Менеджер ліцензій"
	locale.AccountLicenseManagerShort = "Ліцензія"
	locale.AccountLicenseManagerHint = "Переприв’яжіть ліцензію або перевірте дати оплати."
	locale.AccountLoginIntro = "Увійдіть, щоб синхронізувати збережені з’єднання між пристроями."
	locale.AccountLoginGoogle = "Увійти з Google"
	locale.AccountConnectionsSync = "Синк з'єднань"
	locale.AccountSyncOn = "вкл"
	locale.AccountSyncOff = "вимк"
	locale.AccountSyncOnDesc = "Наскрізне шифрування з'єднань між вашими девайсами."
	locale.AccountAutoSyncNew = "Синкати нові з'єднання в хмару автоматично"
	locale.AccountResetWarn = "Скидання з нуля: з'єднання цього девайса замінять синк зі старим passphrase — старі дані стануть нечитабельні. Введіть новий:"
	locale.AccountNewPassphrase = "Новий sync passphrase"
	locale.AccountResetOverwrite = "Скинути й замінити"
	locale.AccountResetting = "Скидання..."
	locale.AccountResetFailed = "Скидання не вдалось: %v"
	locale.AccountCheckingPassphrase = "Перевірка passphrase..."
	locale.AccountWrongPassphrase = "Невірна passphrase: вона не розшифровує синхронізовані з'єднання цього акаунта."
	locale.AccountSetPassphraseHint = "Задайте sync passphrase, щоб синкати з'єднання між девайсами (на сервер не йде):"
	locale.AccountPassphrasePlaceholder = "Sync passphrase"
	locale.AccountSetPassphrase = "Задати passphrase"
	locale.AccountLoginTimeout = "Логін не завершено — спробуйте «Увійти» ще раз."
	locale.AccountSessionExpired = "Сесія завершилась — підключення не синхронізуються. Вийдіть і увійдіть знову."
	locale.AccountSyncFailed = "Помилка синхронізації підключень, буде повтор: %s"
	locale.AccountLoginExpired = "Посилання логіну прострочене — натисніть «Увійти» знову."
	locale.TailscaleSignInGoogle = "Увійти з Google"
	locale.TailscaleSignOut = "Вийти"
	locale.AgentCatalogSubtitle = "Встановіть host-сервіс на ПК, яким керуєте."
	locale.AgentCatalogFooterHint = "Agent ставиться на цільову машину, не на цей клієнт."
	locale.AgentFeatLowLatency = "Стрім з ультранизькою затримкою"
	locale.AgentFeatClipboard = "Спільний буфер обміну"
	locale.AgentFeatMultiMonitor = "Підтримка кількох моніторів"
	locale.AgentFeatVirtualDisplay = "Віртуальний дисплей"
	locale.AgentFeatWebClient = "Веб-клієнт у браузері"
	locale.AgentFeatPreLogin = "Доступ Windows до логіну"
	locale.AgentFeatFastConnect = "Швидкий конект"
	locale.AgentFeat444 = "Колір 4:4:4"
	locale.AgentFeatUSB = "Емуляція USB"
	locale.AgentFeatWacom = "Підтримка планшета Wacom"
	locale.AgentFeatRecording = "Запис сесій і аудит"
	locale.AgentFeatCompanyRollout = "Для розгортання в компанії"
	locale.AgentChipBasic = "+ Basic"
	locale.AgentChipPro = "+ Pro"
	locale.VideoCodec = "Codec"
	locale.VideoLowLatencyFmt = "Низька затримка (%.1f %s)"
	locale.VideoHighFidelityFmt = "Висока якість (%.1f %s)"
	locale.VideoParameters = "Параметри відео"
	locale.PairingPINTitle = "Потрібне парування"
	locale.PairingPINMessage = "Введіть цей PIN на хості: у вікні агента USBridge натисніть + біля Moonlight або на сторінці парування стрімера."
	locale.PairingPINWaiting = "Чекаємо, поки хост підтвердить..."
	locale.OtherSettings = "ІНШІ НАЛАШТУВАННЯ"
	locale.NetGraphSize = "Розмір"
	locale.NetGraphBackground = "Фон"
	locale.EnableVSync = "VSync"
	locale.EnableVSyncHint = "Синхронізує кадри з екраном, без розривів при швидкому русі."
	locale.EnableVSyncBadge = "Радимо"
	locale.AMDFSR = "AMD FSR 1.0 Upscaler"
	locale.AMDFSRHint = "Підвищує чіткість картинки при низькій роздільній здатності трансляції."
	locale.AMDFSRBadge = "Нове"
	locale.AIVision = "Накладка AI Vision"
	locale.AIVisionHint = "Показує поверх відео те, що бачить ui.parse() (рамки + hex ID). Це налагодження: скрипти й AI-агенти працюють і без неї."
	locale.AIVisionBadge = "Debug"
	locale.Color444Hint = "Повна хрома 4:4:4 замість 4:2:0 — чіткіший текст, вищий бітрейт."
	locale.Color444UnavailableHint = "Віддалений GPU не вміє HEVC 4:4:4 — потрібне залізо 4:4:4 або кодек PyroWave."
	locale.Color444UnavailableMessage = "Цей віддалений GPU не кодує HEVC 4:4:4. Потрібне залізо 4:4:4 або кодек PyroWave."
	locale.Color444DecodeUnavailableHint = "Відеодекодер цього пристрою не відтворює HEVC 4:4:4 — потік лишається 4:2:0."
	locale.Color444DecodeUnavailableMessage = "Хост уміє кодувати HEVC 4:4:4, але апаратний відеодекодер цього пристрою його не декодує. Це обмеження пристрою."
	locale.Color444RequiresH265Hint = "Недоступно для цього кодека — потрібен H.265 (із залізом 4:4:4) або кодек PyroWave."
	locale.HdrHint = "HDR-потік (BT.2020, PQ) замість SDR — яскравіші світла на HDR-екрані."
	locale.HdrUnavailableHint = "Цей віддалений хост не пропонує HDR encode. Потрібне залізо HEVC Main10 або кодек PyroWave."
	locale.HdrUnavailableMessage = "HDR — окремий шлях encode, не 4:4:4: хост має вміти HDR. Зараз це Mac на Apple Silicon (VideoToolbox), ПК Windows/Linux з GPU NVIDIA (NVENC) або кодек PyroWave. Це обмеження заліза, не ліцензії — HDR безкоштовний."
	locale.HdrClientUnsupportedHint = "Хост може передавати HDR, але цей пристрій або дисплей зараз не підтримує вивід HDR10."
	locale.HdrRequiresH265Hint = "Недоступно для цього кодека — потрібен H.265 (із 10-bit залізом) або кодек PyroWave."
	locale.VideoJPEGRTPHint = "JPEG RTP: MJPEG іде напряму; YUYV кодується в JPEG перед відправкою."
	locale.VideoRawYUYVHint = "RAW YUYV: без стиснення по RTP. Лише на швидкому LAN."
	locale.VideoModeH265Description = "HEVC апаратне кодування — краща якість при нижчому бітрейті"
	locale.VideoModeAV1Description = "AV1 апаратне кодування — краще стиснення (Apple Silicon)"
	locale.VideoModeJPEGDescription = "MJPEG напряму / YUYV encode → RTP"
	locale.VideoModeRawYUYVDescription = "YUYV (без стиснення) → RTP → Direct Render"
	locale.DevicesMountNewISO = "Новий ISO"
	locale.DevicesMount = "Монтувати"
	locale.DevicesEmptyAudio = "Немає аудіо"
	locale.UplinkMicrophone = "Мікрофон → віддалений ПК"
	locale.UplinkMIDIPrefix = "MIDI → віддалений ПК: "
	locale.UplinkCameraPrefix = "Камера → віддалений ПК: "
	locale.UplinkMicFailed = "Не вдалося відкрити мікрофон: %s"
	locale.UplinkMicAuto = "Авто"
	locale.UplinkMicAccessOff = "Windows не дозволяє програмам користуватися мікрофоном. Увімкніть доступ до мікрофона (і \"Дозволити класичним програмам доступ до мікрофона\") у Параметри → Конфіденційність і захист → Мікрофон, потім знову увімкніть мікрофон."
	locale.UplinkMicAccessOffMacOS = "macOS не дозволяє USBridge користуватися мікрофоном. Увімкніть USBridge у Системні параметри → Приватність і безпека → Мікрофон, потім знову увімкніть мікрофон."
	locale.UplinkMicAccessOffIOS = "USBridge не має дозволу на мікрофон. Увімкніть Мікрофон на сторінці цієї програми в Параметрах, потім знову увімкніть мікрофон."
	locale.UplinkMicAccessOffAndroid = "USBridge не має дозволу на мікрофон. Дозвольте Мікрофон у Про застосунок → Дозволи, потім знову увімкніть мікрофон."
	locale.UplinkMicOpenSettings = "Відкрити Параметри"
	locale.DevicesEmptyStorage = "Немає storage / ISO"
	locale.DevicesEmptyUSB = "Немає USB"
	locale.DevicesCardUSBPassthrough = "USB-Passthrough"
	locale.DevicesHardwareOnly = "Лише hardware"
	locale.DevicesUSBEndpoints = "USB-ендпоінти"
	locale.DevicesUSBEndpointsFree = "вільно %d IN · %d OUT"
	locale.DevicesUSBEndpointsNoRoomTitle = "Не вистачає USB-ендпоінтів"
	locale.DevicesUSBEndpointsNoRoom = "%s потребує %s, а на USB-порту цього KVM вільно лише %s.\n\nЗараз зайнято:\n%s\n\nВимкніть щось із цього, щоб звільнити місце."
	locale.DevicesUSBEndpointKinds = map[string]string{
		"keyboard": "Клавіатура", "mouse_relative": "Миша", "mouse_absolute": "Миша",
		"gamepad": "Геймпад", "rndis": "Мережева карта", "setup_net": "Мережева карта (налаштування)",
		"drive": "Диск", "mtp": "Резервні копії (MTP)", "usbaudio": "USB-звук", "midi": "MIDI",
		"microphone": "Мікрофон", "uvc": "Камера", "serial": "Послідовна консоль", "clone": "Клонований пристрій", "other": "Інше",
	}
	locale.DevicesUSBEndpointsChipTip = "Займає %s USB-ендпоінтів KVM. Усього в KVM %d IN + %d OUT; зараз вільно: %s."
	locale.DevicesUSBEndpointsChipNoRoom = "Потребує %s, а на USB-порту KVM вільно лише %s. Спершу вимкніть щось із цього: %s."
	locale.DevicesUSBEndpointsChipShared = "Використовує MIDI-порт, що вже є на USB-шині: більше ендпоінтів не займає."
	locale.DevicesZadigTitle = "Не бачите свій пристрій?"
	locale.DevicesZadigMessage = "Якщо USB-пристрій не з’явився в цьому списку, встановіть Zadig і призначте йому драйвер WinUSB. Після повторного підключення він з’явиться тут."
	locale.DevicesZadigDownload = "Завантажити Zadig"
	locale.DevicesUSBHelpTitle = "USB-Passthrough у Windows"
	locale.DevicesUSBHelpText = "Клавіатури, миші, пера та інші HID-пристрої, а також геймпади Xbox прокидаються без додаткового налаштування.\n\nЩоб прокинути будь-який інший пристрій сирим (накопичувачі, адаптери, власне обладнання), Windows має використовувати для нього драйвер WinUSB. Замініть драйвер пристрою на WinUSB через Zadig: спочатку відкрийте Options → List All Devices (за замовчуванням Zadig приховує пристрої, які вже мають драйвер, тож більшість кандидатів на сирий USB інакше не з’являться), потім виберіть пристрій, оберіть WinUSB цільовим драйвером і натисніть Replace Driver. Якщо пристрій був HID-пристроєм, він зникне зі списку HID одразу після призначення WinUSB і з’явиться як сирий USB-пристрій — це очікувано, але також означає, що сама Windows більше не зможе користуватися ним звично, доки ви не повернете початковий драйвер.\n\nЩоб повернути пристрій до звичайного використання, перевстановіть початковий драйвер у Диспетчері пристроїв."
	locale.DevicesUSBHelpOpenZadig = "Відкрити сайт Zadig"
	locale.DevicesEmptyNetwork = "Немає network bridge"
	locale.DevicesEmptyBackup = "Немає backup"
	locale.DevicesCardNetwork = "Network"
	locale.DevicesCardBackups = "Backups"
	locale.SnapshotsTitle = "Знімки"
	locale.SnapshotsHeaderSubtitle = "Незмінні точки відновлення. Монтуй без зміни оригіналу."
	locale.SnapshotsHeaderSubtitleMobile = "Точки відновлення. Монтуй без зміни оригіналу."
	locale.SnapshotsCountFmt = "%d знімків"
	locale.SnapshotsColDate = "ДАТА"
	locale.SnapshotsColSize = "РОЗМІР"
	locale.SnapshotsMountBackupFlash = "Примонтувати backup flash"
	locale.SnapshotsStatusAvailable = "Доступний"
	locale.SnapshotsStatusMounted = "Змонтовано"
	locale.ScriptsMCPSubtitle = "Локальний підписаний MCP."
	locale.ScriptsAutomationTitle = "Скрипти"
	locale.ScriptsAutomationSubtitle = "Starlark-задачі на девайсі."
	locale.ScriptsCountFmt = "%d скриптів"
	locale.ScriptsColSource = "ДЖЕРЕЛО"
	locale.ScriptsNewEMMC = "Новий (eMMC)"
	locale.ScriptsNewSD = "Новий (SD Card)"
	locale.PCPanelPowerControls = "Power controls"
	locale.PCPanelPowerHardwareOnly = "Power controls лише на hardware USBridge."
	locale.PCPanelAction = "Дія"
	locale.PCPanelHoldToConfirm = "Утримуй"
	locale.PCPanelDuration = "Тривалість"
	locale.PCPanelShortHold = "Коротке (0s)"
	locale.PCPanelLongHold = "Довге (10s)"
	locale.PCPanelPowerOff = "Вимкнути"
	locale.ConnectingDevice = "підключення"
	locale.SnapshotsEmpty = "Поки немає знімків"
	locale.ScriptsEmpty = "Поки немає скриптів"
	locale.ScriptsLocalEndpoint = "Local endpoint"
	locale.ScriptsLocalModels = "Локальні моделі"
	locale.ScriptsDownloadModels = "Завантажити моделі (~88 МБ)"
	locale.ScriptsDownloadingModels = "Завантаження моделей…"
	locale.ScriptsStateIdle = "Idle"
	locale.ScriptsStateStopped = "Стоп"
	locale.ScriptsStateRunning = "Онлайн"
	locale.MenuBenchmark = "Запустити бенчмарк"
	locale.MenuKVMSettings = "Налаштування KVM"
	locale.MenuClientSettings = "Налаштування клієнта"
	locale.TailscaleServerTitle = "Сервер Tailscale"
	locale.TailscaleServerTailscale = "Tailscale"
	locale.TailscaleServerHeadscale = "Власний Headscale"
	locale.TailscaleServerAddress = "Адреса сервера"
	locale.TailscaleServerHint = "Кожен сервер має власний вхід: після перемикання увійдіть один раз; повернення відновлює попередній. Агенти у вашому Headscale віддають HTTPS із самопідписаним сертифікатом на своїх IP-адресах."
	locale.TailscaleServerNeedURL = "Введіть адресу вашого Headscale."
	locale.ScrollSpeed = "Прокрутка двома пальцями"
	locale.VideoRenderer = "Рендерер відео"
	locale.DisplayServer = "Графічний сервер"
	locale.RendererAuto = "Авто"
	locale.RendererSoftware = "Програмний (CPU)"
	locale.RendererGDI = "GDI (програмний)"
	locale.RendererHintLinux = "Рендерер застосовується до наступного стріму, графічний сервер — після перезапуску клієнта."
	locale.PhaseSync = "Синхронізувати кадри з цим екраном"
	locale.SwapWinAlt = "Поміняти місцями Win і Alt"
	locale.SwapWinAltHint = "Win працює на хості як Alt, а Alt як Win. З PC-клавіатурою та хостом Mac клавіша Command (Win) опиняється біля пробілу, як на клавіатурі Mac."
	locale.KeepAwakeMouse = "Не давати заснути: рухати мишею"
	locale.KeepAwakeShift = "Не давати заснути: натискати Shift"
	locale.KeepAwakeAfterSeconds = "Після %d с бездіяльності"
	locale.KeepAwakeAfterMinutes = "Після %d хв бездіяльності"
	locale.PhaseSyncHint = "Менша затримка: хост розраховує кожен кадр так, щоб він надходив якраз перед оновленням цього екрана. Працює, коли хост має швидке джерело, наприклад віртуальний дисплей від 240 Гц. Без ефекту з вимкненим VSync або на Linux X11."
	locale.RendererHintWindows = "Застосовується після перезапуску клієнта."
	locale.RendererHintMac = "Застосовується до наступного стріму."
	locale.KVMNetEthernet = "Ethernet"
	locale.KVMNetWiFi = "Wi-Fi"
	locale.KVMEventLog = "Журнал подій"
	locale.KVMTailscaleSignIn = "Увійти"
	locale.KVMTailscaleKey = "Ключ автентифікації (необов’язково)"
	locale.KVMTailscaleLogout = "Вийти"
	locale.KVMTailscaleOff = "Вхід не виконано"
	locale.KVMTailscaleWaiting = "Завершіть вхід у браузері"
	locale.KVMNetSection = "Розділ"
	locale.KVMNetConnected = "Підключено"
	locale.KVMNetNoCable = "Немає кабелю"
	locale.KVMNetNotConnected = "Не підключено"
	locale.KVMNetConnecting = "Підключення..."
	locale.KVMNetAddressMode = "Адреса"
	locale.KVMNetDHCP = "Автоматично (DHCP)"
	locale.KVMNetStatic = "Статична"
	locale.KVMNetIP = "IP-адреса"
	locale.KVMNetNetmask = "Маска мережі"
	locale.KVMNetGateway = "Шлюз"
	locale.KVMNetDNS = "DNS"
	locale.KVMNetApply = "Застосувати"
	locale.KVMNetApplied = "Збережено й застосовано. Якщо адреса KVM змінилася, підключіться до нової."
	locale.KVMNetNoEthernet = "На цій платі немає Ethernet-порту."
	locale.KVMNetNoWiFi = "На цій платі немає Wi-Fi."
	locale.KVMWiFiScan = "Шукати"
	locale.KVMWiFiScanning = "Пошук..."
	locale.KVMWiFiNetwork = "Мережа"
	locale.KVMWiFiPassword = "Пароль"
	locale.KVMWiFiConnect = "Підключити"
	locale.KVMWiFiDisconnect = "Відключити"
	locale.KVMWiFiForget = "Забути"
	locale.KVMWiFiNoNetworks = "Мереж не знайдено"
	locale.KVMWiFiPickNetwork = "Спершу знайдіть і виберіть мережу"
	locale.KVMEventsRefresh = "Оновити"
	locale.KVMEventsEmpty = "Подій ще немає"
	locale.KVMPower = "Живлення й продуктивність"
	locale.KVMInfo = "Інфо"
	locale.KVMPowerNone = "На цій платі немає налаштувань живлення."
	locale.KVMPowerStock = "штатно"
	locale.KVMUpdates = "Оновлення"
	locale.KVMUpdateVersion = "Встановлено"
	locale.KVMUpdateCheck = "Перевірити оновлення"
	locale.KVMUpdateCommit = "Підтвердити оновлення"
	locale.KVMUpdateHint = "KVM завантажує й встановлює знайдене оновлення, потім перезапускається в нього (A/B, з відкатом)."
	locale.KVMSDCard = "SD-карта"
	locale.KVMSDNone = "У слоті немає SD-карти"
	locale.KVMSDUsage = "Зайнято %s з %s (%s)"
	locale.KVMSDFormat = "Форматувати SD-карту"
	locale.KVMSDFormatConfirm = "Стерти все на SD-карті й підготувати її як сховище резервних копій (btrfs зі знімками)?"
	locale.KVMReboot = "Перезавантажити KVM"
	locale.KVMRebootConfirm = "Перезавантажити KVM? Відео, клавіатура, миша й диски зникнуть приблизно на хвилину. Комп’ютер працюватиме далі."
	locale.KVMRebooting = "Перезавантаження… підключіться знову за хвилину."
	locale.KVMSDFormatBlocked = "Форматування заборонено: %s"
	locale.KVMSDFormatting = "Форматування: %s"
	locale.KVMSnapQuiet = "Знімок після стількох секунд без запису"
	locale.KVMSnapMaxInterval = "Знімок щонайменше кожні N хвилин під час запису"
	locale.KVMSave = "Зберегти"
	locale.BenchTitle = "Бенчмарк стрімерів"
	locale.BenchHint = "Кожен вибраний стрімер вмикається на хості, запускається з нуля й показує те саме динамічне відео з увімкненим Net Graph. Час запуску рахується окремо; відео стартує лише після запуску стріму."
	locale.BenchDuration = "Вимірювати кожен стрімер"
	locale.BenchMonitor = "Монітор хоста (захоплення + тестове відео)"
	locale.BenchCodec = "Кодек"
	locale.BenchCodecSaved = "Як у налаштуваннях відео"
	locale.BenchFPS = "Частота кадрів"
	locale.BenchFPSSaved = "Як у налаштуваннях відео"
	locale.BenchResolution = "Роздільна здатність"
	locale.BenchResolutionSaved = "Як у налаштуваннях відео"
	locale.BenchMonitorPrimary = "основний"
	locale.BenchDisplay = "Дисплей"
	locale.BenchDisplayAsIs = "Як є (реальний монітор)"
	locale.BenchDisplayVirtual = "Віртуальний дисплей"
	locale.BenchNotInstalled = "не встановлено на хості"
	locale.BenchNeedOne = "Виберіть хоча б один стрімер."
	locale.BenchStart = "Почати"
	locale.BenchFooterBusy = "вимірювання стрімерів"
	locale.BenchStepStatus = "Запит до хоста…"
	locale.BenchStepPrepare = "Підготовка тестового відео на хості…"
	locale.BenchStepSwitch = "%s: перемикання стрімера на хості…"
	locale.BenchStepStart = "%s: запуск стріму…"
	locale.BenchStepVideo = "%s: запуск тестового відео…"
	locale.BenchStepRecord = "%s: вимірювання, лишилось %d с"
	locale.BenchStepRestore = "Відновлення попереднього стрімера…"
	locale.BenchFailed = "Бенчмарк не вдався"
	locale.BenchResultsTitle = "Результати бенчмарку"
	locale.BenchSavedTo = "Збережено в %s"
	locale.BenchSaveResults = "Завантажити результати…"
	locale.BenchSaveResultsDone = "Результати збережено в %s"
	locale.BenchSaveResultsFailed = "Не вдалося зберегти результати: %v"
	locale.BenchShareResults = "Поділитися результатами…"
	locale.BenchStalls = "Усі фризи"
	locale.BenchNoStalls = "без фризів"
	locale.MenuHotkeys = "Гарячі клавіші"
	locale.HotkeysTitle = "Ctrl+Alt+Shift + клавіша"
	locale.HotkeyQuit = "Зупинити стрім"
	locale.HotkeyFullscreen = "Повний екран"
	locale.HotkeyStats = "Показати / сховати статистику (Net Graph)"
	locale.HotkeyMouseMode = "Перемкнути режим миші (абсолютний / захоплення)"
	locale.HotkeyMouseRelease = "Звільнити режим захоплення назад в абсолютний (діє лише під час захоплення)"
	locale.HotkeyCursor = "Показати / сховати курсор хоста"
	locale.HotkeyPaste = "Надрукувати текст із буфера на хості"
	locale.HotkeyMic = "Увімкнути / вимкнути мікрофон → віддалений ПК"
	locale.HotkeyMicToastOn = "Мікрофон → віддалений ПК: УВІМК."
	locale.HotkeyMicToastOff = "Мікрофон → віддалений ПК: ВИМК."
	locale.HotkeyDisplays = "Перемкнути монітор хоста (Sunshine)"
	locale.HotkeysNote = "Клавіші розпізнаються за положенням, тож працюють у будь-якій розкладці."
	locale.HotkeyLeaveFullscreen = "Вийти з повного екрана (сам Esc іде на хост)"
	locale.HotkeyFKeysMac = "F1 … F12 на хост"
	locale.FullscreenExitHint = "Ctrl+Alt+Shift+X, F11 або Ctrl+Esc: вийти з повного екрана"
	locale.FullscreenExitSwipe = "Свайпніть від лівого краю, щоб вийти з повного екрана"
	locale.FullscreenExitHintMac = "Ctrl+Option+Shift+X або Ctrl+Esc: вийти з повного екрана"
	locale.TouchOverlayTitle = "Ігрове керування"
	locale.TouchOverlayShow = "Показати ігрове керування"
	locale.TouchOverlayEdit = "Редагувати розкладку…"
	locale.TouchOverlayCopyCode = "Скопіювати код розкладки"
	locale.TouchOverlayImport = "Імпорт розкладки з буфера"
	locale.TouchOverlayDelete = "Видалити цю розкладку"
	locale.TouchOverlayImported = "Розкладку імпортовано"
	locale.TouchOverlayImportFailed = "У буфері немає коду розкладки"
	locale.TouchOverlayCodeCopied = "Код розкладки скопійовано"
	locale.TouchOverlayAddButton = "+ Кнопка"
	locale.TouchOverlayAddStick = "+ Стік"
	locale.TouchOverlayAddLook = "+ Камера"
	locale.TouchOverlayAddPad = "+ Геймпад"
	locale.TouchOverlayFreeArea = "Вільна зона"
	locale.TouchOverlayFreePointer = "Тап = клік"
	locale.TouchOverlayFreeRMBDrag = "Тап = клік, протяжка = камера (ПКМ)"
	locale.TouchOverlayFreeMouseLook = "Огляд мишею"
	locale.TouchOverlayFreeNone = "Ігнорувати"
	locale.TouchOverlayOpacity = "Прозорість"
	locale.TouchOverlaySize = "Розмір"
	locale.TouchOverlayKey = "Клавіша"
	locale.TouchOverlayChangeKey = "Змінити…"
	locale.TouchOverlayMode = "Режим"
	locale.TouchOverlayModeHold = "Утримання"
	locale.TouchOverlayModeTap = "Натискання"
	locale.TouchOverlayModeToggle = "Перемикач"
	locale.TouchOverlayModeTurbo = "Турбо"
	locale.TouchOverlayTurboRate = "Повтор, мс"
	locale.TouchOverlayLock2Tap = "Подвійний тап фіксує"
	locale.TouchOverlayLook = "Протяжка рухає камеру"
	locale.TouchOverlayLabel = "Підпис"
	locale.TouchOverlayKeys = "Клавіші"
	locale.TouchOverlayDiagonals = "Діагоналі"
	locale.TouchOverlayFloating = "Плаваючий"
	locale.TouchOverlaySprint = "Клавіша при повному нахилі"
	locale.TouchOverlaySensitivity = "Чутливість"
	locale.TouchOverlayHoldWhileDrag = "Утримувати під час протяжки"
	locale.TouchOverlayStick = "Стік"
	locale.TouchOverlayPadButton = "Кнопка"
	locale.TouchOverlayRemove = "Видалити"
	locale.TouchOverlayName = "Назва"
	locale.TouchOverlayNone = "Немає"
	locale.TouchOverlayPickKey = "Оберіть клавішу"
	locale.TouchOverlayEditorHint = "Перетягніть для переміщення · тап для налаштування"
	locale.TouchOverlaySave = "Зберегти"
	locale.TouchOverlayKBM = "Клавіатура + миша"
	locale.TouchOverlayPad = "Геймпад"
	return locale
}

// Current holds the current active localization
var Current *LocalizedStrings

// LanguagePrefKey is the Fyne Preferences key for the last chosen UI language.
const LanguagePrefKey = "language"

var currentCode = "en"

// Code is the active UI language: "en", "es", or "uk".
func Code() string {
	if currentCode == "" {
		return "en"
	}
	return currentCode
}

// Init initializes the localization system
func Init(language string) {
	switch language {
	case "es", "ES":
		currentCode = "es"
		Current = ES()
	case "uk", "UK", "ua", "UA":
		currentCode = "uk"
		Current = UKProper()
	default:
		currentCode = "en"
		Current = EN()
	}
}

// SetLanguage changes the current language
func SetLanguage(language string) {
	Init(language)
}
