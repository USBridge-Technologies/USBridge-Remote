package gui

import (
	"errors"
	"fmt"
	"image/color"
	"math"
	"path/filepath"
	"runtime"
	"strings"
	"time"

	"usbridge-client/internal/api"
	"usbridge-client/internal/gui/assets"
	"usbridge-client/internal/gui/controller"
	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/input"
	"usbridge-client/internal/models"

	"github.com/sirupsen/logrus"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	fynetheme "fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
)

const (
	addressBarGap        float32 = 10
	addressBarHostHideAt float32 = 180
	statusIconSize       float32 = 18
)

// debugForceAllStatusIndicators, when true, makes updateStatusBar report
// every peripheral/backup/snapshot/gamepad/audio/script indicator and the SD
// storage chip as present with plausible fake values, regardless of what's
// actually plugged into the connected device -- so the Control header's
// full icon set can be tuned visually without physically attaching an SD
// card, keyboard, mouse, gamepad, etc. Flip back to false before shipping;
// it only affects display, never any real device/API call.
const debugForceAllStatusIndicators = false

func protocolDropdownLabel(protocol string) string {
	switch strings.TrimSpace(protocol) {
	case models.ConnectionProtocolTailscale:
		return "ts"
	case models.ConnectionProtocolDirect:
		return "lan"
	default:
		return models.ConnectionProtocolAuto
	}
}

func protocolDropdownValue(label string) string {
	switch strings.TrimSpace(strings.ToLower(label)) {
	case "ts":
		return models.ConnectionProtocolTailscale
	case "lan":
		return models.ConnectionProtocolDirect
	default:
		return models.ConnectionProtocolAuto
	}
}

// createInterface initializes the address bar fields.
func (mw *MainWindow) createInterface() {
	mw.hostEntry = widget.NewEntry()
	mw.hostEntry.SetPlaceHolder(i18n.Current.ServerAddress)

	mw.hostEntry.OnChanged = func(string) {
		mw.persistConnectionDraft()
		if mw.connectionManager != nil {
			mw.connectionManager.HandleFormEdited(
				mw.hostEntry.Text,
				mw.tokenEntry.Text,
				mw.protocolSelect.Selected,
			)
		}
		mw.refreshConnectionControls()
	}

	mw.tokenEntry = widget.NewEntry()
	mw.tokenEntry.SetPlaceHolder("Master Key")
	mw.tokenEntry.Password = true
	mw.tokenEntry.OnChanged = func(string) {
		mw.persistConnectionDraft()
		if mw.connectionManager != nil {
			mw.connectionManager.HandleFormEdited(
				mw.hostEntry.Text,
				mw.tokenEntry.Text,
				mw.protocolSelect.Selected,
			)
		}
	}

	mw.protocolSelect = widget.NewSelect([]string{
		models.ConnectionProtocolAuto,
		models.ConnectionProtocolTailscale,
		models.ConnectionProtocolDirect,
	}, nil)
	mw.protocolSelect.OnChanged = func(value string) {
		mw.persistConnectionDraft()
		if mw.connectionManager != nil {
			mw.connectionManager.HandleFormEdited(
				mw.hostEntry.Text,
				mw.tokenEntry.Text,
				value,
			)
		}
		if mw.protocolDropdown != nil {
			mw.protocolDropdown.SetSelected(protocolDropdownLabel(value))
		}
	}

	mw.protocolDropdown = view.NewHeaderDropdown([]string{
		models.ConnectionProtocolAuto,
		"ts",
		"lan",
	}, protocolDropdownLabel(mw.config.ConnectionProtocol), func(value string) {
		mw.protocolSelect.SetSelected(protocolDropdownValue(value))
	})
	mw.protocolDropdown.Compact = true
	mw.protocolSelect.SetSelected(mw.config.ConnectionProtocol)

	mw.connectionBtn = view.NewHeaderActionButton(mw.handleConnectionToggle)

	mw.sdStorageProgress = view.NewStorageProgressBar()
	mw.sdStorageProgress.SetOnTapped(mw.showStorageInfoDialog)
	mw.mobileSnapshotStorage = view.NewMobileSnapshotStorage()
	mw.mobileSnapshotStorage.SetOnTapped(mw.showStorageInfoDialog)
	mw.mobileSnapshotStorage.Hide()
	mw.syncStorageChipVisibility(false)

	if mw.backupWidget != nil {
		mw.backupWidget.UpdateHostEntry(mw.hostEntry)
	}

	mw.refreshConnectionControls()
}

func (mw *MainWindow) refreshConnectionControls() {
	if mw.connectionBtn == nil || mw.protocolSelect == nil || mw.protocolDropdown == nil {
		return
	}

	if mw.isConnected {
		text, fill, foreground := protocolButtonState(mw.connectedProtocol)
		mw.connectionBtn.ApplySpec(view.HeaderActionButtonSpec{
			Disabled:   mw.isConnectionPending.Load(),
			Fill:       fill,
			Foreground: foreground,
			Stroke:     color.Transparent,
			Text:       text,
		})
		mw.protocolDropdown.Hide()
	} else {
		hasHost := strings.TrimSpace(mw.hostEntry.Text) != ""
		spec := view.HeaderActionButtonSpec{
			Disabled:   mw.isConnectionPending.Load() || !hasHost,
			Fill:       design.ColorAccent,
			Foreground: design.ColorBackground,
			Icon:       assets.ConnectIconBoldBlack,
			Stroke:     color.Transparent,
		}

		if !hasHost {
			spec.Fill = color.Transparent
			spec.Foreground = design.ColorBorder
			spec.Icon = assets.ConnectIconMuted
			spec.Stroke = design.ColorBorder
			spec.StrokeWidth = 1
		}
		if mw.isConnectionLoading {
			spec.Disabled = true
			spec.Fill = design.ColorAccent
			spec.Foreground = design.ColorBackground
			spec.Icon = nil
			spec.Stroke = color.Transparent
			spec.SpinnerFrames = assets.LoadingGrayFrames
		}

		mw.connectionBtn.ApplySpec(spec)
		mw.protocolDropdown.SetDisabled(mw.isConnectionPending.Load())
		mw.protocolDropdown.Show()
	}

	mw.protocolDropdown.Refresh()
	if mw.connectionManager != nil && mw.isConnectionPending.Load() && !mw.isConnected {
		mw.connectionManager.SetConnectionPending(true)
	}
}

// setDefaultValues sets initial values for fields.
func (mw *MainWindow) setDefaultValues() {
	mw.restoreConnectionDraft()
}

