package controller

import (
	"errors"
	"fmt"
	"runtime"
	"sort"
	"strings"
	"sync/atomic"
	"time"

	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/platform"
	"usbridge-client/internal/service"

	"github.com/sirupsen/logrus"
)

// This client's microphone, MIDI inputs and cameras, played on the streaming host
// (USBridge extension, service.MoonlightUplinkSender): on a NanoKVM the
// target PC gets them as its own USB microphone and USB MIDI port; a PC
// running the agent gets them, and the camera, as USB devices of its own
// (the camera is H.264 over the stream, a USB webcam on the host). They sit
// in the Audio card, one row each, and switch on locally like a captured
// pen tablet (disk_widget_pen.go): there is no agent-side mount step, the
// capture just forwards into whatever stream is up.

const uplinkMicKey = "mic"

// micDevicePref / micDeviceNamePref: the microphone picked on Devices (an
// endpoint id; "" is Auto, the system default) and its name, to show it
// while it's unplugged. One choice for this client, whatever the host.
const (
	micDevicePref     = "uplink_mic_device"
	micDeviceNamePref = "uplink_mic_device_name"
)

func uplinkMIDIKey(id string) string { return "midi:" + id }

const uplinkCameraPrefix = "cam:"

func uplinkCameraKey(id string) string { return uplinkCameraPrefix + id }

// loadUplinkDevices refreshes the MIDI input and camera lists (polled with
// the pen tablets, see startPenTabletPolling).
func (dw *DiskWidget) loadUplinkDevices() {
	inputs := platform.ListMIDIInputs()
	cameras := platform.ListCameras()
	mics := platform.MicDevices()
	dw.updateUIAsync(func() {
		if midiInputsEqual(dw.midiInputs, inputs) && camerasEqual(dw.cameras, cameras) && micDevicesEqual(dw.micDevices, mics) {
			return
		}
		if !micDevicesEqual(dw.micDevices, mics) {
			// Logged: a Bluetooth headset's microphone came and went from
			// the list on Windows; this shows when the system dropped it.
			names := make([]string, len(mics))
			for i, d := range mics {
				names[i] = d.Name
			}
			logrus.Infof("🎤 [UPLINK] microphones (%d): %s", len(mics), strings.Join(names, " | "))
		}
		dw.midiInputs = inputs
		dw.cameras = cameras
		dw.micDevices = mics
		dw.scheduleCombine()
	})
}

func camerasEqual(a, b []platform.CameraInfo) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func micDevicesEqual(a, b []platform.MicDeviceInfo) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

func midiInputsEqual(a, b []platform.MIDIInputInfo) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i] != b[i] {
			return false
		}
	}
	return true
}

// uplinkItems are the rows combineDrives adds to the Audio card; oldMounted
// carries each row's toggle over the rebuild.
func (dw *DiskWidget) uplinkItems(oldMounted map[string]bool) []DriveItem {
	// on: the row's state; one this device had on last time comes on again
	// (once, as it appears: a MIDI port or camera may show up later).
	on := func(key string) bool {
		if dw.uplinkRestore[key] {
			delete(dw.uplinkRestore, key)
			logrus.Infof("🎤 [UPLINK] %s: on again, as last time on this device", key)
			return true
		}
		if _, active := dw.activeUplink[key]; active {
			return true
		}
		return oldMounted[key]
	}
	var items []DriveItem
	if service.MicUplinkSupported() {
		items = append(items, DriveItem{
			Name:      i18n.Current.UplinkMicrophone,
			Size:      "N/A",
			Source:    "uplink",
			IsMounted: on(uplinkMicKey),
			IsUplink:  true,
			UplinkKey: uplinkMicKey,
		})
	}
	for _, in := range dw.midiInputs {
		key := uplinkMIDIKey(in.ID)
		items = append(items, DriveItem{
			Name:      i18n.Current.UplinkMIDIPrefix + in.Name,
			Size:      "N/A",
			Source:    "uplink",
			IsMounted: on(key),
			IsUplink:  true,
			UplinkKey: key,
		})
	}
	for _, cam := range dw.cameras {
		key := uplinkCameraKey(cam.ID)
		items = append(items, DriveItem{
			Name:      i18n.Current.UplinkCameraPrefix + cam.Name,
			Size:      "N/A",
			Source:    "uplink",
			IsMounted: on(key),
			IsUplink:  true,
			UplinkKey: key,
		})
	}
	return items
}

