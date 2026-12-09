package gui

import (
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
	platform.SetDesktopModeHook(func(bool) {
		fyne.Do(func() {
			if mw.isConnected {
				logrus.Info("🖥️ Desktop mode changed during a session: layout follows after it")
				return
			}
			if view.ApplyDesktopMode() {
				logrus.Infof("🖥️ Desktop mode %v: rebuilding the UI", platform.DesktopMode())
				mw.reloadUI()
			}
		})
	})
}
