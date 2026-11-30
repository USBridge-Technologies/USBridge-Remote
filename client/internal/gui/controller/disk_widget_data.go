package controller

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"usbridge-client/internal/api"
	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/models"
	"usbridge-client/internal/platform"
	"usbridge-client/internal/service"
	"usbridge-client/internal/usbpass"

	"github.com/sirupsen/logrus"
)

func firstNonEmpty(values ...string) string {
	for _, value := range values {
		if strings.TrimSpace(value) != "" {
			return value
		}
	}
	return ""
}

// uploadState holds the upload state so it can be restored after combineDrives
type uploadState struct {
	progress float64
	speed    float64
}

// loadLocalDrives loads local devices via the API
func (dw *DiskWidget) loadLocalDrives() {
	if !dw.loadingLocalDrives.CompareAndSwap(false, true) {
		logrus.Debug("loadLocalDrives already in flight, skipping overlapping refresh")
		return
	}
	go func() {
		defer dw.loadingLocalDrives.Store(false)
		client := dw.usbClient
		if client == nil {
			logrus.Debug("USB client not initialized, skipping local device load")
			return
		}

		localDrives, err := client.GetLocalDrives()
		if err != nil {
			logrus.Errorf("Error loading local devices: %v", err)
			return
		}

		// Convert to pointers
		dw.localDrives = make([]*models.LocalDrive, len(localDrives.Drives))
		for i := range localDrives.Drives {
			dw.localDrives[i] = &localDrives.Drives[i]
		}

		logrus.Debugf("Loaded %d devices from the API", len(dw.localDrives))
		dw.updateUIAsync(func() {
			dw.scheduleCombine()
		})

		// Load info about SD card space (iso/data/backup partition)
		dw.loadISOSpace()
	}()
}

// loadISOSpace loads info about SD card space
func (dw *DiskWidget) loadISOSpace() {
	client := dw.usbClient
	if client == nil {
		return
	}
	spaceInfo, err := client.GetISOSpace()
	if err != nil {
		logrus.Debugf("SD card space info unavailable: %v", err)
		dw.updateUIAsync(func() {
			dw.sdSpaceInfo = nil
			dw.updateSDStorageInfo()
		})
		return
	}
	dw.updateUIAsync(func() {
		dw.sdSpaceInfo = spaceInfo
		dw.updateSDStorageInfo()
	})
}

// updateSDStorageInfo updates the progress bar in the main window via callback
func (dw *DiskWidget) updateSDStorageInfo() {
	dw.syncDashboardBackupSpace()
	if dw.sdSpaceInfo == nil || dw.sdSpaceInfo.TotalSpace <= 0 {
		if dw.onStorageInfoUpdate != nil {
			dw.onStorageInfoUpdate(0, 0, 0)
		}
		return
	}
	usedPct := dw.sdSpaceInfo.UsedPercent
	total := dw.sdSpaceInfo.TotalSpace
	available := dw.sdSpaceInfo.AvailableSpace
	if dw.onStorageInfoUpdate != nil {
		dw.onStorageInfoUpdate(usedPct/100, available, total)
	}
}

// syncDashboardBackupSpace fills the Backups card header meter from the
// latest SD-card reading (same ISOSpaceInfo the header chip uses). Hidden
// until a real total is known -- GetDashboardContainer may not have built
// the meter yet, which is why this no-ops on a nil widget.
func (dw *DiskWidget) syncDashboardBackupSpace() {
	if dw.dashboardBackupSpace == nil {
		return
	}
	info := dw.sdSpaceInfo
	if info == nil || info.TotalSpace <= 0 {
		dw.dashboardBackupSpace.Clear()
		return
	}
	used := info.UsedSpace
	if used <= 0 {
		used = info.TotalSpace - info.AvailableSpace
		if used < 0 {
			used = 0
		}
	}
	pct := info.UsedPercent / 100
	if pct <= 0 && info.TotalSpace > 0 {
		pct = float64(used) / float64(info.TotalSpace)
	}
	dw.dashboardBackupSpace.Set(pct, models.FormatStorageSizeOnly(used, info.TotalSpace))
}

// loadLocalFiles loads local files from the isos folder
func (dw *DiskWidget) loadLocalFiles() {
	if !dw.loadingLocalFiles.CompareAndSwap(false, true) {
		logrus.Debug("loadLocalFiles already in flight, skipping overlapping refresh")
		return
	}

	go func() {
		defer dw.loadingLocalFiles.Store(false)

		var foundFiles []*models.DiskInfo

		for _, scanPath := range dw.scanPaths {
			if _, err := os.Stat(scanPath); os.IsNotExist(err) {
				continue
			}

			err := filepath.Walk(scanPath, func(path string, info os.FileInfo, err error) error {
				if err != nil {
					return nil
				}

				if info.IsDir() {
					return nil
				}

				if dw.isSupportedFile(path) {
					diskInfo, err := models.NewDiskInfo(path)
					if err != nil {
						logrus.Errorf("Error creating DiskInfo for %s: %v", path, err)
						return nil
					}

					foundFiles = append(foundFiles, diskInfo)
				}

				return nil
			})

			if err != nil {
				logrus.Errorf("Error scanning %s: %v", scanPath, err)
			}
		}

		logrus.Debugf("Found %d local files", len(foundFiles))
		dw.updateUIAsync(func() {
			dw.localFiles = foundFiles
			dw.scheduleCombine()
		})
	}()
}