// uplinkSender is the stream as service.MoonlightUplinkSender, or nil.
func (dw *DiskWidget) uplinkSender() service.MoonlightUplinkSender {
	if dw.moonlightProvider == nil {
		return nil
	}
	s, _ := dw.moonlightProvider().(service.MoonlightUplinkSender)
	return s
}

var uplinkDropLog atomic.Uint64

// syncUplinkCaptures starts and stops captures to match the switched-on
// rows. UI goroutine only (dw.allDrives/dw.activeUplink); opening a device
// doesn't block on the network, so it runs right here.
func (dw *DiskWidget) syncUplinkCaptures() {
	if dw.activeUplink == nil {
		dw.activeUplink = make(map[string]platform.UplinkCapture)
	}
	wanted := make(map[string]bool)
	for _, d := range dw.allDrives {
		if d.IsUplink && d.IsMounted {
			wanted[d.UplinkKey] = true
		}
	}
	for key, c := range dw.activeUplink {
		if !wanted[key] {
			logrus.Infof("🎤 [UPLINK] stopping %s", key)
			c.Stop()
			delete(dw.activeUplink, key)
		}
	}
	for key := range wanted {
		if _, ok := dw.activeUplink[key]; ok {
			continue
		}
		if key == uplinkMicKey && !dw.micPermissionReady() {
			continue
		}
		if strings.HasPrefix(key, uplinkCameraPrefix) && !dw.camPermissionReady(key) {
			continue
		}
		c, err := dw.startUplinkCapture(key)
		if err != nil {
			dw.uplinkStartFailed(key, err)
			continue
		}
		logrus.Infof("🎤 [UPLINK] started %s", key)
		dw.activeUplink[key] = c
	}
	dw.updateMicUplinkActive()
}

// restoreSavedUplinksNow starts saved uplinks (Mic, MIDI, cameras) right
// after connecting, without waiting for the user to open the Devices tab:
// scheduleCombine() defers combineDrives() while on the Control tab, which
// otherwise left saved uplinks unstarted until Devices was visited or the
// toggle was cycled OFF/ON. UI goroutine only.
func (dw *DiskWidget) restoreSavedUplinksNow() {
	if len(dw.uplinkRestore) == 0 {
		return
	}
	if dw.activeUplink == nil {
		dw.activeUplink = make(map[string]platform.UplinkCapture)
	}
	var cams []platform.CameraInfo
	var midis []platform.MIDIInputInfo
	camsLoaded, midisLoaded := false, false

	keys := make([]string, 0, len(dw.uplinkRestore))
	for k := range dw.uplinkRestore {
		keys = append(keys, k)
	}
	sort.Strings(keys)

	for _, key := range keys {
		if !dw.uplinkRestore[key] {
			continue
		}
		if _, ok := dw.activeUplink[key]; ok {
			delete(dw.uplinkRestore, key)
			continue
		}
		if !dw.profileAllowsDrive(DriveItem{IsUplink: true, UplinkKey: key}) {
			continue
		}
		switch {
		case key == uplinkMicKey:
			if !service.MicUplinkSupported() || !dw.micPermissionReady() {
				continue
			}
		case strings.HasPrefix(key, uplinkCameraPrefix):
			if !platform.CameraSupported() {
				continue
			}
			if !camsLoaded {
				cams = dw.cameras
				if len(cams) == 0 {
					cams = platform.ListCameras()
				}
				camsLoaded = true
			}
			camID := strings.TrimPrefix(key, uplinkCameraPrefix)
			present := false
			for _, cam := range cams {
				if cam.ID == camID {
					present = true
					break
				}
			}
			if !present || !dw.camPermissionReady(key) {
				continue
			}
		case strings.HasPrefix(key, "midi:"):
			if !midisLoaded {
				midis = dw.midiInputs
				if len(midis) == 0 {
					midis = platform.ListMIDIInputs()
				}
				midisLoaded = true
			}
			midiID := strings.TrimPrefix(key, "midi:")
			present := false
			for _, in := range midis {
				if in.ID == midiID {
					present = true
					break
				}
			}
			if !present {
				continue
			}
		default:
			continue
		}

		c, err := dw.startUplinkCapture(key)
		delete(dw.uplinkRestore, key)
		if err != nil {
			dw.uplinkStartFailed(key, err)
			continue
		}
		logrus.Infof("🎤 [UPLINK] started %s on connect (restored)", key)
		dw.activeUplink[key] = c
		for i := range dw.allDrives {
			if dw.allDrives[i].IsUplink && dw.allDrives[i].UplinkKey == key {
				dw.allDrives[i].IsMounted = true
			}
		}
	}
	dw.updateMicUplinkActive()
}

