package gui

import (
	"context"
	"errors"
	"fmt"
	"image/color"
	"net"
	"net/url"
	"strconv"
	"strings"
	"time"

	"usbridge-client/internal/analytics"
	"usbridge-client/internal/api"
	"usbridge-client/internal/gui/assets"
	"usbridge-client/internal/gui/controller"
	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/models"
	"usbridge-client/internal/service"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

func (mw *MainWindow) handleSelectionFromManager(tailscaleRegister bool) {
	mw.pendingTailscaleRegister = tailscaleRegister
}

// handleConnectionFromDeepLink handles the deep-link connect callback.
func (mw *MainWindow) handleConnectionFromDeepLink(host, masterKey, protocol string, tailscaleRegister bool) {
	mw.handleConnectionFromManager(host, masterKey, protocol, tailscaleRegister)
}

// handleConnectionFromManager handles connection from the manager (arrow on the card).
// masterKey is the API secret (from QR sync).
func (mw *MainWindow) handleConnectionFromManager(host, masterKey, protocol string, tailscaleRegister bool) {
	mw.setGuestSession(nil) // the owner's connection, not a guest's
	setForm := func() {
		mw.hostEntry.SetText(host)
		mw.tokenEntry.SetText(masterKey)
		if protocol != "" {
			mw.protocolSelect.SetSelected(protocol)
		}
	}
	// Silently, via connectionManager -- for the OnUse (Grid/List card)
	// caller, cm.SelectConnection(idx) already just populated these same
	// entries under its own syncingForm guard; setting them again here
	// unguarded fires OnChanged -> HandleFormEdited, which (before this fix)
	// compared against a value the form was never actually populated with
	// and wrongly cleared cm.selectedIndex mid-connect -- see
	// HandleFormEdited's and SetFormTextSilently's doc comments for the
	// full chain (it also desyncs SetConnectionPending's redundant-call
	// activeIndex, which is what made the toast/button flicker).
	if mw.connectionManager != nil {
		mw.connectionManager.SetFormTextSilently(setForm)
	} else {
		setForm()
	}
	mw.pendingTailscaleRegister = tailscaleRegister
	mw.handleConnectionToggle()
}

// handleSaveFromDeepLink saves data from a deep link WITHOUT connecting.
func (mw *MainWindow) handleSaveFromDeepLink(name, internalHost, tailscaleHost, masterKey, protocol, hwID string, tailscaleRegister bool) {
	host := strings.TrimSpace(tailscaleHost)
	if host == "" {
		host = strings.TrimSpace(internalHost)
	}
	logrus.Infof("💾 handleSaveFromDeepLink: name='%s' internal='%s' tailscale='%s' masterKey='%s' protocol='%s' register=%v", name, internalHost, tailscaleHost, maskSensitiveToken(masterKey), protocol, tailscaleRegister)

	fyne.Do(func() {
		mw.hostEntry.SetText(host)
		mw.tokenEntry.SetText(masterKey)
		if protocol != "" {
			mw.protocolSelect.SetSelected(protocol)
		}
	})

	if mw.connectionManager != nil {
		generatedName := mw.connectionManager.SaveConnection(name, internalHost, tailscaleHost, masterKey, protocol, hwID, tailscaleRegister, analytics.SourceLink)
		logrus.Infof("✅ Connection '%s' saved", generatedName)
		fyne.Do(func() {
			logrus.Infof("💾 Saved as: %s", generatedName)
		})
	} else {
		logrus.Warn("⚠️ ConnectionManager is not initialized")
	}
}

func (mw *MainWindow) canAttemptConnection() bool {
	return strings.TrimSpace(mw.hostEntry.Text) != ""
}

func (mw *MainWindow) setConnectionLoading(loading bool) {
	mw.isConnectionLoading = loading
	mw.refreshConnectionControls()
}

// connectingToastBarDuration paces the connecting toast's progress bar --
// deliberately NOT mw.config.APITimeout: that bounds only the first network
// call inside doConnect, while several earlier steps (tsnet's own 25s
// WaitUntilReady waits, sync, Tailscale registration polling) run on their
// own separate timeouts and can make the real wall-clock attempt take
// noticeably longer than APITimeout before anything actually resolves. The
// bar reaching 100% doesn't close the toast (handleConnectingStateChange
// only closes it once the real attempt resolves) -- it just gives a sense
// of pace for a typical attempt without pretending to know the real one.
const connectingToastBarDuration = 15 * time.Second

// handleConnectingStateChange is ConnectionManager's connectingStateSink --
// wired up once in createConnectionAddressBar (main_window_layout.go),
// alongside the header's other cross-package status sinks. Shows/hides the
// bottom "Connecting to X…" toast (view.ShowConnectingToast) in lockstep
// with connectionPending's own start/stop, so it tracks a Connect press
// regardless of which button started it (Grid card, List row, or a saved
// deep link) without any of those call sites needing to know about the
// toast themselves.
func (mw *MainWindow) handleConnectingStateChange(connecting bool, name string) {
	fyne.Do(func() {
		if !connecting && mw.suppressConnectingToastClose {
			// A connect failure just called ShowError on this same toast
			// (see handleConnectFailure) -- leave it open instead of
			// closing it out from under that transform.
			mw.suppressConnectingToastClose = false
			return
		}

		if mw.connectingToast != nil {
			logrus.Infof("🔌 [CONNECT-TOAST] closing (connecting=%v name=%q)", connecting, name)
			mw.connectingToast.Close()
			mw.connectingToast = nil
		}
		if !connecting {
			return
		}

		logrus.Infof("🔌 [CONNECT-TOAST] showing (name=%q)", name)
		message := fmt.Sprintf(i18n.Current.ConnectingToConnection, name)
		mw.connectingToast = view.ShowConnectingToast(message, connectingToastBarDuration, mw.window, mw.abortInFlightConnect)
	})
}

func (mw *MainWindow) clearConnectionPending() {
	mw.isConnectionPending.Store(false)
	mw.isConnectionLoading = false
	mw.pendingTailscaleRegister = false
	if mw.connectionManager != nil {
		mw.connectionManager.SetConnectionPending(false)
	}
}

func (mw *MainWindow) resolveConnectionToken(host, masterKey string) string {
	resolved := strings.TrimSpace(masterKey)
	if resolved != "" {
		return resolved
	}

	if mw.connectionManager != nil {
		resolved = mw.connectionManager.ResolveMasterKey(host, masterKey)
		if resolved != "" {
			logrus.Infof("🔍 [DEBUG] Resolved master key from saved connection for host='%s'", host)
			return resolved
		}
	}

	return ""
}

func (mw *MainWindow) resolveBootstrapHost(host string) string {
	host = strings.TrimSpace(host)
	if host == "" {
		return ""
	}
	if mw.connectionManager != nil {
		if resolved := strings.TrimSpace(mw.connectionManager.ResolveInternalHost(host)); resolved != "" {
			return resolved
		}
	}
	if !strings.HasSuffix(strings.ToLower(host), ".ts.net") {
		return host
	}
	return ""
}

// connectionRecoveryRetryDelays is the backoff schedule
// tryRecoverConnectionAfterLoss waits through after a transport loss before
// giving up and tearing down the connection.
//
// This must comfortably outlast a real Tailscale/tsnet re-establishment
// after a client-side network path change (Wi-Fi<->cellular handoff, AP
// roam, DHCP renewal): observed field logs on Android show the netcheck
// (probing every DERP region) plus WireGuard re-handshake taking 15-30s
// after such a blip. The previous {1,2,5}s schedule (~8s budget) gave up
// while tsnet was still mid-reconnect, surfacing every transient network
// hiccup as a full "connection lost" dialog requiring the user to manually
// reconnect -- see the investigation this schedule was widened for.
var connectionRecoveryRetryDelays = []time.Duration{
	1 * time.Second,
	2 * time.Second,
	4 * time.Second,
	8 * time.Second,
	15 * time.Second,
	20 * time.Second,
}

// shouldAttemptConnectionRecovery is true only for Tailscale paths, where a
// transport blip can be a real tsnet/DERP re-handshake that we should ride
// out. A direct LAN KVM that just lost power will never come back within
// the multi-minute recovery budget, and leaving widgets attached during
// that wait freezes the Fyne loop (HTTP timeouts + Vulkan overlay input).
func (mw *MainWindow) shouldAttemptConnectionRecovery() bool {
	if mw.connectedProtocol == models.ConnectionProtocolTailscale {
		return true
	}
	host := ""
	if mw.hostEntry != nil {
		host = mw.hostEntry.Text
	}
	return isLikelyTailscaleHost(host)
}

func (mw *MainWindow) tryRecoverConnectionAfterLoss(client *api.USBClient, lastErr error) bool {
	if client == nil || client != mw.usbClient || !mw.isConnected {
		return false
	}
	if !mw.shouldAttemptConnectionRecovery() {
		host := ""
		if mw.hostEntry != nil {
			host = mw.hostEntry.Text
		}
		logrus.Infof("⏭️ Skipping automatic connection recovery for non-Tailscale host=%s protocol=%s", host, mw.connectedProtocol)
		return false
	}

	protocol := mw.connectedProtocol
	if protocol == "" {
		protocol = models.ConnectionProtocolAuto
	}

	logrus.Infof("🔄 Attempting automatic connection recovery for host=%s protocol=%s", mw.hostEntry.Text, protocol)

	retryDelays := connectionRecoveryRetryDelays
	for attempt, delay := range retryDelays {
		if !mw.isConnected || client != mw.usbClient || mw.isClosing.Load() {
			return false
		}

		select {
		case <-time.After(delay):
		}

		fyne.Do(func() {
			mw.isConnectionPending.Store(true)
			mw.isConnectionLoading = true
			mw.refreshConnectionControls()
			mw.hostEntry.Disable()
			mw.tokenEntry.Disable()
			mw.protocolSelect.Disable()
		})

		ctx, cancel := context.WithTimeout(context.Background(), time.Duration(mw.config.APITimeout)*time.Second)
		err := mw.doConnectWithProtocol(ctx, mw.hostEntry.Text, protocol, 0)
		cancel()
		if err == nil {
			return true
		}
		logrus.Warnf("⚠️ Recovery attempt %d/%d failed: %v", attempt+1, len(retryDelays), err)
	}

	return false
}

func (mw *MainWindow) handleConnectionLost(err error, client *api.USBClient) {
	if mw.isClosing.Load() {
		mw.connectionLossInProgress.Store(false)
		return
	}
	if client != nil && client != mw.usbClient {
		mw.connectionLossInProgress.Store(false)
		return
	}

	// Detach pollers / overlay / clipboard *before* any recovery wait so the
	// Fyne loop stays responsive even if the host never comes back.
	mw.pauseDeadConnectionIO()

	if mw.tryRecoverConnectionAfterLoss(client, err) {
		logrus.Infof("✅ Connection recovered automatically after transport loss")
		mw.connectionLossInProgress.Store(false)
		return
	}

	logrus.Errorf("❌ Connection lost, tearing down local state: %v", err)
	mw.cleanupDeadConnectionState()

	fyne.Do(func() {
		mw.clearConnectionPending()
		mw.refreshConnectionControls()
		mw.hostEntry.Enable()
		mw.tokenEntry.Enable()
		mw.protocolSelect.Enable()
		mw.updateStatus()
		mw.showConnectionManager()
		view.ShowConnectionErrorDialog(fmt.Errorf(i18n.Current.ConnectionLost, err), mw.window)
	})

	mw.connectionLossInProgress.Store(false)
}

// pauseDeadConnectionIO stops every client that still holds a pointer to the
// dead USBClient. cleanupDeadConnectionState used to only nil mw.usbClient
// and tear down video — disk/backup/pcpanel/scripts/clipboard kept polling
// the powered-off KVM (15s HTTP timeouts) and video reconcile kept retrying
// Moonlight with desiredStreaming=true.
func (mw *MainWindow) pauseDeadConnectionIO() {
	if mw.clipboardSync != nil {
		mw.clipboardSync.Stop()
		mw.clipboardSync = nil
	}

	if mw.videoWidget != nil {
		mw.videoWidget.MarkUserStopped()
		mw.videoWidget.HandleConnectionLost()
	}

	fyne.Do(func() {
		if mw.diskWidget != nil {
			mw.diskWidget.UpdateClient(nil)
		}
		if mw.videoWidget != nil {
			mw.videoWidget.UpdateClient(nil)
		}
		if mw.backupWidget != nil {
			mw.backupWidget.UpdateClient(nil)
		}
		if mw.pcpanelWidget != nil {
			mw.pcpanelWidget.SetClient(nil)
		}
		if mw.scriptsWidget != nil {
			mw.scriptsWidget.SetClient(nil)
		}
	})
}

func (mw *MainWindow) cleanupDeadConnectionState() {
	mw.isConnected = false
	mw.isStreaming = false
	if mw.appState != nil {
		mw.appState.IsConnected = false
		mw.appState.IsStreaming = false
	}

	mw.pauseDeadConnectionIO()
	mw.usbClient = nil
}

func isLikelyTailscaleAuthKey(token string) bool {
	token = strings.ToLower(strings.TrimSpace(token))
	return strings.HasPrefix(token, "tskey-")
}

// needsEmbeddedTailscale: host is on the tailnet and this machine has no
// system Tailscale to route to it, so the embedded tsnet node has to carry
// the connection (and be signed in). With the OS's Tailscale up, a tailnet
// address is dialed like a LAN one.
func needsEmbeddedTailscale(host string) bool {
	return isLikelyTailscaleHost(host) && !service.SystemTailscaleUp()
}

func isLikelyTailscaleHost(host string) bool {
	host, _ = splitAPIHostPort(strings.ToLower(host))
	return host != "" && (strings.HasSuffix(host, ".ts.net") || strings.HasPrefix(host, "100."))
}

func splitBridgeAuthInputs(raw string) (deviceToken, tailscaleAuthKey string) {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return "", ""
	}

	parts := strings.FieldsFunc(raw, func(r rune) bool {
		return r == '|' || r == ',' || r == ';' || r == '\n'
	})
	if len(parts) == 0 {
		return "", ""
	}

	deviceToken = strings.TrimSpace(parts[0])
	if len(parts) > 1 {
		tailscaleAuthKey = strings.TrimSpace(parts[1])
	}
	return deviceToken, tailscaleAuthKey
}