func (dw *DiskWidget) loadVideoDevices() {
	if !dw.loadingVideoDevices.CompareAndSwap(false, true) {
		logrus.Debug("loadVideoDevices already in flight, skipping overlapping refresh")
		return
	}
	go func() {
		defer dw.loadingVideoDevices.Store(false)
		devices, err := getAvailableVideoDevices(dw.usbClient)
		if err != nil {
			logrus.Debugf("video devices unavailable: %v", err)
			dw.updateUIAsync(func() {
				dw.videoDevices = nil
				dw.scheduleCombine()
			})
			return
		}

		dw.updateUIAsync(func() {
			dw.videoDevices = devices
			dw.scheduleCombine()
			if dw.onVideoDevicesChanged != nil {
				dw.onVideoDevicesChanged(devices)
			}
		})
	}()
}

func (dw *DiskWidget) loadAudioDevices() {
	if !dw.loadingAudioDevices.CompareAndSwap(false, true) {
		logrus.Debug("loadAudioDevices already in flight, skipping overlapping refresh")
		return
	}
	go func() {
		defer dw.loadingAudioDevices.Store(false)
		if dw.usbClient == nil {
			dw.updateUIAsync(func() {
				dw.audioDevices = nil
				dw.scheduleCombine()
			})
			return
		}
		devices, err := dw.usbClient.GetAudioDevices()
		if err != nil {
			logrus.Debugf("audio devices unavailable: %v", err)
			dw.updateUIAsync(func() {
				dw.audioDevices = nil
				dw.scheduleCombine()
			})
			return
		}
		dw.updateUIAsync(func() {
			dw.audioDevices = devices
			dw.scheduleCombine()
		})
	}()
}

// isSupportedFile checks whether the file is supported
func (dw *DiskWidget) isSupportedFile(filePath string) bool {
	diskInfo := &models.DiskInfo{Path: filePath}
	return diskInfo.IsSupported(dw.supportedTypes)
}