// uplinkStartFailed switches the row back off rather than retry on every
// refresh, and says why once.
func (dw *DiskWidget) uplinkStartFailed(key string, err error) {
	logrus.Warnf("🎤 [UPLINK] %s: %v", key, err)
	for i := range dw.allDrives {
		if dw.allDrives[i].IsUplink && dw.allDrives[i].UplinkKey == key {
			dw.allDrives[i].IsMounted = false
		}
	}
	dw.showUplinkError(key, err)
	dw.requestDevicesRefresh()
}

// micPermissionReady: whether the microphone may open now (macOS, iOS and
// Android ask per app). The first switch-on shows the OS prompt; the row
// stays on meanwhile and the capture starts on yes. Refused, the row
// switches back off with the way to the settings.
func (dw *DiskWidget) micPermissionReady() bool {
	switch platform.MicPermission() {
	case platform.MicAuthGranted:
		return true
	case platform.MicAuthDenied:
		dw.uplinkStartFailed(uplinkMicKey, platform.ErrMicAccessDenied)
		return false
	}
	if dw.micAsking {
		return false
	}
	dw.micAsking = true
	logrus.Infof("🎤 [UPLINK] asking for the microphone permission")
	platform.RequestMicPermission(func(granted bool) {
		dw.updateUIAsync(func() {
			dw.micAsking = false
			if !granted {
				dw.uplinkStartFailed(uplinkMicKey, platform.ErrMicAccessDenied)
				return
			}
			dw.restoreSavedUplinksNow()
			dw.syncUplinkCaptures()
			dw.requestDevicesRefresh()
		})
	})
	return false
}

func (dw *DiskWidget) camPermissionReady(key string) bool {
	switch platform.CameraPermission() {
	case platform.MicAuthGranted:
		return true
	case platform.MicAuthDenied:
		dw.uplinkStartFailed(key, fmt.Errorf("camera access is off in the system privacy settings"))
		return false
	}
	if dw.camAsking {
		return false
	}
	dw.camAsking = true
	logrus.Infof("📷 [UPLINK] asking for the camera permission")
	platform.RequestCameraPermission(func(granted bool) {
		dw.updateUIAsync(func() {
			dw.camAsking = false
			if !granted {
				dw.uplinkStartFailed(key, fmt.Errorf("camera access is off in the system privacy settings"))
				return
			}
			dw.restoreSavedUplinksNow()
			dw.syncUplinkCaptures()
			dw.requestDevicesRefresh()
		})
	})
	return false
}

