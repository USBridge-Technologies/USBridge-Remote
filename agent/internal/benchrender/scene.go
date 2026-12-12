package benchrender

import (
	"fmt"
	"math"
	"time"
)

// glDraw is the minimal OpenGL 1.1 fixed-function drawing surface shared by
// render_other.go (go-gl) and render_windows.go (opengl32.dll).
// All coordinates are in window pixels (origin top-left, y down).
// No float arguments are used in any method so Windows can call opengl32.dll
// directly via LazyProc.Call without ABI float-register marshaling.
type glDraw interface {
	BeginFrame(w, h int)
	SetBlend(enable bool)
	LoadTextureRGBA(w, h int, pix []byte) uint32
	BindTexture(tex uint32)
	BeginQuads()
	BeginTriangles()
	BeginLines()
	End()
	Color4(r, g, b, a uint8)
	TexCoord2(u, v float32)
	Vertex2(x, y int32)
}

type rgba struct{ r, g, b, a uint8 }

type scenePalette struct {
	skyTop, skyMid, skyHorizon, horizonGlow rgba
	sunTop, sunBot                          rgba
	mtnFill, mtnEdgeA, mtnEdgeB             rgba
	groundFill, roadFill                    rgba
	roadEdge, laneDiv, gridLine             rgba
	palmTrunk, palmFrond, obeliskA, obeliskB rgba
	playerBody, playerTrim, playerTail      rgba
	star                                    rgba
}

var normalPalette = scenePalette{
	skyTop:      rgba{5, 2, 16, 255},
	skyMid:      rgba{22, 7, 48, 255},
	skyHorizon:  rgba{72, 14, 86, 255},
	horizonGlow: rgba{210, 40, 140, 255},
	sunTop:      rgba{255, 232, 75, 255},
	sunBot:      rgba{255, 32, 130, 255},
	mtnFill:     rgba{15, 7, 34, 255},
	mtnEdgeA:    rgba{0, 225, 255, 255},
	mtnEdgeB:    rgba{230, 45, 175, 255},
	groundFill:  rgba{8, 4, 22, 255},
	roadFill:    rgba{6, 5, 16, 255},
	roadEdge:    rgba{255, 34, 170, 255},
	laneDiv:     rgba{0, 240, 255, 255},
	gridLine:    rgba{125, 45, 210, 255},
	palmTrunk:   rgba{220, 45, 165, 255},
	palmFrond:   rgba{0, 238, 255, 255},
	obeliskA:    rgba{255, 36, 175, 255},
	obeliskB:    rgba{0, 235, 255, 255},
	playerBody:  rgba{30, 34, 48, 255},
	playerTrim:  rgba{0, 240, 255, 255},
	playerTail:  rgba{255, 40, 70, 255},
	star:        rgba{160, 220, 255, 220},
}

var matrixFlashPalette = scenePalette{
	skyTop:      rgba{0, 0, 0, 255},
	skyMid:      rgba{0, 18, 8, 255},
	skyHorizon:  rgba{0, 48, 20, 255},
	horizonGlow: rgba{0, 255, 110, 255},
	sunTop:      rgba{240, 255, 240, 255},
	sunBot:      rgba{0, 255, 100, 255},
	mtnFill:     rgba{0, 10, 4, 255},
	mtnEdgeA:    rgba{0, 255, 110, 255},
	mtnEdgeB:    rgba{180, 255, 200, 255},
	groundFill:  rgba{0, 6, 3, 255},
	roadFill:    rgba{0, 0, 0, 255},
	roadEdge:    rgba{0, 255, 110, 255},
	laneDiv:     rgba{255, 255, 255, 255},
	gridLine:    rgba{0, 160, 70, 255},
	palmTrunk:   rgba{0, 220, 95, 255},
	palmFrond:   rgba{190, 255, 210, 255},
	obeliskA:    rgba{0, 255, 110, 255},
	obeliskB:    rgba{255, 255, 255, 255},
	playerBody:  rgba{8, 20, 12, 255},
	playerTrim:  rgba{0, 255, 110, 255},
	playerTail:  rgba{255, 255, 255, 255},
	star:        rgba{0, 255, 110, 220},
}

