package ui

import (
	"context"
	"errors"
	"fmt"
	"time"

	"usbridge_agent/internal/adminapi"
	"usbridge_agent/internal/update"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/widget"
	"github.com/sirupsen/logrus"

	"usbridge_agent/internal/ui/design"
)

const agentUpdatesDialogWidth float32 = 380

type agentReleaseVersionOption struct {
	version    string
	tag        string
	prerelease bool
}

// updatesBackend drives the Updates dialog behind the footer version ->
// What's new. Set only by an engine-owning window (see
// installUpdatesBackend); nil hides the entry point.
type updatesBackendFuncs struct {
	testChannel    func() bool
	setTestChannel func(test bool)
	check          func() (newVersion string, err error) // blocks; "" = up to date
	install        func()
	listReleases   func() ([]agentReleaseVersionOption, error)
	installTag     func(tag, version string)
}

var updatesBackend *updatesBackendFuncs

// startWhatsNewSync shows the cached release notes at once and refreshes
// them from the selected channel's GitHub release in the background; the
// embedded catalog covers a first offline launch.
func startWhatsNewSync() {
	if data := update.CachedWhatsNew(); data != nil {
		if err := setRemoteWhatsNew(data); err != nil {
			logrus.WithField("component", "update").WithError(err).Warn("ignoring cached release notes")
		}
	}
	go func() {
		data, err := update.FetchWhatsNew(context.Background())
		if err != nil {
			logrus.WithField("component", "update").WithError(err).Debug("release notes not refreshed (offline or not published yet)")
			return
		}
		if err := setRemoteWhatsNew(data); err != nil {
			logrus.WithField("component", "update").WithError(err).Warn("ignoring downloaded release notes")
		}
	}()
}

// installUpdatesBackend wires the dialog to internal/update. An attach-only
// GUI never calls it: applying an update there would not touch the headless
// instance that runs the engine (see docs/AUTO_UPDATE.md).
func (w *Window) installUpdatesBackend(parent fyne.Window) {
	var pending *update.Manifest
	updatesBackend = &updatesBackendFuncs{
		testChannel: func() bool { return update.GetChannel() == update.ChannelTest },
		setTestChannel: func(test bool) {
			if test {
				update.SetChannel(update.ChannelTest)
			} else {
				update.SetChannel(update.ChannelStable)
			}
			startWhatsNewSync()
			fyne.Do(w.applyStreamerChannelFooters)
		},
		check: func() (string, error) {
			manifest, err := update.CheckNow(context.Background(), appVersion)
			pending = manifest
			if manifest == nil {
				return "", err
			}
			return manifest.Version, nil
		},
		install: func() {
			manifest := pending
			if manifest == nil {
				return
			}
			fyne.Do(func() {
				progress := showUpdateProgressDialog(parent, manifest.Version)
				go func() {
					err := update.DownloadAndApply(context.Background(), manifest, progress.Update)
					progress.Close()
					if err != nil {
						logrus.WithField("component", "update").WithError(err).Error("failed to apply update")
						showErrorDialog(err, parent)
					}
				}()
			})
		},
		listReleases: func() ([]agentReleaseVersionOption, error) {
			entries, err := update.ListReleases(context.Background())
			if err != nil {
				return nil, err
			}
			out := make([]agentReleaseVersionOption, 0, len(entries))
			for _, e := range entries {
				out = append(out, agentReleaseVersionOption{
					version:    e.Version,
					tag:        e.Tag,
					prerelease: e.Prerelease,
				})
			}
			return out, nil
		},
		installTag: func(tag, ver string) {
			fyne.Do(func() {
				progress := showUpdateProgressDialog(parent, ver)
				go func() {
					manifest, err := update.FetchRelease(context.Background(), tag)
					if err == nil {
						err = update.DownloadAndApply(context.Background(), manifest, progress.Update)
					}
					progress.Close()
					if err != nil {
						logrus.WithField("component", "update").WithError(err).Errorf("failed to install version %s (%s)", ver, tag)
						showErrorDialog(err, parent)
					}
				}()
			})
		},
	}
}

