package gui

import (
	"image/color"

	"usbridge-client/internal/gui/assets"
	"usbridge-client/internal/gui/controller"
	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/touchctl"
	"usbridge-client/internal/gui/view"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/dialog"
)

func (mw *MainWindow) initGameOverlayToggle(iconSize float32, hoverColor color.Color, hoverRadius float32) *headerStatusBadgeButton {
	if !controller.TouchOverlaySupported() {
		return nil
	}
	b := newHeaderStatusBadgeButton(assets.GamepadIcon, func() {
		mw.showGameOverlayMenu()
	})
	b.SetIconSize(fyne.NewSize(iconSize, iconSize))
	b.SetBadgeText("")
	b.SetHoverStyle(hoverColor, hoverRadius)
	b.SetSelectedStyle(design.ColorAlphaWhite12, assets.GamepadIconActive)
	mw.mobileGameOverlayToggle = b
	// Long press on the overlay's own corner button: the same menu, centred
	// (the footer may be off screen in fullscreen).
	controller.OnTouchOverlayMenu = func() { mw.showGameOverlayMenuAt(nil) }
	return b
}

// newMobileGameOverlayButton is the Control footer's gamepad button: the
// game controls overlay (on/off, layout, editor, share codes). Nil where
// the platform has no native overlay layer.
func (mw *MainWindow) newMobileGameOverlayButton(btnSize float32) fyne.CanvasObject {
	b := mw.initGameOverlayToggle(16, design.ColorAlphaWhite07, btnSize/2)
	if b == nil {
		return nil
	}
	return container.NewGridWrap(fyne.NewSize(btnSize, btnSize), b)
}

// newDesktopGameOverlayButton builds the same game-overlay button styled for
// the wide Control footer used by tablets (iPad / Android tablets). Returns nil
// on desktop platforms where TouchOverlaySupported() is false.
func (mw *MainWindow) newDesktopGameOverlayButton() fyne.CanvasObject {
	b := mw.initGameOverlayToggle(statusBarPeripheralIconSize, design.ColorStatusBarIconChip, statusBarIconHoverRadius)
	if b == nil {
		return nil
	}
	return controlFooterIconBox(b)
}

func (mw *MainWindow) syncGameOverlayToggleLook() {
	if mw.mobileGameOverlayToggle == nil {
		return
	}
	mw.mobileGameOverlayToggle.SetSelected(mw.videoWidget != nil && mw.videoWidget.TouchOverlayEnabled())
}

func (mw *MainWindow) showGameOverlayMenu() {
	if mw.mobileGameOverlayToggle != nil {
		mw.showGameOverlayMenuAt(mw.mobileGameOverlayToggle)
	}
}

// showGameOverlayMenuAt opens the menu above anchor, or centred on the
// window when anchor is nil.
func (mw *MainWindow) showGameOverlayMenuAt(anchor fyne.CanvasObject) {
	vw := mw.videoWidget
	if vw == nil {
		return
	}
	s := i18n.Current
	on := vw.TouchOverlayEnabled()
	active := vw.TouchOverlayLayout()
	items := []view.StyledMenuItem{{
		Label:    s.TouchOverlayShow,
		Selected: on,
		OnTap: func() {
			vw.SetTouchOverlayEnabled(!on)
			mw.syncGameOverlayToggleLook()
		},
	}}
	pick := func(id string) {
		vw.SelectTouchOverlayLayout(id)
		if !vw.TouchOverlayEnabled() {
			vw.SetTouchOverlayEnabled(true)
		}
		mw.syncGameOverlayToggleLook()
	}
	variantIcon := func(l touchctl.Layout) fyne.Resource {
		if touchctl.UsesPad(l) {
			return assets.GamepadIcon
		}
		return assets.KeyboardIcon
	}
	// One row per game: presets that differ only by input (keyboard+mouse
	// vs gamepad) open a two-item submenu instead of being listed twice.
	for _, g := range touchctl.GroupLayouts(controller.TouchOverlayLayouts()) {
		g := g
		cur := g.Variants[0]
		selected := false
		for _, v := range g.Variants {
			if v.ID == active.ID {
				cur, selected = v, true
			}
		}
		item := view.StyledMenuItem{Label: g.Name, Icon: variantIcon(cur), Selected: selected}
		if len(g.Variants) == 1 {
			item.OnTap = func() { pick(cur.ID) }
		} else {
			item.SecondaryLabel = "›"
			item.OnTap = func() {
				var sub []view.StyledMenuItem
				for _, v := range g.Variants {
					v := v
					label := s.TouchOverlayKBM
					if touchctl.UsesPad(v) {
						label = s.TouchOverlayPad
					}
					sub = append(sub, view.StyledMenuItem{
						Label: label, Icon: variantIcon(v), Selected: v.ID == active.ID,
						OnTap: func() { pick(v.ID) },
					})
				}
				mw.showStyledMenuAtOrCentered(anchor, sub)
			}
		}
		items = append(items, item)
	}
	items = append(items,
		view.StyledMenuItem{Label: s.TouchOverlayEdit, OnTap: vw.OpenTouchOverlayEditor},
		view.StyledMenuItem{Label: s.TouchOverlayCopyCode, OnTap: func() {
			mw.window.Clipboard().SetContent(touchctl.ShareCode(vw.TouchOverlayLayout()))
			dialog.ShowInformation(s.TouchOverlayTitle, s.TouchOverlayCodeCopied, mw.window)
		}},
		view.StyledMenuItem{Label: s.TouchOverlayImport, OnTap: func() {
			l, err := touchctl.ParseShareCode(mw.window.Clipboard().Content())
			if err != nil {
				dialog.ShowInformation(s.TouchOverlayTitle, s.TouchOverlayImportFailed, mw.window)
				return
			}
			vw.SaveTouchOverlayLayout(l)
			dialog.ShowInformation(s.TouchOverlayTitle, s.TouchOverlayImported+": "+l.Name, mw.window)
		}},
	)
	if !touchctl.IsPreset(active.ID) {
		items = append(items, view.StyledMenuItem{Label: s.TouchOverlayDelete, OnTap: func() {
			vw.DeleteTouchOverlayLayout(active.ID)
		}})
	}
	mw.showStyledMenuAtOrCentered(anchor, items)
}

// showStyledMenuAtOrCentered opens a menu above anchor, or centred on the
// window when anchor is nil (the overlay's corner button, maybe fullscreen).
func (mw *MainWindow) showStyledMenuAtOrCentered(anchor fyne.CanvasObject, items []view.StyledMenuItem) {
	if anchor != nil {
		view.ShowMobileStyledMenuAbove(anchor, items)
		return
	}
	c := mw.window.Canvas()
	view.ShowMobileStyledMenuCentered(c.Content(), items, c.Size().Height*0.85)
}
