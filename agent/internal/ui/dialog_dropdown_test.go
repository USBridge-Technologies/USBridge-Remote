package ui

import (
	"strings"
	"testing"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/test"
)

func TestDialogDropdown_EllipsizesLongLabelInNarrowCard(t *testing.T) {
	test.NewApp()
	dd := newDialogDropdown(
		[]string{streamerChannelReleaseLabel, streamerChannelTestLabel},
		streamerChannelTestLabel,
		nil,
	)
	const narrowW = float32(140)
	dd.Resize(fyne.NewSize(narrowW, dialogDropdownHeight))

	if dd.Selected != streamerChannelTestLabel {
		t.Fatalf("Selected mutated to %q, want %q", dd.Selected, streamerChannelTestLabel)
	}
	if !strings.HasSuffix(dd.label.Text, "…") {
		t.Fatalf("label.Text = %q, expected ellipsis truncation at width %.0f", dd.label.Text, narrowW)
	}
	measured := fyne.MeasureText(dd.label.Text, dd.label.TextSize, dd.label.TextStyle).Width
	if maxW := narrowW - 32; measured > maxW {
		t.Fatalf("label width %.1f exceeds available %.1f (text=%q)", measured, maxW, dd.label.Text)
	}
}