// recreateContainers recreates containers with the connection manager.
func (mw *MainWindow) recreateContainers() {
	storageUpdate := func(usedPct float64, available, total int64) {
		fyne.Do(func() {
			if mw.sdStorageProgress == nil {
				return
			}
			if total <= 0 {
				mw.syncStorageChipVisibility(false)
				if useMobileControl() {
					mw.refreshMainHeaderLayout()
				}
				return
			}
			mw.currentStorageTotal = total
			mw.currentStorageAvailable = available
			mw.currentStorageDir = ""
			if mw.backupWidget != nil && mw.backupWidget.GetISODirectory() != "" {
				mw.currentStorageDir = mw.backupWidget.GetISODirectory()
			}
			if mw.currentStorageDir == "" && mw.diskWidget != nil {
				mw.currentStorageDir = mw.diskWidget.GetISODirectory()
			}
			icon := assets.MemoryChipIcon
			if mw.currentStorageDir == "/mnt/sdcard/iso" {
				icon = assets.SDCardIcon
			}
			used := total - available
			if used < 0 {
				used = 0
			}
			mw.applyStorageChip(icon, usedPct, models.FormatStorageSizeOnly(used, total))
			mw.refreshMainHeaderLayout()
		})
	}
	if mw.diskWidget != nil {
		mw.diskWidget.SetOnStorageInfoUpdate(storageUpdate)
		mw.diskWidget.SetOnButtonsChanged(mw.refreshDeviceFooterButtons)
		if mw.videoWidget != nil {
			mw.diskWidget.SetOnMouseTypeChanged(mw.videoWidget.SetMouseInputMode)
			mw.videoWidget.SetOnAdoptKVMMouseMode(func(mode string) {
				fyne.DoAndWait(func() { mw.diskWidget.SetMouseMode(mode) })
			})
			mw.diskWidget.SetOnMouseModeReconfigured(func() {
				mw.videoWidget.RecoverAfterControlDeviceRebuildAsync()
			})
			mw.diskWidget.SetOnVideoConfigRequested(func(devicePath string) {
				onControlTab := mw.tabs != nil && mw.tabs.SelectedIndex() == mw.controlTabIndex()
				logrus.Infof("🎯 [CODEC-TRACE] video settings opened from device row: devicePath=%s selectedTab=%d controlTab=%d restartOnApply=%v",
					devicePath, tabsSelectedIndexOrNegOne(mw.tabs), mw.controlTabIndex(), onControlTab)
				mw.videoWidget.ShowVideoDeviceSettings(devicePath, onControlTab, false)
			})
			mw.diskWidget.SetOnVideoConnect(func(devicePath string) {
				mw.videoWidget.StartVideoDevice(devicePath)
				mw.scheduleVideoMonitorChipRefresh()
			})
			mw.diskWidget.SetOnVideoDevicesChanged(func(devices []models.SystemDevice) {
				mw.applyVideoMonitorChip(devices)
			})
			mw.diskWidget.SetOnVideoDisconnect(func() {
				mw.videoWidget.StopVideoAsync()
			})
			mw.diskWidget.SetOnAgentProtocol(mw.videoWidget.SetAgentProtocol)
			mw.videoWidget.SetOnAgentProtocolChanged(mw.persistAgentProtocol)
			mw.diskWidget.SetOnAudioConnect(func(devicePath string) {
				if mw.usbClient != nil {
					if err := mw.usbClient.StartAudio(devicePath); err != nil {
						logrus.Errorf("Failed to start audio: %v", err)
					} else {
						mw.updateStatusBar()
					}
				}
			})
			mw.diskWidget.SetOnAudioDisconnect(func() {
				if mw.usbClient != nil {
					if err := mw.usbClient.StopAudio(); err != nil {
						logrus.Errorf("Failed to stop audio: %v", err)
					} else {
						mw.updateStatusBar()
					}
				}
			})
			mw.diskWidget.SetOnUSBAudioConnect(func(mode string) {
				if mw.usbClient != nil {
					// Synchronous: selectUSBAudio goroutine waits for USB gadget teardown+rebuild
					// to complete before calling onAudioConnect("uac"). If this were async, the UAC
					// ALSA card would be destroyed mid-loopback, killing the PulseAudio loopback.
					req := models.DeviceStartBatchRequest{models.DeviceStartRequest{
						Device: "usbaudio",
						Type:   mode,
					}}
					if _, err := mw.usbClient.StartDevicesBatchWithMerge(req, true); err != nil {
						logrus.Errorf("Failed to connect USB audio codec: %v", err)
					}
				}
			})
			mw.videoWidget.SetOnFPSChanged(func(fps float64) {
				mw.currentVideoFPS = fps
				mw.updateVideoIconLabel()
			})
			mw.videoWidget.SetOnResolutionChanged(func(width, height int) {
				mw.currentVideoWidth = width
				mw.currentVideoHeight = height
				mw.updateVideoIconLabel()
			})
		}
	}
	if mw.backupWidget != nil {
		mw.backupWidget.SetOnStorageInfoUpdate(storageUpdate)
		if mw.diskWidget != nil {
			mw.backupWidget.SetOnSnapshotsLoaded(mw.diskWidget.SetDashboardSnapshotCount)
		}
	}

	mw.createStatusBar()
	mainAddressBar := mw.createMainAddressBar()
	connectionAddressBar := mw.createConnectionAddressBar()
	mainFooter := mw.createDeviceFooterBar()
	connectionFooter := mw.createConnectionFooterBar()
	devicesTabTitle := i18n.Current.TabLabelDevices
	controlTabTitle := i18n.Current.TabLabelControl
	snapshotsTabTitle := i18n.Current.TabLabelSnapshots
	scriptsTabTitle := i18n.Current.TabLabelScripts

	devicesScriptFooter := view.NewScriptFooterStatus()
	snapshotsScriptFooter := view.NewScriptFooterStatus()
	controlScriptFooter := view.NewScriptFooterStatus()
	controlConnecting := view.NewDeviceDashboardBusyHint(i18n.Current.ConnectingDevice)
	snapshotsConnecting := view.NewDeviceDashboardBusyHint(i18n.Current.ConnectingDevice)
	controlBench := view.NewDeviceDashboardBusyHintTeal(i18n.Current.BenchFooterBusy)
	if mw.diskWidget != nil {
		mw.diskWidget.SetDashboardScriptFooter(devicesScriptFooter)
		if mw.scriptsWidget != nil {
			mw.diskWidget.AttachConnectingHint(mw.scriptsWidget.ConnectingHint())
		}
		mw.diskWidget.AttachConnectingHint(snapshotsConnecting)
		mw.diskWidget.AttachConnectingHint(controlConnecting)
	}
	if mw.backupWidget != nil {
		mw.backupWidget.SetScriptFooter(snapshotsScriptFooter)
		mw.backupWidget.SetConnectingHint(snapshotsConnecting)
	}
	if mw.scriptsWidget != nil {
		mw.scriptsWidget.AttachFooterStatus(devicesScriptFooter)
		mw.scriptsWidget.AttachFooterStatus(snapshotsScriptFooter)
		mw.scriptsWidget.AttachFooterStatus(controlScriptFooter)
	}
	var controlBottom fyne.CanvasObject
	if !useMobileControl() {
		controlBottom = view.NewAppFooter("", mw.buildDesktopControlFooterActions(), controlConnecting, controlScriptFooter, controlBench)
		mw.benchmarkFooterHints = append(mw.benchmarkFooterHints[:0], controlBench)
	}
	controlContent := view.NewEdgeStack(nil, controlBottom, mw.videoWidget.GetContainer())
	devicesContent := mw.diskWidget.GetDashboardContainer()
	snapshotsContent := mw.createBackupFlashTab()
	var scriptsContent fyne.CanvasObject = mw.scriptsWidget.GetContainer()
	if view.IsMobile() {
		// Desktop two-column / table MinSize is wider than a phone frame.
		// Ignore that width so opening these tabs cannot grow the window.
		devicesContent = view.NewMobileFillWidth(devicesContent)
		snapshotsContent = view.NewMobileFillWidth(snapshotsContent)
		scriptsContent = view.NewMobileFillWidth(scriptsContent)
	}

	// Each tab's ThemeOverride sits in a plain Stack that applyTabVisualState
	// shows and hides: Show on the ThemeOverride itself refreshes its whole
	// tree (every text re-measured), up to half a second per tab switch in
	// the browser; a Container's Show only flips its flag.
	tabPage := func(content fyne.CanvasObject) fyne.CanvasObject {
		return container.NewStack(container.NewThemeOverride(content, design.NewBrandTheme()))
	}
	mw.tabs = newTabSet(
		container.NewTabItem(controlTabTitle, tabPage(controlContent)),
		container.NewTabItem(devicesTabTitle, tabPage(devicesContent)),
		container.NewTabItem(snapshotsTabTitle, tabPage(snapshotsContent)),
		container.NewTabItem(scriptsTabTitle, tabPage(scriptsContent)),
	)
	mw.applyTabVisualState(0)
	mw.tabs.OnSelected = func(tab *container.TabItem) {
		tabSwitchStart := time.Now()
		tabName := "?"
		if tab != nil {
			tabName = tab.Text
		}
		// steps: how long each part took, logged when the switch is slow.
		var steps []string
		step := func(name string, t0 time.Time) {
			steps = append(steps, fmt.Sprintf("%s=%v", name, time.Since(t0).Round(time.Millisecond)))
		}
		t0 := time.Now()
		mw.applyTabVisualState(mw.tabs.SelectedIndex())
		step("visual", t0)
		t0 = time.Now()
		mw.updateDeviceButtonsVisibility()
		step("buttons", t0)
		// syncVideoOverlayForNav is the single authoritative place that
		// calls NotifyOverlayShow/Hide for tab/screen navigation — see its
		// own doc comment for why this must not do so directly.
		t0 = time.Now()
		mw.syncVideoOverlayForNav()
		step("overlay", t0)
		t0 = time.Now()
		if tab != nil && tab.Text == controlTabTitle {
			if mw.videoWidget != nil {
				mw.videoWidget.BootstrapControlSessionAsync()
				mw.videoWidget.RefreshViewportGeometry()
				// The tab's content may not have been laid out to its final
				// size yet at the point this callback runs, so retry shortly
				// after — mirrors scheduleControlBootstrap's settle delays.
				time.AfterFunc(150*time.Millisecond, mw.videoWidget.RefreshViewportGeometry)
			}
		}
		if tab != nil && tab.Text == devicesTabTitle {
			if mw.diskWidget != nil {
				mw.diskWidget.FlushPendingCombine()
			}
		}
		if tab != nil && tab.Text == snapshotsTabTitle {
			// Snapshots otherwise only update via BackupWidget's 30s background
			// ticker -- opening this tab right after a new snapshot lands on
			// the device (e.g. via the on-device auto-snapshot daemon) could
			// show stale data for up to 30s, easy to mistake for "doesn't
			// update at all" since only a full reconnect forced an immediate
			// fetch. Force one here too, same as Control's bootstrap above.
			if mw.backupWidget != nil {
				mw.backupWidget.Refresh()
			}
		}
		step("tab-specific", t0)
		if d := time.Since(tabSwitchStart); d > 100*time.Millisecond {
			logrus.Warnf("📑 [Tabs] switched to %q in %v (slow: %s)", tabName, d, strings.Join(steps, " "))
		} else {
			logrus.Infof("📑 [Tabs] switched to %q in %v", tabName, d)
		}
	}

	deviceFooterOverlay := container.NewBorder(nil, mainFooter, nil, nil, nil)
	// mw.tabs itself is never added to the visible tree -- its own native
	// tab strip is what tabHeaderButtons (createMainAddressBar's own left
	// zone) replaces. Its four Content objects (already each wrapped in
	// their own ThemeOverride above) are what actually render, stacked and
	// shown/hidden by applyTabVisualState instead of by AppTabs' own
	// renderer -- see MainWindow.tabContentStack's own doc comment.
	mw.tabContentStack = container.NewStack(
		mw.tabs.Items[0].Content,
		mw.tabs.Items[1].Content,
		mw.tabs.Items[2].Content,
		mw.tabs.Items[3].Content,
	)

	var mainBottom fyne.CanvasObject
	if useMobileControl() && mw.mobileTabFooter != nil {
		mw.connectedFooterBusy = controlConnecting
		mw.connectedFooterScript = controlScriptFooter
		mw.applyConnectedChromeLayout(true)
		mainBottom = mw.connectedChromeHost
	}
	mainBg := canvas.NewRectangle(design.ColorGray950)
	mw.mainContent = container.NewStack(
		mainBg,
		view.NewEdgeStack(
			mainAddressBar,
			mainBottom,
			container.NewStack(mw.tabContentStack, deviceFooterOverlay),
		),
	)

	connBg := canvas.NewRectangle(design.ColorGray950)
	mw.connectionContent = container.NewStack(
		connBg,
		view.NewEdgeStack(
			connectionAddressBar,
			connectionFooter,
			mw.connectionManager.GetContainer(),
		),
	)

	mw.window.SetContent(mw.wrapWithResizeGuard(mw.connectionContent))
	mw.onMainContent = false
}

// applyTabVisualState is what actually switches which tab is showing, now
// that mw.tabs itself is never rendered (see MainWindow.tabContentStack's
// own doc comment): shows activeIndex's own Content inside
// mw.tabContentStack and hides the other three, and updates
// mw.tabHeaderButtons' selected look to match. Every mw.tabs.OnSelected
// caller (this file's own OnSelected handler, plus every tab-jump shortcut
// like mouseIcon/gamepadIcon/snapshotIcon) already goes through
// mw.tabs.Select/SelectIndex, which is what fires OnSelected -- so nothing
// else needs to call this directly.
func (mw *MainWindow) applyTabVisualState(activeIndex int) {
	if mw == nil || mw.tabs == nil || len(mw.tabs.Items) < 3 {
		return
	}
	for i, item := range mw.tabs.Items {
		if item == nil || item.Content == nil {
			continue
		}
		if i == activeIndex {
			item.Content.Show()
			// A Container's Show doesn't ask for a repaint.
			canvas.Refresh(item.Content)
		} else {
			item.Content.Hide()
		}
	}
	for i, btn := range mw.tabHeaderButtons {
		if btn == nil {
			continue
		}
		btn.SetSelected(i == activeIndex)
	}
	if useMobileControl() && mw.onMainContent {
		view.SetFooterVersionDigitsVisible(activeIndex != mw.controlTabIndex())
	}
	mw.syncMobileKeyboardButton(activeIndex == mw.controlTabIndex())
	if activeIndex == mw.controlTabIndex() && mw.videoWidget != nil {
		mw.videoWidget.PrefetchCaptureModesAsync()
	}
}

// createConnectionAddressBar creates the connection screen's header bar (see
// connection_header.go for the component itself). This is only the
// composition point: it owns nothing visual, just wires the header's
// reported actions to the real controller calls.
func (mw *MainWindow) createConnectionAddressBar() *fyne.Container {
	actions := connectionHeaderActions{
		OnClientSettings: mw.showClientSettingsDialog,
		OnOpenCommunity: func(anchor fyne.CanvasObject) {
			if mw.connectionManager != nil {
				mw.connectionManager.ShowCommunityMenu(anchor)
			}
		},
		OnOpenInfo: func(anchor fyne.CanvasObject) {
			if mw.connectionManager != nil {
				mw.connectionManager.ShowInfoMenu(anchor)
			}
		},
		OnOpenHardwareAgent: func() {
			if mw.connectionManager != nil {
				mw.connectionManager.OpenHardwareAgentPage()
			}
		},
		OnOpenSoftwareAgent: func() {
			if mw.connectionManager != nil {
				mw.connectionManager.ShowAgentCatalog()
			}
		},
		OnToggleTailscale: func() {
			if mw.connectionManager != nil {
				mw.connectionManager.ToggleTailscale()
			}
		},
		OnTailscaleServer: func() { mw.showTailscaleServerDialog() },
		OnTransportChanged: func() {
			if mw.videoWidget != nil {
				mw.videoWidget.RestartStream("transport-changed")
			}
		},
		OnOpenAccount: func() {
			mw.showAccountDialog()
		},
		ViewMode: func() string {
			if mw.connectionManager != nil {
				return mw.connectionManager.ViewMode()
			}
			return "list"
		},
		OnViewModeChange: func(mode string) {
			if mw.connectionManager != nil {
				mw.connectionManager.SetViewMode(mode)
			}
		},
	}
	var band *fyne.Container
	var handle *ConnectionHeaderHandle
	if view.IsMobile() {
		band, handle = newMobileConnectionHeader(actions)
	} else {
		band, handle = newConnectionHeader(actions)
	}

	// The header owns the Tailscale toggle widget now; hand the controller a
	// way to push live status into it without either side knowing the
	// other's types (see ConnectionHeaderHandle).
	if mw.connectionManager != nil {
		mw.connectionManager.SetTailscaleStatusSink(handle.SetTailscaleState)
		mw.connectionManager.SetAccountStateSink(handle.SetAccountState)
		mw.connectionManager.SetConnectingStateSink(mw.handleConnectingStateChange)
		mw.connectionManager.SetOpenAccount(func() {
			mw.showAccountDialog()
		})
	}

	return band
}

