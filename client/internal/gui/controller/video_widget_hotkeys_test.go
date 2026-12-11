package controller

import (
	"testing"
	"time"

	"fyne.io/fyne/v2/test"
)

func TestHotkeyMic_ConsumesAndTriggersToggle(t *testing.T) {
	app := test.NewApp()
	defer app.Quit()

	vw := &VideoWidget{}
	called := 0
	vw.SetHotkeyActions(HotkeyActions{
		ToggleMic: func() { called++ },
	})

	// Hold Ctrl + Shift + Alt (hotkeyModsMask = 1|2|4).
	vw.keyboardModifierState.Store(hotkeyModsMask)

	if !vw.handleHotkeyVK(vkHotkeyMic) {
		t.Fatal("expected Ctrl+Alt+Shift+I KeyDown to be consumed")
	}
	if !vw.hotkeysHeld[vkHotkeyMic] {
		t.Fatal("expected vkHotkeyMic to be recorded in hotkeysHeld")
	}
	if !vw.consumeHotkeyUpVK(vkHotkeyMic) {
		t.Fatal("expected Ctrl+Alt+Shift+I KeyUp to be consumed")
	}
	if vw.hotkeysHeld[vkHotkeyMic] {
		t.Fatal("expected vkHotkeyMic to be cleared from hotkeysHeld after KeyUp")
	}
	deadline := time.Now().Add(time.Second)
	for called == 0 && time.Now().Before(deadline) {
		time.Sleep(5 * time.Millisecond)
	}
	if called != 1 {
		t.Fatalf("ToggleMic called %d times, want 1", called)
	}

	// Without all three modifiers, I should pass through to the host.
	vw.keyboardModifierState.Store(1 | 2)
	if vw.handleHotkeyVK(vkHotkeyMic) {
		t.Fatal("expected Ctrl+Shift+I without Alt not to be consumed")
	}
	if called != 1 {
		t.Fatalf("ToggleMic called %d times after non-hotkey, want 1", called)
	}
}