func (mw *MainWindow) resolveBridgeAuthInputs(host, masterKey string) (deviceToken, tailscaleAuthKey string) {
	deviceToken, tailscaleAuthKey = splitBridgeAuthInputs(masterKey)
	if deviceToken == "" {
		deviceToken = mw.resolveConnectionToken(host, "")
	}
	return deviceToken, tailscaleAuthKey
}

func (mw *MainWindow) handleConnectionToggle() {
	if mw.isConnectionPending.Load() {
		logrus.Warn("⚠️ A connect/disconnect operation is already in progress, ignoring repeated press")
		return
	}

	if mw.isConnected {
		// Immediately provide visual feedback
		if mw.mainExitBtn != nil {
			mw.mainExitBtn.ApplySpec(view.HeaderActionButtonSpec{
				Disabled:      true,
				Fill:          design.ColorSurfaceLight,
				Foreground:    design.ColorTextLight,
				Stroke:        color.NRGBA{R: 0xd6, G: 0x6d, B: 0x6d, A: 0xff},
				StrokeWidth:   1.2,
				SpinnerFrames: assets.LoadingGrayFrames,
			})
		}
		mw.isConnectionPending.Store(true)
		mw.refreshConnectionControls()
		mw.enqueueLifecycleOp("disconnect", func() {
			mw.handleDisconnect()
		})
		return
	}

	if !mw.canAttemptConnection() {
		return
	}

	// Register cancel BEFORE the toast appears so an X tap that lands
	// between SetConnectionPending and handleConnect still aborts this
	// attempt instead of racing a newly begun generation.
	userCtx, gen := mw.beginConnectAttempt()
	mw.isConnectionPending.Store(true)
	mw.setConnectionLoading(true)
	mw.hostEntry.Disable()
	mw.tokenEntry.Disable()
	mw.protocolSelect.Disable()

	go mw.handleConnect(userCtx, gen)
}

// errConnectAborted is returned when the user cancelled an in-flight connect
// (the connecting toast's X). Distinct from a timeout / network error so
// handleConnect does not transform the toast into an error.
var errConnectAborted = errors.New("connection attempt canceled")

func (mw *MainWindow) beginConnectAttempt() (context.Context, uint64) {
	ctx, cancel := context.WithCancel(context.Background())
	mw.connectCancelMu.Lock()
	mw.connectCancel = cancel
	mw.connectCtx = ctx
	gen := mw.connectGen.Add(1)
	mw.connectLiveGen.Store(gen)
	mw.connectCancelMu.Unlock()
	return ctx, gen
}

