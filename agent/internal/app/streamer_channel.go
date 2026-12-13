package app

import (
	"log"

	"usbridge_agent/internal/entitlement"
	"usbridge_agent/internal/forkrelease"
)

// Streamer release channels (config.StreamerChannels, one per streamer): "release"
// downloads and updates a streamer from its latest release, "test" from the newest one
// with pre-releases counted -- USBridge Streamer ("rustshine") through the entitlement
// backend (channel=test on its download endpoints), Sunshine/Vibepollo/Punktfunk from
// the Streamers-Forks releases.

var streamerKinds = []string{"rustshine", "sunshine", "vibepollo", "punktfunk", "rubylight"}

// StreamerChannel is "release" or "test" for one streamer.
func (a *App) StreamerChannel(kind string) string {
	if a.cfg.StreamerTestChannel(kind) {
		return "test"
	}
	return "release"
}

// applyStreamerChannel hands the saved channels to the downloaders.
func (a *App) applyStreamerChannel() {
	entitlement.SetTestChannel(a.cfg.StreamerTestChannel("rustshine"))
	for _, k := range streamerKinds[1:] {
		forkrelease.SetTestChannel(k, a.cfg.StreamerTestChannel(k))
	}
}

// SetStreamerChannel saves one streamer's channel and then looks for an update of it,
// so switching to "test" brings the newest build without another click.
func (a *App) SetStreamerChannel(kind, channel string) error {
	known := false
	for _, k := range streamerKinds {
		known = known || k == kind
	}
	if !known {
		return nil
	}
	next := a.cfg
	next.StreamerChannels = map[string]string{}
	for k, v := range a.cfg.StreamerChannels {
		next.StreamerChannels[k] = v
	}
	if channel == "test" {
		next.StreamerChannels[kind] = "test"
	} else {
		delete(next.StreamerChannels, kind)
	}
	if len(next.StreamerChannels) == 0 {
		next.StreamerChannels = nil
	}
	if next.StreamerTestChannel(kind) == a.cfg.StreamerTestChannel(kind) {
		return nil
	}
	if err := a.SaveConfig(next); err != nil {
		return err
	}
	a.applyStreamerChannel()
	log.Printf("[app] %s channel: %s", kind, a.StreamerChannel(kind))
	go func() {
		var err error
		switch kind {
		case "rustshine":
			err = a.CheckRustShineUpdateNow()
		case "sunshine":
			err = a.CheckSunshineUpdateNow()
		case "punktfunk":
			err = a.CheckPunktfunkUpdateNow()
		case "vibepollo":
			err = a.CheckVibepolloUpdateNow()
		case "rubylight":
			err = a.CheckRubylightUpdateNow()
		}
		if err != nil {
			log.Printf("[app] %s update check after the channel change: %v", kind, err)
		}
	}()
	return nil
}
