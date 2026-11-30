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
		{"id":"dell_km632","label":"Dell KM632"},
		{"id":"perixx_peripad","label":"Perixx PERIPAD (PTP)"},
		{"id":"mele_f10_pro","label":"MeLE F10 Pro","audio":true}
	]}`), &st); err != nil {
		t.Fatal(err)
	}
	dw := &DiskWidget{usbIdentity: &st}

	kbm, aud, ch := dw.preferredIdentityForProfile(deviceProfileHighEmulateKBM)
	if !ch || kbm != "dell_km632" || aud != "" {
		t.Errorf("KBM identity = (%q, %q, %v), want (dell_km632, \"\", true)", kbm, aud, ch)
	}
	kbm, aud, ch = dw.preferredIdentityForProfile(deviceProfileHighEmulateTablet)
	if !ch || kbm != "perixx_peripad" || aud != "" {
		t.Errorf("Tablet identity = (%q, %q, %v), want (perixx_peripad, \"\", true)", kbm, aud, ch)
	}
	kbm, aud, ch = dw.preferredIdentityForProfile(deviceProfileHighEmulateAudio)
	if !ch || aud != "mele_f10_pro" {
		t.Errorf("Audio identity = (%q, %q, %v), want (_, mele_f10_pro, true)", kbm, aud, ch)
	}
}