// createMainAddressBar creates the main address bar.
func (mw *MainWindow) createMainAddressBar() *fyne.Container {
	if mw.pcpanelWidget == nil {
		mw.pcpanelWidget = controller.NewPCPanelWidget(mw.window)
	}
	if mw.mainExitBtn == nil {
		mw.mainExitBtn = view.NewHeaderActionButton(mw.handleConnectionToggle)
		mw.mainExitBtn.ApplySpec(view.HeaderActionButtonSpec{
			Fill:            design.ColorExitButtonFill,
			Foreground:      design.ColorExitButtonText,
			Stroke:          design.ColorExitButtonBorder,
			StrokeWidth:     1.2,
			Icon:            assets.ExitIcon,
			IconSize:        fyne.NewSize(12, 12),
			Text:            connectionProtocolLabel(mw.connectedProtocol),
			HoverFill:       design.ColorExitButtonHoverFill,
			HoverStroke:     design.ColorExitButtonHoverBorder,
			HoverForeground: design.ColorExitButtonHoverText,
			HoverIcon:       assets.ExitIconHover,
		})
	}
	if mw.awdlGrantBtn == nil {
		// A more visible duplicate of awdlIcon's own menu toggle (see
		// awdl_status.go) -- sits right in the always-on-screen main
		// header instead of buried in a footer icon's popup menu, and
		// only while the one-time sudoers permission is still missing
		// (refreshAWDLUI hides it once granted). Default HeaderActionButton
		// styling (accent-green fill) -- no ApplySpec override -- since
		// this is an inviting "turn on a nice-to-have" action, not an
		// alarm; WarningTriangleIcon alone carries the "needs attention"
		// signal.
		mw.awdlGrantBtn = view.NewHeaderActionButton(mw.handleAWDLGrantTapped)
		mw.awdlGrantBtn.ApplySpec(view.HeaderActionButtonSpec{
			Fill:       design.ColorAccent,
			Foreground: design.ColorBackground,
			Icon:       assets.WarningTriangleIcon,
			IconSize:   fyne.NewSize(12, 12),
			Text:       i18n.Current.AWDLGrantAccess,
		})
		mw.awdlGrantBtn.Hide()
	}
	if mw.udpBufGrantBtn == nil {
		// Same shape as awdlGrantBtn: an invitation to a one-time grant that fixes periodic
		// frame loss (udpbuf_status.go), shown only while it is missing.
		mw.udpBufGrantBtn = view.NewHeaderActionButton(mw.handleUDPBufferGrantTapped)
		mw.udpBufGrantBtn.ApplySpec(view.HeaderActionButtonSpec{
			Fill:       design.ColorAccent,
			Foreground: design.ColorBackground,
			Icon:       assets.WarningTriangleIcon,
			IconSize:   fyne.NewSize(12, 12),
			Text:       i18n.Current.UDPBufferGrantAccess,
		})
		mw.udpBufGrantBtn.Hide()
		mw.refreshUDPBufferUI()
	}
	if mw.snapPlugsBtn == nil {
		mw.snapPlugsBtn = view.NewHeaderActionButton(mw.handleSnapPlugsTapped)
		mw.snapPlugsBtn.ApplySpec(view.HeaderActionButtonSpec{
			Fill:       design.ColorAccent,
			Foreground: design.ColorBackground,
			Icon:       assets.WarningTriangleIcon,
			IconSize:   fyne.NewSize(12, 12),
			Text:       i18n.Current.SnapConnectDevices,
		})
		mw.snapPlugsBtn.Hide()
		mw.watchSnapPlugs()
	}
	// Control's own reuse of the connections screen's header accessories
	// (see connection_header.go's newHeaderSettingsMenuButton) -- same
	// Info/Community/Client settings/Account actions as createConnectionAddressBar
	// wires into newConnectionHeader, just collapsed into one gear-icon
	// dropdown instead of four separate buttons so they don't crowd this
	// row's pcpanel/status-icon/protocol/exit elements.
	settingsBtn := newHeaderSettingsMenuButton(headerSettingsMenuActions{
		OnPowerReset: func() {
			if mw.pcpanelWidget != nil {
				mw.pcpanelWidget.ShowPowerMenu()
			}
		},
		OnClientSettings: mw.showClientSettingsDialog,
		OnOpenCommunity: func(anchor fyne.CanvasObject) {
			if mw.connectionManager != nil {
				mw.connectionManager.ShowCommunityMenu(anchor)
			}
		},
		OnOpenInfo: func(anchor fyne.CanvasObject) {
			if mw.connectionManager != nil {
				mw.connectionManager.ShowInfoMenu(anchor)
			}
		},
		OnOpenHardwareAgent: func() {
			if mw.connectionManager != nil {
				mw.connectionManager.OpenHardwareAgentPage()
			}
		},
		OnOpenSoftwareAgent: func() {
			if mw.connectionManager != nil {
				mw.connectionManager.ShowAgentCatalog()
			}
		},
		OnOpenAccount: func() {
			mw.showAccountDialog()
		},
		OnRunBenchmark: mw.benchmarkMenuAction(),
		OnShowHotkeys:  mw.showHotkeysDialog,
		OnKVMSettings:  mw.showKVMSettingsDialog,
	})
	// mw.mainExitBtn no longer has a protocol badge stuck on top of it (see
	// connectionProtocolLabel) -- it just sizes itself to its own icon+text
	// content now (view.HeaderActionButton.MinSize), so it sits here
	// directly instead of behind an overlay layout.
	rightGroup := fyne.CanvasObject(container.NewHBox(
		mw.awdlGrantBtn,
		mw.udpBufGrantBtn,
		mw.snapPlugsBtn,
		settingsBtn,
		mw.mainExitBtn,
	))
	middleGroup := mw.buildStatusIndicatorBar()
	// Phone: clip the status strip so a narrow frame cannot grow the window.
	// Desktop: leave it unclipped so showing the monitor chip can widen the
	// info block instead of chopping it off on the right.
	middleSlot := fyne.CanvasObject(middleGroup)
	if useMobileControl() {
		middleSlot = container.NewClip(middleGroup)
	}
	// mw.pcpanelWidget's own container used to sit here (the power/reset
	// button) -- it's the gear menu's "Power Reset" row now (see
	// OnPowerReset above), freeing this left zone for the tab selector.
	tabs := mw.buildTabHeaderButtons()
	left := fyne.CanvasObject(tabs)
	if useMobileControl() {
		// Phone: settings left, status strip in the middle, Exit right.
		// Tabs live in the bigger connected footer.
		left = settingsBtn
		// Stretch Exit to the same 28px header-button height it had when
		// it sat in an HBox with the gear (its own MinSize is only the
		// 12px icon + label).
		exitHeight := canvas.NewRectangle(color.Transparent)
		exitHeight.SetMinSize(fyne.NewSize(0, headerCompactButtonSize.Height))
		rightGroup = container.NewMax(exitHeight, mw.mainExitBtn)
		mw.mobileTabFooter = mw.createMobileConnectedFooter(tabs)
	}
	row := container.New(
		&mainHeaderBarLayout{edgeInset: 0, sideGap: 10},
		left,
		middleSlot,
		rightGroup,
	)
	normal := view.NewHeaderBand("", row)
	mw.mainHeaderNormal = normal
	if useMobileControl() {
		// Mobile: keyboard stack replaces this band with special keys +
		// collapse (see applyMainHeaderForKeyboardStack).
		mw.mainHeaderHost = container.NewMax(normal)
		return mw.mainHeaderHost
	}
	mw.mainHeaderHost = nil
	return normal
}

func headerGapSpacer(width float32) fyne.CanvasObject {
	spacer := canvas.NewRectangle(color.Transparent)
	spacer.SetMinSize(fyne.NewSize(width, 1))
	return spacer
}

func newHeaderPassiveIndicator(icon fyne.Resource, size fyne.Size) fyne.CanvasObject {
	image := canvas.NewImageFromResource(icon)
	image.FillMode = canvas.ImageFillContain
	image.SetMinSize(size)
	return container.NewCenter(image)
}

func (mw *MainWindow) createConnectionFooterBar() fyne.CanvasObject {
	var extras []fyne.CanvasObject
	var rightParts []fyne.CanvasObject
	if mw.connectionManager != nil {
		if !view.IsMobile() {
			extras = append(extras, mw.connectionManager.AgentFooterChip())
			extras = append(extras, mw.connectionManager.FirmwareFooterChip())
		}
		if promo := mw.connectionManager.PromoFooterChip(); promo != nil {
			rightParts = append(rightParts, promo)
		}
	}
	// Real phones are already mobile — the preview switch is for desktop.
	if !fyne.CurrentDevice().IsMobile() {
		var chip *view.FooterTintChip
		chip = view.NewFooterTintChipWithIcon(view.DesignModeFooterLabel(), design.ColorTextMuted, assets.ExpandIconHover, assets.ExpandIconWhite, func() {
			mw.showDesignModeMenu(chip)
		})
		mw.designModeChip = chip
		rightParts = append(rightParts, chip)
	}
	var modeChip fyne.CanvasObject
	switch len(rightParts) {
	case 1:
		modeChip = rightParts[0]
	case 0:
	default:
		modeChip = container.New(&view.DeviceRowControlsLayout{Gap: 12}, rightParts...)
	}
	return view.NewConnectionsAppFooter(view.AppVersion(), modeChip, nil, extras...)
}

func (mw *MainWindow) showDesignModeMenu(anchor fyne.CanvasObject) {
	view.ShowDesignPreviewMenu(anchor, mw.applyDesktopDesignPreview, mw.applyCompactSizeMode, mw.applyPhonePreviewScale)
}

func (mw *MainWindow) applyDesktopDesignPreview() {
	if view.ForceMobileDesign {
		mw.persistWindowPlacement()
	}
	mw.freezeWindowPlacement = true
	view.ForceMobileDesign = false
	if mw.app != nil {
		mw.app.Preferences().SetBool(view.ForceMobileDesignPrefKey, false)
	}
	if mw.window != nil {
		mw.window.SetFixedSize(false)
	}
	view.RestorePreviewUserScale()
	view.ReloadFyneCanvasScale()
	logrus.Info("🪟 [Size] desktop — reloading UI")
	mw.reloadUI()
	mw.freezeWindowPlacement = false
	mw.applyDesktopWindowGeometry()
}

func (mw *MainWindow) applyCompactSizeMode() {
	if !view.ForceMobileDesign {
		mw.persistWindowPlacement()
	}
	mw.freezeWindowPlacement = true
	view.ForceMobileDesign = true
	view.ForceMobilePresetID = view.CompactWindowPreset().ID
	if mw.app != nil {
		mw.app.Preferences().SetBool(view.ForceMobileDesignPrefKey, true)
		mw.app.Preferences().SetString(view.ForceMobilePresetPrefKey, view.ForceMobilePresetID)
	}
	view.ApplyPreviewUserScale()
	logrus.Infof("🪟 [Size] compact scale=%s — reloading UI", view.FormatPhonePreviewScale(view.ForceMobileScale))
	mw.reloadUI()
	mw.freezeWindowPlacement = false
}

func (mw *MainWindow) applyPhonePreviewScale(scale float32) {
	view.ForceMobileScale = view.ClampPhonePreviewScale(scale)
	if mw.app != nil {
		mw.app.Preferences().SetFloat(view.ForceMobileScalePrefKey, float64(view.ForceMobileScale))
	}
	if mw.designModeChip != nil {
		mw.designModeChip.SetLabel(view.DesignModeFooterLabel())
	}
	if !view.ForceMobileDesign {
		return
	}
	mw.applyPhonePreviewWindowSize()
	logrus.Infof("🪟 [Size] compact scale=%s", view.FormatPhonePreviewScale(view.ForceMobileScale))
}