// remoteAgentUpdater is the engine's self-update, reached through the
// admin API (adminapi/agent_update.go) by a GUI that only attached to it.
type remoteAgentUpdater interface {
	AgentUpdateChannel() (bool, error)
	SetAgentUpdateChannel(test bool) error
	CheckAgentUpdate() (string, error)
	InstallAgentUpdate() error
	AgentUpdateStatus() (adminapi.AgentUpdateStatus, error)
	ListAgentReleases() ([]adminapi.AgentReleaseEntry, error)
	InstallAgentReleaseTag(tag string) error
}

// installRemoteUpdatesBackend wires the same dialog to the engine this GUI
// attached to (a Windows service, a headless systemd/launchd instance):
// that process checks, follows the channel and applies, and this one
// relaunches itself onto the new build once the engine has gone down for
// the swap (relaunchAfterEngineUpdate).
func (w *Window) installRemoteUpdatesBackend(parent fyne.Window, r remoteAgentUpdater) {
	test, err := r.AgentUpdateChannel()
	if err != nil {
		// An engine from before these endpoints existed: nothing to drive.
		logrus.WithField("component", "update").WithError(err).Info("engine has no update API -- updates stay hidden")
		return
	}
	var pendingVersion string
	updatesBackend = &updatesBackendFuncs{
		testChannel: func() bool { return test },
		setTestChannel: func(t bool) {
			if err := r.SetAgentUpdateChannel(t); err != nil {
				logrus.WithField("component", "update").WithError(err).Warn("could not switch the engine's update channel")
				return
			}
			test = t
			if t {
				update.SetChannel(update.ChannelTest) // this GUI's release notes follow along
			} else {
				update.SetChannel(update.ChannelStable)
			}
			startWhatsNewSync()
			fyne.Do(w.applyStreamerChannelFooters)
		},
		check: func() (string, error) {
			v, err := r.CheckAgentUpdate()
			pendingVersion = v
			return v, err
		},
		install: func() {
			version := pendingVersion
			if version == "" {
				return
			}
			fyne.Do(func() {
				progress := showUpdateProgressDialog(parent, version)
				go func() {
					if err := w.followRemoteAgentUpdate(r, "", progress); err != nil {
						progress.Close()
						logrus.WithField("component", "update").WithError(err).Error("engine update failed")
						showErrorDialog(err, parent)
						return
					}
					relaunchAfterEngineUpdate(r)
				}()
			})
		},
		listReleases: func() ([]agentReleaseVersionOption, error) {
			entries, err := r.ListAgentReleases()
			if err != nil {
				return nil, err
			}
			out := make([]agentReleaseVersionOption, 0, len(entries))
			for _, e := range entries {
				out = append(out, agentReleaseVersionOption{
					version:    e.Version,
					tag:        e.Tag,
					prerelease: e.Prerelease,
				})
			}
			return out, nil
		},
		installTag: func(tag, ver string) {
			fyne.Do(func() {
				progress := showUpdateProgressDialog(parent, ver)
				go func() {
					if err := w.followRemoteAgentUpdate(r, tag, progress); err != nil {
						progress.Close()
						logrus.WithField("component", "update").WithError(err).Errorf("engine install %s failed", ver)
						showErrorDialog(err, parent)
						return
					}
					relaunchAfterEngineUpdate(r)
				}()
			})
		},
	}
}