var invertFlashPalette = scenePalette{
	skyTop:      rgba{215, 245, 255, 255},
	skyMid:      rgba{160, 225, 255, 255},
	skyHorizon:  rgba{255, 185, 235, 255},
	horizonGlow: rgba{255, 255, 255, 255},
	sunTop:      rgba{20, 10, 45, 255},
	sunBot:      rgba{180, 20, 110, 255},
	mtnFill:     rgba{235, 245, 255, 255},
	mtnEdgeA:    rgba{20, 10, 60, 255},
	mtnEdgeB:    rgba{210, 20, 120, 255},
	groundFill:  rgba{225, 235, 250, 255},
	roadFill:    rgba{20, 12, 40, 255},
	roadEdge:    rgba{255, 30, 150, 255},
	laneDiv:     rgba{0, 245, 255, 255},
	gridLine:    rgba{90, 60, 180, 255},
	palmTrunk:   rgba{190, 20, 120, 255},
	palmFrond:   rgba{15, 110, 190, 255},
	obeliskA:    rgba{180, 20, 120, 255},
	obeliskB:    rgba{10, 120, 200, 255},
	playerBody:  rgba{240, 248, 255, 255},
	playerTrim:  rgba{255, 20, 140, 255},
	playerTail:  rgba{255, 30, 60, 255},
	star:        rgba{20, 10, 60, 200},
}

type cutMode int

const (
	cutNone cutMode = iota
	cutSnowWinter
	cutDayAerial
	cutBumperCam
	cutSnowBumper
	cutNightAerial
)

const (
	biomeDurationSec = 10.0
	biomeFadeSec     = 1.6
	cutPeriodSec     = 10.0
)

// biomeBlend returns the current and previous biome (0=Night, 1=Snow, 2=Desert),
// the smooth cross-fade factor [0..1] into the current biome, and seconds until next change.
func biomeBlend(t float64) (cur, prev int, blend float64, nextSec float64) {
	idx := int(t / biomeDurationSec)
	phase := math.Mod(t, biomeDurationSec)
	cur = idx % 3
	prev = (idx - 1 + 3) % 3
	if idx == 0 || phase >= biomeFadeSec {
		blend = 1.0
	} else {
		u := phase / biomeFadeSec
		blend = u * u * (3 - 2*u) // smoothstep
	}
	return cur, prev, blend, biomeDurationSec - phase
}

func activeCut(t float64) (cutMode, float64) {
	cur, _, _, nextSec := biomeBlend(t)
	switch cur {
	case 1:
		return cutSnowWinter, nextSec
	case 2:
		return cutDayAerial, nextSec
	default:
		return cutNone, nextSec
	}
}

func (m cutMode) label() string {
	switch m {
	case cutSnowWinter:
		return "BIOME:SNOW"
	case cutBumperCam:
		return "NIGHT:BUMPER"
	case cutDayAerial:
		return "BIOME:DESERT"
	case cutSnowBumper:
		return "SNOW:BUMPER"
	case cutNightAerial:
		return "NIGHT:AERIAL"
	default:
		return "BIOME:NIGHT"
	}
}

func lerpU8(a, b uint8, t float64) uint8 {
	if t <= 0 {
		return a
	}
	if t >= 1 {
		return b
	}
	return uint8(float64(a) + (float64(b)-float64(a))*t)
}

func lerpColor(a, b rgba, t float64) rgba {
	return rgba{lerpU8(a.r, b.r, t), lerpU8(a.g, b.g, t), lerpU8(a.b, b.b, t), lerpU8(a.a, b.a, t)}
}

const ftHistLen = 180

// sceneState holds frame timing, simulation state, and FPS telemetry across frames.
type sceneState struct {
	start     time.Time
	lastFrame time.Time
	frameIdx  uint64
	emaMs     float64
	ftHistory [ftHistLen]float64
	ftHead    int
	dropCount int64
	plate     string
	racer     *racerSim
	assets    *racerAssets
}

func newSceneState() *sceneState {
	now := time.Now()
	s := &sceneState{start: now, lastFrame: now, emaMs: 8.3, plate: "USBRIDGE", racer: newRacerSim(), assets: &racerAssets{}}
	for i := range s.ftHistory {
		s.ftHistory[i] = 8.3
	}
	return s
}

func (s *sceneState) render(g glDraw, w, h, targetFPS int, now time.Time) {
	if w <= 0 || h <= 0 {
		return
	}
	dt := now.Sub(s.lastFrame).Seconds()
	s.lastFrame = now
	if dt > 0 && dt < 0.5 {
		ms := dt * 1000.0
		s.emaMs = s.emaMs*0.92 + ms*0.08
		s.ftHistory[s.ftHead%ftHistLen] = ms
		s.ftHead++
		if targetFPS > 0 && s.frameIdx > 10 && ms > (1000.0/float64(targetFPS))*1.5 {
			s.dropCount++
		}
	}
	s.frameIdx++
	t := now.Sub(s.start).Seconds()
	s.racer.advanceTo(t)

	g.BeginFrame(w, h)
	g.SetBlend(true)

	sx := float64(w) / 1920.0
	sy := float64(h) / 1080.0

	hudH := int32(math.Round(topHudHeight * sy))
	metaY := int32(math.Round(metaBarY * sy))
	sceneTop := hudH
	sceneBot := metaY

	cut, nextCutSec := activeCut(t)

	// 1. Main js-racer-turbo Scene (clipped between sceneTop and sceneBot).
	s.racer.render(g, s.assets, w, sceneTop, sceneBot, cut, t, s.plate)

	// 2. Top HUD strip (solid dark bar + crisp monospace telemetry).
	renderTopHUD(g, w, h, hudH, sx, sy, targetFPS, s.emaMs, s.plate)

	// 3. Bottom metadata strip + live frametime graph + strictly binary full-width barcode.
	s.renderBottomPanel(g, w, h, metaY, sx, sy, targetFPS, now)
}