func (mw *MainWindow) createDeviceFooterBar() *fyne.Container {
	bottomInset := float32(6)
	// 36 clears Android's navigation bar. iOS already keeps the canvas inside the
	// safe area, so the same padding there is an empty row under the buttons.
	if view.IsMobile() && runtime.GOOS != "ios" {
		bottomInset = 36
	}
	bar := view.NewInset(container.NewCenter(mw.deviceButtonsPanel), 6, 8, 2, bottomInset)
	mw.deviceFooterBar = bar
	mw.deviceFooterBar.Hide()
	return bar
}

type collapsingBoxLayout struct{}
type optionalLeadingGapLayout struct {
	gap float32
}
type connectionAddressBarLayout struct {
	gap           float32
	hideHostAt    float32
	keepHostShown func() bool
}
type addressBarResponsiveLayout struct {
	hideHostAt    float32
	keepHostShown func() bool
}
type mainHeaderBarLayout struct {
	edgeInset float32
	sideGap   float32
}
type centeredInlineLayout struct {
	gap    float32
	minGap float32
}
type distributedVisibleLayout struct {
	minGap float32
}

func newCollapsingBox(objects ...fyne.CanvasObject) *fyne.Container {
	return container.New(&collapsingBoxLayout{}, objects...)
}

func newOptionalLeadingGap(width float32, content fyne.CanvasObject) *fyne.Container {
	return container.New(&optionalLeadingGapLayout{gap: width}, headerGapSpacer(width), content)
}

func newHeaderStatusIcon(resource fyne.Resource) fyne.CanvasObject {
	icon := canvas.NewImageFromResource(resource)
	icon.FillMode = canvas.ImageFillContain
	return container.NewGridWrap(fyne.NewSize(statusIconSize, statusIconSize), icon)
}

func newProtocolIndicator(protocol string) fyne.CanvasObject {
	textColor := design.ColorTextMuted
	if strings.TrimSpace(protocol) != "" {
		textColor = design.ColorAccent
	}

	label := canvas.NewText(strings.TrimSpace(protocol), textColor)
	label.TextSize = 14
	label.TextStyle.Bold = true

	return container.NewCenter(label)
}

// connectionProtocolLabel is the Exit button's own LAN/Tailscale text (see
// createMainAddressBar/updateStatusBarUI) -- replaces the old floating
// "online"/"tailscale" badge stuck on top of that button
// (newProtocolBadge, since removed) with plain text baked into the button
// itself instead.
func connectionProtocolLabel(protocol string) string {
	if protocol == models.ConnectionProtocolTailscale {
		if useMobileControl() {
			return "TS"
		}
		return "Tailscale"
	}
	return "LAN"
}

func minFloat32(a, b float32) float32 {
	if a < b {
		return a
	}
	return b
}

func maxFloat32(a, b float32) float32 {
	if a > b {
		return a
	}
	return b
}

func (l *distributedVisibleLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	visible := make([]fyne.CanvasObject, 0, len(objects))
	totalWidth := float32(0)
	maxHeight := float32(0)
	for _, obj := range objects {
		if !hasVisibleContent(obj) {
			obj.Move(fyne.NewPos(0, 0))
			obj.Resize(fyne.NewSize(0, 0))
			continue
		}
		min := obj.MinSize()
		totalWidth += min.Width
		if min.Height > maxHeight {
			maxHeight = min.Height
		}
		visible = append(visible, obj)
	}
	if len(visible) == 0 {
		return
	}
	if len(visible) == 1 {
		min := visible[0].MinSize()
		visible[0].Move(fyne.NewPos(0, maxFloat32(0, (size.Height-min.Height)/2)))
		visible[0].Resize(min)
		return
	}

	gap := l.minGap
	if extra := size.Width - totalWidth; extra > 0 {
		distributed := extra / float32(len(visible)-1)
		if distributed > gap {
			gap = distributed
		}
	}

	x := float32(0)
	for _, obj := range visible {
		min := obj.MinSize()
		obj.Move(fyne.NewPos(x, maxFloat32(0, (size.Height-min.Height)/2)))
		obj.Resize(min)
		x += min.Width + gap
	}
}

func (l *distributedVisibleLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	width := float32(0)
	height := float32(0)
	count := 0
	for _, obj := range objects {
		if !hasVisibleContent(obj) {
			continue
		}
		min := obj.MinSize()
		width += min.Width
		if min.Height > height {
			height = min.Height
		}
		count++
	}
	if count > 1 {
		width += float32(count-1) * l.minGap
	}
	return fyne.NewSize(width, height)
}

func (l *mainHeaderBarLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	if len(objects) < 3 {
		return
	}

	left := objects[0]
	center := objects[1]
	right := objects[2]

	leftMin := left.MinSize()
	rightMin := right.MinSize()
	// centerMin comes from the wrapped content's own MinSize, not center's
	// (the Clip wrapper) -- Clip.MinSize() always reports a degenerate
	// {1,1} since it has no natural size of its own (see container/clip.go),
	// so using it directly here would collapse both this row's height and
	// centerY's vertical centering down to that same 1px.
	centerMin := headerCenterContentMinSize(center)

	leftY := maxFloat32(0, (size.Height-leftMin.Height)/2)
	left.Move(fyne.NewPos(l.edgeInset, leftY))
	left.Resize(leftMin)

	rightX := maxFloat32(0, size.Width-l.edgeInset-rightMin.Width)
	rightY := maxFloat32(0, (size.Height-rightMin.Height)/2)
	right.Move(fyne.NewPos(rightX, rightY))
	right.Resize(rightMin)

	centerMaxWidth := rightX - (leftMin.Width + l.edgeInset*2 + l.sideGap*2)
	if centerMaxWidth < 0 {
		centerMaxWidth = 0
	}
	centerWidth := minFloat32(centerMin.Width, centerMaxWidth)
	centerMinX := leftMin.Width + l.edgeInset + l.sideGap
	centerMaxX := rightX - l.sideGap - centerWidth
	centerX := maxFloat32(centerMinX, (size.Width-centerWidth)/2)
	if centerX > centerMaxX {
		centerX = maxFloat32(centerMinX, centerMaxX)
	}
	centerY := maxFloat32(0, (size.Height-centerMin.Height)/2)
	center.Move(fyne.NewPos(centerX, centerY))
	center.Resize(fyne.NewSize(centerWidth, centerMin.Height))
}

func (l *mainHeaderBarLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	if len(objects) < 3 {
		return fyne.NewSize(0, 0)
	}

	leftMin := objects[0].MinSize()
	centerMin := headerCenterContentMinSize(objects[1])
	rightMin := objects[2].MinSize()
	height := maxFloat32(leftMin.Height, maxFloat32(centerMin.Height, rightMin.Height))
	width := leftMin.Width + rightMin.Width + l.edgeInset*2 + l.sideGap*2
	// Phone: the status strip is clipped and must not drive window width.
	if !useMobileControl() {
		width += centerMin.Width
	}
	return fyne.NewSize(width, height)
}

// headerCenterContentMinSize reports the natural size of the header bar's
// center slot -- unwrapping container.Clip if that's what's actually
// there (see createMainAddressBar's middleClip) rather than trusting
// Clip.MinSize() itself, which always degenerates to {1,1} since a Clip
// has no natural size of its own.
func headerCenterContentMinSize(center fyne.CanvasObject) fyne.Size {
	if cl, ok := center.(*container.Clip); ok && cl.Content != nil {
		center = cl.Content
	}
	if center == nil || !center.Visible() {
		return fyne.NewSize(0, 0)
	}
	return center.MinSize()
}

func (l *centeredInlineLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	visible := make([]fyne.CanvasObject, 0, len(objects))
	totalChildWidth := float32(0)
	maxHeight := float32(0)

	for _, obj := range objects {
		if !hasVisibleContent(obj) {
			obj.Move(fyne.NewPos(0, 0))
			obj.Resize(fyne.NewSize(0, 0))
			continue
		}
		min := obj.MinSize()
		totalChildWidth += min.Width
		if min.Height > maxHeight {
			maxHeight = min.Height
		}
		visible = append(visible, obj)
	}

	if len(visible) == 0 {
		return
	}
	gap := l.gap
	if len(visible) > 1 {
		minGap := l.minGap
		if minGap < 0 {
			minGap = 0
		}
		maxGap := (size.Width - totalChildWidth) / float32(len(visible)-1)
		if maxGap < minGap {
			gap = minGap
		} else if maxGap < gap {
			gap = maxGap
		}
	}
	totalWidth := totalChildWidth
	if len(visible) > 1 {
		totalWidth += float32(len(visible)-1) * gap
	}

	x := maxFloat32(0, (size.Width-totalWidth)/2)
	for _, obj := range visible {
		min := obj.MinSize()
		obj.Move(fyne.NewPos(x, maxFloat32(0, (size.Height-min.Height)/2)))
		obj.Resize(min)
		x += min.Width + gap
	}
}

func (l *centeredInlineLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	width := float32(0)
	height := float32(0)
	count := 0
	for _, obj := range objects {
		if !hasVisibleContent(obj) {
			continue
		}
		min := obj.MinSize()
		width += min.Width
		if min.Height > height {
			height = min.Height
		}
		count++
	}
	if count > 1 {
		gap := l.gap
		if gap < l.minGap {
			gap = l.minGap
		}
		width += float32(count-1) * gap
	}
	return fyne.NewSize(width, height)
}

func (l *connectionAddressBarLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	if len(objects) < 3 {
		return
	}

	host := objects[0]
	protocol := objects[1]
	connect := objects[2]

	connectMin := connect.MinSize()
	connectWidth := minFloat32(connectMin.Width, size.Width)
	connectX := maxFloat32(0, size.Width-connectWidth)
	connect.Move(fyne.NewPos(connectX, maxFloat32(0, (size.Height-connectMin.Height)/2)))
	connect.Resize(fyne.NewSize(connectWidth, minFloat32(size.Height, connectMin.Height)))

	availableForProtocol := connectX - l.gap
	if availableForProtocol < 0 {
		availableForProtocol = 0
	}
	protocolMin := protocol.MinSize()
	protocolWidth := minFloat32(protocolMin.Width, availableForProtocol)
	protocolX := maxFloat32(0, availableForProtocol-protocolWidth)
	protocol.Move(fyne.NewPos(protocolX, maxFloat32(0, (size.Height-protocolMin.Height)/2)))
	protocol.Resize(fyne.NewSize(protocolWidth, minFloat32(size.Height, protocolMin.Height)))

	hostWidth := protocolX - l.gap
	keepShown := l.keepHostShown != nil && l.keepHostShown()
	if !keepShown && hostWidth < l.hideHostAt {
		host.Hide()
		host.Move(fyne.NewPos(0, 0))
		host.Resize(fyne.NewSize(0, 0))
		return
	}

	if hostWidth < 0 {
		hostWidth = 0
	}
	host.Show()
	hostMin := host.MinSize()
	host.Move(fyne.NewPos(0, maxFloat32(0, (size.Height-hostMin.Height)/2)))
	host.Resize(fyne.NewSize(hostWidth, minFloat32(size.Height, hostMin.Height)))
}

func (l *connectionAddressBarLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	if len(objects) < 3 {
		return fyne.NewSize(0, 0)
	}

	hostMin := objects[0].MinSize()
	protocolMin := objects[1].MinSize()
	connectMin := objects[2].MinSize()
	height := maxFloat32(hostMin.Height, maxFloat32(protocolMin.Height, connectMin.Height))
	return fyne.NewSize(protocolMin.Width+connectMin.Width+2*l.gap, height)
}