func (dw *DiskWidget) startUplinkCapture(key string) (platform.UplinkCapture, error) {
	if key == uplinkMicKey {
		if dw.app != nil {
			platform.SetMicDevice(dw.app.Preferences().String(micDevicePref))
		}
		return service.StartMicUplink(func(seq uint16, opus []byte) {
			s := dw.uplinkSender()
			if s == nil {
				return
			}
			if _, mic := s.UplinkSupport(); !mic || !s.SendMoonlightMic(seq, opus) {
				if uplinkDropLog.Add(1)%500 == 1 {
					logrus.Warnf("🎤 [UPLINK] microphone frame not sent: no stream, or the host has no microphone")
				}
			}
		})
	}
	if camID, ok := strings.CutPrefix(key, uplinkCameraPrefix); ok {
		return dw.startCameraUplink(camID)
	}
	id, ok := strings.CutPrefix(key, "midi:")
	if !ok {
		return nil, fmt.Errorf("unknown uplink %q", key)
	}
	return platform.StartMIDICapture(id, func(data []byte) {
		s := dw.uplinkSender()
		if s == nil {
			return
		}
		if midi, _ := s.UplinkSupport(); !midi || !s.SendMoonlightMIDI(data) {
			logrus.Warnf("🎹 [UPLINK] MIDI not sent: no stream, or the host has no MIDI port")
		}
	})
}

var cameraDropLog atomic.Uint64

// startCameraUplink sends the camera's H.264 over the stream; frames that
// can't go out (no stream, host without a camera, network behind) are
// skipped and the encoder restarts with a keyframe.
func (dw *DiskWidget) startCameraUplink(id string) (platform.UplinkCapture, error) {
	var frame uint16
	return platform.StartCameraCapture(id, func(au []byte, keyframe bool) bool {
		s := dw.uplinkSender()
		if s == nil || !s.CameraUplinkSupported() {
			if cameraDropLog.Add(1)%300 == 1 {
				logrus.Warnf("📷 [UPLINK] camera picture not sent: no stream, or the host shows no camera")
			}
			return false
		}
		frame++
		if !s.SendMoonlightCamera(frame, keyframe, au) {
			if cameraDropLog.Add(1)%300 == 1 {
				logrus.Warnf("📷 [UPLINK] camera picture skipped: the network is behind (au=%d bytes, key=%v)", len(au), keyframe)
			}
			// Give ENet packetQueue time to drain before requesting another keyframe.
			time.Sleep(100 * time.Millisecond)
			return false
		}
		return true
	})
}

// showUplinkError tells why a microphone/MIDI/camera row didn't switch on;
// for the microphone with access off in the OS, with a button to the
// settings page that turns it on.
func (dw *DiskWidget) showUplinkError(key string, err error) {
	if dw.window == nil {
		return
	}
	if key == uplinkMicKey && errors.Is(err, platform.ErrMicAccessDenied) {
		view.ShowErrorDialogWithAction(errors.New(micAccessOffText()), i18n.Current.UplinkMicOpenSettings,
			platform.OpenMicSettings, dw.window)
		return
	}
	if key == uplinkMicKey {
		err = fmt.Errorf(i18n.Current.UplinkMicFailed, err)
	}
	view.ShowErrorDialog(err, dw.window)
}

// micAccessOffText says where this OS turns the microphone back on.
func micAccessOffText() string {
	switch runtime.GOOS {
	case "darwin":
		return i18n.Current.UplinkMicAccessOffMacOS
	case "ios":
		return i18n.Current.UplinkMicAccessOffIOS
	case "android":
		return i18n.Current.UplinkMicAccessOffAndroid
	}
	return i18n.Current.UplinkMicAccessOff
}

// newUplinkToggle switches a microphone/MIDI row; looked up by key at click
// time, since combineDrives rebuilds dw.allDrives on its own cadence (see
// newPenTabletToggle).
func (dw *DiskWidget) newUplinkToggle(drive DriveItem) *view.DeviceToggle {
	allowed := dw.profileAllowsDrive(drive)
	t := view.NewDeviceToggle(drive.IsMounted, func(on bool) {
		dw.setUplinkEnabled(drive, on)
	})
	dw.scrollWithPage(t)
	t.SetEnabled(!dw.controlsLocked() && (drive.IsMounted || allowed))
	return t
}

