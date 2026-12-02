package gui

import (
	"context"
	"sync"

	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/update"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

// StartWhatsNewSync shows the cached release notes at once and refreshes
// them from the selected channel's GitHub release in the background; the
// embedded catalog covers a first offline launch. Call after the app is
// up. Safe to call again, e.g. after the channel changed.
func (mw *MainWindow) StartWhatsNewSync() {
	apply := func(data []byte, source string) {
		if data == nil {
			return
		}
		if err := view.SetRemoteWhatsNew(data); err != nil {
			logrus.WithField("component", "update").WithError(err).Warnf("ignoring %s release notes", source)
			return
		}
		fyne.Do(view.RefreshWhatsNewFooter)
	}
	apply(update.CachedWhatsNew(), "cached")
	go func() {
		data, err := update.FetchWhatsNew(context.Background())
		if err != nil {
			logrus.WithField("component", "update").WithError(err).Debug("release notes not refreshed (offline or not published yet)")
			return
		}
		apply(data, "downloaded")
	}()
}

// InstallUpdatesBackend wires the footer version -> What's new -> Updates
// dialog (Release/Test channel switch, check and install on demand) to
// internal/update. Does nothing where the store delivers updates (iOS, market
// builds), which hides the dialog's entry point.
func (mw *MainWindow) InstallUpdatesBackend(version string) {
	if !update.InAppUpdates() {
		return
	}
	var (
		mu      sync.Mutex
		pending *update.Manifest
	)
	view.Updates = &view.UpdatesBackend{
		TestChannel: func() bool { return update.GetChannel() == update.ChannelTest },
		SetTestChannel: func(test bool) {
			if test {
				update.SetChannel(update.ChannelTest)
			} else {
				update.SetChannel(update.ChannelStable)
			}
			mw.StartWhatsNewSync()
		},
		Check: func() (string, error) {
			manifest, err := update.CheckNow(context.Background(), version)
			mu.Lock()
			pending = manifest
			mu.Unlock()
			if manifest == nil {
				return "", err
			}
			return manifest.Version, nil
		},
		Install: func() {
			mu.Lock()
			manifest := pending
			mu.Unlock()
			if manifest == nil {
				return
			}
			fyne.Do(func() {
				progress := mw.ShowUpdateProgressDialog(manifest.Version)
				go func() {
					err := update.DownloadAndApply(context.Background(), manifest, progress.Update)
					progress.Close()
					if err != nil {
						logrus.Errorf("failed to apply update: %v", err)
						mw.ShowUpdateFailedDialog(err)
					}
				}()
			})
		},
		ListReleases: func() ([]view.ReleaseVersionOption, error) {
			entries, err := update.ListReleases(context.Background())
			if err != nil {
				return nil, err
			}
			out := make([]view.ReleaseVersionOption, 0, len(entries))
			for _, e := range entries {
				out = append(out, view.ReleaseVersionOption{
					Version:    e.Version,
					Tag:        e.Tag,
					Prerelease: e.Prerelease,
				})
			}
			return out, nil
		},
		InstallTag: func(tag, ver string) {
			fyne.Do(func() {
				progress := mw.ShowUpdateProgressDialog(ver)
				go func() {
					manifest, err := update.FetchRelease(context.Background(), tag)
					if err == nil {
						err = update.DownloadAndApply(context.Background(), manifest, progress.Update)
					}
					progress.Close()
					if err != nil {
						logrus.Errorf("failed to install version %s (%s): %v", ver, tag, err)
						mw.ShowUpdateFailedDialog(err)
					}
				}()
			})
		},
	}
}