func (mw *MainWindow) abortConnectAttempt() {
	mw.connectCancelMu.Lock()
	mw.connectGen.Add(1)
	cancel := mw.connectCancel
	mw.connectCancelMu.Unlock()
	if cancel != nil {
		cancel()
	}
}

func (mw *MainWindow) connectAttemptLive(gen uint64) bool {
	return gen != 0 && mw.connectGen.Load() == gen
}

func (mw *MainWindow) connectAborted(ctx context.Context, gen uint64) bool {
	if gen == 0 {
		return false
	}
	if !mw.connectAttemptLive(gen) {
		return true
	}
	return ctx != nil && errors.Is(ctx.Err(), context.Canceled)
}

func (mw *MainWindow) finishConnectAttempt(gen uint64) {
	mw.connectCancelMu.Lock()
	defer mw.connectCancelMu.Unlock()
	if mw.connectLiveGen.Load() == gen {
		mw.connectLiveGen.Store(0)
		mw.connectCancel = nil
		mw.connectCtx = nil
	}
}

// abortInFlightConnect is the connecting toast's X. It only cancels the
// attempt's context and invalidates its generation -- teardown runs on the
// connect goroutine (handleConnectCanceled) so a second Connect cannot
// start until USB/Moonlight cleanup has finished.
func (mw *MainWindow) abortInFlightConnect() {
	if !mw.isConnectionPending.Load() {
		return
	}
	logrus.Info("🔌 [CONNECT] aborted by user")
	mw.abortConnectAttempt()
}

func (mw *MainWindow) handleConnectCanceled() {
	logrus.Info("🔌 [CONNECT] attempt canceled — tearing down any partial session")

	if mw.videoWidget != nil {
		mw.videoWidget.MarkUserStopped()
	}

	if mw.tailscalePollCancel != nil {
		mw.tailscalePollCancel()
		mw.tailscalePollCancel = nil
	}

	if mw.clipboardSync != nil {
		mw.clipboardSync.Stop()
		mw.clipboardSync = nil
	}

	// Moonlight /cancel and overlay teardown on this goroutine — not via
	// handleDisconnect, which would SetContent+RefreshList the Connections
	// screen (and rebuild the Devices dashboard) even when we never left it.
	// That work on the Fyne loop is what the Vulkan watchdog reports as a
	// main-loop freeze after a toast-X cancel.
	if mw.videoWidget != nil {
		_ = mw.videoWidget.StopVideoSync()
	}
	if mw.videoClient != nil {
		_ = mw.videoClient.Disconnect()
	}

	client := mw.usbClient
	mw.usbClient = nil
	mw.isConnected = false
	mw.isStreaming = false
	mw.connectedProtocol = ""
	if mw.appState != nil {
		mw.appState.IsConnected = false
		mw.appState.IsStreaming = false
	}
	if client != nil {
		client.Disconnect()
	}

	fyne.Do(func() {
		if mw.videoWidget != nil {
			mw.videoWidget.UpdateClient(nil)
		}
		if mw.pcpanelWidget != nil {
			mw.pcpanelWidget.SetClient(nil)
		}
		if mw.scriptsWidget != nil {
			mw.scriptsWidget.SetClient(nil)
		}
		if mw.onMainContent {
			if mw.diskWidget != nil {
				mw.diskWidget.UpdateClient(nil)
			}
			if mw.backupWidget != nil {
				mw.backupWidget.UpdateClient(nil)
			}
			mw.showConnectionManagerNow()
		}

		mw.clearConnectionPending()
		mw.refreshConnectionControls()
		if mw.hostEntry != nil {
			mw.hostEntry.Enable()
		}
		if mw.tokenEntry != nil {
			mw.tokenEntry.Enable()
		}
		if mw.protocolSelect != nil {
			mw.protocolSelect.Enable()
		}
	})
}

// handleConnect handles connecting
func (mw *MainWindow) handleConnect(userCtx context.Context, gen uint64) {
	logrus.Infof("🔍 [DEBUG] handleConnect() called")
	defer mw.finishConnectAttempt(gen)

	host := mw.hostEntry.Text
	masterKey := mw.tokenEntry.Text

	if host == "" {
		logrus.Warn("Enter a server address")
		mw.clearConnectionPending()
		mw.refreshConnectionControls()
		return
	}

	if mw.connectAborted(userCtx, gen) {
		mw.handleConnectCanceled()
		return
	}

	apiCtx, apiCancel := context.WithTimeout(userCtx, time.Duration(mw.config.APITimeout)*time.Second)
	defer apiCancel()

	err := mw.doConnect(userCtx, apiCtx, host, masterKey, gen)
	if mw.connectAborted(userCtx, gen) || errors.Is(err, errConnectAborted) {
		mw.handleConnectCanceled()
		return
	}
	if err != nil {
		mw.handleConnectFailure("Connection failed", err)
		return
	}
	analytics.ConnectionStarted(mw.connectedProtocol)
}

// testConnectionWithRetry wraps TestConnectionWithContext with retry logic for
// transient "no route to host" errors. On macOS these can occur briefly when
// the system network stack is reconfiguring (e.g. WiFi handoff, DNS change).
func testConnectionWithRetry(ctx context.Context, client *api.USBClient, host string) error {
	const maxAttempts = 4
	const retryDelay = 700 * time.Millisecond
	var lastErr error
	for attempt := 1; attempt <= maxAttempts; attempt++ {
		lastErr = client.TestConnectionWithContext(ctx)
		if lastErr == nil {
			return nil
		}
		if !api.IsConnectionLostError(lastErr) {
			return lastErr
		}
		if attempt < maxAttempts {
			logrus.Warnf("⚠️ [CONNECT] Direct connection to %s failed (attempt %d/%d): %v — retrying in %.0fs",
				host, attempt, maxAttempts, lastErr, retryDelay.Seconds())
			select {
			case <-time.After(retryDelay):
			case <-ctx.Done():
				return ctx.Err()
			}
		}
	}
	return lastErr
}

// getFreeVideoUDPPort finds an available UDP port dynamically
func getFreeVideoUDPPort() int {
	addr, err := net.ResolveUDPAddr("udp", "127.0.0.1:0")
	if err != nil {
		return models.DefaultVideoUDPPort
	}
	l, err := net.ListenUDP("udp", addr)
	if err != nil {
		return models.DefaultVideoUDPPort
	}
	port := l.LocalAddr().(*net.UDPAddr).Port
	l.Close()
	return port
}