func (dw *DiskWidget) setUplinkEnabled(drive DriveItem, on bool) {
	key := drive.UplinkKey
	if on && !dw.profileAllowsDrive(drive) {
		return
	}
	if on && dw.refuseForEndpoints(drive, "") {
		return
	}
	if !on {
		delete(dw.uplinkRestore, key)
	}
	found := false
	for i := range dw.allDrives {
		if dw.allDrives[i].IsUplink && dw.allDrives[i].UplinkKey == key {
			dw.allDrives[i].IsMounted = on
			found = true
			break
		}
	}
	if !found && on {
		drive.IsMounted = true
		dw.allDrives = append(dw.allDrives, drive)
	}
	dw.saveUplinks()
	dw.syncUplinkCaptures()
	dw.requestDevicesRefresh()
}

// ToggleMicUplink flips Microphone -> remote PC on or off (for the
// Ctrl+Alt+Shift+I hotkey). Must run on the UI goroutine.
func (dw *DiskWidget) ToggleMicUplink() {
	if dw == nil || !service.MicUplinkSupported() || dw.controlsLocked() {
		return
	}
	currentlyOn := false
	drive := DriveItem{
		Name:      i18n.Current.UplinkMicrophone,
		Size:      "N/A",
		Source:    "uplink",
		IsUplink:  true,
		UplinkKey: uplinkMicKey,
	}
	found := false
	for _, d := range dw.allDrives {
		if d.IsUplink && d.UplinkKey == uplinkMicKey {
			currentlyOn = d.IsMounted
			drive = d
			found = true
			break
		}
	}
	if !found {
		_, active := dw.activeUplink[uplinkMicKey]
		currentlyOn = active || dw.uplinkRestore[uplinkMicKey]
	}
	next := !currentlyOn
	logrus.Infof("⌨️ [hotkey] Ctrl+Alt+Shift+I: microphone -> %v", next)
	dw.setUplinkEnabled(drive, next)
	if next && dw.IsMicUplinkActive() {
		service.ShowVideoHint(i18n.Current.HotkeyMicToastOn, 2*time.Second)
	} else if !next && !dw.IsMicUplinkActive() {
		service.ShowVideoHint(i18n.Current.HotkeyMicToastOff, 2*time.Second)
	}
}

// IsMicUplinkActive reports whether the microphone uplink capture is currently running.
func (dw *DiskWidget) IsMicUplinkActive() bool {
	return dw != nil && dw.micUplinkActive.Load()
}

// SetOnMicUplinkChanged registers a callback fired on the UI goroutine when
// microphone uplink starts or stops.
func (dw *DiskWidget) SetOnMicUplinkChanged(fn func(bool)) {
	if dw == nil {
		return
	}
	dw.onMicUplinkChanged = fn
}

func (dw *DiskWidget) updateMicUplinkActive() {
	_, active := dw.activeUplink[uplinkMicKey]
	prev := dw.micUplinkActive.Swap(active)
	if prev != active && dw.onMicUplinkChanged != nil {
		dw.onMicUplinkChanged(active)
	}
}

// stopAllUplinkCaptures stops every capture and switches the rows off;
// called on disconnect (a microphone left recording for no stream).
func (dw *DiskWidget) stopAllUplinkCaptures() {
	for i := range dw.allDrives {
		if dw.allDrives[i].IsUplink {
			dw.allDrives[i].IsMounted = false
		}
	}
	for key, c := range dw.activeUplink {
		c.Stop()
		delete(dw.activeUplink, key)
	}
	dw.updateMicUplinkActive()
}

