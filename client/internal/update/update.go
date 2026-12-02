//go:build !noselfupdate

// This file is the real self-update implementation. It's compiled out
// entirely (see update_disabled.go) when built with `-tags noselfupdate` —
// the Android "market" flavor (Play Store / F-Droid / any other channel
// that must not fetch or install executable code on its own) uses that tag
// via client/scripts/build_android_gradle.sh's default (no self-update
// unless the build explicitly opts in with WITH_SELF_UPDATE=1, which is
// what the GitHub-Releases "direct" flavor passes). See docs/AUTO_UPDATE.md.
package update

import (
	"context"
	"fmt"
	"net/http"
	"os"
	"runtime"
	"time"

	"github.com/sirupsen/logrus"
)

// checkTimeout bounds the manifest fetch+verify step so a slow/unreachable
// GitHub never meaningfully delays startup — this check runs unconditionally
// on every launch, so it must fail fast and safe, never block.
const checkTimeout = 8 * time.Second

// downloadTimeout bounds the (much larger) artifact download, only entered
// once a genuinely newer, signature-verified version was found and the
// user (or, for a headless launch, policy) has agreed to install it.
const downloadTimeout = 5 * time.Minute

// platformKey identifies this build in the manifest's "platforms" map.
func platformKey() string {
	return runtime.GOOS + "-" + runtime.GOARCH
}

// Check runs USBridge's mandatory startup update check: fetch and verify
// the signed manifest, and report a newer version if one names an artifact
// for this platform. It returns nil whenever there is nothing actionable
// to do — already up to date, offline, GitHub unreachable, bad signature,
// or a manifest with no artifact for this platform — logging the reason at
// Debug/Warn as appropriate. Callers must treat a nil return as "nothing to
// do" and continue startup normally; this never blocks longer than
// checkTimeout.
func Check(ctx context.Context, currentVersion string) *Manifest {
	m, err := check(ctx, currentVersion)
	if err != nil {
		logrus.WithField("component", "update").WithError(err).Debug("update check skipped (offline, GitHub unreachable, or no signed manifest yet)")
		return nil
	}
	return m
}

// CheckNow is the user-initiated check behind the version dialog. Unlike
// Check it reports failures. A nil manifest with a nil error means up to
// date.
func CheckNow(ctx context.Context, currentVersion string) (*Manifest, error) {
	return check(ctx, currentVersion)
}

// ListReleases fetches recent published GitHub releases for the active update
// channel so the user can manually install or roll back to an older version.
func ListReleases(ctx context.Context) ([]ReleaseEntry, error) {
	if runtime.GOOS == "ios" || os.Getenv("SNAP") != "" || os.Getenv("FLATPAK_ID") != "" {
		return nil, nil
	}
	listCtx, cancel := context.WithTimeout(ctx, checkTimeout)
	defer cancel()
	client := &http.Client{Timeout: checkTimeout}
	return listReleaseEntries(listCtx, client, GetChannel() == ChannelTest)
}

// FetchRelease fetches and Ed25519-verifies the manifest for a specific
// GitHub release tag, allowing manual installation or rollback to an older
// signed build.
func FetchRelease(ctx context.Context, tag string) (*Manifest, error) {
	if runtime.GOOS == "ios" || os.Getenv("SNAP") != "" || os.Getenv("FLATPAK_ID") != "" {
		return nil, fmt.Errorf("in-app version switching is not supported on this platform")
	}
	fetchCtx, cancel := context.WithTimeout(ctx, checkTimeout)
	defer cancel()
	client := &http.Client{Timeout: checkTimeout}
	manifest, err := fetchManifestForTag(fetchCtx, client, tag)
	if err != nil {
		return nil, err
	}
	if _, ok := manifest.Platforms[platformKey()]; !ok {
		return nil, fmt.Errorf("release %s has no build for %s", manifest.Version, platformKey())
	}
	return manifest, nil
}

