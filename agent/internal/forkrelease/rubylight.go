package forkrelease

import (
	"context"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
)

// Rubylight (RamazanKara/Rubylight, with the USBridge changes from Streamers-Forks'
// rubylight/ directory: web_bind_address, USB broker bridge, VRR/0x5530 phase sync,
// static FFmpeg/Opus/PyroWave, no WDK/usbip drivers) from Streamers-Forks' latest
// release: signed manifest, SHA-256 per asset, unpacked beside the live dir and
// swapped in whole. Windows x64 only.

// RubylightAssetName is this platform's Rubylight asset, "" where the release has none.
func RubylightAssetName() string {
	if runtime.GOOS+"/"+runtime.GOARCH == "windows/amd64" {
		return "Rubylight-Windows-x64-portable.zip"
	}
	return ""
}

// RubylightDir is where the staged Rubylight lives (butterpollo.exe, assets/, ...).
// Not <stateDir>/rubylight: that name stays free for per-backend data.
func RubylightDir(stateDir string) string { return filepath.Join(stateDir, "rubylight-host") }

// RubylightBinary is the staged Rubylight's executable, "" off Windows x64.
func RubylightBinary(stateDir string) string {
	if runtime.GOOS == "windows" {
		return filepath.Join(RubylightDir(stateDir), "butterpollo.exe")
	}
	return ""
}

// RubylightStaged reports whether a staged Rubylight is in place.
func RubylightStaged(stateDir string) bool {
	bin := RubylightBinary(stateDir)
	if bin == "" {
		return false
	}
	_, err := os.Stat(bin)
	return err == nil
}

// RubylightStagedVersion is the staged Rubylight's release tag, "" if none.
func RubylightStagedVersion(stateDir string) string {
	b, err := os.ReadFile(filepath.Join(RubylightDir(stateDir), "VERSION"))
	if err != nil {
		return ""
	}
	return strings.TrimSpace(string(b))
}

// LatestRubylightVersion asks the latest release which Rubylight it carries
// (signature-verified). "" with a nil error when it has none for this platform.
func LatestRubylightVersion(ctx context.Context) (string, error) {
	asset := RubylightAssetName()
	if asset == "" {
		return "", fmt.Errorf("no Rubylight build for %s/%s", runtime.GOOS, runtime.GOARCH)
	}
	m, _, err := fetchManifest(ctx, "rubylight")
	if err != nil {
		return "", err
	}
	if _, ok := m.Assets[asset]; !ok {
		return "", nil
	}
	return m.Version, nil
}

// PreparedRubylight is a downloaded, verified Rubylight not yet put in place.
type PreparedRubylight struct {
	stateDir string
	nextDir  string
	Version  string
}

// PrepareRubylight downloads the latest Rubylight for Windows x64, verifies the manifest
// signature and the archive's SHA-256, and unpacks it into a sibling directory. Nothing
// live is touched until Commit.
func PrepareRubylight(ctx context.Context, stateDir string, onProgress ProgressFunc) (*PreparedRubylight, error) {
	asset := RubylightAssetName()
	if asset == "" {
		return nil, fmt.Errorf("no Rubylight build for %s/%s", runtime.GOOS, runtime.GOARCH)
	}
	m, _, err := fetchManifest(ctx, "rubylight")
	if err != nil {
		return nil, err
	}
	entry, ok := m.Assets[asset]
	if !ok || len(entry.SHA256) != 64 {
		return nil, fmt.Errorf("release %s has no signed %s", m.Version, asset)
	}
	prefix, err := base(ctx, "rubylight")
	if err != nil {
		return nil, err
	}
	archive, err := download(ctx, prefix+asset, entry.SHA256, onProgress)
	if err != nil {
		return nil, fmt.Errorf("download %s: %w", asset, err)
	}
	defer os.Remove(archive)

	live := RubylightDir(stateDir)
	if err := os.MkdirAll(filepath.Dir(live), 0o755); err != nil {
		return nil, err
	}
	next := live + ".next"
	_ = os.RemoveAll(next)
	if err := os.MkdirAll(next, 0o755); err != nil {
		return nil, err
	}
	p := &PreparedRubylight{stateDir: stateDir, nextDir: next, Version: m.Version}
	exe := "butterpollo.exe"
	err = extractZipTree(archive, next, zipTopDir(archive))
	if err == nil {
		if _, statErr := os.Stat(filepath.Join(next, exe)); statErr != nil {
			err = fmt.Errorf("%s has no %s", asset, exe)
		}
	}
	if err == nil {
		err = os.WriteFile(filepath.Join(next, "VERSION"), []byte(m.Version+"\n"), 0o644)
	}
	if err != nil {
		_ = os.RemoveAll(next)
		return nil, err
	}
	return p, nil
}

// Commit swaps the prepared tree in whole. Rubylight must not be running from it: the
// caller stops it first.
func (p *PreparedRubylight) Commit() error {
	live := RubylightDir(p.stateDir)
	old := live + ".old"
	_ = os.RemoveAll(old)
	if _, err := os.Stat(live); err == nil {
		if err := renameRetry(live, old); err != nil {
			return fmt.Errorf("move the old Rubylight aside: %w", err)
		}
	}
	if err := renameRetry(p.nextDir, live); err != nil {
		_ = os.Rename(old, live)
		return fmt.Errorf("put the new Rubylight in place: %w", err)
	}
	_ = os.RemoveAll(old)
	return nil
}

// Discard drops a prepared build that won't be committed.
func (p *PreparedRubylight) Discard() {
	_ = os.RemoveAll(p.nextDir)
}
