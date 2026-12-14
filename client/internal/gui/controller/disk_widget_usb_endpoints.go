package controller

import (
	"fmt"
	"strings"

	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/models"

	"fyne.io/fyne/v2"
)

// USB endpoint budget of a USBridge KVM (models.USBEndpointsInfo, from
// /api/device/info): the WalnutPi ZeroW's musb has 4 IN + 4 OUT, and a
// gadget function left without one takes keyboard and mouse off the bus
// with it. The meter above the dashboard shows what each function takes;
// turning a device on that doesn't fit explains why instead of asking.

// setAgentUSBEndpoints records the budget from /api/device/info (nil: the
// KVM reports none, nothing is limited) and updates the meter.
func (dw *DiskWidget) setAgentUSBEndpoints(info *models.USBEndpointsInfo) {
	if dw == nil {
		return
	}
	dw.usbEndpoints = info
	dw.syncEndpointMeter()
}

func endpointKindLabel(kind string) string {
	if l, ok := i18n.Current.DevicesUSBEndpointKinds[kind]; ok && l != "" {
		return l
	}
	if l, ok := i18n.EN().DevicesUSBEndpointKinds[kind]; ok {
		return l
	}
	return kind
}

// syncEndpointMeter shows the gadget's functions in the meter, the same
// kinds merged (two drives: "Drive ×2").
func (dw *DiskWidget) syncEndpointMeter() {
	if dw.dashboardEndpointMeter == nil {
		return
	}
	info := dw.usbEndpoints
	if info == nil {
		dw.dashboardEndpointMeter.Set(0, 0, nil)
		return
	}
	type agg struct {
		use   view.EndpointUse
		count int
	}
	var order []string
	byKind := map[string]*agg{}
	for _, f := range info.Functions {
		kind := f.Kind
		if kind == "mouse_relative" || kind == "mouse_absolute" {
			kind = "mouse_absolute" // one "Mouse" entry
		}
		a, ok := byKind[kind]
		if !ok {
			a = &agg{use: view.EndpointUse{Kind: f.Kind, Label: endpointKindLabel(f.Kind)}}
			byKind[kind] = a
			order = append(order, kind)
		}
		a.use.In += f.In
		a.use.Out += f.Out
		a.count++
	}
	uses := make([]view.EndpointUse, 0, len(order))
	for _, k := range order {
		a := byKind[k]
		if a.count > 1 {
			a.use.Label = fmt.Sprintf("%s ×%d", a.use.Label, a.count)
		}
		uses = append(uses, a.use)
	}
	dw.dashboardEndpointMeter.Set(info.Budget.In, info.Budget.Out, uses)
}

// endpointCostKey is the costs[] key of what turning drive on adds to the
// gadget, "" for things outside it (video, capture-card sound, the
// client's own devices).
func (dw *DiskWidget) endpointCostKey(drive DriveItem) string {
	switch {
	case drive.IsKeyboard:
		return "keyboard"
	case drive.IsMouse:
		if strings.EqualFold(drive.MouseType, "mouse") || strings.EqualFold(drive.MouseType, "relative") {
			return "mouse_relative"
		}
		return "mouse_absolute"
	case drive.IsGamepad:
		if dw.virtualPads() || strings.EqualFold(drive.GamepadMode, "xinput") {
			return "" // over the stream / raw_gadget alone on the port
		}
		return "gamepad"
	case drive.IsRNDIS:
		if drive.RNDISMode == rndisModeUSBSetup {
			return "setup_net"
		}
		return "rndis"
	case drive.IsUSBAudio:
		if drive.USBAudioMode == "uac2" {
			return "usbaudio_uac2"
		}
		return "usbaudio_uac1"
	case drive.IsUplink:
		// The client's microphone, MIDI inputs and cameras become gadget
		// functions on a USBridge KVM (mic_port / midi_port / uvc_port).
		switch {
		case drive.UplinkKey == uplinkMicKey:
			return "microphone"
		case strings.HasPrefix(drive.UplinkKey, "midi:"):
			return "midi"
		case strings.HasPrefix(drive.UplinkKey, uplinkCameraPrefix):
			return "uvc"
		}
		return ""
	case drive.IsVideo, drive.IsAudio, drive.IsPenTablet, drive.IsUSBPassthrough:
		return ""
	case isDashboardBackupDrive(drive):
		return "mtp"
	}
	if drive.LocalDrive != nil || drive.DiskInfo != nil || drive.Source == "api" || drive.Source == "local" || drive.Source == "user" {
		return "drive"
	}
	return ""
}

