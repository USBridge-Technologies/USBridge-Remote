package view

import (
	"fmt"
	"image/color"

	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/widget"
)

const updatesDialogPanelWidth = float32(380)

// ReleaseVersionOption is one published release shown in the expandable
// "Older versions" rollback list.
type ReleaseVersionOption struct {
	Version    string
	Tag        string
	Prerelease bool
}

// UpdatesBackend is what the Updates dialog drives. It is wired once at
// startup (cmd/main.go) so this package doesn't import internal/update. A
// nil Updates hides the dialog's entry point (self-update compiled out).
type UpdatesBackend struct {
	// TestChannel reports whether the pre-release channel is selected.
	TestChannel func() bool
	// SetTestChannel persists the channel choice.
	SetTestChannel func(test bool)
	// Check blocks on the network. newVersion == "" means up to date.
	Check func() (newVersion string, err error)
	// Install downloads and applies the version Check last returned.
	Install func()
	// ListReleases fetches recent published releases for the active channel.
	ListReleases func() ([]ReleaseVersionOption, error)
	// InstallTag downloads, verifies, and installs a specific release tag.
	InstallTag func(tag, version string)
}

// Updates is the backend behind the footer-version "Updates" entry.
var Updates *UpdatesBackend

// ShowUpdatesDialog lets the user pick Release or Test builds and update
// on demand. It checks as soon as it opens and again on every switch.
func ShowUpdatesDialog(parent fyne.Window) {
	b := Updates
	if parent == nil || b == nil {
		return
	}
	var popup *widget.PopUp
	closeDialog := func() {
		if popup != nil {
			popup.Hide()
		}
	}

	title := NewBrandText(i18n.Current.UpdatesTitle, 13, design.ColorTextLight, true)
	closeBtn := newIconChromeButton(iconChromeButtonSpec{
		NormalFill: color.Transparent,
		HoverFill:  design.ColorSurfaceLight,
		NormalIcon: videoDialogCancelIconSVG,
		HoverIcon:  videoDialogCancelIconSVG,
		IconSize:   fyne.NewSize(18, 18),
		ButtonSize: fyne.NewSize(28, 28),
		OnTapped:   closeDialog,
	})
	headerSepLine := color.NRGBA{R: 0x30, G: 0x34, B: 0x2e, A: 0xff}
	headerSep := canvas.NewRectangle(headerSepLine)
	headerSep.SetMinSize(fyne.NewSize(0, 1))
	headerBlock := container.NewVBox(newVideoDialogTopAccentBar(), NewInset(title, 21, 44, 9, 4), headerSep)

	textW := updatesDialogPanelWidth - 52
	current := newVideoDialogWrapText(textW, 11, false, videoDialogWrapSpan{
		Text:  fmt.Sprintf(i18n.Current.UpdatesCurrent, AppVersion()),
		Color: design.ColorTextLight,
	})
	hint := newVideoDialogWrapText(textW, 10, false, videoDialogWrapSpan{
		Text:  i18n.Current.UpdatesChannelHint,
		Color: videoDialogHintColor,
	})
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
	runCheck = func() {
		generation++
		mine := generation
		setStatus(i18n.Current.UpdatesChecking, nil)
		go func() {
			newVersion, err := b.Check()
			fyne.Do(func() {
				if mine != generation {
					return
				}
				switch {
				case err != nil:
					setStatus(fmt.Sprintf(i18n.Current.UpdatesCheckFailed, err.Error()),
						newVideoDialogCancelButton(i18n.Current.UpdatesCheckAgain, runCheck))
				case newVersion == "":
					setStatus(i18n.Current.UpdatesUpToDate,
						newVideoDialogCancelButton(i18n.Current.UpdatesCheckAgain, runCheck))
				default:
					setStatus(fmt.Sprintf(i18n.Current.UpdatesAvailable, newVersion),
						newVideoDialogApplyButton(i18n.Current.UpdateNowButton, func() {
							closeDialog()
							b.Install()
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
			return i18n.Current.UpdatesOlderVersions + " ▾"
		}
		return i18n.Current.UpdatesOlderVersions + " ▸"
	}
	loadOlder = func() {
		if b.ListReleases == nil {
			return
		}
		olderGen++
		mine := olderGen
		loadingTxt := canvas.NewText(i18n.Current.UpdatesOlderLoading, videoDialogHintColor)
		loadingTxt.TextSize = 10
		olderListHost.Objects = []fyne.CanvasObject{NewInset(loadingTxt, 2, 2, 4, 4)}
		olderListHost.Refresh()
		if popup != nil {
			popup.Refresh()
		}
		go func() {
			releases, err := b.ListReleases()
			fyne.Do(func() {
				if mine != olderGen || !olderExpanded {
					return
				}
				olderLoaded = true
				if err != nil {
					errTxt := newVideoDialogWrapText(textW, 10, false, videoDialogWrapSpan{
						Text:  fmt.Sprintf(i18n.Current.UpdatesCheckFailed, err.Error()),
						Color: design.ColorAlert,
					})
					olderListHost.Objects = []fyne.CanvasObject{errTxt}
					olderListHost.Refresh()
					if popup != nil {
						popup.Refresh()
					}
					return
				}
				if len(releases) == 0 {
					emptyTxt := canvas.NewText(i18n.Current.UpdatesOlderEmpty, videoDialogHintColor)
					emptyTxt.TextSize = 10
					olderListHost.Objects = []fyne.CanvasObject{emptyTxt}
					olderListHost.Refresh()
					if popup != nil {
						popup.Refresh()
					}
					return
				}
				rows := container.NewVBox()
				curVer := AppVersion()
				for _, rel := range releases {
					r := rel
					label := "v" + r.Version
					if r.Prerelease {
						label += " (test)"
					}
					verTxt := canvas.NewText(label, design.ColorTextLight)
					verTxt.TextSize = 11
					var right fyne.CanvasObject
					if r.Version == curVer {
						badge := canvas.NewText(i18n.Current.UpdatesCurrentBadge, design.ColorAccent)
						badge.TextSize = 10
						right = badge
					} else if b.InstallTag != nil {
						installBtn := newVideoDialogCancelButton(i18n.Current.UpdatesInstallVersion, func() {
							closeDialog()
							b.InstallTag(r.Tag, r.Version)
						})
						right = installBtn
					}
					row := container.NewBorder(nil, nil, verTxt, right)
					rows.Add(NewInset(row, 4, 4, 2, 2))
				}
				scroll := container.NewVScroll(rows)
				scroll.SetMinSize(fyne.NewSize(textW, minFloat32(rows.MinSize().Height, 165)))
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
		current, videoDialogVSpace(10),
		NewDialogField(i18n.Current.UpdatesChannelLabel, channelRow), videoDialogVSpace(6), hint, videoDialogVSpace(12),
		status, videoDialogVSpace(8), actionHost,
	}
	if b.ListReleases != nil && b.InstallTag != nil {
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
		sep := canvas.NewRectangle(headerSepLine)
		sep.SetMinSize(fyne.NewSize(0, 1))
		bodyItems = append(bodyItems,
			videoDialogVSpace(10), sep, videoDialogVSpace(6),
			olderToggle, videoDialogVSpace(4), olderListHost,
		)
	}

	body := container.NewVBox(bodyItems...)
	form := container.NewBorder(headerBlock, nil, nil, nil, NewInset(body, 18, 18, 14, 12))
	bg := canvas.NewRectangle(design.ColorGray900)
	bg.CornerRadius = design.RadiusMD
	border := canvas.NewRectangle(color.Transparent)
	border.CornerRadius = design.RadiusMD
	border.StrokeColor = design.ColorBorder
	border.StrokeWidth = 1
	cornerBtn := container.New(&videoDialogCornerButtonLayout{Top: 12, Right: 12}, closeBtn)
	panel := container.NewStack(bg, NewInsetExact(form, 0, 0, 0, 8), cornerBtn, border)

	popup = ShowOverlayPopup(parent, OverlayPopupSpec{
		Panel:        panel,
		DimColor:     color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x72},
		OnOutsideTap: closeDialog,
		PanelSize: func(canvasSize fyne.Size, panel fyne.CanvasObject) fyne.Size {
			margin := clampFloat32(minFloat32(canvasSize.Width, canvasSize.Height)*0.04, 20, 28)
			maxWidth := canvasSize.Width - margin*2
			maxHeight := canvasSize.Height - margin*2
			if maxWidth <= 0 {
				maxWidth = canvasSize.Width
			}
			if maxHeight <= 0 {
				maxHeight = canvasSize.Height
			}
			panelMin := panel.MinSize()
			w := minFloat32(maxFloat32(panelMin.Width, updatesDialogPanelWidth), maxWidth)
			h := minFloat32(panelMin.Height, maxHeight)
			return fyne.NewSize(w, h)
		},
	})
	runCheck()
}

// newChannelPicker is the Release/Test dropdown (Release by default);
// onChanged runs after a switch has been stored.
func newChannelPicker(b *UpdatesBackend, onChanged func()) *HeaderDropdown {
	stable, test := i18n.Current.UpdatesChannelStable, i18n.Current.UpdatesChannelTest
	selected := stable
	if b.TestChannel() {
		selected = test
	}
	return NewDialogPicker([]string{stable, test}, selected, func(v string) {
		want := v == test
		if b.TestChannel() == want {
			return
		}
		b.SetTestChannel(want)
		if onChanged != nil {
			onChanged()
		}
	})
}