// combineDrives merges devices from the API, local files, and keyboard
func (dw *DiskWidget) combineDrives() {
	// Save the upload and mount state before rebuilding
	uploadingByPath := make(map[string]uploadState)
	mountingByExportName := make(map[string]bool)
	oldReadOnly := make(map[string]bool)
	selectedKeys := make(map[string]bool)
	oldMouseType := normalizeMouseMode(dw.preferredMouseMode) // preserve the user's choice (touchpad/touchscreen/absolute)
	oldRNDISMode := "auto"
	oldGamepadMode := "" // "" = not chosen; resolved per agent by effectiveGamepadMode
	oldUSBAudioMode := "uac1"
	// oldPenMounted preserves a locally-captured pen tablet's toggle state
	// across the rebuild below -- there is no agent-reported "mounted"
	// signal for this source the way gamepad/keyboard/mouse have (see
	// disk_widget_pen.go's newPenTabletToggle doc comment), so it has to be
	// carried over by hand like oldGamepadMode is.
	oldPenMounted := make(map[string]bool)
	oldUplinkMounted := make(map[string]bool)
	for i, d := range dw.allDrives {
		if d.IsMouse && d.MouseType != "" {
			oldMouseType = d.MouseType
		}
		if d.IsRNDIS && d.RNDISMode != "" {
			oldRNDISMode = d.RNDISMode
		}
		if d.IsGamepad && d.GamepadMode != "" {
			oldGamepadMode = d.GamepadMode
		}
		if d.IsPenTablet && d.PenTabletID != "" {
			oldPenMounted[d.PenTabletID] = d.IsMounted
		}
		if d.IsUplink {
			oldUplinkMounted[d.UplinkKey] = d.IsMounted
		}
		if d.IsUSBAudio && d.USBAudioMode != "" {
			oldUSBAudioMode = d.USBAudioMode
		}
		if d.IsUploading && d.DiskInfo != nil && d.DiskInfo.Path != "" {
			uploadingByPath[d.DiskInfo.Path] = uploadState{progress: d.UploadProgress, speed: d.UploadSpeed}
		}
		if d.IsMounting {
			if d.DiskInfo != nil {
				mountingByExportName[d.DiskInfo.Name] = true
			} else if d.LocalDrive != nil {
				mountingByExportName[d.LocalDrive.Name] = true
			} else {
				mountingByExportName[d.Name] = true
			}
		}
		// Preserve RO/RW for overlay images (vdi/vmdk/qcow2)
		key := ""
		if d.DiskInfo != nil {
			key = d.DiskInfo.Path
		} else if d.LocalDrive != nil && d.LocalDrive.SourceType != "mtp" {
			key = "api:" + d.LocalDrive.Name
		}
		if key != "" {
			ext := ""
			if d.DiskInfo != nil {
				ext = strings.ToLower(filepath.Ext(d.DiskInfo.Path))
			} else if d.LocalDrive != nil {
				ext = strings.ToLower(filepath.Ext(d.LocalDrive.Name))
			}
			if service.IsOverlayCapableExtension(ext) {
				oldReadOnly[key] = d.ReadOnly
			}
		}
		dw.selectedItemsMu.RLock()
		isSelected := dw.selectedItems[i]
		dw.selectedItemsMu.RUnlock()
		if isSelected {
			selectedKeys[driveSelectionKey(d)] = true
		}
	}

	dw.allDrives = make([]DriveItem, 0)

	if dw.devicesTraceBudget > 0 {
		logrus.Infof("[devices-ui] combineDrives: api localDrives=%d", len(dw.localDrives))
		// Charged even with zero drives to iterate below -- otherwise this
		// summary line alone never decrements the budget and logs on every
		// combineDrives call forever whenever localDrives is empty (the
		// common case before any device is plugged in). Confirmed live:
		// this was spamming "api localDrives=0" once a second indefinitely.
		dw.devicesTraceBudget--
		for idx, drive := range dw.localDrives {
			if dw.devicesTraceBudget <= 0 {
				break
			}
			logrus.Infof(
				"[devices-ui] api drive[%d]: name=%q source_type=%q file_type=%q mounted=%v source_path=%q",
				idx,
				drive.Name,
				drive.SourceType,
				drive.FileType,
				drive.IsMounted,
				drive.SourcePath,
			)
			dw.devicesTraceBudget--
		}
	}

	// Add devices from the API
	for _, drive := range dw.localDrives {
		// By default: overlay images (vdi/vmdk/qcow2) are RW, otherwise RO
		readOnly := true
		if drive.SourceType != "mtp" {
			ext := strings.ToLower(filepath.Ext(drive.Name))
			if service.IsOverlayCapableExtension(ext) && ext != ".iso" {
				readOnly = false
			}
			if ro, ok := oldReadOnly["api:"+drive.Name]; ok {
				readOnly = ro
			}
		}
		item := DriveItem{
			Name:       drive.Name,
			Size:       drive.FormatSize(),
			Source:     "api",
			IsMounted:  drive.IsMounted,
			LocalDrive: drive,
			ReadOnly:   readOnly,
		}
		dw.allDrives = append(dw.allDrives, item)
	}

	// Add local files
	for _, file := range dw.localFiles {
		ext := strings.ToLower(filepath.Ext(file.Path))
		readOnly := !service.IsOverlayCapableExtension(ext) || ext == ".iso"
		if ro, ok := oldReadOnly[file.Path]; ok {
			readOnly = ro
		}
		item := DriveItem{
			Name:      file.Name,
			Size:      file.FormatSize(),
			Source:    "local",
			IsMounted: false,
			DiskInfo:  file,
			ReadOnly:  readOnly,
		}
		dw.allDrives = append(dw.allDrives, item)
	}

	// Add user images
	for _, file := range dw.userImages {
		logrus.Debugf("🔍 [combineDrives] Processing user image: Name='%s', Path='%s', Type='%s'", file.Name, file.Path, file.Type)
		displayName := dw.formatPathForDisplay(file.Path, file.Name)
		logrus.Debugf("🔍 [combineDrives] After formatPathForDisplay: displayName='%s'", displayName)

		ext := strings.ToLower(filepath.Ext(file.Path))
		readOnly := !service.IsOverlayCapableExtension(ext) || ext == ".iso"
		if ro, ok := oldReadOnly[file.Path]; ok {
			readOnly = ro
		}
		item := DriveItem{
			Name:      displayName,
			Size:      file.FormatSize(),
			Source:    "user",
			IsMounted: false,
			DiskInfo:  file,
			ReadOnly:  readOnly,
		}
		dw.allDrives = append(dw.allDrives, item)
	}

	// Add video devices
	for i := range dw.videoDevices {
		device := dw.videoDevices[i]
		item := DriveItem{
			Name:        fmt.Sprintf("%s [%s]", firstNonEmpty(device.Description, device.Name, device.Path), device.Path),
			Size:        device.Path,
			Source:      "video",
			IsMounted:   false,
			IsVideo:     true,
			VideoDevice: &dw.videoDevices[i],
		}
		dw.allDrives = append(dw.allDrives, item)
	}

	// Add the keyboard
	keyboardItem := DriveItem{
		Name:       i18n.Current.DeviceKeyboard,
		Size:       "N/A",
		Source:     "keyboard",
		IsMounted:  false,
		IsKeyboard: true,
	}
	dw.allDrives = append(dw.allDrives, keyboardItem)

	// Add the mouse
	oldMouseType = normalizeMouseMode(oldMouseType)
	oldRNDISMode = normalizeRNDISMode(oldRNDISMode)
	mouseItem := DriveItem{
		Name:      i18n.Current.DeviceMouse,
		Size:      "N/A",
		Source:    "mouse",
		IsMounted: false,
		IsMouse:   true,
		MouseType: oldMouseType,
	}
	dw.allDrives = append(dw.allDrives, mouseItem)

	// Add the network card (RNDIS) - only on known USBridge KVM hardware
	if knownUSBridgeHardware(dw.agentOS) {
		rndisItem := DriveItem{
			Name:      i18n.Current.DeviceNetworkCard,
			Size:      "N/A",
			Source:    "rndis",
			IsMounted: false,
			IsRNDIS:   true,
			RNDISMode: oldRNDISMode,
		}
		dw.allDrives = append(dw.allDrives, rndisItem)
	}

	// Add gamepads from the system (macOS: IOKit; other platforms: empty)
	for _, gpad := range dw.gamepadDevices {
		gamepadItem := DriveItem{
			Name:             gpad.Name,
			Size:             "N/A",
			Source:           "gamepad",
			IsMounted:        false,
			IsGamepad:        true,
			GamepadID:        gpad.ID,
			GamepadMode:      oldGamepadMode,
			GamepadVendorID:  gpad.VendorID,
			GamepadProductID: gpad.ProductID,
		}
		dw.allDrives = append(dw.allDrives, gamepadItem)
	}

	// usbpassVIDs tracks which vendor IDs are already represented by a raw
	// USB-passthrough row (dw.usbPassDevices, populated below) so the pen-
	// tablet loop right after can skip adding a second, redundant card for
	// the same physical device -- see that loop's doc comment.
	usbpassVIDs := make(map[string]bool, len(dw.usbPassDevices))
	for _, d := range dw.usbPassDevices {
		usbpassVIDs[strings.ToLower(d.VID)] = true
	}

	// Add pen tablets captured locally (macOS: IOKit; web build: a WebHID
	// grant) -- distinct from a real tablet forwarded raw from the agent's
	// own machine (drive.IsUSBPassthrough && isWacomTablet, see
	// disk_widget_dashboard.go). When the same physical tablet is also
	// enumerated as a raw USB-passthrough device (true for every Wacom on
	// macOS since listHIDDarwin's HID enumeration was generalized beyond
	// Wacom), skip the local-capture row here and let the passthrough one
	// represent it -- otherwise the same tablet shows up as two cards.
	for _, tab := range dw.penTablets {
		if usbpassVIDs[strings.ToLower(fmt.Sprintf("%04x", tab.VID))] {
			continue
		}
		penItem := DriveItem{
			Name:        tab.Name,
			Size:        "N/A",
			Source:      "pen",
			IsMounted:   oldPenMounted[tab.ID],
			IsPenTablet: true,
			PenTabletID: tab.ID,
		}
		dw.allDrives = append(dw.allDrives, penItem)
	}

	// Add audio capture devices
	for i := range dw.audioDevices {
		device := dw.audioDevices[i]
		audioItem := DriveItem{
			Name:        fmt.Sprintf("%s [%s]", firstNonEmpty(device.Description, device.Name, device.Path), device.Path),
			Size:        device.Path,
			Source:      "audio",
			IsMounted:   false,
			IsAudio:     true,
			AudioDevice: &dw.audioDevices[i],
		}
		dw.allDrives = append(dw.allDrives, audioItem)
	}

	// USB Audio Gadget (UAC) — only on known USBridge KVM hardware
	if knownUSBridgeHardware(dw.agentOS) {
		usbAudioItem := DriveItem{
			Name:         i18n.Current.DeviceUSBAudio,
			Size:         "N/A",
			Source:       "usbaudio",
			IsMounted:    false,
			IsUSBAudio:   true,
			USBAudioMode: oldUSBAudioMode,
		}
		dw.allDrives = append(dw.allDrives, usbAudioItem)
	}
	// The other direction: this client's microphone, MIDI inputs and
	// cameras into the target PC (disk_widget_uplink.go) -- a board's own
	// USB gadget, or the streamer's virtual USB devices on a PC running
	// the agent.
	dw.allDrives = append(dw.allDrives, dw.uplinkItems(oldUplinkMounted)...)

	for i := range dw.usbPassDevices {
		d := dw.usbPassDevices[i]
		name := d.Description
		if name == "" {
			name = d.VID + ":" + d.PID
		}
		if d.Protected {
			name = name + " (" + i18n.Current.USBPassthroughProtected + ")"
		}
		dw.allDrives = append(dw.allDrives, DriveItem{
			Name:             name,
			Size:             d.VID + ":" + d.PID,
			Source:           "usbpass",
			IsUSBPassthrough: true,
			USBPassthrough:   &dw.usbPassDevices[i],
		})
	}

	// Restore the upload and mount state
	for i := range dw.allDrives {
		if dw.allDrives[i].DiskInfo != nil {
			if state, ok := uploadingByPath[dw.allDrives[i].DiskInfo.Path]; ok {
				dw.allDrives[i].IsUploading = true
				dw.allDrives[i].UploadProgress = state.progress
				dw.allDrives[i].UploadSpeed = state.speed
			}
			if mountingByExportName[dw.allDrives[i].DiskInfo.Name] {
				dw.allDrives[i].IsMounting = true
			}
		}
		if dw.allDrives[i].LocalDrive != nil && mountingByExportName[dw.allDrives[i].LocalDrive.Name] {
			dw.allDrives[i].IsMounting = true
		}
	}
	remappedSelection := make(map[int]bool, len(selectedKeys))
	for i := range dw.allDrives {
		if dw.allDrives[i].IsVideo {
			continue
		}
		if selectedKeys[driveSelectionKey(dw.allDrives[i])] {
			remappedSelection[i] = true
		}
	}
	dw.selectedItemsMu.Lock()
	dw.selectedItems = remappedSelection
	dw.selectedItemsMu.Unlock()

	dw.updateDevicesStatus()
	dw.rebuildListItems()

	logrus.Debugf("Combined %d items (API: %d, local: %d, user: %d, video: %d, keyboard: 1, mouse: 1, RNDIS: %v), agentOS: %q",
		len(dw.allDrives), len(dw.localDrives), len(dw.localFiles), len(dw.userImages), len(dw.videoDevices), knownUSBridgeHardware(dw.agentOS), dw.agentOS)
}