func (l *addressBarResponsiveLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	if len(objects) < 2 {
		return
	}

	host := objects[0]
	right := objects[1]
	rightMin := right.MinSize()
	rightWidth := minFloat32(size.Width, rightMin.Width)
	rightX := size.Width - rightWidth
	if rightX < 0 {
		rightX = 0
	}

	right.Move(fyne.NewPos(rightX, maxFloat32(0, (size.Height-rightMin.Height)/2)))
	right.Resize(fyne.NewSize(rightWidth, minFloat32(size.Height, rightMin.Height)))

	hostWidth := size.Width - rightWidth
	keepShown := l.keepHostShown != nil && l.keepHostShown()
	if !keepShown && hostWidth < l.hideHostAt {
		host.Hide()
		host.Move(fyne.NewPos(0, 0))
		host.Resize(fyne.NewSize(0, 0))
		return
	}

	host.Show()
	hostMin := host.MinSize()
	host.Move(fyne.NewPos(0, maxFloat32(0, (size.Height-hostMin.Height)/2)))
	host.Resize(fyne.NewSize(hostWidth, minFloat32(size.Height, hostMin.Height)))
}

func (l *addressBarResponsiveLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	if len(objects) < 2 {
		return fyne.NewSize(0, 0)
	}

	hostMin := objects[0].MinSize()
	rightMin := objects[1].MinSize()
	height := maxFloat32(hostMin.Height, rightMin.Height)
	return fyne.NewSize(rightMin.Width, height)
}

func (l *collapsingBoxLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	x := float32(0)
	for _, obj := range objects {
		if !hasVisibleContent(obj) {
			obj.Resize(fyne.NewSize(0, 0))
			continue
		}
		min := obj.MinSize()
		obj.Move(fyne.NewPos(x, (size.Height-min.Height)/2))
		obj.Resize(min)
		x += min.Width
	}
}

func (l *collapsingBoxLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	width := float32(0)
	height := float32(0)
	for _, obj := range objects {
		if !hasVisibleContent(obj) {
			continue
		}
		min := obj.MinSize()
		width += min.Width
		if min.Height > height {
			height = min.Height
		}
	}
	return fyne.NewSize(width, height)
}

func (l *optionalLeadingGapLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	if len(objects) != 2 {
		return
	}

	gapObj := objects[0]
	content := objects[1]
	if !hasVisibleContent(content) {
		gapObj.Resize(fyne.NewSize(0, 0))
		content.Resize(fyne.NewSize(0, 0))
		return
	}

	contentMin := content.MinSize()
	gapObj.Move(fyne.NewPos(0, 0))
	gapObj.Resize(fyne.NewSize(l.gap, size.Height))
	content.Move(fyne.NewPos(l.gap, (size.Height-contentMin.Height)/2))
	content.Resize(contentMin)
}

func (l *optionalLeadingGapLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	if len(objects) != 2 || !hasVisibleContent(objects[1]) {
		return fyne.NewSize(0, 0)
	}

	contentMin := objects[1].MinSize()
	return fyne.NewSize(l.gap+contentMin.Width, contentMin.Height)
}

func hasVisibleContent(obj fyne.CanvasObject) bool {
	if obj == nil || !obj.Visible() {
		return false
	}
	if c, ok := obj.(*fyne.Container); ok {
		for _, child := range c.Objects {
			if hasVisibleContent(child) {
				return true
			}
		}
		return false
	}
	return true
}

// createStatusBar creates the status bar.
func (mw *MainWindow) createStatusBar() *fyne.Container {
	mw.connectionIcon = widget.NewButton("🔌", func() {})
	mw.connectionIcon.Importance = widget.LowImportance
	mw.nbdIcon = widget.NewButton("💿", func() {})
	mw.nbdIcon.Importance = widget.LowImportance
	mw.videoIcon = newHeaderStatusBadgeButton(assets.CameraIcon, func() {
		if mw.videoWidget != nil {
			mw.videoWidget.ShowCurrentVideoSettings(false)
		}
	})
	// 14x14, not headerStatusBadgeButton's own 22x22 default -- this button
	// (like every other one in mw.statusPanel, see the GridWrap wrapping in
	// buildHeaderStatusIndicators's own caller below) is capped to
	// statusBarIconBoxSize (22px) regardless of its own MinSize, so the
	// default icon size left almost no margin once actually squeezed down
	// to that size.
	mw.videoIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.videoIcon.SetBadgeText("")
	mw.videoIcon.SetSecondaryBadgeText("")
	mw.videoIcon.Hide()
	mw.footerVideoSettingsIcon = newHeaderStatusBadgeButton(assets.CameraIcon, func() {
		if mw.videoWidget != nil {
			mw.videoWidget.ShowCurrentVideoSettings(false)
		}
	})
	mw.footerVideoSettingsIcon.SetIconSize(fyne.NewSize(12, 12))
	mw.footerVideoSettingsIcon.SetBadgeText("")
	mw.footerVideoSettingsIcon.Hide()
	mw.fullscreenIcon = newHeaderStatusBadgeButton(assets.FullscreenIconFooter, func() {
		if mw.videoWidget != nil {
			mw.videoWidget.ShowFullscreen()
		}
	})
	mw.fullscreenIcon.SetIconSize(fyne.NewSize(12, 12))
	// newHeaderStatusBadgeButton defaults badgeText to "0" (the video icon's
	// own fps badge, before that moved to mw.videoFPSText next to it -- see
	// updateVideoIconLabel) -- this button has nothing to badge, so it was
	// showing a stray green "0" circle until explicitly cleared here.
	mw.fullscreenIcon.SetBadgeText("")
	mw.fullscreenIcon.Hide()
	mw.audioIcon = newHeaderStatusBadgeButton(assets.AudioIcon, func() {
		mw.showAudioMenu()
	})
	mw.audioIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.audioIcon.SetBadgeText("")
	mw.audioIcon.Hide()
	mw.captureIcon = widget.NewButtonWithIcon("", assets.CameraIcon, func() {
		if mw.videoWidget != nil {
			mw.videoWidget.ShowCurrentVideoSettings(false)
		}
	})
	mw.captureIcon.Importance = widget.LowImportance
	// keyboardIcon/mouseIcon/rndisIcon are headerStatusBadgeButton, not a
	// plain widget.Button, so they get the same hover-lightens-the-icon
	// treatment as videoIcon/audioIcon/fullscreenIcon (SetHoverIcon below,
	// in buildStatusIndicatorBar) -- a stock widget.Button has no hook for
	// swapping its own icon resource on hover.
	mw.keyboardIcon = newHeaderStatusBadgeButton(assets.KeyboardIcon, func() {
		if mw.tabs != nil && len(mw.tabs.Items) > mw.controlTabIndex() {
			mw.tabs.Select(mw.tabs.Items[mw.controlTabIndex()])
		}
		if useMobileControl() {
			mw.toggleMobileKeyboardStack()
			return
		}
		if mw.videoWidget != nil {
			mw.videoWidget.HandleVirtualKeyboard()
		}
	})
	mw.keyboardIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.keyboardIcon.SetBadgeText("")
	mw.keyboardIcon.Hide()
	mw.mouseIcon = newHeaderStatusBadgeButton(assets.MouseIcon, func() {
		mw.showMouseModeMenu()
	})
	mw.mouseIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.mouseIcon.SetBadgeText("")
	mw.mouseIcon.Hide()
	mw.clipboardIcon = newHeaderStatusBadgeButton(assets.ClipboardIcon, func() {
		mw.showClipboardMenu()
	})
	mw.clipboardIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.clipboardIcon.SetBadgeText("")
	mw.clipboardIcon.Hide()
	mw.keepAwakeIcon = newHeaderStatusBadgeButton(assets.KeepAwakeIcon, func() {
		mw.showKeepAwakeMenu()
	})
	mw.keepAwakeIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.keepAwakeIcon.SetBadgeText("")
	mw.keepAwakeIcon.Hide()
	mw.screenshotToolIcon = newHeaderStatusBadgeButton(assets.ScreenshotToolIcon, func() {
		mw.showScreenshotToolMenu()
	})
	mw.screenshotToolIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.screenshotToolIcon.SetBadgeText("")
	mw.screenshotToolIcon.Hide()
	mw.inputModeIcon = newHeaderStatusBadgeButton(assets.KeyboardInputModeIcon, func() {
		mw.showKeyboardInputModeMenu()
	})
	mw.inputModeIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.inputModeIcon.SetBadgeText("")
	mw.inputModeIcon.Hide()
	mw.rndisIcon = newHeaderStatusBadgeButton(assets.NetworkIcon, func() {
		mw.showRNDISModeMenu()
	})
	mw.rndisIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.rndisIcon.SetBadgeText("")
	mw.rndisIcon.Hide()
	// awdlIcon: macOS-desktop-only (see awdl_support_darwin.go) -- starts
	// hidden like every icon here, refreshAWDLUI (awdl_status.go) is what
	// actually shows/hides and picks its icon resource, driven off
	// updateStatus's per-tick refresh.
	mw.awdlIcon = newHeaderStatusBadgeButton(assets.AWDLIcon, func() {
		mw.showAWDLMenu()
	})
	mw.awdlIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.awdlIcon.SetBadgeText("")
	mw.awdlIcon.Hide()
	// wlanIcon: Windows-only, shown by refreshWLANUI (wlan_status.go) while
	// a Wi-Fi interface is connected.
	mw.wlanIcon = newHeaderStatusBadgeButton(assets.WLANIcon, func() {
		mw.showWLANMenu()
	})
	mw.wlanIcon.SetIconSize(fyne.NewSize(14, 14))
	mw.wlanIcon.SetBadgeText("")
	mw.wlanIcon.Hide()
	// gamepadIcon/cdromIcon/backupIcon/snapshotIcon are plain display-only
	// indicators (newHeaderPassiveIndicator -- a bare canvas.Image, not a
	// widget.Button) -- they used to be tappable shortcuts into the Devices/
	// Snapshots tab, which made them flash a hover/press background despite
	// not being (and not looking like) real header buttons. They're grouped
	// separately from mw.statusBarButtonsGroup below for the same reason.
	// backupIcon/snapshotIcon are 2px/1px smaller than the other two -- not
	// buttons that need a consistent hit target, so nothing stops them
	// reading a touch smaller for visual balance among the four.
	mw.gamepadIcon = newHeaderPassiveIndicator(assets.GamepadIconIndicator, fyne.NewSize(14, 14))
	mw.gamepadIcon.Hide()
	mw.cdromIcon = newHeaderPassiveIndicator(assets.DiscIconIndicator, fyne.NewSize(14, 14))
	mw.cdromIcon.Hide()
	mw.backupIcon = newHeaderPassiveIndicator(assets.SDCardIconIndicator, fyne.NewSize(12, 12))
	mw.backupIcon.Hide()
	mw.snapshotIcon = newHeaderPassiveIndicator(assets.SnapshotsIconIndicator, fyne.NewSize(13, 13))
	mw.snapshotIcon.Hide()
	mw.micIcon = newHeaderPassiveIndicator(assets.MicIconIndicator, fyne.NewSize(14, 14))
	mw.micIcon.Hide()
	mw.scriptIcon = widget.NewButtonWithIcon("", fynetheme.MediaPlayIcon(), func() {
		mw.showScriptRunningMenu()
	})
	mw.scriptIcon.Importance = widget.LowImportance
	mw.scriptIcon.Hide()

	if useMobileControl() {
		// Built so the same icons still update, but the phone Control
		// header does not show this strip. Desktop parents these widgets
		// from buildDesktopControlFooterActions.
		mw.statusBarButtonsGroup = container.New(&centeredInlineLayout{gap: 4, minGap: 2},
			container.NewGridWrap(statusBarIconBoxSize, mw.audioIcon),
			container.NewGridWrap(statusBarIconBoxSize, mw.rndisIcon),
			container.NewGridWrap(statusBarIconBoxSize, mw.scriptIcon),
		)
		mw.statusBarIndicatorsGroup = container.New(&centeredInlineLayout{gap: 4, minGap: 2},
			container.NewGridWrap(statusBarIconBoxSize, mw.backupIcon),
			container.NewGridWrap(statusBarIconBoxSize, mw.cdromIcon),
			container.NewGridWrap(statusBarIconBoxSize, mw.gamepadIcon),
			container.NewGridWrap(statusBarIconBoxSize, mw.snapshotIcon),
			container.NewGridWrap(statusBarIconBoxSize, mw.micIcon),
		)
		mw.statusBarIndicatorsDivider = newStatusBarDivider()
		mw.statusBarIndicatorsDivider.Hide()
		mw.statusPanel = container.New(&centeredInlineLayout{gap: statusIndicatorBarGap, minGap: 4},
			mw.statusBarButtonsGroup,
			mw.statusBarIndicatorsDivider,
			mw.statusBarIndicatorsGroup,
		)
	} else {
		mw.statusPanel = container.NewHBox()
	}
	mountBtn, unmountBtn, _ := mw.diskWidget.GetButtons()
	mw.deviceMountBtn = mountBtn
	mw.deviceUnmountBtn = unmountBtn
	mw.deviceButtonsPanel = container.NewHBox()
	mw.refreshDeviceFooterButtons()
	mw.deviceButtonsPanel.Hide()
	mw.updateVideoIconLabel()

	return container.NewBorder(nil, nil, mw.deviceButtonsPanel, nil, nil)
}

