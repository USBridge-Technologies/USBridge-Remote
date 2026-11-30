package controller

import (
	"fmt"
	"testing"

	"usbridge-client/internal/service"
)

type recordingMouseInput struct {
	recordingInput
}

var _ service.MoonlightInputSender = (*recordingMouseInput)(nil)

func (r *recordingMouseInput) SendMoonlightControllerArrival(uint16, uint16, uint8, uint32, uint16) {}

func (r *recordingMouseInput) SendMoonlightMousePosition(x, y, refW, refH int16) {
	r.record(fmt.Sprintf("pos %d,%d", x, y))
}

func (r *recordingMouseInput) SendMoonlightMouseButton(action int8, button int) {
	dir := "press"
	if action == service.LiMouseButtonRelease {
		dir = "release"
	}
	r.record(fmt.Sprintf("btn %s %d", dir, button))
}

func TestAbsoluteButtonPositionsBeforePress(t *testing.T) {
	t.Run("PressAbsoluteButton moves before press and syncs after", func(t *testing.T) {
		rec := &recordingMouseInput{}
		vw := &VideoWidget{videoClient: rec}
		vw.PressAbsoluteButton(1, 16000, 12000)
		rec.waitSent(t,
			"pos 16000,12000",
			"btn press 1",
			"pos 16000,12000",
		)
	})

	t.Run("ClickAbsoluteButton moves before press and syncs after press and release", func(t *testing.T) {
		rec := &recordingMouseInput{}
		vw := &VideoWidget{videoClient: rec}
		vw.ClickAbsoluteButton(1, 16000, 12000)
		rec.waitSent(t,
			"pos 16000,12000",
			"btn press 1",
			"pos 16000,12000",
			"btn release 1",
			"pos 16000,12000",
		)
	})
}