// loadGamepadDevices refreshes the gamepad list from the OS and rebuilds the device list.
func (dw *DiskWidget) loadGamepadDevices() {
	gamepads := platform.EnumerateGamepads()
	ids := make([]string, 0, len(gamepads))
	for _, g := range gamepads {
		ids = append(ids, fmt.Sprintf("%s %q %s:%s", g.ID, g.Name, g.VendorID, g.ProductID))
	}
	// Logged only when the result changes -- this runs on a 1s poll
	// (gamepadPollInterval) for the whole widget lifetime on every platform,
	// so logging unconditionally spams "gamepads found: 0 []" indefinitely
	// whenever nothing is plugged in.
	if sig := fmt.Sprintf("%d %v", len(gamepads), ids); sig != dw.lastGamepadLogSig {
		dw.lastGamepadLogSig = sig
		logrus.Infof("🎮 gamepads found: %d %v", len(gamepads), ids)
	}
	dw.updateUIAsync(func() {
		dw.gamepadDevices = gamepads
		dw.scheduleCombine()
	})
}

// loadPenTabletDevices refreshes the pen tablet list (platform.ListPenTablets --
// macOS's own IOKit tap, or a WebHID grant on the web build) and rebuilds the
// device list, same pattern as loadGamepadDevices.
func (dw *DiskWidget) loadPenTabletDevices() {
	tablets := platform.ListPenTablets()
	dw.updateUIAsync(func() {
		dw.penTablets = tablets
		dw.scheduleCombine()
	})
}

