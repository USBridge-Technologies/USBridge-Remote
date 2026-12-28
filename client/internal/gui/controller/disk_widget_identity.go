package controller

import (
	"fmt"
	"image/color"
	"time"

	"usbridge-client/internal/api"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/models"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

// The monitor (EDID) and USB device the KVM shows the PC: pickers in the
// headers of the Video and HID cards (dashboardVideoHeaderPickers,
// dashboardHIDHeaderPickers), only where the KVM has the API -- the EDID one
// only where its HDMI chip can be written (NanoKVM other than the UE
// revision, or a board with an MS2130 / MS2109 capture card).

const usbIdentityOwn = "USBridge"

// loadIdentityOptions fetches both; a KVM without them leaves the pickers out.
func (dw *DiskWidget) loadIdentityOptions() {
	client := dw.usbClient
	if client == nil || !knownUSBridgeHardware(dw.agentOS) {
		return
	}
	edid, err := client.GetEDID()
	if err != nil {
		logrus.Debugf("EDID: %v", err)
		edid = nil
	}
	usbID, err := client.GetUSBIdentity()
	if err != nil {
		logrus.Debugf("USB identity: %v", err)
		usbID = nil
	}
	fyne.Do(func() {
		if dw.usbClient != client {
			return
		}
		dw.edidStatus = edid
		dw.usbIdentity = usbID
		if usbID != nil && usbID.Profile != "" {
			dw.activeProfile = normalizeDeviceProfileID(usbID.Profile)
			dw.saveDeviceProfile()
		}
		dw.refreshDashboard()
		// A capture-card write already running (started here before a
		// restart, or from another client): lock HID controls and follow it to the end.
		if edid != nil && edid.Writing {
			pendingLabel := edid.Pending
			for _, p := range edid.Presets {
				if p.ID == edid.Pending {
					pendingLabel = formatEDIDPresetLabel(p)
					break
				}
			}
			dw.beginEDIDFlashUI(pendingLabel, edid.Phase, edid.Progress)
			go dw.followEDID(client, edid, nil)
		}
	})
}

// refreshIdentityPickers puts the pickers into the card headers.
// usbAudio: the USB audio codec is in the gadget, which then takes the
// audio identity (the board's selectedUSBIdentity): only that picker shows.
func (dw *DiskWidget) refreshIdentityPickers(hasKeyboardOrMouse, usbAudio bool) {
	if dw.dashboardVideoHeaderPickers != nil {
		dw.dashboardVideoHeaderPickers.Objects = nil
		if p := dw.newDashboardEDIDPicker(); p != nil {
			dw.dashboardVideoHeaderPickers.Objects = []fyne.CanvasObject{p}
		}
		dw.dashboardVideoHeaderPickers.Refresh()
	}
	if dw.dashboardHIDHeaderPickers != nil {
		dw.dashboardHIDHeaderPickers.Objects = nil
		if hasKeyboardOrMouse {
			dw.dashboardHIDHeaderPickers.Objects = dw.newDashboardUSBIdentityPickers(usbAudio)
		}
		dw.dashboardHIDHeaderPickers.Refresh()
	}
}

// Bright gold/amber so 240Hz profiles stand out sharply against the default teal picker text (#41e0c3).
var edidHighRefreshOptionColor = color.NRGBA{R: 0xff, G: 0xc8, B: 0x45, A: 0xff}

func formatEDIDPresetLabel(p models.EDIDPreset) string {
	label := p.Label
	if p.MaxHz >= 120 {
		label += fmt.Sprintf(" · %dHz", p.MaxHz)
	} else if p.MaxRes != "" {
		label += " · " + p.MaxRes
	}
	if p.Audio {
		if view.IsMobile() {
			label += " ♪"
		} else {
			label += " ♪ Audio"
		}
	}
	return label
}

// newDashboardEDIDPicker is the monitor picker, nil where the KVM can't change it.
func (dw *DiskWidget) newDashboardEDIDPicker() fyne.CanvasObject {
	s := dw.edidStatus
	if s == nil || !s.Supported || len(s.Presets) == 0 {
		return nil
	}
	labels := make([]string, len(s.Presets))
	optionColors := make(map[string]color.Color)
	selected := formatEDIDPresetLabel(s.Presets[0])
	current := s.Selected
	if s.Writing {
		current = s.Pending
	}
	for i, p := range s.Presets {
		labels[i] = formatEDIDPresetLabel(p)
		if p.MaxHz >= 120 {
			optionColors[labels[i]] = edidHighRefreshOptionColor
		}
		if p.ID == current {
			selected = labels[i]
		}
	}
	if s.Writing {
		// Writing into the capture card: the picker shows it and waits.
		w := fmt.Sprintf("%s (writing %d%%)", selected, s.Progress)
		picker := view.NewDeviceDashboardModePicker([]string{w}, w, func(string) {})
		picker.SetDisabled(true)
		return picker
	}
	var picker *view.HeaderDropdown
	picker = view.NewDeviceDashboardModePicker(labels, selected, func(label string) {
		if label == selected {
			return
		}
		var id string
		for i, p := range s.Presets {
			if labels[i] == label {
				id = p.ID
				break
			}
		}
		msg := fmt.Sprintf("Write the %s EDID into the KVM's HDMI chip?\n\nThe PC sees the new monitor after the KVM is unplugged from power and plugged back in.", label)
		switch s.Chip {
		case "rk628":
			msg = fmt.Sprintf("Show the PC the %s monitor?\n\nThe PC sees it at once: its screen goes dark for a moment.", label)
		case "ms2130":
			msg = fmt.Sprintf("Write the %s EDID into the KVM's capture card?\n\nIt takes about 4 minutes: keep the card plugged in meanwhile. The PC sees the new monitor after the capture card is unplugged and plugged back in.", label)
		case "ms2109":
			msg = fmt.Sprintf("Write the %s EDID into the KVM's capture card?\n\nIt takes a few seconds. The PC sees the new monitor after the capture card is unplugged and plugged back in.", label)
			if id == s.Presets[0].ID {
				msg = "Put the capture card's own EDID back?\n\nThe PC sees it after the capture card is unplugged and plugged back in."
			}
		}
		checkLabel := ""
		if s.Chip == "ms2130" || ((s.Chip == "ms2109" || s.Chip == "rk628") && id != s.Presets[0].ID) {
			checkLabel = "120 & 240 Hz mode"
		} else if s.Chip == "lt6911" && id != s.Presets[0].ID {
			checkLabel = "120 Hz mode (720p@120)"
		}
		view.ShowEDIDConfirmDialogWithCheck(dw.window, "Monitor (EDID)", msg, checkLabel, true, "Write EDID", "Cancel",
			func(ok bool, highRefresh bool) {
				if !ok {
					picker.SetSelected(selected)
					return
				}
				dw.applyEDID(id, label, checkLabel != "" && highRefresh)
			})
	})
	if len(optionColors) > 0 {
		picker.OptionColors = optionColors
	}
	picker.OnHover = dw.dashboardVideoHover
	picker.SetDisabled(dw.controlsLocked())
	return picker
}

func (dw *DiskWidget) beginEDIDFlashUI(monitorLabel, phase string, pct int) {
	dw.edidWriteInFlight.Store(true)
	dw.setButtonsEnabled(false)
	dw.refreshDashboard()
	if dw.edidProgressDlg == nil && dw.window != nil {
		dw.edidProgressDlg = view.ShowEDIDProgressDialog(dw.window, "Flashing Monitor EDID", monitorLabel)
	}
	if dw.edidProgressDlg != nil {
		dw.edidProgressDlg.Update(phase, pct)
	}
}

func (dw *DiskWidget) endEDIDFlashUI() {
	dw.edidWriteInFlight.Store(false)
	if dw.edidProgressDlg != nil {
		dw.edidProgressDlg.Close()
		dw.edidProgressDlg = nil
	}
	dw.setButtonsEnabled(true)
	dw.refreshDashboard()
}

func (dw *DiskWidget) applyEDID(id, monitorLabel string, highRefresh bool) {
	client := dw.usbClient
	if client == nil {
		return
	}
	dw.beginEDIDFlashUI(monitorLabel, "read", 0)
	go func() {
		s, err := client.SetEDIDWithOptions(id, highRefresh)
		dw.followEDID(client, s, err)
	}()
}

// followEDID polls a capture-card write until it ends, updating the non-closable
// progress modal and keeping HID controls locked until it finishes.
func (dw *DiskWidget) followEDID(client *api.USBClient, s *models.EDIDStatus, err error) {
	for err == nil && s != nil && s.Writing && dw.usbClient == client {
		cur := s
		fyne.Do(func() {
			dw.edidStatus = cur
			if dw.edidProgressDlg != nil {
				dw.edidProgressDlg.Update(cur.Phase, cur.Progress)
			}
			dw.refreshDashboard()
		})
		time.Sleep(2 * time.Second)
		var next *models.EDIDStatus
		if next, err = client.GetEDID(); err != nil {
			// The KVM may be busy or the link short of breath: keep asking.
			logrus.Debugf("EDID status: %v", err)
			time.Sleep(3 * time.Second)
			next, err = client.GetEDID()
		}
		if err == nil {
			s = next
		}
	}
	if dw.usbClient != client {
		fyne.Do(func() {
			dw.endEDIDFlashUI()
		})
		return
	}
	fyne.Do(func() {
		if err == nil && s != nil && s.Error != "" {
			err = fmt.Errorf("%s", s.Error)
		}
		if err != nil {
			dw.endEDIDFlashUI()
			view.ShowChromeActionDialog(dw.window, "Monitor (EDID)", "EDID write failed:\n\n"+err.Error(), "OK", nil)
			return
		}
		if s == nil {
			dw.endEDIDFlashUI()
			return
		}
		dw.edidStatus = s
		dw.endEDIDFlashUI()
		if s.Chip == "ms2130" || s.Chip == "ms2109" {
			view.ShowChromeActionDialog(dw.window, "Monitor (EDID)", "Written into the capture card. Unplug the capture card and plug it back in so the PC sees the new monitor.", "OK", nil)
			return
		}
		if s.Chip == "rk628" {
			view.ShowChromeActionDialog(dw.window, "Monitor (EDID)", "The PC sees the new monitor now.", "OK", nil)
			return
		}
		view.ShowChromeActionDialog(dw.window, "Monitor (EDID)", "Written. Unplug the KVM from power and plug it back in so the PC sees the new monitor.", "OK", nil)
	})
}

// newDashboardUSBIdentityPickers is the USB device picker in use: the
// keyboard-and-mouse one, or with USB audio in the gadget the audio one (the
// KVM is one USB device, one name covers everything in it).
//
// The choice lives on the KVM (usbridge_usb_identity.json), every client
// shows it from there. A keyboard/mouse gadget with no keyboard/mouse
// identity of its own takes the audio one (the board's pickUSBIdentity): the
// keyboard picker then shows that one, and USBridge there drops both.
func (dw *DiskWidget) newDashboardUSBIdentityPickers(usbAudio bool) []fyne.CanvasObject {
	s := dw.usbIdentity
	if s == nil || len(s.Identities) == 0 {
		return nil
	}
	wantAudio, wantAbs, miniAudioOnly := dw.effectiveUSBIdentityCategory(usbAudio)
	picker := func(audio bool, current string) fyne.CanvasObject {
		prefix := ""
		if audio {
			prefix = "Audio: "
		}
		labels := []string{prefix + usbIdentityOwn}
		ids := []string{""}
		selected := labels[0]
		matchedCurrent := false
		for _, id := range dw.filterUSBIdentities(audio, wantAbs, miniAudioOnly) {
			labels = append(labels, prefix+id.Label)
			ids = append(ids, id.ID)
			if id.ID == current {
				selected = prefix + id.Label
				matchedCurrent = true
			}
		}
		// Keep the currently active identity visible if it came from another
		// category (e.g. a saved audio identity inherited on a non-audio boot).
		if !matchedCurrent && current != "" {
			for _, id := range s.Identities {
				if id.ID == current && id.Audio && !audio {
					labels = append(labels, prefix+id.Label)
					ids = append(ids, id.ID)
					selected = prefix + id.Label
					break
				}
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
				case audio:
					aud = ids[i]
				case ids[i] == "":
					kbm, aud = "", ""
				default:
					kbm = ids[i]
				}
				dw.applyUSBIdentity(kbm, aud)
			}
		})
		p.OnHover = dw.dashboardHIDHover
		p.SetDisabled(dw.controlsLocked())
		return p
	}
	current := s.KBM
	if wantAudio || current == "" {
		current = s.Audio
	}
	if p := picker(wantAudio, current); p != nil {
		return []fyne.CanvasObject{p}
	}
	return nil
}

func (dw *DiskWidget) applyUSBIdentity(kbm, audio string) {
	client := dw.usbClient
	if client == nil {
		return
	}
	go func() {
		s, err := client.SetUSBIdentity(kbm, audio)
		fyne.Do(func() {
			if err != nil {
				view.ShowErrorDialog(err, dw.window)
			} else {
				dw.usbIdentity = s
				view.ShowInfoDialog("USB device", "Saved on the KVM. The PC sees the new device in a few seconds (older KVM firmware: the next time it starts its USB devices).", dw.window)
			}
			dw.refreshDashboard()
		})
	}()
}