// endpointCost is what turning drive on would take from the KVM's
// endpoints now; ok is false when it takes none of them (outside the gadget,
// or no budget reported). shared: a MIDI input next to the MIDI port already
// on the bus, free of charge.
func (dw *DiskWidget) endpointCost(drive DriveItem) (cost models.USBEndpointCount, shared, ok bool) {
	info := dw.usbEndpoints
	key := dw.endpointCostKey(drive)
	if info == nil || key == "" {
		return cost, false, false
	}
	switch key {
	case "midi":
		for _, f := range info.Functions {
			if f.Kind == "midi" {
				return cost, true, true
			}
		}
	case "uvc":
		for _, f := range info.Functions {
			if f.Kind == "uvc" {
				return cost, true, true
			}
		}
	case "microphone":
		// Into the USB sound card already in the gadget: one more IN.
		for _, f := range info.Functions {
			if f.Kind == "usbaudio" {
				return models.USBEndpointCount{In: 1}, false, true
			}
		}
		if c, ok := info.Costs["microphone_alone"]; ok {
			return c, false, true
		}
	}
	cost, ok = info.Costs[key]
	return cost, false, ok
}

// endpointsInUse lists the functions holding endpoints, "Drive (1 IN + 1 OUT)".
func (dw *DiskWidget) endpointsInUse(sep, format string) string {
	var used []string
	for _, f := range dw.usbEndpoints.Functions {
		if f.In == 0 && f.Out == 0 {
			continue
		}
		used = append(used, fmt.Sprintf(format, endpointKindLabel(f.Kind), endpointCountText(models.USBEndpointCount{In: f.In, Out: f.Out})))
	}
	return strings.Join(used, sep)
}

// endpointRoom: whether cost fits what is free, replacing given back first,
// and what is free.
func (dw *DiskWidget) endpointRoom(cost models.USBEndpointCount, replacing string) (bool, models.USBEndpointCount) {
	info := dw.usbEndpoints
	free := info.Free()
	if replacing != "" {
		for _, f := range info.Functions {
			if f.Kind == replacing {
				free.In += f.In
				free.Out += f.Out
			}
		}
	}
	fits := cost.In <= free.In && cost.Out <= free.Out
	free.In, free.Out = max(free.In, 0), max(free.Out, 0)
	return fits, free
}

// refuseForEndpoints shows why drive can't be turned on and reports true
// when the KVM has no endpoints left for it. replacing is a function kind
// (usbaudio) whose endpoints the change gives back first, "" for none.
func (dw *DiskWidget) refuseForEndpoints(drive DriveItem, replacing string) bool {
	cost, shared, ok := dw.endpointCost(drive)
	if !ok || shared {
		return false
	}
	fits, free := dw.endpointRoom(cost, replacing)
	if fits {
		return false
	}
	key := dw.endpointCostKey(drive)
	name := strings.TrimSpace(drive.Name)
	if name == "" {
		kind := key
		if strings.HasPrefix(kind, "usbaudio_") {
			kind = "usbaudio"
		}
		name = endpointKindLabel(kind)
	}
	msg := fmt.Sprintf(i18n.Current.DevicesUSBEndpointsNoRoom, name, endpointCountText(cost), endpointCountText(free), dw.endpointsInUse("\n", "• %s — %s"))
	if dw.window != nil {
		view.ShowChromeActionDialog(dw.window, i18n.Current.DevicesUSBEndpointsNoRoomTitle, msg, "", nil)
	}
	return true
}

// newEndpointChip is the "1 IN · 1 OUT" plaque for drive's row, with a
// note on hover; nil where the device takes nothing from the KVM's
// endpoints or the KVM reports no budget.
func (dw *DiskWidget) newEndpointChip(drive DriveItem) fyne.CanvasObject {
	cost, shared, ok := dw.endpointCost(drive)
	if !ok {
		return nil
	}
	info := dw.usbEndpoints
	if shared {
		return view.NewEndpointChip(0, 0, i18n.Current.DevicesUSBEndpointsChipShared, false)
	}
	replacing := ""
	if drive.IsUSBAudio {
		replacing = "usbaudio"
	}
	fits, free := dw.endpointRoom(cost, replacing)
	if !drive.IsMounted && !fits {
		tip := fmt.Sprintf(i18n.Current.DevicesUSBEndpointsChipNoRoom, endpointCountText(cost), endpointCountText(free), dw.endpointsInUse(", ", "%s (%s)"))
		return view.NewEndpointChip(cost.In, cost.Out, tip, true)
	}
	tip := fmt.Sprintf(i18n.Current.DevicesUSBEndpointsChipTip, endpointCountText(cost), info.Budget.In, info.Budget.Out, endpointCountText(info.Free()))
	return view.NewEndpointChip(cost.In, cost.Out, tip, false)
}

// endpointCountText: "1 IN + 1 OUT", "2 IN", "1 OUT".
func endpointCountText(c models.USBEndpointCount) string {
	switch {
	case c.In > 0 && c.Out > 0:
		return fmt.Sprintf("%d IN + %d OUT", c.In, c.Out)
	case c.Out > 0:
		return fmt.Sprintf("%d OUT", c.Out)
	default:
		return fmt.Sprintf("%d IN", c.In)
	}
}