func (mw *MainWindow) refreshDeviceFooterButtons() {
	if mw.deviceButtonsPanel == nil {
		return
	}

	buildGap := func() fyne.CanvasObject {
		gap := canvas.NewRectangle(color.Transparent)
		gap.SetMinSize(fyne.NewSize(16, 1))
		return gap
	}

	objects := make([]fyne.CanvasObject, 0, 5)

	if mw.deviceMountBtn != nil {
		objects = append(objects, mw.deviceMountBtn)
	}
	if mw.deviceUnmountBtn != nil {
		if len(objects) > 0 {
			objects = append(objects, buildGap())
		}
		objects = append(objects, mw.deviceUnmountBtn)
	}

	mw.deviceButtonsPanel.Objects = objects
	mw.deviceButtonsPanel.Refresh()
	if mw.deviceFooterBar != nil {
		mw.deviceFooterBar.Refresh()
	}
}

// updateDeviceButtonsVisibility updates the visibility of device buttons.
func (mw *MainWindow) updateDeviceButtonsVisibility() {
	if mw.tabs == nil || mw.deviceButtonsPanel == nil || mw.deviceFooterBar == nil {
		return
	}

	fyne.Do(func() {
		mw.refreshDeviceFooterButtons()
		mw.deviceButtonsPanel.Hide()
		mw.deviceFooterBar.Hide()
		mw.deviceButtonsPanel.Refresh()
		mw.deviceFooterBar.Refresh()
	})
}

// updateStatusBar updates the status panel.
func (mw *MainWindow) updateStatusBar() {
	if mw.usbClient == nil {
		mw.updateStatusBarUI(false, false, false, false, false, false, mw.videoWidget != nil && mw.videoWidget.IsStreaming(), false, false, false)
		return
	}

	if !mw.statusBarBusy.CompareAndSwap(false, true) {
		mw.statusBarAgain.Store(true)
		return
	}
	go func() {
		for {
			mw.statusBarAgain.Store(false)
			mw.pollStatusBar()
			time.Sleep(time.Second)
			if !mw.statusBarAgain.Load() {
				break
			}
		}
		mw.statusBarBusy.Store(false)
		// A call between the last check and the Store above lost its CAS.
		if mw.statusBarAgain.Load() {
			mw.updateStatusBar()
		}
	}()
}

// pollStatusBar is one status-bar poll: the agent's devices, audio, scripts
// and storage, then the header.
func (mw *MainWindow) pollStatusBar() {
	{
		client := mw.usbClient
		if client == nil {
			return
		}

		keyboardConnected := false
		mouseConnected := false
		rndisConnected := false
		cdromConnected := false
		backupConnected := false
		snapshotConnected := false
		gamepadConnected := false

		deviceInfo, err := client.GetDeviceInfo()
		if err == nil {
			for _, device := range deviceInfo.Devices {
				if device.Status == "connected" {
					if controller.IsKeyboardDeviceType(device.Type) {
						keyboardConnected = true
					}
					if controller.IsMouseDeviceType(device.Type) {
						mouseConnected = true
					}
					if controller.IsRNDISDeviceType(device.Type) {
						rndisConnected = true
					}
					if controller.IsGamepadDeviceType(device.Type) {
						gamepadConnected = true
					}
					if controller.IsStorageDeviceType(device.Type, device.Name) {
						cdromConnected = true
						logrus.Infof("📌 [STATUS] storage match device=%q type=%q name=%q", device.Device, device.Type, device.Name)
					}
					if controller.IsBackupDeviceType(device.Type, device.Name, device.ProductName) {
						backupConnected = true
						logrus.Infof("📌 [STATUS] backup match device=%q type=%q name=%q", device.Device, device.Type, device.Name)
					}
					if controller.IsSnapshotDeviceType(device.Type, device.Name, device.ProductName) {
						snapshotConnected = true
						logrus.Infof("📌 [STATUS] snapshot match device=%q type=%q name=%q", device.Device, device.Type, device.Name)
					}
				}
			}
		}

		if err == nil && controller.IsSoftwareAgentOS(deviceInfo.AgentOS) {
			if cdromConnected || backupConnected || snapshotConnected {
				logrus.Infof("📌 [STATUS] hiding disk/backup/snapshot icons on software agent (agentOS=%q)", deviceInfo.AgentOS)
			}
			cdromConnected = false
			backupConnected = false
			snapshotConnected = false
		}

		if mw.backupWidget != nil && !snapshotConnected && (err != nil || !controller.IsSoftwareAgentOS(deviceInfo.AgentOS)) {
			snapshotsResp, err := client.GetSnapshots()
			if err == nil {
				for _, snapshot := range snapshotsResp.Snapshots {
					if snapshot.Connected {
						snapshotConnected = true
						break
					}
				}
			}
		}

		videoStreaming := mw.videoWidget != nil && mw.videoWidget.IsStreaming()
		audioStreaming := false
		if info, err := client.GetAudioInfo(); err == nil && info != nil {
			audioStreaming = info.Streaming
		}
		micActive := mw.diskWidget != nil && mw.diskWidget.IsMicUplinkActive()

		if debugForceAllStatusIndicators {
			keyboardConnected = true
			mouseConnected = true
			rndisConnected = true
			cdromConnected = true
			backupConnected = true
			snapshotConnected = true
			gamepadConnected = true
			audioStreaming = true
			micActive = true
		}

		mw.updateStatusBarUI(keyboardConnected, mouseConnected, rndisConnected, cdromConnected, backupConnected, snapshotConnected, videoStreaming, gamepadConnected, audioStreaming, micActive)

		if scriptStatuses, err := client.GetScriptStatus(); err == nil {
			var runningPath, runningName string
			for _, st := range scriptStatuses {
				if st.Running {
					runningPath = st.Path
					runningName = filepath.Base(st.Path)
					break
				}
			}
			if debugForceAllStatusIndicators && runningPath == "" {
				runningPath = "debug.sh"
				runningName = "debug.sh"
			}
			fyne.Do(func() {
				if runningPath == mw.runningScriptPath && runningName == mw.runningScriptName &&
					(mw.scriptIcon == nil || mw.scriptIcon.Visible() == (runningPath != "")) {
					return
				}
				mw.runningScriptPath = runningPath
				mw.runningScriptName = runningName
				if mw.scriptIcon != nil {
					if runningPath != "" {
						mw.scriptIcon.Show()
					} else {
						mw.scriptIcon.Hide()
					}
					mw.scriptIcon.Refresh()
					mw.syncStatusBarDividers()
				}
			})
		}

		// Fetch detailed storage status
		storageStatus, err := client.GetStorageStatus()
		if err == nil {
			fyne.Do(func() {
				mw.storageStatus = storageStatus
				// Update the header progress bar with whichever storage
				// actually represents "the SD card" right now -- normally
				// the literal /mnt/sdcard figures, but when booted from the
				// SD slot itself (no separate card slot free), that's the
				// /mnt/emmc figures instead (this same card's own storage,
				// see StorageDisplayInfo's doc comment). Previously this
				// only ever checked SDCard.Total, so the header bar simply
				// never appeared at all while running from SD.
				display, ok := storageStatus.StorageDisplayInfo()
				if debugForceAllStatusIndicators && !ok {
					display = models.StorageInfo{Total: 32 << 30, Used: 20 << 30, Free: 12 << 30, Percent: 62.5}
				}
				if display.Total > 0 {
					mw.currentStorageTotal = display.Total
					mw.currentStorageAvailable = display.Free

					used := display.Used
					usedPct := display.Percent / 100 // view.ProgressBar expects 0..1

					sizeText := models.FormatStorageSizeOnly(used, display.Total)
					if chip := fmt.Sprintf("%.3f|%s", usedPct, sizeText); chip != mw.lastStorageChip {
						mw.lastStorageChip = chip
						mw.applyStorageChip(assets.SDCardIcon, usedPct, sizeText)
						mw.refreshMainHeaderLayout()
					}
				}
			})
		}
	}
}