func check(ctx context.Context, currentVersion string) (*Manifest, error) {
	if runtime.GOOS == "ios" {
		// Apple's App Store is the only sanctioned update path on iOS.
		return nil, nil
	}
	if os.Getenv("SNAP") != "" {
		// A snap is updated by snapd from the Snap Store, and its files are
		// read-only (client/snap/snapcraft.yaml).
		return nil, nil
	}

	if os.Getenv("FLATPAK_ID") != "" {
		// Same for a Flatpak: `flatpak update` brings it, /app is read-only.
		return nil, nil
	}

	log := logrus.WithField("component", "update")

	checkCtx, cancel := context.WithTimeout(ctx, checkTimeout)
	defer cancel()

	client := &http.Client{Timeout: checkTimeout}
	manifest, err := fetchManifest(checkCtx, client)
	if err != nil {
		return nil, err
	}

	newer := isNewerVersion(manifest.Version, currentVersion)
	if !newer {
		log.WithFields(logrus.Fields{
			"current": currentVersion,
			"latest":  manifest.Version,
		}).Debug("already up to date")
		return nil, nil
	}

	if _, ok := manifest.Platforms[platformKey()]; !ok {
		log.WithFields(logrus.Fields{
			"latest":    manifest.Version,
			"platform":  platformKey(),
			"platforms": sortedPlatformKeys(manifest.Platforms),
		}).Warn("update available but manifest has no artifact for this platform")
		return nil, fmt.Errorf("release %s has no build for %s", manifest.Version, platformKey())
	}

	return manifest, nil
}

// DownloadAndApply downloads the platform artifact named in manifest
// (already signature-verified by Check), verifies its SHA-256, and applies
// it — replacing this install and re-launching the new binary. Only call
// this once the update has been approved (either by explicit user consent
// via a confirm dialog, or — for a non-interactive launch — by policy);
// Check itself never applies anything.
//
// onProgress, if non-nil, is called periodically during the download with
// bytes-downloaded/total — see ProgressFunc's doc comment for threading
// rules. Pass nil for a launch path with no UI to report to (e.g. the
// agent's --headless service mode via CheckAndApply below).
//
// A successful apply on desktop platforms (Windows/Linux/macOS) never
// returns — it hands off to a helper/relaunch and calls os.Exit itself. On
// Android it hands off to the system installer UI and returns normally.
func DownloadAndApply(ctx context.Context, manifest *Manifest, onProgress ProgressFunc) error {
	log := logrus.WithField("component", "update")

	if packageManagedApply != nil {
		if handled, err := packageManagedApply(ctx, manifest.Version, manifest.Tag); handled {
			if err != nil {
				return fmt.Errorf("apply update: %w", err)
			}
			return nil
		}
	}

	asset, ok := manifest.Platforms[platformKey()]
	if !ok {
		return fmt.Errorf("manifest has no artifact for platform %s", platformKey())
	}

	log.WithFields(logrus.Fields{
		"version": manifest.Version,
		"asset":   asset.Asset,
	}).Info("downloading approved update")

	dlCtx, dlCancel := context.WithTimeout(ctx, downloadTimeout)
	defer dlCancel()

	dlClient := &http.Client{Timeout: 0} // context governs the overall deadline; large files stream
	path, err := downloadArtifact(dlCtx, dlClient, assetURL(manifest.Tag, asset.Asset), asset.SHA256, onProgress)
	if err != nil {
		return fmt.Errorf("download/verify update: %w", err)
	}

	log.WithField("version", manifest.Version).Info("update verified — applying")
	if err := apply(dlCtx, path, manifest.Version); err != nil {
		return fmt.Errorf("apply update: %w", err)
	}
	return nil
}

// CheckAndApply is Check followed immediately by DownloadAndApply (no
// progress reporting, no user confirmation in between) — for launch paths
// with no GUI to report through (e.g. the agent's --headless service
// mode). Every failure is logged and swallowed so the current,
// already-running version starts up exactly as if this package didn't
// exist.
func CheckAndApply(ctx context.Context, currentVersion string) {
	manifest := Check(ctx, currentVersion)
	if manifest == nil {
		return
	}
	if err := DownloadAndApply(ctx, manifest, nil); err != nil {
		logrus.WithField("component", "update").WithError(err).Error("failed to apply update — staying on current version")
	}
}

// unsupportedPlatformApply is the fallback apply() body for any GOOS/GOARCH
// this package doesn't have a real updater for yet — it's a safe no-op, not
// a panic, since applying an update must never take down a working install.
func unsupportedPlatformApply(_ context.Context, _ string, _ string) error {
	return fmt.Errorf("self-update not implemented for %s/%s", runtime.GOOS, runtime.GOARCH)
}

// Enabled reports whether this build can self-update at all.
const Enabled = true

// exitAfterHandoff ends this process once apply has started whatever takes
// over (the swap helper or the new binary). os.Exit skips deferred calls, so
// the cleanup apply would otherwise do with defer has to run here: before
// this, every successful update left its downloaded archive in the temp
// folder, and on Windows the service's temp folder filled up with them.
func exitAfterHandoff(cleanup ...func()) {
	for _, c := range cleanup {
		c()
	}
	os.Exit(0)
}
