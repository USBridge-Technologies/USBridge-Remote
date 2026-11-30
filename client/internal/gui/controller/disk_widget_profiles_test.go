package controller

import (
	"encoding/json"
	"testing"

	"usbridge-client/internal/models"
)

func TestProfileAllowsDriveHardLock(t *testing.T) {
	dw := &DiskWidget{agentOS: "usbridge"}

	kb := DriveItem{IsKeyboard: true}
	mouse := DriveItem{IsMouse: true}
	video := DriveItem{IsVideo: true}
	captureAudio := DriveItem{IsAudio: true}
	usbAudio := DriveItem{IsUSBAudio: true}
	mic := DriveItem{IsUplink: true, UplinkKey: uplinkMicKey}
	midi := DriveItem{IsUplink: true, UplinkKey: uplinkMIDIKey("0")}
	rndis := DriveItem{IsRNDIS: true}
	iso := DriveItem{Source: "api", LocalDrive: &models.LocalDrive{Name: "win.iso", SourceType: "images"}}
	mtp := DriveItem{Source: "api", LocalDrive: &models.LocalDrive{Name: "data", SourceType: "mtp"}}
	gamepad := DriveItem{IsGamepad: true}

	// Full profile allows everything.
	dw.activeProfile = deviceProfileFull
	for _, d := range []DriveItem{kb, mouse, video, captureAudio, usbAudio, mic, midi, rndis, iso, mtp, gamepad} {
		if !dw.profileAllowsDrive(d) {
			t.Errorf("Full profile should allow %+v", d)
		}
	}

	// High Emulate KBM (no audio): only video, capture audio, keyboard, mouse.
	dw.activeProfile = deviceProfileHighEmulateKBM
	for _, d := range []DriveItem{kb, mouse, video, captureAudio} {
		if !dw.profileAllowsDrive(d) {
			t.Errorf("High Emulate KBM should allow %+v", d)
		}
	}
	for _, d := range []DriveItem{usbAudio, mic, midi, rndis, iso, mtp, gamepad} {
		if dw.profileAllowsDrive(d) {
			t.Errorf("High Emulate KBM must hard-lock %+v", d)
		}
	}
	if dw.profileAllowsStorage() || dw.profileAllowsMouseModeSwitch() {
		t.Error("High Emulate KBM must lock storage and mouse mode switching")
	}

	// High Emulate Tablet (no audio): same hard-locks.
	dw.activeProfile = deviceProfileHighEmulateTablet
	if dw.profileAllowsDrive(usbAudio) || dw.profileAllowsDrive(mic) || dw.profileAllowsDrive(rndis) || dw.profileAllowsDrive(mtp) {
		t.Error("High Emulate Tablet must hard-lock USB audio, mic, RNDIS, and MTP")
	}

	// High Emulate KBM + Audio: allows USB audio and mic, still locks storage/RNDIS/MTP/MIDI/gamepad.
	dw.activeProfile = deviceProfileHighEmulateAudio
	if !dw.profileAllowsDrive(usbAudio) || !dw.profileAllowsDrive(mic) {
		t.Error("High Emulate KBM+Audio should allow USB audio and microphone")
	}
	for _, d := range []DriveItem{midi, rndis, iso, mtp, gamepad} {
		if dw.profileAllowsDrive(d) {
			t.Errorf("High Emulate KBM+Audio must hard-lock %+v", d)
		}
	}

	// Custom profile unlocks everything.
	dw.activeProfile = deviceProfileCustom
	if !dw.profileAllowsStorage() || !dw.profileAllowsMouseModeSwitch() || !dw.profileAllowsDrive(iso) || !dw.profileAllowsDrive(rndis) {
		t.Error("Custom profile should unlock all devices")
	}
}

func TestMarkProfileCustomIfFull(t *testing.T) {
	dw := &DiskWidget{agentOS: "usbridge", activeProfile: deviceProfileFull}
	dw.markProfileCustomIfFull()
	if dw.currentProfileID() != deviceProfileCustom {
		t.Fatalf("profile = %q, want %q", dw.currentProfileID(), deviceProfileCustom)
	}

	// High Emulate must NOT silently degrade to Custom.
	dw.activeProfile = deviceProfileHighEmulateKBM
	dw.markProfileCustomIfFull()
	if dw.currentProfileID() != deviceProfileHighEmulateKBM {
		t.Fatalf("High Emulate degraded to %q", dw.currentProfileID())
	}
}