func (mw *MainWindow) updateStatusBarUI(keyboardConnected, mouseConnected, rndisConnected, cdromConnected, backupConnected, snapshotConnected, videoStreaming, gamepadConnected, audioStreaming, micActive bool) {
	fyne.Do(func() {
		// %p: a rebuilt window (language change, reload) has new widgets.
		key := fmt.Sprint(keyboardConnected, mouseConnected, rndisConnected, cdromConnected, backupConnected, snapshotConnected,
			videoStreaming, gamepadConnected, audioStreaming, micActive, useMobileControl(), mw.connectedProtocol, fmt.Sprintf("%p", mw.statusPanel))
		if key == mw.lastStatusBarKey {
			return
		}
		mw.lastStatusBarKey = key
		if mw.keyboardIcon != nil {
			if useMobileControl() {
				mw.keyboardIcon.Hide()
			} else {
				mw.keyboardIcon.SetIcon(assets.KeyboardIcon)
				mw.keyboardIcon.Show()
			}
			mw.keyboardIcon.Refresh()
		}
		if mw.mouseIcon != nil {
			if useMobileControl() {
				mw.mouseIcon.Hide()
			} else {
				mw.mouseIcon.SetIcon(assets.MouseIcon)
				mw.mouseIcon.Show()
			}
			mw.mouseIcon.Refresh()
		}
		for _, icon := range []*headerStatusBadgeButton{mw.inputModeIcon, mw.clipboardIcon, mw.keepAwakeIcon} {
			if icon == nil {
				continue
			}
			if useMobileControl() {
				icon.Hide()
			} else {
				icon.Show()
			}
			icon.Refresh()
		}
		if mw.videoIcon != nil {
			if videoStreaming {
				mw.videoIcon.SetIcon(assets.CameraIconStatusBar)
				mw.videoIcon.Show()
			} else {
				mw.videoIcon.SetIcon(assets.CameraIcon)
				mw.videoIcon.Hide()
			}
			mw.videoIcon.Refresh()
		}
		if mw.footerVideoSettingsIcon != nil {
			if videoStreaming && !useMobileControl() {
				mw.footerVideoSettingsIcon.Show()
			} else {
				mw.footerVideoSettingsIcon.Hide()
			}
			mw.footerVideoSettingsIcon.Refresh()
		}
		if mw.videoStatusGroup != nil {
			if videoStreaming {
				mw.videoStatusGroup.Show()
			} else {
				mw.videoStatusGroup.Hide()
			}
		}
		if videoStreaming {
			if !mw.videoMonitorChipLoaded {
				mw.videoMonitorChipLoaded = true
				mw.scheduleVideoMonitorChipRefresh()
			}
		} else {
			mw.videoMonitorChipLoaded = false
			if mw.videoMonitorBtn != nil {
				mw.videoMonitorBtn.Hide()
			}
			if mw.videoMonitorDot != nil {
				mw.videoMonitorDot.Hide()
			}
			if mw.videoMonitorText != nil {
				mw.videoMonitorText.Hide()
			}
			if mw.videoMonitorLabelBtn != nil {
				mw.videoMonitorLabelBtn.Hide()
			}
			if mw.mobileMonitorBtn != nil {
				mw.mobileMonitorBtn.Hide()
			}
		}
		if mw.fullscreenIcon != nil {
			if videoStreaming && !useMobileControl() {
				mw.fullscreenIcon.Show()
			} else {
				mw.fullscreenIcon.Hide()
			}
			mw.fullscreenIcon.Refresh()
			if mw.fullscreenKeysBtn != nil {
				if mw.fullscreenIcon.Visible() {
					mw.fullscreenKeysBtn.Show()
				} else {
					mw.fullscreenKeysBtn.Hide()
				}
			}
		}
		if mw.mobileVideoSettingsBtn != nil {
			if videoStreaming {
				mw.mobileVideoSettingsBtn.Show()
			} else {
				mw.mobileVideoSettingsBtn.Hide()
			}
			mw.mobileVideoSettingsBtn.Refresh()
		}
		if mw.mobileClipboardBtn != nil {
			if videoStreaming {
				mw.mobileClipboardBtn.Show()
			} else {
				mw.mobileClipboardBtn.Hide()
			}
			mw.mobileClipboardBtn.Refresh()
		}
		if mw.mobileInputModeBtn != nil {
			if videoStreaming {
				mw.mobileInputModeBtn.Show()
			} else {
				mw.mobileInputModeBtn.Hide()
			}
			mw.mobileInputModeBtn.Refresh()
		}
		if mw.mobileFullscreenBtn != nil {
			if videoStreaming {
				mw.mobileFullscreenBtn.Show()
			} else {
				mw.mobileFullscreenBtn.Hide()
			}
			mw.mobileFullscreenBtn.Refresh()
		}
		if mw.mobileNetGraphBtn != nil {
			if videoStreaming {
				mw.mobileNetGraphBtn.Show()
			} else {
				mw.mobileNetGraphBtn.Hide()
			}
			mw.mobileNetGraphBtn.Refresh()
		}
		if mw.mobileNetGraphSettingsBtn != nil {
			if videoStreaming {
				mw.mobileNetGraphSettingsBtn.Show()
			} else {
				mw.mobileNetGraphSettingsBtn.Hide()
			}
			mw.mobileNetGraphSettingsBtn.Refresh()
		}
		if mw.mobileFooterGraphDivider != nil {
			if videoStreaming && mw.mobileNetGraphBtn != nil {
				mw.mobileFooterGraphDivider.Show()
			} else {
				mw.mobileFooterGraphDivider.Hide()
			}
		}
		if mw.controlFooterGraphDivider != nil {
			if videoStreaming && !useMobileControl() {
				mw.controlFooterGraphDivider.Show()
			} else {
				mw.controlFooterGraphDivider.Hide()
			}
		}
		if mw.audioIcon != nil {
			if audioStreaming && !useMobileControl() {
				mw.audioIcon.SetIcon(assets.AudioIcon)
				mw.audioIcon.Show()
			} else {
				mw.audioIcon.SetIcon(assets.AudioIcon)
				mw.audioIcon.Hide()
			}
			mw.audioIcon.Refresh()
		}
		if mw.cdromIcon != nil {
			if cdromConnected {
				mw.cdromIcon.Show()
			} else {
				mw.cdromIcon.Hide()
			}
			mw.cdromIcon.Refresh()
		}
		if mw.rndisIcon != nil {
			if rndisConnected {
				if useMobileControl() {
					mw.rndisIcon.SetIcon(assets.NetworkIconStatusBar)
				} else {
					mw.rndisIcon.SetIcon(assets.NetworkIcon)
				}
				mw.rndisIcon.Show()
			} else {
				mw.rndisIcon.SetIcon(assets.NetworkIcon)
				mw.rndisIcon.Hide()
			}
			mw.rndisIcon.Refresh()
		}
		if mw.gamepadIcon != nil {
			if gamepadConnected {
				mw.gamepadIcon.Show()
			} else {
				mw.gamepadIcon.Hide()
			}
			mw.gamepadIcon.Refresh()
		}
		if mw.backupIcon != nil {
			if backupConnected {
				mw.backupIcon.Show()
			} else {
				mw.backupIcon.Hide()
			}
			mw.backupIcon.Refresh()
		}
		if mw.snapshotIcon != nil {
			if snapshotConnected {
				mw.snapshotIcon.Show()
			} else {
				mw.snapshotIcon.Hide()
			}
			mw.snapshotIcon.Refresh()
		}
		if mw.micIcon != nil {
			if micActive {
				mw.micIcon.Show()
			} else {
				mw.micIcon.Hide()
			}
			mw.micIcon.Refresh()
		}

		mw.syncStatusBarDividers()
		if mw.statusPanel != nil {
			mw.statusPanel.Refresh()
		}
		if mw.controlFooterActions != nil {
			mw.controlFooterActions.Refresh()
		}
		if mw.mainExitBtn != nil {
			mw.mainExitBtn.SetText(connectionProtocolLabel(mw.connectedProtocol))
		}
		mw.refreshMainHeaderLayout()
	})
}

func (mw *MainWindow) refreshMainHeaderLayout() {
	if mw == nil || mw.window == nil {
		return
	}
	if mw.sdStorageProgress != nil {
		mw.sdStorageProgress.Refresh()
	}
	if mw.mobileSnapshotStorage != nil {
		mw.mobileSnapshotStorage.Refresh()
	}
	if mw.statusPanel != nil {
		mw.statusPanel.Refresh()
	}
	if mw.mainContent != nil {
		mw.mainContent.Refresh()
	}
	if view.PopupActive() {
		return
	}
	if content := mw.window.Content(); content != nil {
		mw.window.Canvas().Refresh(content)
	}
}

// videoResolutionLabel formats the status-indicator strip's "1280 x 720"
// text from the configured capture width/height -- no "Hz"/fps in this
// label, that's what the group's own fps text right before it is for.
func videoResolutionLabel(width, height int) string {
	if width <= 0 || height <= 0 {
		return ""
	}
	return fmt.Sprintf("%d x %d", width, height)
}

// updateVideoIconLabel refreshes the status-indicator strip's fps/resolution
// text next to the video icon (see buildStatusIndicatorBar) -- no more
// floating corner badges on the icon itself. Driven from the same 1Hz
// callback (videoWidget.SetOnFPSChanged, see updateStats) that used to feed
// the old badge text.
func (mw *MainWindow) updateVideoIconLabel() {
	if mw.videoIcon == nil {
		return
	}

	fpsLabel := "FPS"
	if mw.currentVideoFPS > 0 {
		fpsLabel = fmt.Sprintf("%.0f FPS", math.Round(mw.currentVideoFPS))
	}

	// currentVideoWidth/Height (from VideoWidget.SetOnResolutionChanged) win
	// once a real resolution change has actually happened; mw.config's own
	// VideoWidth/Height is only ever the saved/default value from startup
	// and never updates afterward, which is what made this label stick at
	// its initial value (usually the 1280x720 default) forever.
	resWidth, resHeight := mw.currentVideoWidth, mw.currentVideoHeight
	if resWidth <= 0 || resHeight <= 0 {
		if mw.config != nil {
			resWidth, resHeight = mw.config.VideoWidth, mw.config.VideoHeight
		}
	}
	resLabel := videoResolutionLabel(resWidth, resHeight)

	// fps sits in newFixedWidthFPSText ("888 FPS"), so swapping "FPS" for
	// "60 FPS" does not relayout the header -- only the text inside the
	// reserved box. Skip SetBadgeText and any parent Refresh: those were
	// the 1Hz hitch on Metal/Vulkan; skipping the whole function left the
	// label stuck at "FPS" for the entire stream.
	fyne.Do(func() {
		if mw.videoFPSText != nil && mw.videoFPSText.Text != fpsLabel {
			mw.videoFPSText.Text = fpsLabel
			mw.videoFPSText.Refresh()
		}
		if mw.videoResolutionText != nil && mw.videoResolutionText.Text != resLabel {
			mw.videoResolutionText.Text = resLabel
			mw.videoResolutionText.Refresh()
		}
	})
}

func (mw *MainWindow) showAudioMenu() {
	if mw.audioIcon == nil {
		return
	}

	audioMuted := mw.isAudioMuted()
	audioLabel := i18n.Current.MuteAudio
	if audioMuted {
		audioLabel = i18n.Current.UnmuteAudio
	}

	items := []view.StyledMenuItem{
		{
			Label:    audioLabel,
			Selected: audioMuted,
			OnTap: func() {
				mw.toggleAudioMuted()
			},
		},
	}

	view.ShowStyledMenuTealAbove(mw.audioIcon, items)
}

func (mw *MainWindow) isAudioMuted() bool {
	if ms, ok := mw.videoClient.(interface{ GetAudioMuted() bool }); ok {
		return ms.GetAudioMuted()
	}
	return false
}

func (mw *MainWindow) toggleAudioMuted() {
	ms, ok := mw.videoClient.(interface {
		SetAudioMuted(bool)
		GetAudioMuted() bool
	})
	if !ok {
		return
	}
	next := !ms.GetAudioMuted()
	ms.SetAudioMuted(next)
	mw.app.Preferences().SetBool("audio_muted", next)
	logrus.Infof("🔊 Audio muted=%v", next)
}

func (mw *MainWindow) controlTabIndex() int {
	return 0
}

// tabsSelectedIndexOrNegOne is a nil-safe SelectedIndex() for logging --
// mw.tabs can be nil before the tab strip is built.
func tabsSelectedIndexOrNegOne(tabs *tabSet) int {
	if tabs == nil {
		return -1
	}
	return tabs.SelectedIndex()
}

func (mw *MainWindow) devicesTabIndex() int {
	return 1
}

func (mw *MainWindow) snapshotsTabIndex() int {
	return 2
}

func (mw *MainWindow) scriptsTabIndex() int {
	return 3
}

func (mw *MainWindow) showMouseModeMenu() {
	mw.showMouseModeMenuAt(mw.mouseIcon)
}

func (mw *MainWindow) showMouseModeMenuAt(anchor fyne.CanvasObject) {
	if anchor == nil || mw.diskWidget == nil {
		return
	}

	currentMode := mw.diskWidget.GetMouseMode()
	showMouse := mw.app.Preferences().BoolWithFallback("show_mouse_cursor", true)
	// Touchpad is mobile/touch-only -- see mouseConfigOptions' own doc
	// comment. Desktop only ever offers Absolute and Capture.
	var items []view.StyledMenuItem
	if view.IsMobile() {
		items = []view.StyledMenuItem{
			{
				Label:    i18n.Current.DeviceTouchPad,
				Selected: currentMode == controller.MouseModeTouchPad,
				OnTap: func() {
					mw.diskWidget.SetMouseMode(controller.MouseModeTouchPad)
				},
			},
			{
				Label:    i18n.Current.DeviceAbsolute,
				Selected: currentMode == controller.MouseModeAbsolute,
				OnTap: func() {
					mw.diskWidget.SetMouseMode(controller.MouseModeAbsolute)
				},
			},
			{
				Label:    i18n.Current.DeviceVirtualCursor,
				Selected: currentMode == controller.MouseModeVirtualCursor,
				OnTap: func() {
					mw.diskWidget.SetMouseMode(controller.MouseModeVirtualCursor)
				},
			},
			{
				Label:    i18n.Current.DeviceGyroMouse,
				Selected: currentMode == controller.MouseModeGyroMouse,
				OnTap: func() {
					mw.diskWidget.SetMouseMode(controller.MouseModeGyroMouse)
				},
			},
		}
	} else {
		items = []view.StyledMenuItem{
			{
				Label:    i18n.Current.DeviceAbsolute,
				Selected: currentMode == controller.MouseModeAbsolute,
				OnTap: func() {
					mw.diskWidget.SetMouseMode(controller.MouseModeAbsolute)
				},
			},
			{
				Label:    i18n.Current.DeviceCapture,
				Selected: currentMode == controller.MouseModeCapture,
				OnTap: func() {
					mw.diskWidget.SetMouseMode(controller.MouseModeCapture)
				},
			},
		}
	}
	items = append(items, view.StyledMenuItem{
		Label:    i18n.Current.ShowMouseCursor,
		Selected: showMouse,
		OnTap:    mw.toggleShowMouse,
	})
	if view.IsMobile() {
		view.ShowMobileStyledMenuAbove(anchor, items)
		return
	}
	view.ShowStyledMenuTealAbove(anchor, items)
}

