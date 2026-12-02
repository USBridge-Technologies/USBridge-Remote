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
// update has been approved (by the user via a confirm dialog, or by policy
// for a headless launch with no one to ask).
const downloadTimeout = 5 * time.Minute

// BeforeRelaunch, if set, is called by apply() (every platform's
// apply_*.go) immediately before it spawns the replacement process/helper
// that will become the new engine owner. internal/app sets this to release
// its engine.lock fd first -- without it, the replacement's own
// acquireEngineLock races this (about to exit) process's own fd close:
// dial it wrong and the replacement either attaches as a thin client to a
// process that's mid-exit (macOS's "open -n" relaunch carries no
// --headless, so it can't tell the difference and just attaches to
// whatever answers first) or, if it's a --headless relaunch itself,
// unnecessarily evicts a process that was already on its way out anyway.
// Neither is wrong exactly, but releasing the lock first removes the race
// entirely: the replacement's very first acquireEngineLock attempt just
// succeeds. nil (the zero value) is a safe no-op -- update's own tests, and
// any platform whose apply() doesn't relaunch a long-lived process at all
// (apply_other.go), never call it.
//
// internal/update cannot import internal/app directly (app already imports
// update, for CheckAndApply) -- this indirection is what avoids the cycle.
var BeforeRelaunch func()

// packageManagedApply, when set by a platform file, updates an install that
// a system package manager owns (the Linux .deb or Arch package, see
// apply_linux.go) instead of downloading and swapping the binary.
// handled=false means this install isn't package-managed and the normal
// download path runs.
var packageManagedApply func(ctx context.Context, version, tag string) (handled bool, err error)

// platformKey identifies this build in the manifest's "platforms" map.
func platformKey() string {
	return runtime.GOOS + "-" + runtime.GOARCH
}

// Check runs USBridge Agent's mandatory startup update check: fetch and
// verify the signed manifest, and report a newer version if one names an
// artifact for this platform. It returns nil whenever there is nothing
// actionable to do — already up to date, offline, GitHub unreachable, bad
// signature, or a manifest with no artifact for this platform — logging the
// reason at Debug/Warn as appropriate. Callers must treat a nil return as
// "nothing to do" and continue startup normally; this never blocks longer
// than checkTimeout.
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
	listCtx, cancel := context.WithTimeout(ctx, checkTimeout)
	defer cancel()
	client := &http.Client{Timeout: checkTimeout}
	return listReleaseEntries(listCtx, client, GetChannel() == ChannelTest)
}

// FetchRelease fetches and Ed25519-verifies the manifest for a specific
// GitHub release tag, allowing manual installation or rollback to an older
// signed build.
func FetchRelease(ctx context.Context, tag string) (*Manifest, error) {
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
// it in place — replacing this install and re-launching the new binary.
// Only call this once the update has been approved; Check itself never
// applies anything.
//
// onProgress, if non-nil, is called periodically during the download with
// bytes-downloaded/total — see ProgressFunc's doc comment for threading
// rules. Pass nil for a launch path with no UI to report to (e.g.
// CheckAndApply below, used for the --headless service mode).
//
// A successful apply never returns — it hands off to a helper/relaunch and
// calls os.Exit itself.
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
// progress reporting, no user confirmation in between) — used only for the
// agent's --headless service launch, which has no GUI to ask/report
// through. Every failure is logged and swallowed so the current,
// already-running version starts up exactly as if this package didn't
// exist. Non-headless launches use Check + DownloadAndApply directly,
// gated on a confirm dialog and reporting progress — see internal/app.Start
// and internal/ui's ShowAndRun.
func CheckAndApply(ctx context.Context, currentVersion string) {
	CleanStaleTemp()
	manifest := Check(ctx, currentVersion)
	if manifest == nil {
		return
	}
	if err := AutoApply(ctx, manifest); err != nil {
		logrus.WithField("component", "update").WithError(err).Error("failed to apply update — staying on current version")
	}
}

// unsupportedPlatformApply is the fallback apply() body for any GOOS/GOARCH
// this package doesn't have a real updater for — a safe no-op, not a panic,
// since applying an update must never take down a working install.
func unsupportedPlatformApply(_ context.Context, _ string, _ string) error {
	return fmt.Errorf("self-update not implemented for %s/%s", runtime.GOOS, runtime.GOARCH)
}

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