// doConnect performs the blocking connection logic (called from a goroutine).
// masterKey — API master secret (from the QR code): used for sync and to sign API requests.
func (mw *MainWindow) doConnect(waitCtx, apiCtx context.Context, host, masterKey string, gen uint64) error {
	mw.lastTailscaleAuthURL = ""
	// The API port follows the connection: take it from this host (or the
	// default) before any request, the sync below included -- otherwise it
	// kept the previous connection's port (an agent's 8081 used on a KVM
	// that listens on 8080: "connection refused").
	mw.useConnectionAPIPort(host)

	selectedProtocol := mw.protocolSelect.Selected

	// The tsnet (userspace Tailscale) WireGuard stack initialization briefly
	// disrupts the OS network routing table on some platforms, causing even LAN
	// connections to fail with EHOSTUNREACH. Wait for tsnet to reach Running
	// state before making any network calls. WaitUntilReady returns immediately
	// when already Running.
	//
	// Only do this when the target actually needs Tailscale (a tailnet-looking
	// host, or the user explicitly picked the "tailscale" protocol) — an
	// unqualified call here would call tsnet's Up() on every direct/LAN connect
	// attempt, including before the user has ever pressed the Tailscale button,
	// which triggers an unauthenticated tsnet login and pops an auth browser
	// window on top of the app.
	if usesTsnetTransport() && mw.tailscaleService != nil &&
		(needsEmbeddedTailscale(host) || selectedProtocol == models.ConnectionProtocolTailscale) {
		// Deliberately not derived from apiCtx (which is bounded by the short
		// APITimeout meant for the actual API calls below): tsnet coming up
		// cold — especially first-ever interactive login — can take well
		// longer than that. Carving this wait out of ctx's budget left
		// little or nothing for the connect attempt that follows, so the
		// first press after enabling Tailscale would fail with a
		// "context deadline exceeded"-style error even though tsnet itself
		// was still fine — a second press then worked because tsnet was
		// already Running by then.
		//
		// Parent is waitCtx (user-cancelable, no API timeout) so the
		// connecting toast's X still unblocks this wait.
		// Signed out (a guest opening an invitation, a fresh install): sign in
		// automatically instead of failing with "use Google login first".
		if g := mw.guestSession; g != nil && g.Network != "tailscale" {
			// A guest's node registers with the one-use key from the ticket: no
			// browser sign-in.
			if g.Tailnet == nil {
				return fmt.Errorf("the computer's guest network is not set up yet — ask the owner to send the invitation again")
			}
		} else if err := mw.ensureTailscaleSignedIn(waitCtx, gen); err != nil {
			if mw.connectAborted(waitCtx, gen) {
				return errConnectAborted
			}
			return err
		}
		waitReadyCtx, waitCancel := context.WithTimeout(waitCtx, 25*time.Second)
		waitErr := mw.tailscaleService.WaitUntilReady(waitReadyCtx)
		waitCancel()
		if mw.connectAborted(waitCtx, gen) {
			return errConnectAborted
		}
		if waitErr != nil {
			// Nothing below can work without the tailnet: stop here instead of
			// racing it.
			logrus.Warnf("⚠️ [CONNECT] tsnet not ready: %v", waitErr)
			return fmt.Errorf("Tailscale did not come online in time — try again: %w", waitErr)
		}
		mw.waitForTailnetPeer(waitCtx, host)
		if mw.guestSession != nil {
			if err := mw.waitForSharedNode(waitCtx, gen, host); err != nil {
				return err
			}
		}
		// The API budget starts now: signing in and coming up can use most of
		// the one created before doConnect, leaving the first request (healthz)
		// a second or so -- a connect right after the sign-in then failed with
		// "context deadline exceeded".
		var apiCancel context.CancelFunc
		apiCtx, apiCancel = context.WithTimeout(waitCtx, time.Duration(mw.config.APITimeout)*time.Second)
		defer apiCancel()
	}

	if mw.videoWidget != nil {
		_ = mw.videoWidget.StopVideoSync()
	}
	if mw.videoClient != nil {
		_ = mw.videoClient.Disconnect()
	}
	if mw.connectAborted(waitCtx, gen) {
		return errConnectAborted
	}

	mw.config.VideoUDPPort = getFreeVideoUDPPort()
	if mw.videoClient != nil {
		mw.videoClient.UpdateVideoPort(mw.config.VideoUDPPort)
		mw.videoClient.UpdateVideoUDPPort(mw.config.VideoUDPPort)
	}

	protocol := mw.protocolSelect.Selected
	if protocol == "" {
		protocol = models.ConnectionProtocolAuto
	}

	mw.setGameStreamOnly(mw.guestSession == nil && strings.TrimSpace(masterKey) == "")

	if strings.TrimSpace(masterKey) != "" {
		// Master key — perform QR sync.
		key := strings.TrimSpace(masterKey)
		if strings.HasPrefix(key, "usbridge://sync") {
			// Full deep-link URI passed via bar (e.g., manual paste).
			u, _ := url.Parse(key)
			if u != nil {
				if s := u.Query().Get("secret"); s != "" {
					key = s
				}
			}
		}
		// On Android userspace Tailscale (tsnet), wait for the node to be
		// online before sending the sync request to a Tailscale host.
		// tsnet.Up() blocks until Running state (~4s on first launch).
		if usesTsnetTransport() && needsEmbeddedTailscale(host) && mw.tailscaleService != nil {
			logrus.Info("🛰️ [SYNC] Waiting for Tailscale to be ready...")
			// Own budget, not apiCtx (see the identical rationale above) — otherwise
			// this wait alone can exhaust the API timeout, leaving the sync
			// request below to fail immediately with a deadline-exceeded error.
			// Parent is waitCtx so the toast X still unblocks this wait.
			waitReadyCtx, waitCancel := context.WithTimeout(waitCtx, 25*time.Second)
			waitErr := mw.tailscaleService.WaitUntilReady(waitReadyCtx)
			waitCancel()
			if mw.connectAborted(waitCtx, gen) {
				return errConnectAborted
			}
			if waitErr != nil {
				logrus.Warnf("🛰️ [SYNC] Tailscale not ready: %v (proceeding anyway)", waitErr)
			} else {
				mw.waitForTailnetPeer(waitCtx, host)
				logrus.Info("🛰️ [SYNC] Tailscale ready")
			}
		}

		if tsReady, err := mw.syncWithBridgeV2(apiCtx, host, key); err == nil {
			// When the user wants Tailscale registration but the bridge is not yet
			// in the tailnet (no auth key was sent), fall back to Auto or Direct
			// so that registration can proceed over the current connection.
			if mw.pendingTailscaleRegister && !tsReady {
				if !isLikelyTailscaleHost(host) {
					logrus.Infof("🛰️ [CONNECT] Bridge not in Tailscale yet; staying on direct LAN for this session to finish registration")
					protocol = "direct"
				} else if protocol == models.ConnectionProtocolTailscale {
					logrus.Infof("🛰️ [CONNECT] Bridge not in Tailscale yet; switching protocol tailscale→auto for this attempt")
					protocol = models.ConnectionProtocolAuto
				}
			}
		} else {
			if mw.connectAborted(apiCtx, gen) {
				return errConnectAborted
			}
			logrus.Warnf("⚠️ [SYNC] Sync failed: %v", err)
			// For direct and auto protocols, sync failure is not fatal —
			// mw.activeAPISecret was already set at the start of
			// syncWithBridgeV2 (before the network call), so HMAC auth still
			// works via attachUSBClient. Tailscale protocol still requires sync
			// to resolve the Tailscale IP.
			if protocol == models.ConnectionProtocolTailscale {
				return fmt.Errorf("sync failed: %w", err)
			}
			logrus.Infof("🔗 [CONNECT] Sync failed but protocol=%s — proceeding without sync", protocol)
		}
	} else {
		logrus.Info("🎮 [CONNECT] No master key provided — connecting as a plain Sunshine/GameStream host (PIN pairing)")
	}

	if mw.connectAborted(waitCtx, gen) {
		return errConnectAborted
	}

	logrus.Infof("🔗 [CONNECT] start host=%s protocol=%s timeout=%ds",
		strings.TrimSpace(host), protocol, mw.config.APITimeout)

	if mw.pendingTailscaleRegister && tailscaleRegisterSupported() {
		mw.pollTailscaleRegistration(host, masterKey, protocol)
	}

	if err := mw.doConnectWithProtocol(apiCtx, host, protocol, gen); err != nil {
		return err
	}
	// Connected: a KVM offered over USB or by a link is saved now.
	if mw.connectionManager != nil {
		mw.connectionManager.SavePendingOnConnected(masterKey)
	}
	return nil
}

func (mw *MainWindow) pollTailscaleRegistration(host, masterKey, protocol string) {
	// Cancel any previous poll goroutine before starting a new one.
	if mw.tailscalePollCancel != nil {
		mw.tailscalePollCancel()
		mw.tailscalePollCancel = nil
	}

	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	mw.tailscalePollCancel = cancel

	go func() {
		defer func() {
			cancel()
		}()

		logrus.Infof("🛰️ [TS] Starting Tailscale registration polling for host=%s", host)
		time.Sleep(3 * time.Second)

		ticker := time.NewTicker(10 * time.Second)
		defer ticker.Stop()

		for {
			// Pass tailscaleRegister=true so the bridge runs 'tailscale up --json'
			// and returns an AuthURL when not yet logged in.
			syncCtx, syncCancel := context.WithTimeout(ctx, 25*time.Second)
			tsReady, err := mw.syncWithBridgeV2(syncCtx, host, masterKey, true)
			syncCancel()

			if err == nil && tsReady {
				logrus.Infof("🛰️ [TS] Bridge registered in Tailscale for host=%s", host)
				if protocol != models.ConnectionProtocolDirect {
					logrus.Infof("🛰️ [TS] Reconnecting via Tailscale")
					mw.reconnectViaTailscaleAfterRegistration(host, masterKey)
				} else {
					logrus.Infof("🛰️ [TS] LAN protocol selected, skipping Tailscale reconnect")
				}
				return
			}

			if err != nil {
				logrus.Debugf("🛰️ [TS] Poll sync failed for host=%s: %v", host, err)
			}

			select {
			case <-ctx.Done():
				logrus.Warnf("🛰️ [TS] Tailscale registration polling timed out for host=%s", host)
				return
			case <-ticker.C:
			}
		}
	}()
}