func (dw *DiskWidget) loadUSBPassthroughDevices() {
	go func() {
		devs, err := usbpass.ListLocal()
		if err != nil {
			logrus.Debugf("usb passthrough list: %v", err)
			devs = nil
		}
		dw.updateUIAsync(func() {
			dw.usbPassDevices = devs
			dw.scheduleCombine()
		})
	}()
}

// diskMediaStatus: see DiskWidget.mediaStatus.
type diskMediaStatus struct {
	videoKnown     bool
	videoPath      string
	videoStreaming bool
	virtualDisplay bool
	audioPath      string
	audioName      string
	audioStreaming bool
}

// fetchDiskMediaStatus asks the agent; never on the UI goroutine.
func fetchDiskMediaStatus(client *api.USBClient) *diskMediaStatus {
	var m diskMediaStatus
	if info, err := getVideoInfoData(client); err == nil && info != nil {
		m.videoKnown = true
		m.videoPath = info.Device
		m.videoStreaming = info.Streaming
		m.virtualDisplay = info.VirtualDisplaySupported
	}
	if info, err := client.GetAudioInfo(); err == nil && info != nil {
		m.audioPath = info.DevicePath
		m.audioName = info.DeviceName
		m.audioStreaming = info.Streaming
	}
	return &m
}