// clipboardAutoSyncPref is the stored automatic two-way clipboard sync
// toggle; off is manual mode (Send/Get from the clipboard menu).
const clipboardAutoSyncPref = "clipboard_sync_enabled"

// keyboardInputModePref stores controller.KeyboardInputModeText/Keys.
const keyboardInputModePref = "keyboard_input_mode"

// remoteKeyboardLayoutPref stores a hardware KVM target's layout: a KLID
// from input.RemoteLayouts, or input.RemoteLayoutAuto (the default).
const remoteKeyboardLayoutPref = "remote_keyboard_layout"

func (mw *MainWindow) clipboardAutoSyncMenuItem(label string) view.StyledMenuItem {
	return view.StyledMenuItem{
		Label:    label,
		Selected: mw.app.Preferences().BoolWithFallback(clipboardAutoSyncPref, true),
		OnTap: func() {
			next := !mw.app.Preferences().BoolWithFallback(clipboardAutoSyncPref, true)
			mw.app.Preferences().SetBool(clipboardAutoSyncPref, next)
			if mw.clipboardSync != nil {
				mw.clipboardSync.SetEnabled(next)
			}
		},
	}
}

// showClipboardMenu is the Radmin-style clipboard menu: send the local
// clipboard to the host, get the host clipboard, and the automatic two-way
// sync toggle. Send/Get work whether or not auto sync is on.
func (mw *MainWindow) showClipboardMenu() {
	anchor := fyne.CanvasObject(mw.clipboardIcon)
	if useMobileControl() && mw.mobileClipboardToggle != nil {
		anchor = mw.mobileClipboardToggle
	}
	if anchor == nil {
		return
	}
	// report shows a failed manual transfer; called off the UI goroutine.
	report := func(err error) {
		if err == nil {
			return
		}
		logrus.Warnf("[clipboard-sync] manual transfer failed: %v", err)
		msg := err.Error()
		switch {
		case errors.Is(err, api.ErrClipboardNotConnected):
			msg = i18n.Current.ClipboardNotConnected
		case errors.Is(err, api.ErrClipboardEmpty):
			msg = i18n.Current.ClipboardEmpty
		}
		fyne.Do(func() {
			view.ShowInfoDialog(i18n.Current.ClipboardSyncEnabled, msg, mw.window)
		})
	}
	run := func(op func() error) {
		cs := mw.clipboardSync
		if cs == nil {
			view.ShowInfoDialog(i18n.Current.ClipboardSyncEnabled, i18n.Current.ClipboardNotConnected, mw.window)
			return
		}
		go func() { report(op()) }()
	}
	// typeText is Send without a clipboard agent: the text is typed into
	// the host as keystrokes over the Moonlight session.
	typeText := func() {
		vw := mw.videoWidget
		if vw == nil {
			view.ShowInfoDialog(i18n.Current.ClipboardSyncEnabled, i18n.Current.ClipboardNotConnected, mw.window)
			return
		}
		vw.TypeClipboardText(func(typed int) {
			if typed > 0 {
				return
			}
			msg := i18n.Current.ClipboardEmpty
			if !vw.IsStreaming() {
				msg = i18n.Current.ClipboardNotConnected
			}
			fyne.Do(func() {
				view.ShowInfoDialog(i18n.Current.ClipboardSyncEnabled, msg, mw.window)
			})
		})
	}
	var items []view.StyledMenuItem
	if mw.videoWidget != nil && mw.videoWidget.IsHardwareKVM() {
		// USBridge KVM has no clipboard agent: only text can go to the
		// target, typed through the emulated keyboard.
		items = []view.StyledMenuItem{{Label: i18n.Current.ClipboardSend, OnTap: typeText}}
	} else {
		items = []view.StyledMenuItem{
			{
				Label: i18n.Current.ClipboardSend,
				OnTap: func() {
					cs := mw.clipboardSync
					if cs == nil {
						typeText()
						return
					}
					go func() {
						err := cs.PushNow()
						if errors.Is(err, api.ErrClipboardNotConnected) {
							// No agent clipboard (plain Sunshine host, agent
							// still connecting): type the text instead.
							fyne.Do(typeText)
							return
						}
						report(err)
					}()
				},
			},
			{
				Label: i18n.Current.ClipboardReceive,
				OnTap: func() {
					run(func() error { return mw.clipboardSync.PullNow() })
				},
			},
			mw.clipboardAutoSyncMenuItem(i18n.Current.ClipboardAutoSync),
		}
	}
	if useMobileControl() {
		view.ShowMobileStyledMenuAbove(anchor, items)
		return
	}
	view.ShowStyledMenuTealAbove(anchor, items)
}

// showKeyboardInputModeMenu picks how the physical keyboard reaches the
// host: raw keys (host layout decides) or characters (local layout decides).
func (mw *MainWindow) showKeyboardInputModeMenu() {
	anchor := mw.inputModeAnchor()
	if anchor == nil || mw.videoWidget == nil {
		return
	}
	current := mw.videoWidget.GetKeyboardInputMode()
	set := func(mode string) {
		mw.app.Preferences().SetString(keyboardInputModePref, mode)
		if mw.videoWidget != nil {
			mw.videoWidget.SetKeyboardInputMode(mode)
		}
	}
	items := []view.StyledMenuItem{
		{
			Label:    i18n.Current.KeyboardInputKeys,
			Selected: current == controller.KeyboardInputModeKeys,
			OnTap:    func() { set(controller.KeyboardInputModeKeys) },
		},
		{
			Label:    i18n.Current.KeyboardInputText,
			Selected: current == controller.KeyboardInputModeText,
			OnTap:    func() { set(controller.KeyboardInputModeText) },
		},
	}
	if !mw.videoWidget.IsHardwareKVM() {
		// Pasted by the agent's USB broker: a KVM target has no clipboard.
		items = append(items, view.StyledMenuItem{
			Label:    i18n.Current.KeyboardInputClipboard,
			Selected: current == controller.KeyboardInputModeClipboard,
			OnTap:    func() { set(controller.KeyboardInputModeClipboard) },
		})
	}
	if mw.videoWidget.TypesAsUSBKeyboard() {
		// Characters are typed by pressing keys on the target, so they
		// depend on its layout (paste uses it in both modes).
		items = append(items, view.StyledMenuItem{
			Label: fmt.Sprintf(i18n.Current.RemoteKeyboardLayout, mw.remoteKeyboardLayoutName(mw.videoWidget.RemoteKeyboardLayout())),
			OnTap: mw.showRemoteKeyboardLayoutMenu,
		})
	}
	showInputModeMenu(anchor, items)
}

// inputModeAnchor is the input mode icon of this client's Control footer.
func (mw *MainWindow) inputModeAnchor() fyne.CanvasObject {
	if useMobileControl() {
		if mw.mobileInputModeToggle == nil {
			return nil
		}
		return mw.mobileInputModeToggle
	}
	if mw.inputModeIcon == nil {
		return nil
	}
	return mw.inputModeIcon
}

func showInputModeMenu(anchor fyne.CanvasObject, items []view.StyledMenuItem) {
	if useMobileControl() {
		view.ShowMobileStyledMenuAbove(anchor, items)
		return
	}
	view.ShowStyledMenuTealAbove(anchor, items)
}

func (mw *MainWindow) remoteKeyboardLayoutName(setting string) string {
	if name := input.RemoteLayoutName(setting); name != "" {
		return name
	}
	auto := i18n.Current.RemoteKeyboardLayoutAuto
	if name := input.RemoteLayoutName(input.ResolveRemoteLayout(input.RemoteLayoutAuto)); name != "" {
		auto += " (" + name + ")"
	}
	return auto
}

// showRemoteKeyboardLayoutMenu picks the hardware KVM target's layout.
func (mw *MainWindow) showRemoteKeyboardLayoutMenu() {
	anchor := mw.inputModeAnchor()
	if anchor == nil || mw.videoWidget == nil {
		return
	}
	current := mw.videoWidget.RemoteKeyboardLayout()
	set := func(setting string) {
		mw.app.Preferences().SetString(remoteKeyboardLayoutPref, setting)
		if mw.videoWidget != nil {
			mw.videoWidget.SetRemoteKeyboardLayout(setting)
		}
	}
	items := []view.StyledMenuItem{{
		Label:    mw.remoteKeyboardLayoutName(input.RemoteLayoutAuto),
		Selected: current == input.RemoteLayoutAuto,
		OnTap:    func() { set(input.RemoteLayoutAuto) },
	}}
	for _, l := range input.RemoteLayouts() {
		id := l.ID
		items = append(items, view.StyledMenuItem{
			Label:    l.Name,
			Selected: current == id,
			OnTap:    func() { set(id) },
		})
	}
	showInputModeMenu(anchor, items)
}

func (mw *MainWindow) showRNDISModeMenu() {
	if mw.rndisIcon == nil || mw.diskWidget == nil {
		return
	}

	currentMode := mw.diskWidget.GetRNDISMode()
	var items []view.StyledMenuItem
	if mw.diskWidget.HasSetupNetworkMode() {
		items = append(items, view.StyledMenuItem{
			Label:    "usbsetup",
			Selected: currentMode == "usbsetup",
			OnTap: func() {
				mw.diskWidget.SetRNDISMode("usbsetup")
			},
		})
	}
	items = append(items, []view.StyledMenuItem{
		{
			Label:    "auto",
			Selected: currentMode == "auto",
			OnTap: func() {
				mw.diskWidget.SetRNDISMode("auto")
			},
		},
		{
			Label:    "wifirouter",
			Selected: currentMode == "wifirouter",
			OnTap: func() {
				mw.diskWidget.SetRNDISMode("wifirouter")
			},
		},
		{
			Label:    "etherouter",
			Selected: currentMode == "etherouter",
			OnTap: func() {
				mw.diskWidget.SetRNDISMode("etherouter")
			},
		},
		{
			Label:    "etherbridge",
			Selected: currentMode == "etherbridge",
			OnTap: func() {
				mw.diskWidget.SetRNDISMode("etherbridge")
			},
		},
	}...)

	view.ShowStyledMenuTealAbove(mw.rndisIcon, items)
}

func (mw *MainWindow) showScriptRunningMenu() {
	if mw.scriptIcon == nil || mw.runningScriptPath == "" {
		return
	}

	scriptPath := mw.runningScriptPath
	scriptName := mw.runningScriptName

	items := []view.StyledMenuItem{
		{
			Label: "Stop Script",
			OnTap: func() {
				if mw.usbClient != nil {
					go func() {
						if err := mw.usbClient.StopScript(scriptPath); err != nil {
							view.ShowErrorDialog(err, mw.window)
						}
					}()
				}
			},
		},
		{
			Label: "Log",
			OnTap: func() {
				controller.ShowScriptLogDialog(mw.window, mw.usbClient, scriptPath, scriptName)
			},
		},
	}

	view.ShowStyledMenuAbove(mw.scriptIcon, items)
}

func protocolButtonState(protocol string) (string, color.Color, color.Color) {
	switch protocol {
	case models.ConnectionProtocolTailscale:
		return "tailscale", design.ColorAccent, design.ColorBackground
	case "direct":
		return "online", design.ColorSurfaceLight, design.ColorTextLight
	case models.ConnectionProtocolAuto:
		return "online", design.ColorSurfaceLight, design.ColorTextLight
	default:
		return "online", design.ColorSurfaceLight, design.ColorTextLight
	}
}