// uplinkPrefPrefix + DeviceKey: the uplinks switched on for that device, one
// key per line. Saved when the user flips a row, not when a disconnect or a
// failed start turns one off: the choice is the user's, and comes back on
// the next connect (UpdateClient).
const uplinkPrefPrefix = "uplinks_on."

func (dw *DiskWidget) saveUplinks() {
	if dw.app == nil || dw.usbClient == nil {
		return
	}
	key := dw.usbClient.DeviceKey()
	if key == "" {
		return
	}
	var on []string
	for _, d := range dw.allDrives {
		if d.IsUplink && d.IsMounted {
			on = append(on, d.UplinkKey)
		}
	}
	// A saved one whose row isn't listed now (a MIDI port unplugged) stays.
	for k := range dw.uplinkRestore {
		on = append(on, k)
	}
	sort.Strings(on)
	dw.app.Preferences().SetString(uplinkPrefPrefix+key, strings.Join(on, "\n"))
}

func (dw *DiskWidget) savedUplinks(deviceKey string) map[string]bool {
	if dw.app == nil {
		return nil
	}
	saved := dw.app.Preferences().String(uplinkPrefPrefix + deviceKey)
	if saved == "" {
		return nil
	}
	on := make(map[string]bool)
	for _, k := range strings.Split(saved, "\n") {
		if k != "" {
			on[k] = true
		}
	}
	return on
}

// newMicDevicePicker is the microphone row's Auto / device dropdown, or nil
// where the platform lists no microphones (MicDevices). A pick reopens a
// running capture on it.
func (dw *DiskWidget) newMicDevicePicker() *view.HeaderDropdown {
	if len(dw.micDevices) == 0 || dw.app == nil {
		return nil
	}
	prefs := dw.app.Preferences()
	savedID := prefs.String(micDevicePref)
	auto := i18n.Current.UplinkMicAuto
	options := []string{auto}
	ids := map[string]string{auto: ""}
	selected := auto
	add := func(id, name string) string {
		label := shortMicName(name)
		for n := 2; ids[label] != "" || label == auto; n++ {
			label = fmt.Sprintf("%s (%d)", shortMicName(name), n)
		}
		options = append(options, label)
		ids[label] = id
		return label
	}
	present := false
	for _, d := range dw.micDevices {
		label := add(d.ID, d.Name)
		if d.ID == savedID {
			selected, present = label, true
		}
	}
	if savedID != "" && !present {
		// Unplugged: still the choice (Auto records meanwhile), shown so.
		selected = add(savedID, prefs.StringWithFallback(micDeviceNamePref, savedID))
	}
	picker := view.NewDeviceDashboardModePicker(options, selected, func(label string) {
		id, ok := ids[label]
		if !ok || dw.controlsLocked() || id == prefs.String(micDevicePref) {
			return
		}
		name := ""
		for _, d := range dw.micDevices {
			if d.ID == id {
				name = d.Name
			}
		}
		prefs.SetString(micDevicePref, id)
		prefs.SetString(micDeviceNamePref, name)
		logrus.Infof("🎤 [UPLINK] microphone -> %q", name)
		dw.restartMicCapture()
	})
	picker.OnHover = dw.dashboardAudioHover
	picker.SetDisabled(dw.controlsLocked())
	return picker
}

// shortMicName keeps a long endpoint name ("Headset Microphone (Jabra
// Evolve2 65)") from stretching the Audio card.
func shortMicName(name string) string {
	const max = 32
	r := []rune(name)
	if len(r) <= max {
		return name
	}
	return string(r[:max-1]) + "…"
}

// restartMicCapture reopens a running microphone capture on the device
// just picked; one not running picks it up when switched on.
func (dw *DiskWidget) restartMicCapture() {
	c, ok := dw.activeUplink[uplinkMicKey]
	if !ok {
		return
	}
	c.Stop()
	delete(dw.activeUplink, uplinkMicKey)
	dw.syncUplinkCaptures()
}