// followRemoteAgentUpdate starts the engine's install and mirrors its
// download progress until the engine is about to swap files (or already
// went down to do it).
func (w *Window) followRemoteAgentUpdate(r remoteAgentUpdater, tag string, progress *updateProgress) error {
	var err error
	if tag != "" {
		err = r.InstallAgentReleaseTag(tag)
	} else {
		err = r.InstallAgentUpdate()
	}
	if err != nil {
		return err
	}
	unreachable := 0
	for deadline := time.Now().Add(15 * time.Minute); time.Now().Before(deadline); {
		time.Sleep(500 * time.Millisecond)
		st, err := r.AgentUpdateStatus()
		if err != nil {
			if unreachable++; unreachable >= 4 {
				return nil // the engine exited for the swap
			}
			continue
		}
		unreachable = 0
		progress.Update(st.Done, st.Total)
		if st.Error != "" {
			return errors.New(st.Error)
		}
		if st.Applying {
			return nil
		}
		if !st.Active {
			return errors.New("the update stopped without a result")
		}
	}
	return errors.New("the update did not finish in 15 minutes")
}

// showUpdatesDialog lets the user pick Release or Test builds and update on
// demand. It checks as soon as it opens and again on every switch.
func showUpdatesDialog(parent fyne.Window) {
	b := updatesBackend
	if parent == nil || b == nil {
		return
	}
	var popup *widget.PopUp
	closeDialog := func() {
		if popup != nil {
			popup.Hide()
		}
	}

	current := widget.NewLabel(fmt.Sprintf(loc().UpdatesCurrent, appVersion))
	current.Wrapping = fyne.TextWrapWord
	hint := widget.NewLabel(loc().UpdatesChannelHint)
	hint.Wrapping = fyne.TextWrapWord
	status := canvas.NewText("", design.ColorTextLight)
	status.TextSize = 11

	var (
		actionHost = container.NewStack()
		generation int // drops results of a check the user already moved past
		runCheck   func()
	)
	setStatus := func(text string, action fyne.CanvasObject) {
		status.Text = text
		status.Refresh()
		actionHost.Objects = nil
		if action != nil {
			actionHost.Objects = []fyne.CanvasObject{action}
		}
		actionHost.Refresh()
		if popup != nil {
			popup.Refresh()
		}
	}
	again := func() fyne.CanvasObject {
		btn := newIconActionButton(loc().UpdatesCheckAgain, nil, func() { runCheck() })
		btn.Compact = true
		return btn
	}
	runCheck = func() {
		generation++
		mine := generation
		setStatus(loc().UpdatesChecking, nil)
		go func() {
			newVersion, err := b.check()
			fyne.Do(func() {
				if mine != generation {
					return
				}
				switch {
				case err != nil:
					setStatus(fmt.Sprintf(loc().UpdatesCheckFailed, err.Error()), again())
				case newVersion == "":
					setStatus(loc().UpdatesUpToDate, again())
				default:
					setStatus(fmt.Sprintf(loc().UpdatesAvailable, newVersion),
						newDialogCTA(loc().Update, func() {
							closeDialog()
							b.install()
						}))
				}
			})
		}()
	}
	var (
		olderExpanded bool
		olderLoaded   bool
		olderGen      int
		olderListHost = container.NewStack()
		olderToggle   *widget.Button
		loadOlder     func()
	)
	olderToggleLabel := func() string {
		if olderExpanded {
			return loc().UpdatesOlderVersions + " ▾"
		}
		return loc().UpdatesOlderVersions + " ▸"
	}
	loadOlder = func() {
		if b.listReleases == nil {
			return
		}
		olderGen++
		mine := olderGen
		loadingTxt := canvas.NewText(loc().UpdatesOlderLoading, design.ColorMutedOlive)
		loadingTxt.TextSize = 10
		olderListHost.Objects = []fyne.CanvasObject{loadingTxt}
		olderListHost.Refresh()
		if popup != nil {
			popup.Refresh()
		}
		go func() {
			releases, err := b.listReleases()
			fyne.Do(func() {
				if mine != olderGen || !olderExpanded {
					return
				}
				olderLoaded = true
				if err != nil {
					errLbl := widget.NewLabel(fmt.Sprintf(loc().UpdatesCheckFailed, err.Error()))
					errLbl.Wrapping = fyne.TextWrapWord
					olderListHost.Objects = []fyne.CanvasObject{wrapDialogLabel(errLbl, 10, design.ColorAlert)}
					olderListHost.Refresh()
					if popup != nil {
						popup.Refresh()
					}
					return
				}
				if len(releases) == 0 {
					emptyTxt := canvas.NewText(loc().UpdatesOlderEmpty, design.ColorMutedOlive)
					emptyTxt.TextSize = 10
					olderListHost.Objects = []fyne.CanvasObject{emptyTxt}
					olderListHost.Refresh()
					if popup != nil {
						popup.Refresh()
					}
					return
				}
				rows := container.NewVBox()
				for _, rel := range releases {
					r := rel
					label := "v" + r.version
					if r.prerelease {
						label += " (test)"
					}
					verTxt := canvas.NewText(label, design.ColorTextLight)
					verTxt.TextSize = 11
					var right fyne.CanvasObject
					if r.version == appVersion {
						badge := canvas.NewText(loc().UpdatesCurrentBadge, design.ColorAccent)
						badge.TextSize = 10
						right = badge
					} else if b.installTag != nil {
						installBtn := newIconActionButton(loc().UpdatesInstallVersion, nil, func() {
							closeDialog()
							b.installTag(r.tag, r.version)
						})
						installBtn.Compact = true
						right = installBtn
					}
					rows.Add(container.NewBorder(nil, nil, verTxt, right))
				}
				scroll := container.NewVScroll(rows)
				h := rows.MinSize().Height
				if h > 165 {
					h = 165
				}
				scroll.SetMinSize(fyne.NewSize(agentUpdatesDialogWidth-40, h))
				olderListHost.Objects = []fyne.CanvasObject{scroll}
				olderListHost.Refresh()
				if popup != nil {
					popup.Refresh()
				}
			})
		}()
	}

	channelRow := newChannelPicker(b, func() {
		olderLoaded = false
		runCheck()
		if olderExpanded {
			loadOlder()
		}
	})

	bodyItems := []fyne.CanvasObject{
		wrapDialogLabel(current, 11, design.ColorTextLight),
		channelRow,
		wrapDialogLabel(hint, 10, design.ColorMutedOlive),
		status,
		actionHost,
	}
	if b.listReleases != nil && b.installTag != nil {
		olderToggle = widget.NewButton(olderToggleLabel(), func() {
			olderExpanded = !olderExpanded
			olderToggle.SetText(olderToggleLabel())
			if olderExpanded {
				if !olderLoaded {
					loadOlder()
				}
				olderListHost.Show()
			} else {
				olderListHost.Hide()
			}
			if popup != nil {
				popup.Refresh()
			}
		})
		olderToggle.Importance = widget.LowImportance
		olderListHost.Hide()
		bodyItems = append(bodyItems, olderToggle, olderListHost)
	}

	body := container.NewVBox(bodyItems...)
	panel := newBrandedDialogPanelInsets(loc().UpdatesTitle, agentUpdatesDialogWidth, 20, 10, body, nil, closeDialog)
	popup = showOverlayPopup(parent, overlayPopupSpec{
		Panel:        panel,
		OnOutsideTap: closeDialog,
	})
	runCheck()
}

// newChannelPicker is the Release/Test dropdown (Release by default);
// onChanged runs after a switch has been stored.
func newChannelPicker(b *updatesBackendFuncs, onChanged func()) fyne.CanvasObject {
	stable, test := loc().UpdatesChannelStable, loc().UpdatesChannelTest
	selected := stable
	if b.testChannel() {
		selected = test
	}
	return newDialogDropdown([]string{stable, test}, selected, func(v string) {
		want := v == test
		if b.testChannel() == want {
			return
		}
		b.setTestChannel(want)
		if onChanged != nil {
			onChanged()
		}
	})
}