func (mw *MainWindow) reconnectViaTailscaleAfterRegistration(host, masterKey string) {
	if !mw.isConnected {
		// Not connected right now — next manual connect will pick up the saved Tailscale IP.
		return
	}
	if mw.connectedProtocol == models.ConnectionProtocolTailscale {
		// Already on Tailscale — no need to switch.
		logrus.Infof("🛰️ [TS] Bridge in Tailscale but already connected via Tailscale — skipping reconnect")
		return
	}

	capturedHost := host
	capturedKey := masterKey

	// Disconnect from LAN bootstrap session then reconnect via Tailscale.
	fyne.Do(func() {
		mw.enqueueLifecycleOp("tailscale-switch", func() {
			logrus.Infof("🛰️ [TS] Disconnecting LAN bootstrap session to reconnect via Tailscale")
			mw.handleDisconnect()

			// Give background cleanup time before initiating the reconnect.
			time.Sleep(2 * time.Second)

			fyne.Do(func() {
				mw.handleConnectionFromManager(capturedHost, capturedKey, models.ConnectionProtocolTailscale, false)
			})
		})
	})
}

func (mw *MainWindow) doConnectWithProtocol(ctx context.Context, host, protocol string, gen uint64) error {
	// host may carry the agent's API port ("192.168.1.5:9090", see
	// useConnectionAPIPort); lookups of saved connections use it as saved.
	savedHost := host
	connectTailscale := func(ctx context.Context) error {
		resolvedHost := strings.TrimSpace(savedHost)

		// If the current host is not a Tailscale address (e.g. it's a LAN IP from QR scan),
		// look up the Tailscale IP stored by a previous sync for this connection.
		if !isLikelyTailscaleHost(resolvedHost) && mw.connectionManager != nil {
			if tsHost := mw.connectionManager.ResolveTailscaleHost(resolvedHost); tsHost != "" {
				logrus.Infof("🔍 [TS] Resolved tailscale host %s for internal %s", tsHost, resolvedHost)
				// Saved by an older sync without the agent's API port.
				resolvedHost = inheritAPIPort(tsHost, resolvedHost)
			}
		}

		if !isLikelyTailscaleHost(resolvedHost) {
			return fmt.Errorf("no tailscale address available for bridge (do a fresh sync to register)")
		}

		if resolvedHost == "" || !isLikelyTailscaleHost(resolvedHost) {
			return fmt.Errorf("no tailscale address available for bridge (do a fresh sync to register)")
		}
		resolvedHost = mw.useConnectionAPIPort(resolvedHost)

		// dialTailscaleTarget is platform-split: tsnet on desktop/Android
		// (main_window_connection_tailscale_default.go), a plain direct HTTP
		// dial in the browser (main_window_connection_tailscale_wasm.go —
		// wasm has no tsnet to speak of, a Tailscale address is just an
		// ordinary reachable hostname there).
		client, err := mw.dialTailscaleTarget(ctx, resolvedHost)
		if err != nil {
			return fmt.Errorf("tailscale connect failed: %w", err)
		}

		mw.usbClient = mw.attachUSBClient(client)
		mw.videoClient.UpdateHost(resolvedHost)
		mw.connectedProtocol = models.ConnectionProtocolTailscale
		mw.videoWidget.SetTailscaleService(mw.tailscaleService)
		mw.videoWidget.SetTailscaleVideoEnabled(true)
		return nil
	}

	logrus.Infof("🔗 [CONNECT] protocol=%s host=%s", protocol, host)
	mw.seedAgentIdentityFromSaved(host)
	// The direct paths below: the bare host, the API port from it.
	host = mw.useConnectionAPIPort(savedHost)

	switch {
	case mw.gameStreamOnly:
		if err := mw.connectGameStreamOnly(ctx, host); err != nil {
			if mw.connectAborted(ctx, gen) {
				return errConnectAborted
			}
			return err
		}
	case protocol == models.ConnectionProtocolTailscale:
		if err := connectTailscale(ctx); err != nil {
			if mw.connectAborted(ctx, gen) {
				return errConnectAborted
			}
			return err
		}
	case protocol == models.ConnectionProtocolAuto:
		if err := connectTailscale(ctx); err != nil {
			if mw.connectAborted(ctx, gen) {
				return errConnectAborted
			}
			logrus.Warnf("⚠️ Tailscale auto-connect failed, falling back to direct: %v", err)
			host = mw.useConnectionAPIPort(savedHost)
			tempClient := api.NewDirectUSBClient(host, mw.config.USBPort, mw.config.USBTLSPort, mw.config.APITimeout)
			if err2 := testConnectionWithRetry(ctx, tempClient, host); err2 != nil {
				if mw.connectAborted(ctx, gen) {
					return errConnectAborted
				}
				return fmt.Errorf("failed to establish connection in auto mode: %w", err2)
			}
			mw.usbClient = mw.attachUSBClient(tempClient)
			mw.videoClient.UpdateHost(host)
			mw.connectedProtocol = models.ConnectionProtocolDirect
			mw.videoWidget.SetTailscaleVideoEnabled(false)
		}
	case protocol == models.ConnectionProtocolDirect:
		tempClient := api.NewDirectUSBClient(host, mw.config.USBPort, mw.config.USBTLSPort, mw.config.APITimeout)
		if err := testConnectionWithRetry(ctx, tempClient, host); err != nil {
			if mw.connectAborted(ctx, gen) {
				return errConnectAborted
			}
			return err
		}
		mw.usbClient = mw.attachUSBClient(tempClient)
		mw.videoClient.UpdateHost(host)
		mw.connectedProtocol = models.ConnectionProtocolDirect
		mw.videoWidget.SetTailscaleVideoEnabled(false)
	default:
		tempClient := api.NewUSBClient(host, mw.config.USBPort, mw.config.APITimeout)
		if err := tempClient.TestConnectionWithContext(ctx); err != nil {
			if mw.connectAborted(ctx, gen) {
				return errConnectAborted
			}
			return err
		}
		mw.usbClient = mw.attachUSBClient(tempClient)
		mw.videoClient.UpdateHost(host)
		if needsEmbeddedTailscale(host) {
			mw.connectedProtocol = models.ConnectionProtocolTailscale
		} else {
			mw.connectedProtocol = models.ConnectionProtocolDirect
			mw.videoWidget.SetTailscaleVideoEnabled(false)
		}
	}

	if mw.connectAborted(ctx, gen) {
		return errConnectAborted
	}

	// A plain GameStream host has no agent API to verify against;
	// connectGameStreamOnly already proved the streamer answers. Its
	// streamer can't be asked who it is without a key, so keep whatever
	// identity was saved for this host (a RustShine host maps the mouse in
	// desktop space) and only assume Sunshine's stream space when unknown.
	var info *models.DeviceInfoResponse
	var err error
	if mw.gameStreamOnly {
		info = &models.DeviceInfoResponse{}
		savedProtocol := ""
		if mw.connectionManager != nil {
			_, savedProtocol = mw.connectionManager.LookupAgentIdentity(host)
		}
		if strings.TrimSpace(savedProtocol) == "" {
			info.AgentProtocol = "sunshine"
		}
	} else {
		if mw.guestSession != nil {
			err = mw.waitForHostConsent(ctx, gen)
		}
		if err == nil {
			info, err = mw.verifyActiveConnectionWithContext(ctx)
		}
	}
	if err != nil {
		logrus.Errorf("❌ Connection verification failed: %v", err)
		if client := mw.usbClient; client != nil {
			client.Disconnect()
		}
		mw.usbClient = nil
		if mw.connectAborted(ctx, gen) {
			return errConnectAborted
		}
		fyne.Do(func() {
			mw.clearConnectionPending()
			mw.isConnected = false
			mw.connectedProtocol = ""
			mw.refreshConnectionControls()
			mw.hostEntry.Enable()
			mw.tokenEntry.Enable()
			mw.protocolSelect.Enable()
		})
		return fmt.Errorf("connection verification failed: %w", err)
	}

	if mw.connectAborted(ctx, gen) {
		return errConnectAborted
	}

	// /api/device/info already ran for HMAC verification — reuse it so
	// Devices/Control don't paint a KVM/RustShine default for one frame.
	mw.applyConnectedAgentIdentity(info, host)

	mw.diskWidget.UpdateClient(mw.usbClient)
	mw.videoWidget.UpdateClient(mw.usbClient)
	if mw.backupWidget != nil {
		mw.backupWidget.UpdateClient(mw.usbClient)
	}

	mw.isConnected = true
	mw.appState.IsConnected = true
	mw.appState.LastConnected = time.Now()
	mw.connectionLossInProgress.Store(false)

	fyne.Do(func() {
		if !mw.connectAttemptLive(gen) && gen != 0 {
			return
		}
		mw.clearConnectionPending()
		mw.refreshConnectionControls()
		if mw.pcpanelWidget != nil {
			mw.pcpanelWidget.SetClient(mw.usbClient)
		}
		if mw.scriptsWidget != nil {
			mw.scriptsWidget.SetClient(mw.usbClient)
		}
		mw.updateStatus()
		mw.showMainContent()
		if mw.videoWidget != nil {
			mw.videoWidget.ShowVirtualKeyboardIfMobile()
			// showMainContent()'s SetContent() doesn't necessarily finish
			// cascading a real layout pass down to the touchpad wrapper
			// synchronously within this same callback -- confirmed live
			// (via device screenshot) that opening the keyboard panel
			// right here, immediately after SetContent, can leave the
			// video widget laid out against a stale/default size (a tiny
			// video with a large unclaimed gap below it, instead of
			// filling the Control tab's actual available height). Same
			// root cause and same fix already established for the
			// tab-switch case in main_window_layout.go's own
			// time.AfterFunc(150ms, RefreshViewportGeometry) — give the
			// layout a moment to settle, then force the geometry to be
			// recomputed against whatever the touchpad wrapper's real,
			// final size turned out to be.
			time.AfterFunc(200*time.Millisecond, mw.videoWidget.RefreshViewportGeometry)
			time.AfterFunc(800*time.Millisecond, mw.videoWidget.RefreshViewportGeometry)
		}
	})

	logrus.Infof("✅ Connected to USBridge via %s", mw.connectedProtocol)

	if mw.usbClient != nil && mw.connectionManager != nil && !mw.gameStreamOnly && (gen == 0 || mw.connectAttemptLive(gen)) {
		client := mw.usbClient
		connMgr := mw.connectionManager
		connHost := strings.TrimSpace(host)
		liveGen := gen
		probeCtx := ctx
		if gen != 0 {
			mw.connectCancelMu.Lock()
			if mw.connectCtx != nil {
				probeCtx = mw.connectCtx
			}
			mw.connectCancelMu.Unlock()
		}
		go mw.refreshConnectionAgentIdentity(probeCtx, client, connMgr, connHost, liveGen)
	}

	return nil
}

