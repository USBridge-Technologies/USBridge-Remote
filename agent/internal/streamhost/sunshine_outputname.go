package streamhost

import (
	"log"
	"runtime"
	"strings"
)

// Sunshine and Rubylight share sunshine.conf but name a Windows monitor differently:
// Sunshine by its device_id GUID, Rubylight by the GDI name (\\.\DISPLAYn) -- the
// GUIDs it computes are not Sunshine's, so a pin left by Sunshine matched no monitor
// and every launch failed with "display unavailable".

const gdiNamePrefix = `\\.\DISPLAY`

// adaptedOutputName is current as the other of the two hosts understands it: the
// same monitor when devices (Sunshine's own list) knows it, else "" (the primary).
func adaptedOutputName(rubylight bool, current string, devices []windowsOutput) string {
	if current == "" || strings.HasPrefix(current, gdiNamePrefix) == rubylight {
		return current
	}
	for _, d := range devices {
		if rubylight && strings.EqualFold(d.id, current) {
			return d.gdi
		}
		if !rubylight && strings.EqualFold(d.gdi, current) {
			return d.id
		}
	}
	return ""
}

type windowsOutput struct{ id, gdi string }

// adaptOutputNameLocked rewrites a physical monitor pin saved by the other host
// (b.mu held). Vibepollo names monitors the way Sunshine does.
func (b *sunshineBackend) adaptOutputNameLocked() {
	if runtime.GOOS != "windows" {
		return
	}
	current := b.ConfigKey("output_name")
	next := adaptedOutputName(b.rubylight, current, b.sunshineOutputs())
	if next == current {
		return
	}
	log.Printf("[sunshine] output_name %q is the other host's name for a monitor; using %q (\"\" is the primary)", current, next)
	if err := b.setConfigKey("output_name", next); err != nil {
		log.Printf("[sunshine] could not rewrite output_name: %v", err)
	}
}
