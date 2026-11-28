package controller

import (
	"testing"

	"usbridge-client/internal/api"
	"usbridge-client/internal/models"
)

func TestScopeVideoConfigToHost(t *testing.T) {
	a := api.NewUSBClient("192.168.1.10", 8080, 5)
	a.SetAPISecretV2([]byte("host-a"))
	b := api.NewUSBClient("192.168.1.11", 8080, 5)
	b.SetAPISecretV2([]byte("host-b"))
	defer setVideoPrefsClient(nil)

	setVideoPrefsClient(a)
	scopeA := videoHostScope()
	pw := models.VideoDeviceConfig{DevicePath: "winid:0", VideoMode: models.VideoModePyroWave, VideoBitrate: "230000K", HostScope: scopeA}

	if got := scopeVideoConfigToHost(pw); got.VideoMode != models.VideoModePyroWave || got.VideoBitrate != "230000K" {
		t.Fatalf("same host lost its PyroWave pick: %+v", got)
	}

	setVideoPrefsClient(b)
	if got := scopeVideoConfigToHost(pw); got.VideoMode != models.VideoModeH265 || got.VideoBitrate != "20000K" {
		t.Fatalf("another host inherited PyroWave: %+v", got)
	}

	legacy := pw
	legacy.HostScope = ""
	if got := scopeVideoConfigToHost(legacy); got.VideoMode != models.VideoModeH265 {
		t.Fatalf("legacy config kept PyroWave: %+v", got)
	}

	h265 := models.VideoDeviceConfig{VideoMode: models.VideoModeH265, VideoBitrate: "50000K"}
	if got := scopeVideoConfigToHost(h265); got != h265 {
		t.Fatalf("non-PyroWave config changed: %+v", got)
	}
}