// setGameStreamOnly switches the connection mode for the next connect. With
// no master key there is nothing to sign agent API requests with, so any
// secret left over from a previous keyed connection must be dropped too --
// otherwise MoonlightService's PIN relay would sign with it and the wrong
// agent could swallow the PIN instead of it being shown to the user.
func (mw *MainWindow) setGameStreamOnly(enabled bool) {
	mw.gameStreamOnly = enabled
	if mw.videoWidget != nil {
		mw.videoWidget.SetGameStreamOnly(enabled)
	}
	if gs, ok := mw.videoClient.(interface{ SetGameStreamOnly(bool) }); ok {
		gs.SetGameStreamOnly(enabled)
	}
	if !enabled {
		return
	}
	mw.activeAPISecret = nil
	if ms, ok := mw.videoClient.(interface{ SetAPISecret([]byte) }); ok {
		ms.SetAPISecret(nil)
	}
}

// connectGameStreamOnly connects to a host given without a master key: a
// stock Sunshine, a Sunshine fork, or NVIDIA GameStream -- anything Moonlight
// can stream from. There is no usbridge agent API to authenticate against
// (an agent that does answer would only 401 every unsigned call), so instead
// of the agent's /api/device/info this checks the streamer's own GameStream
// /serverinfo. Pairing happens on the first stream start, the same way as in
// Moonlight: the client shows a PIN (view.ShowPairingPINDialog) for the user
// to enter on the host's pairing page.
func (mw *MainWindow) connectGameStreamOnly(ctx context.Context, host string) error {
	prober, ok := mw.videoClient.(interface {
		ProbeGameStreamHost(ctx context.Context) error
	})
	if !ok {
		// The browser client streams over the agent's WebRTC endpoint only;
		// it can't speak GameStream to a plain Sunshine host.
		return fmt.Errorf("a master key is required: the web client can only connect to a USBridge agent")
	}
	mw.videoClient.UpdateHost(host)
	if err := prober.ProbeGameStreamHost(ctx); err != nil {
		return fmt.Errorf("no Sunshine/GameStream host found at %s (enter the master key to connect to a USBridge agent): %w", host, err)
	}

	client := mw.attachUSBClient(api.NewDirectUSBClient(host, mw.config.USBPort, mw.config.USBTLSPort, mw.config.APITimeout))
	// Agent-API pollers (devices, PC panel, scripts, clipboard) have
	// nothing to talk to on a plain GameStream host. Their failures must
	// not count as a lost connection -- the stream is what matters here.
	client.SetOnTransportError(func(err error) {
		logrus.Debugf("🎮 [CONNECT] agent API unavailable on GameStream-only host (ignored): %v", err)
	})
	mw.usbClient = client
	if needsEmbeddedTailscale(host) {
		mw.connectedProtocol = models.ConnectionProtocolTailscale
	} else {
		mw.connectedProtocol = models.ConnectionProtocolDirect
		mw.videoWidget.SetTailscaleVideoEnabled(false)
	}
	logrus.Infof("🎮 [CONNECT] GameStream host %s reachable; Moonlight pairing will ask for a PIN if needed", host)
	return nil
}

func (mw *MainWindow) applyConnectedAgentIdentity(info *models.DeviceInfoResponse, host string) {
	liveOS, liveProtocol, liveDisplay := "", "", ""
	if info != nil {
		liveOS = strings.TrimSpace(info.AgentOS)
		liveProtocol = strings.TrimSpace(info.AgentProtocol)
		liveDisplay = strings.TrimSpace(info.AgentDisplay)
	}
	savedOS, savedProtocol := "", ""
	if mw.connectionManager != nil {
		savedOS, savedProtocol = mw.connectionManager.LookupAgentIdentity(host)
	}
	osName, protocol := controller.MergeAgentIdentity(liveOS, liveProtocol, savedOS, savedProtocol)
	logrus.Infof("🪪 [CONNECT] agent identity os=%q protocol=%q (live os=%q protocol=%q saved os=%q)", osName, protocol, liveOS, liveProtocol, savedOS)

	mw.applyAgentIdentityToWidgets(osName, protocol, liveDisplay, true)
}

func (mw *MainWindow) seedAgentIdentityFromSaved(host string) {
	if mw.connectionManager == nil {
		return
	}
	savedOS, savedProtocol := mw.connectionManager.LookupAgentIdentity(host)
	if strings.TrimSpace(savedOS) == "" && strings.TrimSpace(savedProtocol) == "" {
		return
	}
	mw.applyConnectedAgentIdentity(nil, host)
}

func (mw *MainWindow) applyAgentIdentityToWidgets(osName, protocol, liveDisplay string, applyEnv bool) {
	if mw.diskWidget != nil {
		mw.diskWidget.SetAgentIdentity(osName, protocol)
	}
	if mw.videoWidget != nil {
		if applyEnv {
			mw.videoWidget.SetAgentEnvironment(osName, liveDisplay)
		}
		if protocol != "" {
			mw.videoWidget.SetAgentProtocol(protocol)
		}
	}
	if osName != "" {
		if mw.backupWidget != nil {
			mw.backupWidget.SetAgentOS(osName)
		}
		if mw.pcpanelWidget != nil {
			mw.pcpanelWidget.SetAgentOS(osName)
		}
		if mw.scriptsWidget != nil {
			mw.scriptsWidget.SetAgentOS(osName)
		}
	}
}

func (mw *MainWindow) persistAgentProtocol(protocol string) {
	protocol = strings.TrimSpace(protocol)
	if protocol == "" || mw.connectionManager == nil {
		return
	}
	host := ""
	if mw.hostEntry != nil {
		host = strings.TrimSpace(mw.hostEntry.Text)
	}
	mw.connectionManager.UpdateConnectionOS(host, "", protocol)
}

