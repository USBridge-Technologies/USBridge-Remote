package gui

import (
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

// newMobileGameOverlayButton is the Control footer's gamepad button: the
// game controls overlay (on/off, layout, editor, share codes). Nil where
// the platform has no native overlay layer.
func (mw *MainWindow) newMobileGameOverlayButton(btnSize float32) fyne.CanvasObject {
	if !controller.TouchOverlaySupported() {
		return nil
	}
	b := newHeaderStatusBadgeButton(assets.GamepadIcon, func() {
		mw.showGameOverlayMenu()
	})
	b.SetIconSize(fyne.NewSize(16, 16))
	b.SetBadgeText("")
	b.SetHoverStyle(design.ColorAlphaWhite07, btnSize/2)
	b.SetSelectedStyle(design.ColorAlphaWhite12, assets.GamepadIconActive)
	mw.mobileGameOverlayToggle = b
	// Long press on the overlay's own corner button: the same menu, centred
	// (the footer may be off screen in fullscreen).
	controller.OnTouchOverlayMenu = func() { mw.showGameOverlayMenuAt(nil) }
	return container.NewGridWrap(fyne.NewSize(btnSize, btnSize), b)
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
	for _, l := range controller.TouchOverlayLayouts() {
		l := l
		items = append(items, view.StyledMenuItem{
			Label:          l.Name,
			SecondaryLabel: l.Game,
			Selected:       l.ID == active.ID,
			OnTap: func() {
				vw.SelectTouchOverlayLayout(l.ID)
				if !vw.TouchOverlayEnabled() {
					vw.SetTouchOverlayEnabled(true)
				}
				mw.syncGameOverlayToggleLook()
			},
		})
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
	if anchor != nil {
		view.ShowMobileStyledMenuAbove(anchor, items)
		return
	}
	c := mw.window.Canvas()
	cs := c.Size()
	view.ShowMobileStyledMenuCentered(c.Content(), items, cs.Height*0.85)
}
