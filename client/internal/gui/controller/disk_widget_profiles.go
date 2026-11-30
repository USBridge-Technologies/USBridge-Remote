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

// isAbsoluteUSBIdentity identifies tablet / PTP touchpad VID/PID profiles by ID
// so filtering works with both new and older KVM firmware.
func isAbsoluteUSBIdentity(id string) bool {
	switch id {
	case "perixx_peripad", "xppen_deco_pro", "huion_inspiroy", "wacom_intuos_pro":
		return true
	}
	return false
}

// preferredIdentityForProfile returns the best available USB identity ID on
// this KVM for the given High Emulate profile, or "" if none is available.
func (dw *DiskWidget) preferredIdentityForProfile(profile string) (kbm, audio string, change bool) {
	s := dw.usbIdentity
	if s == nil || len(s.Identities) == 0 {
		return "", "", false
	}
	hasID := func(id string) bool {
		for _, item := range s.Identities {
			if item.ID == id {
				return true
			}
		}
		return false
	}
	firstMatching := func(wantAudio, wantAbs bool) string {
		for _, item := range s.Identities {
			if item.Audio == wantAudio && (!wantAudio && isAbsoluteUSBIdentity(item.ID) == wantAbs || wantAudio) {
				return item.ID
			}
		}
		return ""
	}

	kbm, audio = s.KBM, s.Audio
	switch profile {
	case deviceProfileHighEmulateKBM:
		if kbm != "" && !isAbsoluteUSBIdentity(kbm) && hasID(kbm) {
			return kbm, "", audio != ""
		}
		for _, pref := range []string{"dell_km632", "cherry_touchpad", "ms_aio_media", "lenovo_combo", "hp_km"} {
			if hasID(pref) {
				return pref, "", true
			}
		}
		if fallback := firstMatching(false, false); fallback != "" {
			return fallback, "", true
		}
	case deviceProfileHighEmulateTablet:
		if kbm != "" && isAbsoluteUSBIdentity(kbm) && hasID(kbm) {
			return kbm, "", audio != ""
		}
		for _, pref := range []string{"perixx_peripad", "xppen_deco_pro", "huion_inspiroy", "wacom_intuos_pro"} {
			if hasID(pref) {
				return pref, "", true
			}
		}
		// Older KVM firmware without tablet IDs: keep or pick any non-audio combo.
		if kbm == "" {
			if fallback := firstMatching(false, false); fallback != "" {
				return fallback, "", true
			}
		}
	case deviceProfileHighEmulateAudio:
		if audio != "" && hasID(audio) {
			return kbm, audio, false
		}
		for _, pref := range []string{"mele_f10_pro", "rii_i25a", "logitech_g510"} {
			if hasID(pref) {
				return kbm, pref, true
			}
		}
		if fallback := firstMatching(true, false); fallback != "" {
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
// Emulate panel, filtered to real devices matching the active corporate sub-profile.
func (dw *DiskWidget) newProfileUSBIdentityPicker() fyne.CanvasObject {
	s := dw.usbIdentity
	if s == nil || len(s.Identities) == 0 {
		return nil
	}
	profile := dw.currentProfileID()
	wantAudio := profile == deviceProfileHighEmulateAudio
	wantAbs := profile == deviceProfileHighEmulateTablet

	current := s.KBM
	if wantAudio {
		current = s.Audio
	}

	labels := []string{usbIdentityOwn}
	ids := []string{""}
	selected := labels[0]

	addMatching := func(filterAbs bool) {
		for _, id := range s.Identities {
			if id.Audio != wantAudio {
				continue
			}
			if !wantAudio && filterAbs && isAbsoluteUSBIdentity(id.ID) != wantAbs {
				continue
			}
			labels = append(labels, id.Label)
			ids = append(ids, id.ID)
			if id.ID == current {
				selected = id.Label
			}
		}
	}
	addMatching(true)
	// Fallback for older firmware without dedicated tablet IDs: show all non-audio IDs.
	if len(labels) == 1 && !wantAudio {
		addMatching(false)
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