func (mw *MainWindow) refreshConnectionAgentIdentity(ctx context.Context, client *api.USBClient, connMgr *controller.ConnectionManager, host string, liveGen uint64) {
	if client == nil || connMgr == nil {
		return
	}
	store := func(osName, protocol string) {
		if osName == "" && protocol == "" {
			return
		}
		connMgr.UpdateConnectionOS(host, osName, protocol)
		fyne.Do(func() {
			mw.applyAgentIdentityToWidgets(osName, protocol, "", false)
			if mw.diskWidget != nil && view.NavVideoHidden() {
				mw.diskWidget.FlushPendingCombine()
			}
		})
	}
	probe := func() (osName, protocol string) {
		if ctx != nil && ctx.Err() != nil {
			return "", ""
		}
		if liveGen != 0 && !mw.connectAttemptLive(liveGen) {
			return "", ""
		}
		deviceInfo, err := client.GetDeviceInfoWithContext(ctx)
		if ctx != nil && ctx.Err() != nil {
			return "", ""
		}
		if liveGen != 0 && !mw.connectAttemptLive(liveGen) {
			return "", ""
		}
		if err == nil && deviceInfo != nil {
			osName = strings.TrimSpace(deviceInfo.AgentOS)
			protocol = strings.TrimSpace(deviceInfo.AgentProtocol)
		}
		// A USBridge KVM reports no protocol and has no /api/status (the
		// software agent's route): asking would only log a 404.
		if osName != "" && (protocol != "" || !controller.IsSoftwareAgentOS(osName)) {
			return osName, protocol
		}
		status, statusErr := client.GetStatus()
		if statusErr == nil && status != nil && status.Data != nil {
			if osName == "" {
				osName = strings.TrimSpace(status.Data.OS)
			}
			if protocol == "" {
				protocol = strings.TrimSpace(status.Data.AgentProtocol)
			}
		}
		return osName, protocol
	}

	store(probe())
	// Agent backend switches (Sunshine ↔ RustShine) often finish after the
	// HTTPS listener is already up. Re-probe so the Connections plaque
	// follows the live tariff instead of sticking on the value from first
	// connect.
	for _, wait := range []time.Duration{time.Second, 2 * time.Second, 4 * time.Second} {
		if ctx != nil && ctx.Err() != nil {
			return
		}
		if liveGen != 0 && !mw.connectAttemptLive(liveGen) {
			return
		}
		timer := time.NewTimer(wait)
		if ctx == nil {
			<-timer.C
			store(probe())
			continue
		}
		select {
		case <-ctx.Done():
			timer.Stop()
			return
		case <-timer.C:
		}
		store(probe())
	}
}

func (mw *MainWindow) verifyActiveConnectionWithContext(ctx context.Context) (*models.DeviceInfoResponse, error) {
	if mw.usbClient == nil {
		return nil, fmt.Errorf("usb client is not initialized")
	}

	// Deliberately NOT TestConnectionWithContext: that hits /api/healthz,
	// which the agent registers as sec.Public (see
	// agent/internal/api/security.go's isPublicPath) -- it proves the host
	// is reachable, not that mw.activeAPISecret is the right master key.
	// A wrong key's master-sync call earlier already gets a real 401, but
	// doConnect treats that as non-fatal for direct/auto protocols (the
	// secret is still wired into mw.usbClient via attachUSBClient, in case
	// sync merely had a transient hiccup on an otherwise-correct key) -- so
	// this was the only remaining gate before the client declared itself
	// connected, and reusing the public endpoint here meant a bad password
	// sailed straight through it: the app would show "connected" while
	// every actually-authenticated call (screen, PC panel, disk, scripts)
	// kept silently failing with 401. GetDeviceInfo requires a valid HMAC
	// signature, so a wrong key fails right here instead.
	//
	// The payload is reused immediately: agent_os / agent_protocol used to
	// be discarded, so the first Devices paint treated empty OS as KVM and
	// mouse mapping treated empty protocol as RustShine.
	return mw.usbClient.GetDeviceInfoWithContext(ctx)
}

func (mw *MainWindow) verifyActiveConnection() error {
	_, err := mw.verifyActiveConnectionWithContext(context.Background())
	return err
}

func (mw *MainWindow) handleConnectFailure(message string, err error) {
	logrus.Errorf("%s: %v", message, err)
	fyne.Do(func() {
		// If the "Connecting to X…" toast is up for this attempt, keep it
		// open through clearConnectionPending (which would otherwise close
		// it via handleConnectingStateChange) so the error below can
		// transform that same toast in place instead of closing it and
		// popping a separate dialog on top. Not when the app is closing --
		// there's no error to show then, so let the toast close normally
		// instead of leaving it open with nothing left to transform it.
		closing := mw.isClosing.Load()
		toast := mw.connectingToast
		mw.suppressConnectingToastClose = !closing && toast != nil

		mw.clearConnectionPending()
		mw.isConnected = false
		mw.connectedProtocol = ""
		mw.refreshConnectionControls()
		mw.hostEntry.Enable()
		mw.tokenEntry.Enable()
		mw.protocolSelect.Enable()
		if closing {
			return
		}

		fullErr := fmt.Errorf("%s: %w", message, err)
		if toast != nil {
			toast.ShowError(fullErr.Error())
		} else {
			view.ShowConnectionErrorDialog(fullErr, mw.window)
		}
	})
}

// handleDisconnect handles disconnecting
func (mw *MainWindow) handleDisconnect() {
	defer mw.setGuestSession(nil)
	// A DeX switch or window resize during the session changes the layout
	// now (scheduleLayoutModeCheck runs later, once the disconnect is done).
	defer mw.scheduleLayoutModeCheck()
	logrus.Infof("[shutdown] handleDisconnect: start connected=%v", mw.isConnected)

	// Copy references for background cleanup
	client := mw.usbClient
	video := mw.videoWidget
	backup := mw.backupWidget
	nbd := mw.nbdServer
	diskWidget := mw.diskWidget
	connHost := ""
	if mw.hostEntry != nil {
		connHost = strings.TrimSpace(mw.hostEntry.Text)
	}
	if video != nil {
		mw.persistAgentProtocol(video.AgentProtocol())
	}

	// Must happen synchronously, before anything else: a pending
	// scheduleControlBootstrap timer (main_window_lifecycle.go, fires on a
	// schedule tied to which tab is visible, not to user intent) can land in
	// the gap between now and when the background cleanup goroutine below
	// gets around to stopping video, silently reconnecting it right after
	// this disconnect. Setting the flag from inside that goroutine was too
	// late to reliably win that race.
	if video != nil {
		video.MarkUserStopped()
	}

	// Tell the agent the stream is over, so a Windows host switches its other
	// monitors back on right away (they were off for the virtual display).
	// Waited for briefly only when the app is quitting, which would cut it off.
	if client != nil && mw.isConnected {
		sessionEnded := make(chan struct{})
		go func() {
			defer close(sessionEnded)
			if err := client.EndVideoSession(1500 * time.Millisecond); err != nil {
				logrus.Debugf("[shutdown] session end not sent to the agent: %v", err)
			}
		}()
		if mw.isClosing.Load() {
			select {
			case <-sessionEnded:
			case <-time.After(1500 * time.Millisecond):
			}
		}
	}

	// Stop any running Tailscale registration poll goroutine.
	if mw.tailscalePollCancel != nil {
		mw.tailscalePollCancel()
		mw.tailscalePollCancel = nil
	}

	if mw.clipboardSync != nil {
		mw.clipboardSync.Stop()
		mw.clipboardSync = nil
	}

	// 1. Immediately reset the state
	mw.isConnected = false
	mw.isStreaming = false
	mw.connectedProtocol = ""
	mw.appState.IsConnected = false
	mw.appState.IsStreaming = false
	mw.appState.IsNBDRunning = false
	mw.connectionLossInProgress.Store(false)
	mw.appState.LastDisconnected = time.Now()

	closing := mw.isClosing.Load()

	// 2. Immediately update the UI (go back to the login screen).
	// Skip this on app shutdown -- rebuilding the connection manager
	// queues fyne.Do work into a main loop that is about to Quit, which
	// can freeze the process after "quitting app".
	if !closing {
		fyne.Do(func() {
			mw.showConnectionManager()
			if mw.mainExitBtn != nil {
				mw.mainExitBtn.ApplySpec(view.HeaderActionButtonSpec{
					Fill:            design.ColorExitButtonFill,
					Foreground:      design.ColorExitButtonText,
					Stroke:          design.ColorExitButtonBorder,
					StrokeWidth:     1.2,
					Icon:            assets.ExitIcon,
					IconSize:        fyne.NewSize(12, 12),
					HoverFill:       design.ColorExitButtonHoverFill,
					HoverStroke:     design.ColorExitButtonHoverBorder,
					HoverForeground: design.ColorExitButtonHoverText,
					HoverIcon:       assets.ExitIconHover,
				})
			}

			if mw.diskWidget != nil {
				mw.diskWidget.UpdateClient(nil)
			}
			if video != nil {
				video.UpdateClient(nil)
			}
			if backup != nil {
				backup.UpdateClient(nil)
			}

			mw.usbClient = nil

			mw.clearConnectionPending()
			mw.refreshConnectionControls()

			if mw.pcpanelWidget != nil {
				mw.pcpanelWidget.SetClient(nil)
			}
			if mw.scriptsWidget != nil {
				mw.scriptsWidget.SetClient(nil)
			}

			mw.updateStatus()
			mw.config.VideoBindHost = "127.0.0.1"

			mw.hostEntry.Enable()
			mw.tokenEntry.Enable()
			mw.protocolSelect.Enable()

			mw.updateStatusBar()
		})
	} else {
		mw.usbClient = nil
	}

	// 3. Do the heavy lifting in the BACKGROUND
	done := make(chan struct{})
	go func() {
		defer func() {
			if r := recover(); r != nil {
				logrus.Errorf("🔥 PANIC in background disconnect cleanup: %v", r)
			}
			logrus.Info("✅ [shutdown] Background disconnect cleanup complete")
			close(done)
		}()

		logrus.Info("⏳ [shutdown] Background cleanup starting...")

		if video != nil {
			logrus.Info("🛑 [shutdown] Stopping video...")
			_ = video.StopVideoSync()
			video.Close()
		}

		if backup != nil {
			backup.Close()
		}

		if client != nil {
			if mw.connectionManager != nil && connHost != "" {
				probeCtx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
				if info, err := client.GetDeviceInfoWithContext(probeCtx); err == nil && info != nil {
					mw.connectionManager.UpdateConnectionOS(connHost, info.AgentOS, info.AgentProtocol)
				}
				cancel()
			}
			// Never call StopAllDevicesWithContext here, on any disconnect
			// path (plain Disconnect, reconnect cycle, or the app actually
			// closing) -- it tears down the *device's* whole USB gadget:
			// every mounted drive, keyboard, mouse, RNDIS, not just this
			// client's own local resources (video/NBD/ports, cleaned up
			// below). This client disconnecting must never drop the
			// remote's disk or HID control -- those stay mounted exactly as
			// the user left them, for this client's own next reconnect or
			// for any other consumer (e.g. the device's own SSH-KVM
			// session) using the same gadget in the meantime. Previously
			// unconditional here, so every disconnect (and every app close)
			// silently unmounted whatever was mounted -- confirmed live.
			logrus.Info("ℹ️ [shutdown] Disconnecting without touching the remote gadget")
			client.Disconnect()
		}

		if nbd != nil && nbd.IsRunning() {
			logrus.Info("🛑 [shutdown] Stopping NBD server...")
			_ = nbd.Stop()
		}

		// Stop per-disk NBD servers created by the disk widget (these are separate from mw.nbdServer).
		// Without this, ports remain occupied after a main-window disconnect and reconnection fails.
		if diskWidget != nil {
			logrus.Info("🛑 [shutdown] Stopping disk widget NBD servers...")
			diskWidget.StopAllNBDServers()
			logrus.Info("🛑 [shutdown] Stopping USB passthrough export...")
			diskWidget.StopUSBPassthrough()
		}
	}()

	if closing {
		select {
		case <-done:
		case <-time.After(8 * time.Second):
			logrus.Warn("[shutdown] background disconnect cleanup timed out")
		}
	}
}