func TestPreferredIdentityForProfile(t *testing.T) {
	var st models.USBIdentityStatus
	if err := json.Unmarshal([]byte(`{"identities":[
		{"id":"cherry_touchpad","label":"Cherry G84-5500 Touchpad"},
		{"id":"dell_km632","label":"Dell KM632"},
		{"id":"perixx_peripad","label":"Perixx PERIPAD (PTP)","absolute":true},
		{"id":"wacom_intuos_pro","label":"Wacom Intuos Pro","absolute":true},
		{"id":"mele_f10_pro","label":"MeLE F10 Pro","audio":true},
		{"id":"rii_mini_i13","label":"Rii Mini i13","audio":true},
		{"id":"logitech_g510","label":"Logitech G510","audio":true}
	]}`), &st); err != nil {
		t.Fatal(err)
	}
	dw := &DiskWidget{usbIdentity: &st}

	kbm, aud, ch := dw.preferredIdentityForProfile(deviceProfileHighEmulateKBM)
	if !ch || kbm != "cherry_touchpad" || aud != "" {
		t.Errorf("KBM identity = (%q, %q, %v), want (cherry_touchpad, \"\", true)", kbm, aud, ch)
	}
	kbm, aud, ch = dw.preferredIdentityForProfile(deviceProfileHighEmulateTablet)
	if !ch || kbm != "perixx_peripad" || aud != "" {
		t.Errorf("Tablet identity = (%q, %q, %v), want (perixx_peripad, \"\", true)", kbm, aud, ch)
	}
	kbm, aud, ch = dw.preferredIdentityForProfile(deviceProfileHighEmulateAudio)
	if !ch || aud != "mele_f10_pro" {
		t.Errorf("Audio identity = (%q, %q, %v), want (_, mele_f10_pro, true)", kbm, aud, ch)
	}

	// Relative KBM profile -> only keyboards with touchpads / combos.
	dw.activeProfile = deviceProfileHighEmulateKBM
	wa, wabs, mini := dw.effectiveUSBIdentityCategory(false)
	got := dw.filterUSBIdentities(wa, wabs, mini)
	if len(got) != 2 || got[0].ID != "cherry_touchpad" || got[1].ID != "dell_km632" {
		t.Errorf("KBM filtered = %+v, want [cherry_touchpad, dell_km632]", got)
	}

	// Absolute Tablet profile -> only tablets / PTP.
	dw.activeProfile = deviceProfileHighEmulateTablet
	wa, wabs, mini = dw.effectiveUSBIdentityCategory(false)
	got = dw.filterUSBIdentities(wa, wabs, mini)
	if len(got) != 2 || got[0].ID != "perixx_peripad" || got[1].ID != "wacom_intuos_pro" {
		t.Errorf("Tablet filtered = %+v, want [perixx_peripad, wacom_intuos_pro]", got)
	}

	// Audio profile -> only Chinese composite mini-keyboards (excludes G510 when mini-keyboards exist).
	dw.activeProfile = deviceProfileHighEmulateAudio
	wa, wabs, mini = dw.effectiveUSBIdentityCategory(false)
	got = dw.filterUSBIdentities(wa, wabs, mini)
	if len(got) != 2 || got[0].ID != "mele_f10_pro" || got[1].ID != "rii_mini_i13" {
		t.Errorf("Audio filtered = %+v, want [mele_f10_pro, rii_mini_i13]", got)
	}

	// Full/Custom profile follows mouse mode (absolute -> tablets, relative -> keyboards/touchpads).
	dw.activeProfile = deviceProfileFull
	dw.preferredMouseMode = mouseModeAbsolute
	wa, wabs, mini = dw.effectiveUSBIdentityCategory(false)
	got = dw.filterUSBIdentities(wa, wabs, mini)
	if len(got) != 2 || got[0].ID != "perixx_peripad" {
		t.Errorf("Full+Absolute filtered = %+v, want tablets", got)
	}
	dw.preferredMouseMode = mouseModeCapture
	wa, wabs, mini = dw.effectiveUSBIdentityCategory(false)
	got = dw.filterUSBIdentities(wa, wabs, mini)
	if len(got) != 2 || got[0].ID != "cherry_touchpad" {
		t.Errorf("Full+Relative filtered = %+v, want keyboards/touchpads", got)
	}
}