func fillRect(g glDraw, x0, y0, x1, y1 int32, c rgba) {
	g.Color4(c.r, c.g, c.b, c.a)
	g.BeginQuads()
	g.Vertex2(x0, y0)
	g.Vertex2(x1, y0)
	g.Vertex2(x1, y1)
	g.Vertex2(x0, y1)
	g.End()
}

func fillGradV(g glDraw, x0, y0, x1, y1 int32, top, bot rgba) {
	g.BeginQuads()
	g.Color4(top.r, top.g, top.b, top.a)
	g.Vertex2(x0, y0)
	g.Vertex2(x1, y0)
	g.Color4(bot.r, bot.g, bot.b, bot.a)
	g.Vertex2(x1, y1)
	g.Vertex2(x0, y1)
	g.End()
}

func drawThickLine(g glDraw, x0, y0, x1, y1, halfW float64, c rgba) {
	dx, dy := x1-x0, y1-y0
	l := math.Hypot(dx, dy)
	if l < 0.5 {
		return
	}
	nx, ny := -dy/l*halfW, dx/l*halfW
	g.Color4(c.r, c.g, c.b, c.a)
	g.BeginQuads()
	g.Vertex2(int32(math.Round(x0+nx)), int32(math.Round(y0+ny)))
	g.Vertex2(int32(math.Round(x1+nx)), int32(math.Round(y1+ny)))
	g.Vertex2(int32(math.Round(x1-nx)), int32(math.Round(y1-ny)))
	g.Vertex2(int32(math.Round(x0-nx)), int32(math.Round(y0-ny)))
	g.End()
}

func fillQuad(g glDraw, x0, y0, x1, y1, x2, y2, x3, y3 float64, c rgba) {
	g.Color4(c.r, c.g, c.b, c.a)
	g.BeginQuads()
	g.Vertex2(int32(math.Round(x0)), int32(math.Round(y0)))
	g.Vertex2(int32(math.Round(x1)), int32(math.Round(y1)))
	g.Vertex2(int32(math.Round(x2)), int32(math.Round(y2)))
	g.Vertex2(int32(math.Round(x3)), int32(math.Round(y3)))
	g.End()
}

func renderTopHUD(g glDraw, w, h int, hudH int32, sx, sy float64, targetFPS int, emaMs float64, plate string) {
	fillRect(g, 0, 0, int32(w), hudH, rgba{8, 8, 16, 255})
	fillRect(g, 0, hudH-2, int32(w), hudH, rgba{0, 210, 255, 190})

	scale := int(math.Max(1, math.Round(2.0*sy)))
	textY := (int(hudH) - 7*scale) / 2
	pad := int(math.Round(20 * sx))

	drawText(g, "USBRIDGE BENCHMARK - RETROWAVE ENCODER STRESS TEST", pad, textY, scale, 220, 240, 255, 255)

	actualFPS := 0.0
	if emaMs > 0 {
		actualFPS = 1000.0 / emaMs
	}
	tag := "STRESS: 48 CARS"
	if plate != "" {
		tag = "STREAMER: " + plate
	}
	right := fmt.Sprintf("%dx%d @ %d FPS | ACTUAL: %.1f FPS | FRAME: %.1f ms | %s",
		w, h, targetFPS, actualFPS, emaMs, tag)
	rx := w - pad - textWidth(right, scale)
	if rx > pad {
		drawText(g, right, rx, textY, scale, 0, 230, 255, 255)
	}
}

