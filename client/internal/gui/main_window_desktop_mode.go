package gui

import (
	"time"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"

	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/platform"
)

// followDesktopMode builds the UI for the phone's desktop mode (Samsung
// DeX: desktop layout, see view.ApplyDesktopMode) and rebuilds it when the
// mode changes. Not during a session: the session screen would be torn
// down under the user; the new layout then comes with the next rebuild.
func (mw *MainWindow) followDesktopMode() {
	view.ApplyDesktopMode()
	platform.SetDesktopModeHook(func(bool) { mw.scheduleLayoutModeCheck() })
}

// noteWindowWidthForLayout is called on every resize of the window content:
// a phone or tablet window resized across the desktop-layout width rebuilds
// the UI in the other layout (see view.NoteWindowWidth).
func (mw *MainWindow) noteWindowWidthForLayout(width float32) {
	if view.NoteWindowWidth(width) {
		mw.scheduleLayoutModeCheck()
	}
}

// scheduleLayoutModeCheck rebuilds the UI if the wanted layout (DeX, wide
// window) differs from the built one. Later than the resize that asked for
// it, never from inside a layout pass, and once for a burst of resizes.
func (mw *MainWindow) scheduleLayoutModeCheck() {
	if mw.layoutCheckTimer != nil {
		mw.layoutCheckTimer.Stop()
	}
	mw.layoutCheckTimer = time.AfterFunc(300*time.Millisecond, func() {
		fyne.Do(func() {
			if view.WantsDesktopLayout() == !view.IsMobile() {
				return
			}
			if mw.isConnected {
				logrus.Info("🖥️ Layout change wanted during a session: it follows after it")
				return
			}
			if view.ApplyDesktopMode() {
				logrus.Infof("🖥️ Desktop layout %v (DeX %v): rebuilding the UI", !view.IsMobile(), platform.DesktopMode())
				mw.reloadUI()
			}
		})
	})
}
