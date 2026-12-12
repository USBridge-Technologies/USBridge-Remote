package controller

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"net/url"
	"strings"
	"sync/atomic"
	"time"

	"usbridge-client/internal/api"

	"usbridge-client/internal/models"
	"usbridge-client/internal/service"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

const videoPreferencesKey = "video_preferences_v1"

type videoPreferences struct {
	SelectedDevice string                              `json:"selected_device"`
	Devices        map[string]models.VideoDeviceConfig `json:"devices"`
}

func defaultVideoDeviceConfig(devicePath, deviceName string) models.VideoDeviceConfig {
	// Default to 1080p (clamped to the client's hardware decoder max) until
	// /api/video/info provides the host's native resolution, instead of the
	// old blurry 1280x720 fallback.
	w, h := 1920, 1080
	if maxW, maxH := service.MaxHardwareDecodeResolution(models.VideoModeH265); maxW > 0 && maxH > 0 {
		if cw, ch := SelectBestResolution(w, h, nil, maxW, maxH); cw > 0 && ch > 0 {
			w, h = cw, ch
		}
	}
	return models.VideoDeviceConfig{
		DevicePath:    devicePath,
		DeviceName:    deviceName,
		VideoWidth:    w,
		VideoHeight:   h,
		VideoFPS:      60,
		VideoQuality:  100,
		VideoBitrate:  "20000K",
		VideoMode:     models.VideoModeH265,
		LastAppliedAt: time.Now().Unix(),
	}
}

func loadVideoPreferences() videoPreferences {
	prefs := videoPreferences{
		Devices: make(map[string]models.VideoDeviceConfig),
	}

	app := fyne.CurrentApp()
	if app == nil {
		return prefs
	}

	raw := app.Preferences().StringWithFallback(videoPreferencesKey, "")
	if raw == "" {
		return prefs
	}

	if err := json.Unmarshal([]byte(raw), &prefs); err != nil {
		logrus.Warnf("⚠️ failed to parse saved video preferences: %v", err)
		prefs.Devices = make(map[string]models.VideoDeviceConfig)
		return prefs
	}

	if prefs.Devices == nil {
		prefs.Devices = make(map[string]models.VideoDeviceConfig)
	}

	// Remove stale server-alias entries (e.g. "auto") that are not real device paths.
	for path := range prefs.Devices {
		if !strings.Contains(path, "/") && !strings.Contains(path, ":") {
			delete(prefs.Devices, path)
		}
	}
	if prefs.SelectedDevice != "" && !strings.Contains(prefs.SelectedDevice, "/") && !strings.Contains(prefs.SelectedDevice, ":") {
		prefs.SelectedDevice = ""
	}

	return prefs
}

func saveVideoPreferences(prefs videoPreferences) {
	app := fyne.CurrentApp()
	if app == nil {
		return
	}

	if prefs.Devices == nil {
		prefs.Devices = make(map[string]models.VideoDeviceConfig)
	}

	data, err := json.Marshal(prefs)
	if err != nil {
		logrus.Warnf("⚠️ failed to save video preferences: %v", err)
		return
	}

	app.Preferences().SetString(videoPreferencesKey, string(data))
}

// benchmarkCodec, when set, replaces the saved codec for every stream
// started while the benchmark runs (SetBenchmarkCodec).
var benchmarkCodec atomic.Value // string

// SetBenchmarkCodec forces the streams the benchmark starts to one codec
// (models.VideoModeH264/H265/AV1), or with "" goes back to the saved one.
// Nothing is saved: the user's own codec pick is left as it was.
func SetBenchmarkCodec(codec string) { benchmarkCodec.Store(codec) }

// benchmarkResolution, when both dimensions are positive, replaces the
// saved resolution for every stream started while the benchmark runs
// (SetBenchmarkResolution). Mirrors benchmarkCodec above.
var benchmarkResolution atomic.Value // [2]int{width, height}

// SetBenchmarkResolution forces the streams the benchmark starts to one
// resolution, or (0, 0) goes back to the saved one. Nothing is saved: the
// user's own resolution pick is left as it was.
func SetBenchmarkResolution(width, height int) {
	benchmarkResolution.Store([2]int{width, height})
}

// benchmarkFPS, when positive, replaces the saved frame rate for every stream
// started while the benchmark runs (SetBenchmarkFPS).
var benchmarkFPS atomic.Int32

// SetBenchmarkFPS forces the streams the benchmark starts to one frame rate,
// or 0 goes back to the saved one. Nothing is saved.
func SetBenchmarkFPS(fps int) { benchmarkFPS.Store(int32(fps)) }

func loadSavedVideoDeviceConfig(devicePath, deviceName string) models.VideoDeviceConfig {
	cfg := loadSavedVideoDeviceConfigRaw(devicePath, deviceName)
	if codec, _ := benchmarkCodec.Load().(string); codec != "" {
		cfg.VideoMode = codec
	}
	if wh, ok := benchmarkResolution.Load().([2]int); ok && wh[0] > 0 && wh[1] > 0 {
		cfg.VideoWidth = wh[0]
		cfg.VideoHeight = wh[1]
	}
	if fps := int(benchmarkFPS.Load()); fps > 0 {
		cfg.VideoFPS = fps
	}
	return cfg
}

// videoPrefsClient is the host the video settings are read and saved for
// (VideoWidget.UpdateClient).
var videoPrefsClient atomic.Pointer[api.USBClient]

