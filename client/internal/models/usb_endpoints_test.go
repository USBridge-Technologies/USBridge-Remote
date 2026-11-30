package models

import "testing"

func TestUSBEndpointsFits(t *testing.T) {
	info := &USBEndpointsInfo{
		Budget: USBEndpointCount{In: 4, Out: 4},
		Used:   USBEndpointCount{In: 4, Out: 2},
		Costs: map[string]USBEndpointCount{
			"usbaudio_uac1": {Out: 1},
			"drive":         {In: 1, Out: 1},
		},
	}
	if !info.Fits("usbaudio_uac1") {
		t.Error("UAC1 speaker (1 OUT) should fit 0 IN / 2 OUT free")
	}
	if info.Fits("drive") {
		t.Error("a drive (1 IN) should not fit with no IN free")
	}
	if !info.Fits("unknown_kind") {
		t.Error("unknown cost should not block")
	}
	var none *USBEndpointsInfo
	if !none.Fits("drive") {
		t.Error("no budget should not block")
	}
}
