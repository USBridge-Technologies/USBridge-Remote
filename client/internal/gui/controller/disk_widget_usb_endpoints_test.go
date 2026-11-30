package controller

import (
	"testing"

	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/models"
)

func endpointTestWidget(fns ...models.USBEndpointFunction) *DiskWidget {
	if i18n.Current == nil {
		i18n.Current = i18n.EN()
	}
	info := &models.USBEndpointsInfo{
		Budget:    models.USBEndpointCount{In: 4, Out: 4},
		Functions: fns,
		Costs: map[string]models.USBEndpointCount{
			"keyboard": {In: 1}, "mouse_absolute": {In: 1}, "drive": {In: 1, Out: 1},
			"midi": {In: 1, Out: 1}, "microphone": {In: 1}, "microphone_alone": {In: 1},
			"usbaudio_uac2": {In: 1, Out: 1},
		},
	}
	for _, f := range fns {
		info.Used.In += f.In
		info.Used.Out += f.Out
	}
	return &DiskWidget{usbEndpoints: info}
}

// The client's microphone and MIDI inputs are gadget functions on a
// USBridge KVM: they used to be "outside the gadget" and switched on with
// no check at all.
func TestEndpointCostUplinks(t *testing.T) {
	mic := DriveItem{IsUplink: true, UplinkKey: uplinkMicKey}
	midi := DriveItem{IsUplink: true, UplinkKey: uplinkMIDIKey("1")}
	cam := DriveItem{IsUplink: true, UplinkKey: uplinkCameraKey("0")}

	dw := endpointTestWidget(models.USBEndpointFunction{Kind: "keyboard", In: 1})
	if c, _, ok := dw.endpointCost(mic); !ok || c != (models.USBEndpointCount{In: 1}) {
		t.Errorf("mic alone: %+v %v", c, ok)
	}
	if c, shared, ok := dw.endpointCost(midi); !ok || shared || c != (models.USBEndpointCount{In: 1, Out: 1}) {
		t.Errorf("first MIDI: %+v %v %v", c, shared, ok)
	}
	if _, _, ok := dw.endpointCost(cam); ok {
		t.Error("a camera is not a gadget function")
	}

	dw = endpointTestWidget(models.USBEndpointFunction{Kind: "midi", In: 1, Out: 1})
	if _, shared, ok := dw.endpointCost(midi); !ok || !shared {
		t.Error("a second MIDI input shares the port on the bus")
	}
	if dw.refuseForEndpoints(midi, "") {
		t.Error("a shared MIDI input refused")
	}
}

func TestRefuseForEndpointsWhenFull(t *testing.T) {
	dw := endpointTestWidget(
		models.USBEndpointFunction{Kind: "keyboard", In: 1},
		models.USBEndpointFunction{Kind: "mouse_absolute", In: 1},
		models.USBEndpointFunction{Kind: "setup_net", In: 2, Out: 1},
	)
	mic := DriveItem{IsUplink: true, UplinkKey: uplinkMicKey}
	if !dw.refuseForEndpoints(mic, "") {
		t.Error("microphone with no IN left was let through")
	}
	if fits, free := dw.endpointRoom(models.USBEndpointCount{Out: 1}, ""); !fits || free != (models.USBEndpointCount{Out: 3}) {
		t.Errorf("OUT-only: fits=%v free=%+v", fits, free)
	}
	if chip := dw.newEndpointChip(mic); chip == nil {
		t.Error("no plaque for the microphone")
	}
	if chip := dw.newEndpointChip(DriveItem{IsVideo: true}); chip != nil {
		t.Error("plaque on a video row")
	}
}