func setVideoPrefsClient(c *api.USBClient) { videoPrefsClient.Store(c) }

// videoHostScope identifies the connected host: a hash of its API secret
// (the same on every route to it), or its address before the secret is
// known. "" when no host is connected.
func videoHostScope() string {
	c := videoPrefsClient.Load()
	if c == nil {
		return ""
	}
	if secret := c.APISecret(); len(secret) > 0 {
		sum := sha256.Sum256(append([]byte("usbridge-video-prefs:"), secret...))
		return hex.EncodeToString(sum[:8])
	}
	if u, err := url.Parse(c.BaseURL()); err == nil && u.Hostname() != "" {
		return "addr:" + u.Hostname()
	}
	return ""
}

// pyroWaveMinBitrateKbps: bitrates above the regular codecs' range
// (view.bitrateMaxKbps) are PyroWave's.
const pyroWaveMinBitrateKbps = 150000

// scopeVideoConfigToHost keeps a PyroWave pick only on the host it was made
// on. PyroWave is a deliberate choice for one fast local link (see
// mergeVideoConfigWithInfo); a config saved on another host -- or before
// configs recorded their host -- starts on H.265 with the regular default
// bitrate instead.
func scopeVideoConfigToHost(cfg models.VideoDeviceConfig) models.VideoDeviceConfig {
	scope := videoHostScope()
	if cfg.VideoMode != models.VideoModePyroWave || scope == "" || cfg.HostScope == scope {
		return cfg
	}
	logrus.Infof("🎯 [CODEC-TRACE] saved %s config for %s is from another host (%q, now %q): H.265 instead of PyroWave",
		cfg.VideoMode, cfg.DevicePath, cfg.HostScope, scope)
	cfg.VideoMode = models.VideoModeH265
	if kbps, ok := parseBitrateKbps(cfg.VideoBitrate); !ok || kbps > pyroWaveMinBitrateKbps {
		cfg.VideoBitrate = "20000K"
	}
	return cfg
}

func loadSavedVideoDeviceConfigRaw(devicePath, deviceName string) models.VideoDeviceConfig {
	prefs := loadVideoPreferences()
	if cfg, ok := prefs.Devices[devicePath]; ok {
		cfg = scopeVideoConfigToHost(cfg)
		if cfg.DeviceName == "" {
			cfg.DeviceName = deviceName
		}
		if cfg.VideoQuality <= 0 {
			cfg.VideoQuality = 100
		}
		if cfg.VideoBitrate == "" {
			cfg.VideoBitrate = "20000K"
		}
		if cfg.VideoMode == "" {
			cfg.VideoMode = models.VideoModeH265
		}
		return cfg
	}
	return defaultVideoDeviceConfig(devicePath, deviceName)
}

func hasSavedVideoDeviceConfig(devicePath string) bool {
	if strings.TrimSpace(devicePath) == "" {
		return false
	}
	prefs := loadVideoPreferences()
	_, ok := prefs.Devices[devicePath]
	return ok
}

func saveVideoDeviceConfig(cfg models.VideoDeviceConfig) {
	if cfg.DevicePath == "" {
		return
	}

	prefs := loadVideoPreferences()
	if prefs.Devices == nil {
		prefs.Devices = make(map[string]models.VideoDeviceConfig)
	}

	cfg.LastAppliedAt = time.Now().Unix()
	if scope := videoHostScope(); scope != "" {
		cfg.HostScope = scope
	}
	prefs.SelectedDevice = cfg.DevicePath
	prefs.Devices[cfg.DevicePath] = cfg
	saveVideoPreferences(prefs)
	logrus.Infof("🎯 [CODEC-TRACE] saveVideoDeviceConfig: wrote prefs.SelectedDevice=%q VideoMode=%q", prefs.SelectedDevice, cfg.VideoMode)
}

func selectedVideoDevicePath() string {
	return loadVideoPreferences().SelectedDevice
}

// correctSelectedVideoDevicePath updates prefs.SelectedDevice to newPath
// without touching any per-device saved config -- call this when
// resolvePreferredVideoConfig's device-list lookup falls back to a
// different device than the one saved as "selected".
//
// Without this, a stale SelectedDevice (e.g. a virtual display whose agent
// process has since restarted and forgotten it -- the agent only keeps
// virtual displays in memory, see server.go's virtualDisplayCreate) never
// self-heals: selectedVideoDevicePath() keeps returning the phantom path
// forever, so every future ShowCurrentVideoSettings (header/status-bar gear)
// opens the settings popup for a device that doesn't exist, any change the
// user makes there gets saved under that same phantom path, and the device
// that's actually streaming never sees it -- exactly the "picked H265, still
// streams H264" bug, confirmed live via [CODEC-TRACE] logging (2026-09-18).
func correctSelectedVideoDevicePath(newPath string) {
	if strings.TrimSpace(newPath) == "" {
		return
	}
	prefs := loadVideoPreferences()
	if prefs.SelectedDevice == newPath {
		return
	}
	logrus.Infof("🎯 [CODEC-TRACE] correctSelectedVideoDevicePath: prefs.SelectedDevice %q -> %q (previous device not in current device list)", prefs.SelectedDevice, newPath)
	prefs.SelectedDevice = newPath
	saveVideoPreferences(prefs)
}
