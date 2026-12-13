//go:build windows

package streamhost

import "log"

// sunshineOutputs is the id/GDI-name pairs of Sunshine's last logged monitor list.
func (b *sunshineBackend) sunshineOutputs() []windowsOutput {
	var out []windowsOutput
	for _, d := range b.windowsDisplayDevices() {
		out = append(out, windowsOutput{id: d.DeviceID, gdi: d.DisplayName})
	}
	return out
}

// rubylightCaptureDevices lists the active physical monitors under their GDI names.
// Sunshine's log, which the Sunshine list comes from, is not Rubylight's.
func rubylightCaptureDevices() []CaptureDevice {
	res, err := runDisplayHelper("list", "-")
	if err != nil || res.Error != "" {
		log.Printf("[rubylight] monitor list: %v %s", err, res.Error)
		return nil
	}
	var out []CaptureDevice
	for _, m := range res.Monitors {
		if !m.Active || m.Virtual || m.GDIName == "" {
			continue
		}
		out = append(out, CaptureDevice{
			OutputName:  m.GDIName,
			DisplayName: m.Name,
			GDIName:     m.GDIName,
			Primary:     m.Primary,
			Width:       int(m.Width),
			Height:      int(m.Height),
		})
	}
	return out
}
