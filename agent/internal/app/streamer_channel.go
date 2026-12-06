package app

import (
	"log"

	"usbridge_agent/internal/entitlement"
	"usbridge_agent/internal/forkrelease"
	"usbridge_agent/internal/streamhost"
)

// Streamer release channels (config.StreamerChannel): "release" downloads and updates
// every streamer from its latest release, "test" from the newest one with pre-releases
// counted -- USBridge Streamer through the entitlement backend (channel=test on its
// download endpoints), Sunshine/Vibepollo/Punktfunk from the Streamers-Forks releases.

// StreamerChannel is "release" or "test".
func (a *App) StreamerChannel() string {
	if a.cfg.StreamerTestChannel() {
		return "test"
	}
	return "release"
}

// applyStreamerChannel hands the saved channel to the downloaders.
func (a *App) applyStreamerChannel() {
	on := a.cfg.StreamerTestChannel()
	entitlement.SetTestChannel(on)
	forkrelease.SetTestChannel(on)
}

// SetStreamerChannel saves the channel and then looks for an update of the streamer in
// use on it, so switching to "test" brings the newest build without another click.
func (a *App) SetStreamerChannel(channel string) error {
	next := a.cfg
	next.StreamerChannel = ""
	if channel == "test" {
		next.StreamerChannel = "test"
	}
	if next.StreamerChannel == a.cfg.StreamerChannel {
		return nil
	}
	if err := a.SaveConfig(next); err != nil {
		return err
	}
	a.applyStreamerChannel()
	log.Printf("[app] streamer channel: %s", a.StreamerChannel())
	a.streamMu.Lock()
	stream := a.stream
	a.streamMu.Unlock()
	go func() {
		var err error
		switch streamhost.BackendKind(stream) {
		case "rustshine":
			err = a.CheckRustShineUpdateNow()
		case "sunshine":
			err = a.CheckSunshineUpdateNow()
		case "punktfunk":
			err = a.CheckPunktfunkUpdateNow()
		case "vibepollo":
			err = a.CheckVibepolloUpdateNow()
		}
		if err != nil {
			log.Printf("[app] update check after the channel change: %v", err)
		}
	}()
	return nil
}