// loadMountedDevices loads mounted devices via the API
func (dw *DiskWidget) loadMountedDevices() {
	if !dw.loadingMountedInfo.CompareAndSwap(false, true) {
		logrus.Debug("loadMountedDevices already in flight, skipping overlapping refresh")
		return
	}
	go func() {
		defer dw.loadingMountedInfo.Store(false)
		// Capture once: UpdateClient(nil) on disconnect races with this
		// goroutine (seen on Windows as a nil deref in GetUSBPassthroughStatus
		// after GetDeviceInfo already succeeded).
		client := dw.usbClient
		if client == nil {
			logrus.Debug("USB client not initialized, skipping device load")
			return
		}

		deviceInfo, err := client.GetDeviceInfo()
		if err != nil {
			logrus.Errorf("Error loading device info: %v", err)
			return
		}

		var passSessions []string
		if st, err := client.GetUSBPassthroughStatus(); err == nil && st != nil {
			passSessions = append([]string(nil), st.Sessions...)
		}

		dw.mediaStatus.Store(fetchDiskMediaStatus(client))

		logrus.Debugf("Loaded %d mounted devices, agentOS='%s', usbpass_sessions=%d",
			len(deviceInfo.Devices), deviceInfo.AgentOS, len(passSessions))
		dw.updateUIAsync(func() {
			dw.mountedDevices = make([]*models.DeviceInfo, len(deviceInfo.Devices))
			for i := range deviceInfo.Devices {
				dw.mountedDevices[i] = &deviceInfo.Devices[i]
			}
			dw.setAgentUSBBroker(deviceInfo.USBBroker)
			dw.setAgentSetupNetwork(deviceInfo.SetupNetwork)
			dw.setAgentUSBEndpoints(deviceInfo.USBEndpoints)
			dw.applyLiveAgentIdentity(deviceInfo.AgentOS, deviceInfo.AgentProtocol)
			dw.usbPassSessions = passSessions
			if dw.onAgentProtocol != nil && dw.agentProtocol != "" {
				dw.onAgentProtocol(dw.agentProtocol)
			}
			// Only propagate the server's MountInProgress flag when no local user
			// operation is in flight — a stale poll response must not re-lock the UI
			// after endOperation() already cleared the flag.
			if !dw.userOperationInFlight.Load() {
				dw.apiMountInProgress.Store(deviceInfo.MountInProgress)
			}
			dw.scheduleCombine()
		})
	}()
}

