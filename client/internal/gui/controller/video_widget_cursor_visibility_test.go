package controller

import (
	"testing"

	"usbridge-client/internal/api/moonlight"
)

func TestCursorVisibility_SoftwareAgentControlsHostNotLocal(t *testing.T) {
	rec := &recordingInput{}
	vw := &VideoWidget{
		videoClient:     rec,
		isStreaming:     true,
		hostCursorShown: true,
		showMouseCursor: true,
	}
	vw.SetAgentEnvironment("windows", "")

	// Default Show Mouse = true: host draws cursor, local cursor stays visible.
	vw.SetShowMouseCursor(true)
	if show, ok := moonlight.DisplayCursor(); !ok || !show {
		t.Fatalf("DisplayCursor() = (%v, %v), want (true, true)", show, ok)
	}
	if vw.ShouldHideLocalCursor() {
		t.Fatal("ShouldHideLocalCursor() = true on software agent, want false")
	}

	// Toggling Show Mouse OFF on software agent: records usbridgeDisplayCursor=0,
	// keeps local cursor visible, and sends Ctrl+Alt+Shift+N to the host.
	vw.SetShowMouseCursor(false)
	if show, ok := moonlight.DisplayCursor(); !ok || show {
		t.Fatalf("DisplayCursor() = (%v, %v), want (false, true)", show, ok)
	}
	if vw.ShouldHideLocalCursor() {
		t.Fatal("ShouldHideLocalCursor() = true on software agent with show=false, want false")
	}
	if vw.hostCursorShown {
		t.Fatal("hostCursorShown remained true after SetShowMouseCursor(false)")
	}
	rec.waitSent(t,
		"key down 0xA2 mods=0x02",
		"key down 0xA4 mods=0x06",
		"key down 0xA0 mods=0x07",
		"key down 0x4E mods=0x07",
		"key up 0x4E mods=0x07",
		"key up 0xA0 mods=0x06",
		"key up 0xA4 mods=0x02",
		"key up 0xA2 mods=0x00",
	)

	// Toggling Show Mouse back ON: records usbridgeDisplayCursor=1 and toggles host back.
	vw.SetShowMouseCursor(true)
	if show, ok := moonlight.DisplayCursor(); !ok || !show {
		t.Fatalf("DisplayCursor() = (%v, %v), want (true, true)", show, ok)
	}
	if !vw.hostCursorShown {
		t.Fatal("hostCursorShown remained false after SetShowMouseCursor(true)")
	}
	rec.waitSent(t,
		"key down 0xA2 mods=0x02",
		"key down 0xA4 mods=0x06",
		"key down 0xA0 mods=0x07",
		"key down 0x4E mods=0x07",
		"key up 0x4E mods=0x07",
		"key up 0xA0 mods=0x06",
		"key up 0xA4 mods=0x02",
		"key up 0xA2 mods=0x00",
	)
}

func TestCursorVisibility_HardwareKVMControlsLocalNotHost(t *testing.T) {
	rec := &recordingInput{}
	vw := &VideoWidget{
		videoClient:     rec,
		isStreaming:     true,
		hostCursorShown: true,
		showMouseCursor: true,
	}
	vw.SetAgentEnvironment("usbridge", "")

	// Show Mouse = true: local cursor visible, host cursor param stays true.
	vw.SetShowMouseCursor(true)
	if show, ok := moonlight.DisplayCursor(); !ok || !show {
		t.Fatalf("DisplayCursor() = (%v, %v), want (true, true)", show, ok)
	}
	if vw.ShouldHideLocalCursor() {
		t.Fatal("ShouldHideLocalCursor() = true when show=true, want false")
	}

	// Show Mouse = false on hardware KVM: hides LOCAL cursor, keeps
	// usbridgeDisplayCursor=1, and does NOT send Ctrl+Alt+Shift+N to the host.
	vw.SetShowMouseCursor(false)
	if show, ok := moonlight.DisplayCursor(); !ok || !show {
		t.Fatalf("DisplayCursor() = (%v, %v), want (true, true) on KVM", show, ok)
	}
	if !vw.ShouldHideLocalCursor() {
		t.Fatal("ShouldHideLocalCursor() = false on KVM with show=false while streaming, want true")
	}
	rec.waitSent(t) // nothing sent to host

	// Outside of streaming, local cursor is not hidden.
	vw.isStreaming = false
	if vw.ShouldHideLocalCursor() {
		t.Fatal("ShouldHideLocalCursor() = true while not streaming, want false")
	}
}

func TestCursorVisibility_SetAgentEnvironmentResyncsDisplayCursor(t *testing.T) {
	// Startup calls SetShowMouseCursor before agentOS is known (treated as KVM).
	// Once SetAgentEnvironment identifies a software agent or switches back to KVM,
	// moonlight.DisplayCursor must immediately match the active target type.
	vw := &VideoWidget{}
	vw.SetShowMouseCursor(false)
	if show, ok := moonlight.DisplayCursor(); !ok || !show {
		t.Fatalf("before agentOS known: DisplayCursor() = (%v, %v), want (true, true)", show, ok)
	}

	vw.SetAgentEnvironment("windows", "")
	if show, ok := moonlight.DisplayCursor(); !ok || show {
		t.Fatalf("after SetAgentEnvironment(windows): DisplayCursor() = (%v, %v), want (false, true)", show, ok)
	}

	vw.SetAgentEnvironment("usbridge", "")
	if show, ok := moonlight.DisplayCursor(); !ok || !show {
		t.Fatalf("after SetAgentEnvironment(usbridge): DisplayCursor() = (%v, %v), want (true, true)", show, ok)
	}
}