func (s *sceneState) renderBottomPanel(g glDraw, w, h int, metaY int32, sx, sy float64, targetFPS int, now time.Time) {
	// Solid black background from metaY to bottom of window — strictly isolated from scene effects.
	fillRect(g, 0, metaY, int32(w), int32(h), rgba{0, 0, 0, 255})

	scale := int(math.Max(1, math.Round(2.0*sy)))
	metaPad := int(math.Round(20 * sx))
	metaH := int32(math.Round(metaBarHeight * sy))
	barTop := metaY + int32(math.Round(4*sy))
	barBot := metaY + metaH - int32(math.Round(4*sy))

	// Compute min/max frametime across history
	minFt, maxFt := s.ftHistory[0], s.ftHistory[0]
	for _, v := range s.ftHistory {
		if v < minFt {
			minFt = v
		}
		if v > maxFt {
			maxFt = v
		}
	}

	line1Y := int(metaY) + int(math.Round(10*sy))
	line2Y := line1Y + 7*scale + int(math.Round(10*sy))
	jitterMs := maxFt - minFt
	meta1 := fmt.Sprintf("FRAME: %08d | TIMESTAMP: %s | HOST JITTER: %4.1f ms | DROPS: %d",
		s.frameIdx, now.Format("15:04:05.000"), jitterMs, s.dropCount)
	meta2 := fmt.Sprintf("FT: %4.1f ms | MIN/MAX: %4.1f / %4.1f ms | FPS: %5.1f",
		s.emaMs, minFt, maxFt, 1000.0/math.Max(0.1, s.emaMs))
	drawText(g, meta1, metaPad, line1Y, scale, 215, 230, 242, 255)
	drawText(g, meta2, metaPad, line2Y, scale, 0, 225, 255, 255)

	// Live Frametime Graph on the right half of the metadata strip
	gx0 := int32(float64(w) * 0.52)
	gx1 := int32(w - metaPad)
	gw := gx1 - gx0
	gh := barBot - barTop
	if gw > 40 && gh > 12 {
		// Dark graph box + subtle border
		fillRect(g, gx0, barTop, gx1, barBot, rgba{10, 14, 24, 255})
		g.BeginLines()
		g.Color4(0, 180, 220, 120)
		g.Vertex2(gx0, barTop)
		g.Vertex2(gx1, barTop)
		g.Vertex2(gx1, barBot)
		g.Vertex2(gx0, barBot)
		g.Vertex2(gx0, barTop)
		g.Vertex2(gx0, barBot)
		g.Vertex2(gx1, barTop)
		g.Vertex2(gx1, barBot)
		g.End()

		targetMs := 1000.0 / float64(targetFPS)
		maxScaleMs := math.Max(targetMs*2.2, 20.0)
		if maxFt > maxScaleMs {
			maxScaleMs = math.Min(maxFt*1.15, 60.0)
		}

		// Target frametime horizontal reference line
		refY := barBot - int32(math.Round((targetMs/maxScaleMs)*float64(gh)))
		if refY > barTop && refY < barBot {
			g.BeginLines()
			g.Color4(80, 255, 160, 110)
			g.Vertex2(gx0+1, refY)
			g.Vertex2(gx1-1, refY)
			g.End()
		}

		// Frametime bars + sparkline
		barW := float64(gw-4) / ftHistLen
		g.BeginQuads()
		for i := 0; i < ftHistLen; i++ {
			idx := (s.ftHead + i) % ftHistLen
			ms := s.ftHistory[idx]
			frac := ms / maxScaleMs
			if frac > 1.0 {
				frac = 1.0
			}
			bh := int32(math.Max(1, math.Round(frac*float64(gh-2))))
			bx0 := gx0 + 2 + int32(float64(i)*barW)
			bx1 := gx0 + 2 + int32(float64(i+1)*barW)
			if bx1 <= bx0 {
				bx1 = bx0 + 1
			}
			if ms > targetMs*1.6 {
				g.Color4(255, 65, 110, 220) // spike
			} else {
				g.Color4(0, 220, 255, 195)
			}
			g.Vertex2(bx0, barBot-bh)
			g.Vertex2(bx1, barBot-bh)
			g.Vertex2(bx1, barBot-1)
			g.Vertex2(bx0, barBot-1)
		}
		g.End()

		gLabel := fmt.Sprintf("FRAMETIME (0-%.0fms)", maxScaleMs)
		drawText(g, gLabel, int(gx0)+int(6*sx), int(barTop)+int(4*sy), int(math.Max(1, float64(scale-1))), 160, 200, 220, 200)
	}

	// Strictly binary (#000000 / #FFFFFF) full-width time barcode
	g.SetBlend(false)
	bits := barcodeBits(now)
	for i, white := range bits {
		b := barcodeBox(i, w, h)
		col := rgba{0, 0, 0, 255}
		if white {
			col = rgba{255, 255, 255, 255}
		}
		fillRect(g, int32(b.x), int32(b.y), int32(b.x+b.w), int32(b.y+b.h), col)
	}
	g.SetBlend(true)
}
