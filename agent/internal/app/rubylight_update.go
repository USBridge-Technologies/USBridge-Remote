package app

import (
	"context"
	"errors"
	"fmt"
	"log"
	"time"

	"usbridge_agent/internal/forkrelease"
)

// Rubylight from Streamers-Forks (forkrelease.PrepareRubylight): never shipped with the
// agent; downloaded the first time it is picked as the streamer and updated from then on,
// like Vibepollo, Punktfunk, and Sunshine. Windows x64 only.

const rubylightUpdateInterval = 6 * time.Hour
const rubylightBusyRetry = 15 * time.Minute

var errRubylightStreaming = errors.New("a client is streaming")

func rubylightDownloadable() bool { return forkrelease.RubylightAssetName() != "" }

// DownloadRubylight downloads Rubylight (signature and SHA-256 checked) and
// puts it in place; SetStreamBackend("rubylight") calls it when there is none.
func (a *App) DownloadRubylight(onProgress forkrelease.ProgressFunc) error {
	a.entMu.Lock()
	if a.entStatus.RubylightUpdateInProgress {
		a.entMu.Unlock()
		return fmt.Errorf("rubylight download already in progress")
	}
	a.entStatus.RubylightUpdateInProgress = true
	a.entMu.Unlock()
	defer a.endRubylightUpdate()
	return a.downloadRubylight(onProgress)
}

func (a *App) downloadRubylight(onProgress forkrelease.ProgressFunc) error {
	a.entMu.Lock()
	a.entStatus.DownloadInProgress = true
	a.entStatus.DownloadName = "Rubylight"
	a.entStatus.Progress = -1
	a.entStatus.LastError = ""
	a.entMu.Unlock()
	defer func() {
		a.entMu.Lock()
		a.entStatus.DownloadInProgress = false
		a.entStatus.DownloadName = ""
		a.entMu.Unlock()
	}()
	combined := func(downloaded, total int64) {
		frac := -1.0
		if total > 0 {
			frac = float64(downloaded) / float64(total)
		}
		a.entMu.Lock()
		a.entStatus.Progress = frac
		a.entMu.Unlock()
		if onProgress != nil {
			onProgress(downloaded, total)
		}
	}
	log.Printf("[app] downloading Rubylight (Streamers-Forks latest release)")
	prep, err := forkrelease.PrepareRubylight(context.Background(), a.cfg.StateDir, combined)
	if err == nil {
		if err = prep.Commit(); err != nil {
			prep.Discard()
		}
	}
	if err != nil {
		a.setEntError(fmt.Sprintf("rubylight download failed: %v", err))
		log.Printf("[app] rubylight download failed: %v", err)
		return fmt.Errorf("rubylight download failed: %w", err)
	}
	log.Printf("[app] Rubylight %s downloaded and verified", prep.Version)
	return nil
}

func (a *App) endRubylightUpdate() {
	a.entMu.Lock()
	a.entStatus.RubylightUpdateInProgress = false
	a.entMu.Unlock()
}

func (a *App) checkRubylightUpdate(ctx context.Context) {
	if !rubylightDownloadable() || !forkrelease.RubylightStaged(a.cfg.StateDir) {
		return
	}
	a.entMu.Lock()
	due := time.Since(a.lastRubylightCheck) >= rubylightUpdateInterval && !a.entStatus.RubylightUpdateInProgress
	if due {
		a.lastRubylightCheck = time.Now()
		a.entStatus.RubylightUpdateInProgress = true
	}
	a.entMu.Unlock()
	if !due {
		return
	}
	defer a.endRubylightUpdate()
	err := a.updateRubylight(ctx, true)
	if errors.Is(err, errRubylightStreaming) {
		a.entMu.Lock()
		a.lastRubylightCheck = time.Now().Add(rubylightBusyRetry - rubylightUpdateInterval)
		a.entMu.Unlock()
		log.Printf("[app] rubylight update postponed: %v", err)
	} else if err != nil {
		log.Printf("[app] rubylight update failed (will retry): %v", err)
	}
}

// CheckRubylightUpdateNow is the Rubylight card's "check for updates".
func (a *App) CheckRubylightUpdateNow() error {
	if !rubylightDownloadable() {
		return fmt.Errorf("rubylight is only available on Windows x64")
	}
	a.entMu.Lock()
	if a.entStatus.RubylightUpdateInProgress {
		a.entMu.Unlock()
		return fmt.Errorf("rubylight update already in progress")
	}
	a.entStatus.RubylightUpdateInProgress = true
	a.entStatus.LastError = ""
	a.lastRubylightCheck = time.Now()
	a.entMu.Unlock()
	defer a.endRubylightUpdate()
	if err := a.updateRubylight(context.Background(), false); err != nil {
		a.setEntError(fmt.Sprintf("rubylight update failed: %v", err))
		return err
	}
	return nil
}

func (a *App) updateRubylight(ctx context.Context, spareStream bool) error {
	staged := forkrelease.RubylightStaged(a.cfg.StateDir)
	latest, err := forkrelease.LatestRubylightVersion(ctx)
	if err != nil {
		return err
	}
	if latest == "" || (staged && latest == forkrelease.RubylightStagedVersion(a.cfg.StateDir)) {
		return nil
	}
	if spareStream && a.currentStreamKind() == "rubylight" && a.SessionActive() {
		return errRubylightStreaming
	}
	log.Printf("[app] Rubylight %s available -- downloading", latest)
	prep, err := forkrelease.PrepareRubylight(ctx, a.cfg.StateDir, nil)
	if err != nil {
		return err
	}
	a.streamMu.Lock()
	defer a.streamMu.Unlock()
	active := a.streamKind == "rubylight" && a.stream != nil
	if active && spareStream && a.stream.SessionActive() {
		prep.Discard()
		return errRubylightStreaming
	}
	if active {
		a.stopStreamAndWait(a.stream)
	}
	commitErr := prep.Commit()
	if commitErr != nil {
		prep.Discard()
		commitErr = fmt.Errorf("rubylight update not applied: %w", commitErr)
	} else {
		log.Printf("[app] Rubylight updated to %s", prep.Version)
	}
	if active {
		if err := a.RestartSunshineStartOnly(); err != nil {
			log.Printf("[app] rubylight restart after update failed: %v", err)
		}
	}
	return commitErr
}
