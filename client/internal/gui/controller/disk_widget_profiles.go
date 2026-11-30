package controller

import (
	"time"

	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/models"
	"usbridge-client/internal/usbpass"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

// Device profile IDs for USBridge hardware KVMs: game-style presets at the top
// of the Devices tab ("Full", "High Emulate" with corporate sub-profiles, and
// "Custom"). Corporate High Emulate profiles hard-lock disallowed devices
// (storage, RNDIS, MTP backups/snapshots, and audio for no-audio modes) so
// they cannot be accidentally mounted under corporate DLP/EDR policies.
const (
	deviceProfileFull              = "full"
	deviceProfileCustom            = "custom"
	deviceProfileHighEmulateKBM    = "high_emulate_kbm"
	deviceProfileHighEmulateTablet = "high_emulate_tablet"
	deviceProfileHighEmulateAudio  = "high_emulate_kbm_audio"

	deviceProfilePrefPrefix = "devices.profile."
)

func isHighEmulateProfileID(id string) bool {
	switch id {
	case deviceProfileHighEmulateKBM, deviceProfileHighEmulateTablet, deviceProfileHighEmulateAudio:
		return true
	}
	return false
}

func normalizeDeviceProfileID(id string) string {
	switch id {
	case deviceProfileFull, deviceProfileCustom,
		deviceProfileHighEmulateKBM, deviceProfileHighEmulateTablet, deviceProfileHighEmulateAudio:
		return id
	default:
		return deviceProfileFull
	}
}

func (dw *DiskWidget) currentProfileID() string {
	if dw == nil || dw.activeProfile == "" {
		return deviceProfileFull
	}
	return normalizeDeviceProfileID(dw.activeProfile)
}

func (dw *DiskWidget) isHighEmulateProfile() bool {
	return isHighEmulateProfileID(dw.currentProfileID())
}

// loadDeviceProfile restores the last selected profile for deviceKey without
// rebuilding the KVM gadget on connect.
func (dw *DiskWidget) loadDeviceProfile(deviceKey string) {
	if dw == nil {
		return
	}
	saved := deviceProfileFull
	if dw.app != nil && deviceKey != "" {
		saved = dw.app.Preferences().StringWithFallback(deviceProfilePrefPrefix+deviceKey, deviceProfileFull)
	}
	dw.activeProfile = normalizeDeviceProfileID(saved)
	dw.highEmulateExpanded = isHighEmulateProfileID(dw.activeProfile)
	dw.syncDashboardProfileBar()
}

func (dw *DiskWidget) saveDeviceProfile() {
	if dw == nil || dw.app == nil || dw.usbClient == nil {
		return
	}
	key := dw.usbClient.DeviceKey()
	if key == "" {
		return
	}
	dw.app.Preferences().SetString(deviceProfilePrefPrefix+key, dw.currentProfileID())
}

// markProfileCustomIfFull switches from Full to Custom when the user manually
// toggles devices, mirroring graphics presets in games. High Emulate profiles
// are never silently downgraded: disallowed devices stay hard-locked until the
// user explicitly switches to Full or Custom.
func (dw *DiskWidget) markProfileCustomIfFull() {
	if dw == nil || !knownUSBridgeHardware(dw.agentOS) {
		return
	}
	if dw.currentProfileID() == deviceProfileFull {
		dw.activeProfile = deviceProfileCustom
		dw.saveDeviceProfile()
		dw.syncDashboardProfileBar()
	}
}

// profileAllowsDrive reports whether drive can be enabled/configured under the
// currently active device profile.
func (dw *DiskWidget) profileAllowsDrive(drive DriveItem) bool {
	if dw == nil || !knownUSBridgeHardware(dw.agentOS) {
		return true
	}
	profile := dw.currentProfileID()
	if !isHighEmulateProfileID(profile) {
		return true
	}
	switch {
	case drive.IsVideo, drive.IsAudio:
		// Passive HDMI / line-in capture is invisible to the target PC's USB bus.
		return true
	case drive.IsKeyboard, drive.IsMouse:
		return true
	case drive.IsUSBAudio:
		return profile == deviceProfileHighEmulateAudio
	case drive.IsUplink:
		if drive.UplinkKey == uplinkMicKey {
			return profile == deviceProfileHighEmulateAudio
		}
		// MIDI and client cameras are disabled in corporate stealth profiles.
		return false
	default:
		// Mass storage, ISO images, RNDIS network, MTP backups, gamepads,
		// USB passthrough, and pen tablets are hard-locked.
		return false
	}
}

// profileAllowsStorage reports whether adding/mounting storage images is
// allowed in the active profile.
func (dw *DiskWidget) profileAllowsStorage() bool {
	return dw == nil || !knownUSBridgeHardware(dw.agentOS) || !dw.isHighEmulateProfile()
}

// profileAllowsMouseModeSwitch reports whether the user can freely switch
// relative vs absolute mouse mode (locked in High Emulate profiles to match
// the emulated hardware class).
func (dw *DiskWidget) profileAllowsMouseModeSwitch() bool {
	return dw == nil || !knownUSBridgeHardware(dw.agentOS) || !dw.isHighEmulateProfile()
}

// isAbsoluteUSBIdentity identifies tablet / PTP touchpad VID/PID profiles both
// via the KVM's Absolute flag and by ID fallback for older firmware.
func isAbsoluteUSBIdentity(id models.USBIdentity) bool {
	if id.Absolute {
		return true
	}
	switch id.ID {
	case "perixx_peripad", "xppen_deco_pro", "huion_inspiroy", "wacom_intuos_pro", "veikk_a15_pro":
		return true
	}
	return false
}

// isCompositeMiniAudioIdentity reports whether id is a 2.4 GHz composite
// mini-keyboard dongle with USB audio (as opposed to a full-size keyboard like G510).
func isCompositeMiniAudioIdentity(id models.USBIdentity) bool {
	return id.Audio && id.ID != "logitech_g510"
}

// isAbsoluteMouseActive reports whether the KVM mouse is currently configured
// for absolute coordinates (tablet/digitizer transport).
func (dw *DiskWidget) isAbsoluteMouseActive() bool {
	if dw == nil {
		return false
	}
	for _, d := range dw.allDrives {
		if d.IsMouse && d.MouseType != "" {
			return mouseTransportType(d.MouseType) == mouseModeAbsolute
		}
	}
	if dw.preferredMouseMode != "" {
		return mouseTransportType(dw.preferredMouseMode) == mouseModeAbsolute
	}
	return false
}

// effectiveUSBIdentityCategory resolves which USB identity family should be
// offered in the HID and profile pickers:
//   - absolute mouse / tablet profile  -> graphic tablets & PTP touchpads
//   - relative mouse / KBM profile     -> keyboards with touchpads / combos
//   - USB audio profile                -> composite 2.4 GHz mini-keyboards with audio
func (dw *DiskWidget) effectiveUSBIdentityCategory(usbAudio bool) (wantAudio, wantAbs, miniAudioOnly bool) {
	switch dw.currentProfileID() {
	case deviceProfileHighEmulateTablet:
		return false, true, false
	case deviceProfileHighEmulateKBM:
		return false, false, false
	case deviceProfileHighEmulateAudio:
		return true, false, true
	default:
		if usbAudio {
			return true, false, false
		}
		return false, dw.isAbsoluteMouseActive(), false
	}
}

// filterUSBIdentities returns the subset of KVM USB identities matching the
// requested category, falling back gracefully on older KVM firmware that only
// ships the original identity set.
func (dw *DiskWidget) filterUSBIdentities(wantAudio, wantAbs, miniAudioOnly bool) []models.USBIdentity {
	s := dw.usbIdentity
	if s == nil || len(s.Identities) == 0 {
		return nil
	}
	var out []models.USBIdentity
	if wantAudio {
		if miniAudioOnly {
			for _, id := range s.Identities {
				if isCompositeMiniAudioIdentity(id) {
					out = append(out, id)
				}
			}
			if len(out) > 0 {
				return out
			}
		}
		for _, id := range s.Identities {
			if id.Audio {
				out = append(out, id)
			}
		}
		return out
	}
	for _, id := range s.Identities {
		if !id.Audio && isAbsoluteUSBIdentity(id) == wantAbs {
			out = append(out, id)
		}
	}
	if len(out) > 0 {
		return out
	}
	// Fallback for older firmware without dedicated tablet IDs: show all non-audio IDs.
	for _, id := range s.Identities {
		if !id.Audio {
			out = append(out, id)
		}
	}
	return out
}

// preferredIdentityForProfile returns the best available USB identity ID on
// this KVM for the given High Emulate profile, or "" if none is available.
func (dw *DiskWidget) preferredIdentityForProfile(profile string) (kbm, audio string, change bool) {
	s := dw.usbIdentity
	if s == nil || len(s.Identities) == 0 {
		return "", "", false
	}
	findByID := func(id string) *models.USBIdentity {
		for i := range s.Identities {
			if s.Identities[i].ID == id {
				return &s.Identities[i]
			}
		}
		return nil
	}
	hasID := func(id string) bool { return findByID(id) != nil }
	firstMatching := func(wantAudio, wantAbs, miniOnly bool) string {
		for _, item := range dw.filterUSBIdentities(wantAudio, wantAbs, miniOnly) {
			return item.ID
		}
		return ""
	}

	kbm, audio = s.KBM, s.Audio
	switch profile {
	case deviceProfileHighEmulateKBM:
		if cur := findByID(kbm); cur != nil && !cur.Audio && !isAbsoluteUSBIdentity(*cur) {
			return kbm, "", audio != ""
		}
		for _, pref := range []string{"cherry_touchpad", "ms_aio_media", "rii_x8", "dell_km632", "lenovo_combo", "hp_km"} {
			if hasID(pref) {
				return pref, "", true
			}
		}
		if fallback := firstMatching(false, false, false); fallback != "" {
			return fallback, "", true
		}
	case deviceProfileHighEmulateTablet:
		if cur := findByID(kbm); cur != nil && !cur.Audio && isAbsoluteUSBIdentity(*cur) {
			return kbm, "", audio != ""
		}
		for _, pref := range []string{"perixx_peripad", "wacom_intuos_pro", "huion_inspiroy", "xppen_deco_pro", "veikk_a15_pro"} {
			if hasID(pref) {
				return pref, "", true
			}
		}
		// Older KVM firmware without tablet IDs: keep or pick any non-audio combo.
		if kbm == "" {
			if fallback := firstMatching(false, false, false); fallback != "" {
				return fallback, "", true
			}
		}
	case deviceProfileHighEmulateAudio:
		if cur := findByID(audio); cur != nil && isCompositeMiniAudioIdentity(*cur) {
			return kbm, audio, false
		}
		for _, pref := range []string{"mele_f10_pro", "rii_i25a", "rii_mini_i13", "air_mouse_mx3", "logitech_g510"} {
			if hasID(pref) {
				return kbm, pref, true
			}
		}
		if fallback := firstMatching(true, false, true); fallback != "" {
			return kbm, fallback, true
		}
	}
	return kbm, audio, false
}

func (dw *DiskWidget) handleSelectFullProfile() {
	if dw.controlsLocked() {
		return
	}
	dw.activeProfile = deviceProfileFull
	dw.highEmulateExpanded = false
	dw.saveDeviceProfile()
	dw.refreshDashboard()
}

func (dw *DiskWidget) handleToggleHighEmulatePanel() {
	if dw.controlsLocked() {
		return
	}
	dw.highEmulateExpanded = !dw.highEmulateExpanded
	dw.syncDashboardProfileBar()
	if dw.dashboardContainer != nil {
		dw.dashboardContainer.Refresh()
	}
}

func (dw *DiskWidget) handleSelectCustomProfile() {
	if dw.controlsLocked() {
		return
	}
	dw.activeProfile = deviceProfileCustom
	dw.highEmulateExpanded = false
	dw.saveDeviceProfile()
	dw.refreshDashboard()
}

func (dw *DiskWidget) handleSelectHighEmulateSubProfile(id string) {
	if dw.controlsLocked() || !isHighEmulateProfileID(id) {
		return
	}
	dw.activeProfile = id
	dw.highEmulateExpanded = true
	dw.saveDeviceProfile()
	dw.applyHighEmulateProfile(id)
}

// applyHighEmulateProfile enforces a corporate High Emulate profile on the
// KVM: sets the required mouse mode, selects a matching real hardware USB
// identity, stops disallowed uplinks/passthrough, and rebuilds the gadget with
// only the profile's allowed USB functions.
func (dw *DiskWidget) applyHighEmulateProfile(profile string) {
	client := dw.usbClient
	if client == nil {
		dw.refreshDashboard()
		return
	}

	wantAudio := profile == deviceProfileHighEmulateAudio
	wantMouseMode := mouseModeCapture
	if profile == deviceProfileHighEmulateTablet {
		wantMouseMode = mouseModeAbsolute
	}

	// Stop disallowed client uplinks and USB passthrough immediately.
	for i := range dw.allDrives {
		if dw.allDrives[i].IsUplink && !dw.profileAllowsDrive(dw.allDrives[i]) {
			dw.allDrives[i].IsMounted = false
		}
	}
	dw.saveUplinks()
	dw.syncUplinkCaptures()
	usbpass.StopSession()
	dw.usbPassSessions = nil

	// Update mouse mode locally so the Control tab matches the profile.
	dw.preferredMouseMode = wantMouseMode
	for i := range dw.allDrives {
		if dw.allDrives[i].IsMouse {
			dw.allDrives[i].MouseType = wantMouseMode
		}
	}
	if dw.onMouseTypeChanged != nil {
		dw.onMouseTypeChanged(wantMouseMode)
	}

	// Build the clean gadget request list: Keyboard + Mouse (+ USB Audio if KBM+Audio).
	var reqs []models.DeviceStartRequest
	var hasUSBAudio bool
	var usbAudioMode string
	var hadUSBAudioMounted bool
	for _, d := range dw.allDrives {
		switch {
		case d.IsKeyboard:
			if req, err := dw.buildDeviceRequestForDrive(d, true); err == nil && req != nil {
				reqs = append(reqs, *req)
			}
		case d.IsMouse:
			dCopy := d
			dCopy.MouseType = wantMouseMode
			if req, err := dw.buildDeviceRequestForDrive(dCopy, true); err == nil && req != nil {
				reqs = append(reqs, *req)
			}
		case d.IsUSBAudio:
			hasUSBAudio = true
			hadUSBAudioMounted = d.IsMounted
			usbAudioMode = d.USBAudioMode
			if usbAudioMode == "" {
				usbAudioMode = "uac1"
			}
		}
	}

	kbmID, audioID, needIDChange := dw.preferredIdentityForProfile(profile)

	dw.beginOperation()
	go func() {
		defer dw.endOperation()

		// 1. Update USB hardware identity first (if needed) so the gadget
		//    rebuild immediately comes up with the corporate VID/PID.
		if needIDChange {
			if st, err := client.SetUSBIdentity(kbmID, audioID); err == nil && st != nil {
				fyne.Do(func() {
					dw.usbIdentity = st
				})
			} else if err != nil {
				logrus.Warnf("⚠️ [PROFILE] SetUSBIdentity(%q, %q): %v", kbmID, audioID, err)
			}
		}

		// 2. Stop any local NBD servers for unmounted storage images.
		dw.stopNBDAndCleanup(nil, true)

		// 3. Disconnect USB audio stream if switching to a no-audio profile.
		if !wantAudio && hadUSBAudioMounted && dw.onAudioDisconnect != nil {
			dw.onAudioDisconnect()
		}

		// 4. Rebuild gadget with only the profile's allowed devices (merge=false).
		if len(reqs) > 0 {
			if _, err := executeDeviceBatch(client, dw.startDevicesWithRetry, models.DeviceStartBatchRequest(reqs), false); err != nil {
				logrus.Errorf("❌ [PROFILE] Failed to apply %s: %v", profile, err)
				dw.showErrorAsync(err)
				return
			}
		}

		// 5. Enable USB audio codec for the KBM+Audio composite profile.
		if wantAudio && hasUSBAudio && dw.onUSBAudioConnect != nil {
			if dw.onAudioDisconnect != nil {
				dw.onAudioDisconnect()
			}
			dw.onUSBAudioConnect(usbAudioMode)
			time.Sleep(400 * time.Millisecond)
			if dw.onAudioConnect != nil {
				dw.onAudioConnect("uac")
			}
		}

		logrus.Infof("✅ [PROFILE] Applied device profile %s (mouse=%s, usbAudio=%v)", profile, wantMouseMode, wantAudio)
	}()
}

// newProfileUSBIdentityPicker builds the USB Identity dropdown for the High
// Emulate panel, filtered to real devices matching the active sub-profile.
func (dw *DiskWidget) newProfileUSBIdentityPicker() fyne.CanvasObject {
	s := dw.usbIdentity
	if s == nil || len(s.Identities) == 0 {
		return nil
	}
	wantAudio, wantAbs, miniAudioOnly := dw.effectiveUSBIdentityCategory(false)

	current := s.KBM
	if wantAudio {
		current = s.Audio
	}

	labels := []string{usbIdentityOwn}
	ids := []string{""}
	selected := labels[0]

	for _, id := range dw.filterUSBIdentities(wantAudio, wantAbs, miniAudioOnly) {
		labels = append(labels, id.Label)
		ids = append(ids, id.ID)
		if id.ID == current {
			selected = id.Label
		}
	}
	if len(labels) == 1 {
		return nil
	}

	p := view.NewDeviceDashboardModePicker(labels, selected, func(label string) {
		for i, l := range labels {
			if l != label || ids[i] == current {
				continue
			}
			kbm, aud := s.KBM, s.Audio
			switch {
			case wantAudio:
				aud = ids[i]
			case ids[i] == "":
				kbm, aud = "", ""
			default:
				kbm = ids[i]
			}
			dw.applyUSBIdentity(kbm, aud)
		}
	})
	p.SetDisabled(dw.controlsLocked())
	return p
}

// syncDashboardProfileBar refreshes the top Device Profile bar for USBridge KVMs.
func (dw *DiskWidget) syncDashboardProfileBar() {
	if dw == nil || dw.dashboardProfileBar == nil {
		return
	}
	if !knownUSBridgeHardware(dw.agentOS) {
		dw.dashboardProfileBar.Hide()
		return
	}

	strs := i18n.Current
	if strs == nil {
		strs = i18n.EN()
	}
	profile := dw.currentProfileID()
	group := profile
	if isHighEmulateProfileID(profile) {
		group = "high_emulate"
	}

	st := view.DeviceProfileBarState{
		ActiveGroup: group,
		ActiveID:    profile,
		Expanded:    dw.highEmulateExpanded,
		Disabled:    dw.controlsLocked(),
		HighEmulateOptions: []view.ProfileOption{
			{
				ID:          deviceProfileHighEmulateKBM,
				Title:       strs.DevicesProfileHighEmulateKBM,
				Description: strs.DevicesProfileHighEmulateKBMDesc,
				Available:   []string{"Keyboard", "Mouse (Capture)", "Video"},
				Active:      profile == deviceProfileHighEmulateKBM,
			},
			{
				ID:          deviceProfileHighEmulateTablet,
				Title:       strs.DevicesProfileHighEmulateTablet,
				Description: strs.DevicesProfileHighEmulateTabletDesc,
				Available:   []string{"Keyboard", "Mouse (Absolute)", "Video"},
				Active:      profile == deviceProfileHighEmulateTablet,
			},
			{
				ID:          deviceProfileHighEmulateAudio,
				Title:       strs.DevicesProfileHighEmulateKBMAudio,
				Description: strs.DevicesProfileHighEmulateKBMAudioDesc,
				Available:   []string{"Keyboard", "Mouse (Capture)", "USB Audio", "Mic", "Video"},
				Active:      profile == deviceProfileHighEmulateAudio,
			},
		},
	}

	switch profile {
	case deviceProfileFull:
		st.Description = strs.DevicesProfileFullDesc
		st.Available = []string{"Keyboard", "Mouse", "USB Audio", "Mic / MIDI", "Storage / ISO", "Network (RNDIS)", "Backups (MTP)", "Snapshots"}
	case deviceProfileCustom:
		st.Description = strs.DevicesProfileCustomDesc
		st.Available = []string{"Custom USB set", "Video", "Audio", "Storage / ISO", "Network", "Backups"}
	case deviceProfileHighEmulateKBM:
		st.Description = strs.DevicesProfileHighEmulateKBMDesc
		st.Available = []string{"Keyboard", "Mouse (Capture)", "Video (HDMI)"}
		st.Warning = strs.DevicesProfileWarnNoAudio
	case deviceProfileHighEmulateTablet:
		st.Description = strs.DevicesProfileHighEmulateTabletDesc
		st.Available = []string{"Keyboard", "Mouse (Absolute / Digitizer)", "Video (HDMI)"}
		st.Warning = strs.DevicesProfileWarnNoAudio
		st.ExtraHint = strs.DevicesProfileLinuxTabletHint
	case deviceProfileHighEmulateAudio:
		st.Description = strs.DevicesProfileHighEmulateKBMAudioDesc
		st.Available = []string{"Keyboard", "Mouse (Capture)", "USB Audio", "Microphone", "Video (HDMI)"}
		st.Warning = strs.DevicesProfileWarnAudio
	}

	if dw.highEmulateExpanded {
		st.USBIdentityPicker = dw.newProfileUSBIdentityPicker()
		st.EDIDPicker = dw.newDashboardEDIDPicker()
	}

	dw.dashboardProfileBar.Show()
	dw.dashboardProfileBar.SetState(st)
}