// updateDevicesStatus updates the status of all devices in the list
func (dw *DiskWidget) updateDevicesStatus() {
	logrus.Debugf("🔄 Updating device status. Total devices: %d, mounted: %d", len(dw.allDrives), len(dw.mountedDevices))

	for _, device := range dw.mountedDevices {
		logrus.Debugf("📡 Mounted device: name='%s', device='%s', type='%s', status='%s'",
			device.Name, device.Device, device.Type, device.Status)
	}

	nbdExportToDriveName := make(map[string]string)
	dw.nbdServersMu.Lock()
	for name, srv := range dw.nbdServers {
		if srv != nil && srv.IsRunning() {
			apiName := srv.NBDExportNameForAPI()
			if apiName != "" {
				nbdExportToDriveName[apiName] = name
			}
		}
	}
	dw.nbdServersMu.Unlock()

	var media diskMediaStatus
	if m := dw.mediaStatus.Load(); m != nil {
		media = *m
	}
	currentVideoPath, videoStreaming := media.videoPath, media.videoStreaming
	if media.videoKnown {
		dw.virtualDisplaySupported.Store(media.virtualDisplay)
	}
	currentAudioPath, currentAudioName, audioStreaming := media.audioPath, media.audioName, media.audioStreaming
	// While user's audio switch is in-flight the server may still report the old device.
	// Use the pending path to keep the UI stable and prevent combineDrives from reverting
	// the optimistic selection the user just made.
	if pending, _ := dw.pendingAudioPath.Load().(string); pending != "" {
		currentAudioPath = pending
		audioStreaming = true
	}

	drives := dw.allDrives
	usedMountedIdx := make(map[int]bool)
	gamepadAssignment := gamepadDeviceAssignment(drives, dw.mountedDevices, dw.virtualPads(), usedMountedIdx)
	for i := range drives {
		drive := &drives[i]
		oldStatus := drive.IsMounted
		isMounted := false

		if drive.IsVideo {
			if drive.VideoDevice != nil && videoStreaming && drive.VideoDevice.Path == currentVideoPath {
				isMounted = true
			}
			drive.IsMounted = isMounted
			logrus.Debugf("📺 %s (%s): %v -> %v", drive.Name, drive.Source, oldStatus, drive.IsMounted)
			continue
		}

		if drive.IsAudio {
			if drive.AudioDevice != nil && audioStreaming {
				// Match by ALSA path (canonical) OR by device name (fallback for older server
				// binaries that stored the PulseAudio source name as device_path).
				pathMatch := drive.AudioDevice.Path == currentAudioPath
				nameMatch := currentAudioName != "" && drive.AudioDevice.Name == currentAudioName
				if pathMatch || nameMatch {
					isMounted = true
				}
			}
			drive.IsMounted = isMounted
			logrus.Debugf("🔊 %s (%s): %v -> %v", drive.Name, drive.Source, oldStatus, drive.IsMounted)
			continue
		}

		// A locally-captured pen tablet (IsPenTablet) has no agent-reported
		// mountedDevices entry at all -- its IsMounted is purely the
		// newPenTabletToggle click already applied during the rebuild above
		// (disk_widget_pen.go), and this whole per-drive loop only exists to
		// reconcile *that* signal, which doesn't apply here. Leaving
		// isMounted (the local var, defaulted to false above) in charge past
		// this point -- as every kind below IsPenTablet in this loop except
		// the ones with their own early continue does -- would silently
		// reset the toggle back off on every single combine cycle: confirmed
		// live as the toggle appearing to take effect (capture starts) and
		// then getting torn down again within a few hundred ms, every time,
		// since combineDrives calls syncPenCaptures at its own tail.
		if drive.IsPenTablet || drive.IsUplink {
			continue
		}

		// Resolved by gamepadDeviceAssignment above, not by the generic
		// nested loop below -- see that function's doc comment for why a
		// gamepad row needs its own two-pass (exact-identity-first) matching
		// instead of the first-available-wins search every other kind here
		// uses.
		if drive.IsGamepad {
			if j, ok := gamepadAssignment[i]; ok {
				isMounted = true
				device := dw.mountedDevices[j]
				logrus.Debugf("🎮 Found connected gamepad: %s (type: %s, device: %s)", device.Name, device.Type, device.Device)
			}
			drive.IsMounted = isMounted
			logrus.Debugf("🎮 %s (gamepad): %v -> %v", drive.Name, oldStatus, drive.IsMounted)
			continue
		}

		// USB passthrough green = this client's local export is active.
		// Do NOT use agent /status sessions alone: the broker historically
		// left stale entries after detach, so disconnect looked still mounted.
		if drive.IsUSBPassthrough {
			if drive.USBPassthrough != nil {
				bus := drive.USBPassthrough.BusID
				for _, id := range usbpass.ActiveBusIDs() {
					if strings.EqualFold(id, bus) {
						isMounted = true
						break
					}
				}
			}
			drive.IsMounted = isMounted
			logrus.Debugf("🔌 %s (usbpass): %v -> %v", drive.Name, oldStatus, drive.IsMounted)
			continue
		}

		for j, device := range dw.mountedDevices {
			if device.Status != "connected" {
				continue
			}
			if usedMountedIdx[j] {
				continue
			}

			if drive.IsKeyboard && (device.Type == "keyboard" || strings.HasPrefix(device.Type, "keyboard:")) {
				isMounted = true
				usedMountedIdx[j] = true
				logrus.Debugf("⌨️ Found connected keyboard: %s (type: %s, device: %s)", device.Name, device.Type, device.Device)
				break
			}

			if drive.IsMouse && isMouseDeviceType(device.Type) {
				isMounted = true
				usedMountedIdx[j] = true
				dw.observedMouseMode = mouseModeFromDeviceType(device.Type)
				drive.MouseType = normalizeMouseMode(dw.preferredMouseMode)
				if drive.MouseType == "" {
					drive.MouseType = dw.observedMouseMode
				}
				logrus.Debugf("🖱️ Found connected mouse: %s (type: %s, device: %s)", device.Name, device.Type, device.Device)
				break
			}

			if drive.IsRNDIS && (device.Type == "rndis" || strings.HasPrefix(device.Type, "rndis:")) {
				isMounted = true
				usedMountedIdx[j] = true
				if strings.HasPrefix(device.Type, "rndis:") {
					rndisMode := strings.TrimPrefix(device.Type, "rndis:")
					drive.RNDISMode = normalizeRNDISMode(rndisMode)
				}
				logrus.Debugf("🌐 Found connected network card: %s (type: %s, device: %s)", device.Name, device.Type, device.Device)
				break
			}

			// IsUSBAudio selection is determined exclusively by the GetAudioInfo inference
			// block below — not from mountedDevices, which reflects USB gadget presence
			// (stale) rather than which source PulseAudio is actually streaming.
			// IsGamepad is resolved by gamepadDeviceAssignment's own early continue above.

			if drive.IsKeyboard || drive.IsMouse || drive.IsRNDIS || drive.IsUSBAudio {
				continue
			}

			expectedServerType := ""
			switch drive.Source {
			case "api":
				if drive.LocalDrive != nil && drive.LocalDrive.SourceType == "mtp" {
					expectedServerType = "mtp"
				} else {
					expectedServerType = "local"
				}
			case "local", "user":
				expectedServerType = "nbd"
			}

			if expectedServerType == "" || device.Type != expectedServerType {
				continue
			}

			var driveName string
			if drive.Source == "user" && drive.DiskInfo != nil {
				driveName = filepath.Base(drive.DiskInfo.Path)
			} else if drive.Source == "api" && drive.LocalDrive != nil {
				driveName = drive.LocalDrive.Name
			} else {
				driveName = drive.Name
			}

			if device.Type == "nbd" && device.Name != "" {
				expectedName := nbdExportToDriveName[device.Name]
				matchesDrive := expectedName != "" && (driveName == expectedName || drive.Name == expectedName ||
					(drive.DiskInfo != nil && drive.DiskInfo.Name == expectedName))
				if matchesDrive {
					isMounted = true
					usedMountedIdx[j] = true
					if device.DriveMode != "" {
						drive.DriveMode = device.DriveMode
					}
					logrus.Debugf("🌐 Found connected NBD disk (by export_name): %s (device: %s, API name: %s)", drive.Name, device.Device, device.Name)
					break
				}
			}

			if drive.Source == "api" && drive.LocalDrive != nil {
				expectedDeviceKey := fmt.Sprintf("%s:%s", expectedServerType, driveName)
				if device.Device == expectedDeviceKey || device.Name == driveName {
					isMounted = true
					usedMountedIdx[j] = true
					if device.DriveMode != "" {
						drive.DriveMode = device.DriveMode
					}
					if device.Type == "mtp" {
						logrus.Debugf("📱 Found connected MTP disk: %s (device: %s, API name: %s)", drive.Name, device.Device, device.Name)
					} else {
						logrus.Debugf("💿 Found connected local bridge disk: %s (device: %s, API name: %s)", drive.Name, device.Device, device.Name)
					}
					break
				}
			}

			if device.Type == "nbd" && (strings.Contains(device.Name, driveName) || strings.Contains(driveName, device.Name)) {
				isMounted = true
				usedMountedIdx[j] = true
				if device.DriveMode != "" {
					drive.DriveMode = device.DriveMode
				}
				logrus.Debugf("🌐 Found connected NBD disk: %s (device: %s, API name: %s)", drive.Name, device.Device, device.Name)
				break
			}
		}

		drive.IsMounted = isMounted
		logrus.Debugf("📊 %s (%s): %v -> %v", drive.Name, drive.Source, oldStatus, drive.IsMounted)
	}

	// On the first combineDrives after connecting, if no audio device is already
	// streaming, automatically select and start the first available audio device.
	// Uses audioConnectGen to detect if the user manually switched while the
	// auto-start goroutine was in-flight and bail out to avoid overriding.
	if !audioStreaming && dw.usbClient != nil && dw.audioAutoStarted.CompareAndSwap(false, true) {
		for i := range drives {
			if drives[i].IsAudio && drives[i].AudioDevice != nil {
				drives[i].IsMounted = true
				device := *drives[i].AudioDevice
				gen := dw.audioConnectGen.Add(1)
				logrus.Infof("🔊 [Audio] Auto-starting default audio device: %s (%s)", device.Name, device.Path)
				if dw.onAudioConnect != nil {
					cb := dw.onAudioConnect
					go func() {
						// If the user manually switched audio before this goroutine runs,
						// audioConnectGen will have been incremented — bail out.
						if dw.audioConnectGen.Load() != gen {
							logrus.Infof("🔊 [Audio] Auto-start cancelled: user switched audio manually")
							return
						}
						cb(device.Path)
					}()
				}
				break
			}
		}
	}

	// If audio is streaming to a path not found in any IsAudio drive (e.g. UAC "hw:2"),
	// immediately mark IsUSBAudio as selected so the UI reflects the correct state
	// even before mountedDevices is populated by the async load.
	// Only infer UAC when the audio devices list is already populated — if it's empty
	// (still loading async), we can't distinguish "UAC active" from "no data yet".
	if audioStreaming && currentAudioPath != "" {
		hasAudioDrives := false
		foundInAudioDrive := false
		for _, d := range drives {
			if d.IsAudio && d.AudioDevice != nil {
				hasAudioDrives = true
				// Match by ALSA path OR by device name (handles older server binaries
				// that returned a PulseAudio source name as device_path).
				pathMatch := d.AudioDevice.Path == currentAudioPath
				nameMatch := currentAudioName != "" && d.AudioDevice.Name == currentAudioName
				if pathMatch || nameMatch {
					foundInAudioDrive = true
					break
				}
			}
		}
		if hasAudioDrives && !foundInAudioDrive {
			for i := range drives {
				if drives[i].IsUSBAudio && !drives[i].IsMounted {
					drives[i].IsMounted = true
					break
				}
			}
		}
	}

	dw.updateButtons()
	dw.syncGamepadCaptures()
	dw.syncPenCaptures()
	dw.syncUplinkCaptures()
}