// handleRefresh handles a refresh
func (mw *MainWindow) handleRefresh() {
	if !mw.isConnected || mw.usbClient == nil {
		logrus.Warn("Cannot refresh: no active connection")
		return
	}

	mw.diskWidget.Refresh()
	mw.videoWidget.Refresh()
	if mw.backupWidget != nil {
		mw.backupWidget.Refresh()
	}
}

// updateStatus updates the status in the UI
func (mw *MainWindow) updateStatus() {
	nbdConnected := false
	if mw.nbdServer.IsRunning() {
		clients := mw.nbdServer.GetClients()
		nbdConnected = len(clients) > 0
	}
	mw.appState.IsNBDRunning = nbdConnected

	if mw.videoWidget != nil && mw.videoWidget.IsStreaming() {
		mw.appState.IsStreaming = true
		mw.isStreaming = true
	} else {
		mw.appState.IsStreaming = false
		mw.isStreaming = false
	}

	// awdlSupported() is false on every non-macOS-desktop build, so this is
	// a no-op call everywhere else -- see awdl_status.go.
	mw.syncAWDLStreamingState(mw.isStreaming)
	mw.syncWLANStreamingState(mw.isStreaming)
	mw.syncAndroidWiFiLock(mw.isStreaming)
	mw.syncMonitorListWithStream(mw.isStreaming)

	fyne.Do(func() {
		mw.updateStatusBar()
		mw.refreshAWDLUI()
		mw.refreshWLANUI()
		mw.refreshUDPBufferUI()
	})
}

// resolveVideoBindHost returns the address on which the video client should listen.
// Tailscale: Tailscale interface (100.x.x.x), otherwise 127.0.0.1.
func (mw *MainWindow) resolveVideoBindHost() string {
	ifaces, _ := net.Interfaces()
	for _, iface := range ifaces {
		name := strings.ToLower(iface.Name)
		if !strings.Contains(name, "tailscale") && !strings.Contains(name, "wg") && !strings.Contains(name, "tun") {
			continue
		}
		addrs, _ := iface.Addrs()
		for _, addr := range addrs {
			if ipnet, ok := addr.(*net.IPNet); ok {
				if ip := ipnet.IP.To4(); ip != nil && ip[0] == 100 {
					return ip.String()
				}
			}
		}
	}
	return "127.0.0.1"
}

// apiPortDefault is the API port from the config (usb_port, 8080 unless set
// otherwise), kept apart from mw.config.USBPort, which follows the
// connection being made: an agent can be told to listen elsewhere.
var apiPortDefault int

// useConnectionAPIPort points every API client (all built from
// mw.config.USBPort) at the port in host ("192.168.1.5:9090" -- typed in,
// or from an agent's QR/link when it doesn't listen on the default), or
// back at the default one, and returns host without it: Moonlight, NBD and
// the rest take the bare address.
func (mw *MainWindow) useConnectionAPIPort(host string) string {
	if apiPortDefault == 0 {
		apiPortDefault = mw.config.USBPort
		if apiPortDefault == 0 {
			apiPortDefault = 8080
		}
	}
	bare, port := splitAPIHostPort(host)
	if port > 0 {
		mw.config.USBPort = port
		logrus.Infof("🔗 [CONNECT] %s: API port %d", bare, port)
	} else {
		mw.config.USBPort = apiPortDefault
	}
	return bare
}

// inheritAPIPort is host with from's API port when host has none and from
// has one ("100.64.1.2" from "192.168.1.5:9090" -> "100.64.1.2:9090"): an
// agent listens on the same API port on the LAN and on the tailnet.
func inheritAPIPort(host, from string) string {
	host = strings.TrimSpace(host)
	if host == "" {
		return host
	}
	if _, p := splitAPIHostPort(host); p > 0 {
		return host
	}
	if _, p := splitAPIHostPort(from); p > 0 {
		return net.JoinHostPort(strings.Trim(host, "[]"), strconv.Itoa(p))
	}
	return host
}

// splitAPIHostPort splits "host:port" ("[v6]:port"); a host without a
// port (a bare IPv6 address included) comes back as is, with port 0.
func splitAPIHostPort(host string) (string, int) {
	host = strings.TrimSpace(host)
	h, p, err := net.SplitHostPort(host)
	if err != nil {
		return host, 0
	}
	n, err := strconv.Atoi(p)
	if err != nil || n <= 0 || n > 65535 {
		return host, 0
	}
	return h, n
}

// syncMonitorListWithStream re-reads the agent's monitors a few seconds after a
// stream starts or stops: with "only the virtual monitor" on, a Windows agent
// switches the other monitors off once the session is up and back on a while
// after it ends (agent app.virtualOthersWatchdog), after the list was last read --
// the rows kept showing them on.
func (mw *MainWindow) syncMonitorListWithStream(isStreaming bool) {
	if mw.monitorsStreaming.Swap(isStreaming) == isStreaming || mw.diskWidget == nil {
		return
	}
	delays := []time.Duration{4 * time.Second, 10 * time.Second}
	if !isStreaming {
		delays = []time.Duration{13 * time.Second}
	}
	mw.diskWidget.ReloadVideoDevicesAfter(delays...)
}

// waitForTailnetPeer holds the first request until host is in the fresh
// network map: right after the app starts, tsnet runs on the netmap cached
// on disk, and a request sent then hangs for its whole timeout.
func (mw *MainWindow) waitForTailnetPeer(ctx context.Context, host string) {
	if mw.tailscaleService == nil {
		return
	}
	ip := host
	if h, _, err := net.SplitHostPort(host); err == nil {
		ip = h
	}
	mw.tailscaleService.WaitForPeer(ctx, ip, 15*time.Second)
}
