package benchrender

import (
	"bytes"
	_ "embed"
	"image"
	"image/draw"
	_ "image/png"
	"math"
	"math/rand"
)

// Embedded sprite sheets adapted from js-racer-turbo (CC BY 4.0).
//
//go:embed assets/ambient.png
var ambientPNG []byte

//go:embed assets/ambient_day.png
var ambientDayPNG []byte

//go:embed assets/objects.png
var objectsPNG []byte

//go:embed assets/traffic.png
var trafficPNG []byte

//go:embed assets/player.png
var playerPNG []byte

type spriteRect struct {
	x, y, w, h float64
}

type texAtlas struct {
	id   uint32
	w, h float64
}

type racerAssets struct {
	loaded     bool
	ambient    texAtlas
	ambientDay texAtlas
	objects    texAtlas
	traffic    texAtlas
	player     texAtlas
}

func decodeTexture(g glDraw, pngBytes []byte) texAtlas {
	im, _, err := image.Decode(bytes.NewReader(pngBytes))
	if err != nil {
		return texAtlas{}
	}
	b := im.Bounds()
	rgbaImg := image.NewRGBA(image.Rect(0, 0, b.Dx(), b.Dy()))
	draw.Draw(rgbaImg, rgbaImg.Bounds(), im, b.Min, draw.Src)
	id := g.LoadTextureRGBA(b.Dx(), b.Dy(), rgbaImg.Pix)
	return texAtlas{id: id, w: float64(b.Dx()), h: float64(b.Dy())}
}

func (a *racerAssets) ensureLoaded(g glDraw) {
	if a.loaded {
		return
	}
	a.loaded = true
	a.ambient = decodeTexture(g, ambientPNG)
	a.ambientDay = decodeTexture(g, ambientDayPNG)
	a.objects = decodeTexture(g, objectsPNG)
	a.traffic = decodeTexture(g, trafficPNG)
	a.player = decodeTexture(g, playerPNG)
}

// Sprite coordinates matching the prepared assets.
var (
	// ambient.png (1320x2048)
	sprSky   = spriteRect{20, 20, 1280, 640}
	sprHills = spriteRect{20, 700, 1280, 640}
	sprTrees = spriteRect{20, 1382, 1280, 640}

	// player.png (1600x750)
	sprPlayerLeft           = spriteRect{52, 80, 470, 270}
	sprPlayerStraight       = spriteRect{560, 80, 470, 270}
	sprPlayerRight          = spriteRect{1060, 80, 470, 270}
	sprPlayerUphillLeft     = spriteRect{52, 380, 470, 270}
	sprPlayerUphillStraight = spriteRect{560, 380, 470, 270}
	sprPlayerUphillRight    = spriteRect{1060, 380, 470, 270}

	// traffic.png (1600x440)
	sprTraffic = []spriteRect{
		{22, 35, 232, 144},  // CAR01
		{265, 35, 232, 139}, // CAR02
		{507, 35, 230, 159}, // CAR03
		{750, 35, 232, 125}, // CAR04
		{991, 35, 259, 196}, // TRUCK
		{1260, 35, 298, 367}, // SEMI
	}

	// objects.png (1500x1350) - all 22 items from JSR_SPRITES_MAP.LOW.OBJECTS
	sprStreetlight = spriteRect{578, 744, 319, 590}
	sprPalm        = spriteRect{619, 21, 277, 690}
	sprTree1       = spriteRect{1105, 80, 378, 377}
	sprTree2       = spriteRect{1149, 489, 334, 344}
	sprCactus      = spriteRect{293, 754, 277, 142}
	sprBush1       = spriteRect{346, 904, 223, 212}
	sprBush2       = spriteRect{335, 1124, 235, 212}
	sprDeadTree1   = spriteRect{906, 21, 189, 437}
	sprDeadTree2   = spriteRect{906, 488, 234, 474}
	sprStump       = spriteRect{907, 988, 226, 173}
	sprBoulder1    = spriteRect{1213, 845, 271, 239}
	sprBoulder2    = spriteRect{907, 1187, 224, 147}
	sprBoulder3    = spriteRect{1142, 1094, 342, 240}
	sprBillboards  = []spriteRect{
		{14, 52, 291, 167},   // ITEM_2
		{14, 229, 213, 225},  // ITEM_3
		{14, 463, 232, 226},  // ITEM_4
		{14, 711, 271, 186},  // ITEM_5
		{14, 904, 311, 212},  // ITEM_6
		{14, 1125, 298, 209}, // ITEM_7
		{311, 51, 299, 198},  // ITEM_8
		{320, 258, 290, 248}, // ITEM_9
		{293, 514, 317, 220}, // ITEM_10
	}
	sprPlants = []spriteRect{
		sprPalm, sprTree1, sprTree2, sprCactus, sprBush1, sprBush2,
		sprDeadTree1, sprDeadTree2, sprStump, sprBoulder1, sprBoulder2, sprBoulder3,
	}
)

const (
	racerRoadWidth     = 2000.0
	racerSegmentLength = 450.0
	racerRumbleLength  = 3
	racerLanes         = 4
	racerCameraHeight  = 1000.0
	racerDrawDistance  = 240
	racerFogDensity    = 5.0
	racerSimDt         = 1.0 / 120.0
	racerPlayerScale   = 0.3 / 470.0 // 0.3 * (1 / player.STRAIGHT.w)
)

type projPoint struct {
	worldX, worldY, worldZ    float64
	screenX, screenY, screenW float64
	screenScale               float64
}

type roadSprite struct {
	rect   spriteRect
	offset float64
}

type roadCar struct {
	offset  float64
	z       float64
	sprite  spriteRect
	speed   float64
	percent float64
}

type roadSegment struct {
	index  int
	p1, p2 projPoint
	curve  float64
	color  segColors
	clip   float64
	sprites []roadSprite
	cars    []*roadCar
	looped  bool
}

type segColors struct {
	road, grass, rumble, lane rgba
	hasLane                   bool
}

type racerSim struct {
	simTime     float64
	segments    []roadSegment
	cars        []*roadCar
	trackLength float64

	position    float64
	speed       float64
	maxSpeed    float64
	playerX     float64
	targetX     float64
	steer       float64
	playerZ     float64
	cameraDepth float64

	skyOffset  float64
	hillOffset float64
	treeOffset float64
}

func newRacerSim() *racerSim {
	s := &racerSim{
		maxSpeed:    racerSegmentLength * 60.0,
		cameraDepth: 1.0 / math.Tan((100.0/2.0)*math.Pi/180.0),
	}
	s.playerZ = racerCameraHeight * s.cameraDepth
	s.speed = s.maxSpeed * 0.92
	s.buildRoad()
	s.buildCars()
	return s
}

func (s *racerSim) lastY() float64 {
	if len(s.segments) == 0 {
		return 0
	}
	return s.segments[len(s.segments)-1].p2.worldY
}

func (s *racerSim) addSegment(curve, y float64) {
	n := len(s.segments)
	dark := (n/racerRumbleLength)%2 == 1
	var col segColors
	if n < 3 {
		col = segColors{
			road: rgba{255, 0, 255, 255}, grass: rgba{255, 0, 255, 255},
			rumble: rgba{0, 255, 255, 255}, lane: rgba{255, 0, 255, 255}, hasLane: true,
		}
	} else if dark {
		col = segColors{
			road: rgba{8, 8, 14, 255}, grass: rgba{40, 0, 78, 255},
			rumble: rgba{0, 255, 255, 255}, hasLane: false,
		}
	} else {
		col = segColors{
			road: rgba{10, 10, 18, 255}, grass: rgba{110, 0, 221, 255},
			rumble: rgba{0, 255, 255, 255}, lane: rgba{0, 255, 255, 255}, hasLane: true,
		}
	}
	s.segments = append(s.segments, roadSegment{
		index: n,
		p1:    projPoint{worldY: s.lastY(), worldZ: float64(n) * racerSegmentLength},
		p2:    projPoint{worldY: y, worldZ: float64(n+1) * racerSegmentLength},
		curve: curve,
		color: col,
	})
}

func easeIn(a, b, p float64) float64    { return a + (b-a)*math.Pow(p, 2) }
func easeOut(a, b, p float64) float64   { return a + (b-a)*(1-math.Pow(1-p, 2)) }
func easeInOut(a, b, p float64) float64 { return a + (b-a)*((-math.Cos(p*math.Pi)/2)+0.5) }

func (s *racerSim) addRoad(enter, hold, leave int, curve, y float64) {
	startY := s.lastY()
	endY := startY + y*racerSegmentLength
	total := float64(enter + hold + leave)
	for n := 0; n < enter; n++ {
		s.addSegment(easeIn(0, curve, float64(n)/float64(enter)), easeInOut(startY, endY, float64(n)/total))
	}
	for n := 0; n < hold; n++ {
		s.addSegment(curve, easeInOut(startY, endY, float64(enter+n)/total))
	}
	for n := 0; n < leave; n++ {
		s.addSegment(easeInOut(curve, 0, float64(n)/float64(leave)), easeInOut(startY, endY, float64(enter+hold+n)/total))
	}
}

func (s *racerSim) addStraight(n int)          { s.addRoad(n, n, n, 0, 0) }
func (s *racerSim) addCurve(n int, c, h float64) { s.addRoad(n, n, n, c, h) }
func (s *racerSim) addHill(n int, h float64)     { s.addRoad(n, n, n, 0, h) }
func (s *racerSim) addLowRollingHills(num int, height float64) {
	s.addRoad(num, num, num, 0, height/2)
	s.addRoad(num, num, num, 0, -height)
	s.addRoad(num, num, num, 2, height)
	s.addRoad(num, num, num, 0, 0)
	s.addRoad(num, num, num, -2, height/2)
	s.addRoad(num, num, num, 0, 0)
}
func (s *racerSim) addBumps() {
	s.addRoad(10, 10, 10, 0, 5)
	s.addRoad(10, 10, 10, 0, -2)
	s.addRoad(10, 10, 10, 0, -5)
	s.addRoad(10, 10, 10, 0, 8)
	s.addRoad(10, 10, 10, 0, 5)
	s.addRoad(10, 10, 10, 0, -7)
	s.addRoad(10, 10, 10, 0, 5)
	s.addRoad(10, 10, 10, 0, -2)
}
func (s *racerSim) addSCurves() {
	s.addRoad(25, 25, 25, -2, 0)
	s.addRoad(25, 25, 25, 4, 20)
	s.addRoad(25, 25, 25, 2, -20)
	s.addRoad(25, 25, 25, -4, 40)
	s.addRoad(25, 25, 25, -2, -40)
}
func (s *racerSim) addDownhillToEnd(num int) {
	s.addRoad(num, num, num, -2, -s.lastY()/racerSegmentLength)
}

func (s *racerSim) addSprite(seg int, r spriteRect, offset float64) {
	if seg >= 0 && seg < len(s.segments) {
		s.segments[seg].sprites = append(s.segments[seg].sprites, roadSprite{rect: r, offset: offset})
	}
}

func (s *racerSim) buildRoad() {
	s.segments = nil
	s.addStraight(25)
	s.addLowRollingHills(25, 20)
	s.addSCurves()
	s.addCurve(50, 4, 20)
	s.addBumps()
	s.addLowRollingHills(25, 20)
	s.addCurve(100, 4, 40)
	s.addStraight(50)
	s.addHill(50, 60)
	s.addSCurves()
	s.addCurve(100, -4, 0)
	s.addHill(100, 60)
	s.addCurve(100, 4, -20)
	s.addBumps()
	s.addHill(100, -40)
	s.addStraight(50)
	s.addSCurves()
	s.addDownhillToEnd(150)
	s.trackLength = float64(len(s.segments)) * racerSegmentLength

	rng := rand.New(rand.NewSource(42))
	// Port of jsr-game.js resetSprites() across all 22 object sprites
	for i, off := range []float64{-1, -1, -1, -1, -1, -1, -1, -1, -1} {
		s.addSprite(20+i*20, sprBillboards[i], off)
	}
	s.addSprite(240, sprBillboards[6], -1.2)
	s.addSprite(240, sprBillboards[5], 1.2)
	s.addSprite(len(s.segments)-25, sprBillboards[6], -1.2)
	s.addSprite(len(s.segments)-25, sprBillboards[5], 1.2)

	for n := 10; n < 200; n += 4 + n/100 {
		s.addSprite(n, sprPalm, 0.5+rng.Float64()*0.5)
		s.addSprite(n, sprPalm, 1.0+rng.Float64()*2.0)
	}
	for n := 250; n < 1000 && n < len(s.segments); n += 5 {
		s.addSprite(n, sprStreetlight, 1.1)
		s.addSprite(n+rng.Intn(5), sprTree1, -1.0-rng.Float64()*2.0)
		s.addSprite(n+rng.Intn(5), sprTree2, -1.0-rng.Float64()*2.0)
	}
	for n := 200; n < len(s.segments); n += 3 {
		side := 1.0
		if rng.Intn(2) == 0 {
			side = -1.0
		}
		s.addSprite(n, sprPlants[rng.Intn(len(sprPlants))], side*(2.0+rng.Float64()*5.0))
	}
	for n := 1000; n < len(s.segments)-50; n += 100 {
		side := 1.0
		if rng.Intn(2) == 0 {
			side = -1.0
		}
		s.addSprite(n+rng.Intn(50), sprBillboards[rng.Intn(len(sprBillboards))], -side)
		for i := 0; i < 16; i++ {
			s.addSprite(n+rng.Intn(50), sprPlants[rng.Intn(len(sprPlants))], side*(1.5+rng.Float64()))
		}
	}
}

func (s *racerSim) buildCars() {
	rng := rand.New(rand.NewSource(1337))
	const totalCars = 48
	s.cars = make([]*roadCar, 0, totalCars)
	for i := 0; i < totalCars; i++ {
		offset := (rng.Float64()*1.6 - 0.8)
		z := rng.Float64() * float64(len(s.segments)) * racerSegmentLength
		sp := sprTraffic[rng.Intn(len(sprTraffic))]
		spd := s.maxSpeed * (0.28 + rng.Float64()*0.38)
		c := &roadCar{offset: offset, z: z, sprite: sp, speed: spd}
		s.cars = append(s.cars, c)
		seg := s.findSegment(z)
		seg.cars = append(seg.cars, c)
	}
}

func (s *racerSim) findSegment(z float64) *roadSegment {
	n := len(s.segments)
	idx := int(math.Floor(z/racerSegmentLength)) % n
	if idx < 0 {
		idx += n
	}
	return &s.segments[idx]
}

func increaseWrap(start, inc, max float64) float64 {
	r := start + inc
	for r >= max {
		r -= max
	}
	for r < 0 {
		r += max
	}
	return r
}

func (s *racerSim) updateCars(dt float64, playerSeg *roadSegment, playerW float64) {
	for _, c := range s.cars {
		oldSeg := s.findSegment(c.z)
		c.offset += s.updateCarOffset(c, oldSeg, playerSeg, playerW)
		c.z = increaseWrap(c.z, dt*c.speed, s.trackLength)
		c.percent = math.Mod(c.z, racerSegmentLength) / racerSegmentLength
		newSeg := s.findSegment(c.z)
		if oldSeg != newSeg {
			for i, oc := range oldSeg.cars {
				if oc == c {
					oldSeg.cars = append(oldSeg.cars[:i], oldSeg.cars[i+1:]...)
					break
				}
			}
			newSeg.cars = append(newSeg.cars, c)
		}
	}
}

func overlap(x1, w1, x2, w2, percent float64) bool {
	half := percent / 2.0
	min1, max1 := x1-(w1*half), x1+(w1*half)
	min2, max2 := x2-(w2*half), x2+(w2*half)
	return !(max1 < min2 || min1 > max2)
}

func (s *racerSim) updateCarOffset(car *roadCar, carSeg, playerSeg *roadSegment, playerW float64) float64 {
	const lookahead = 20
	carW := car.sprite.w * racerPlayerScale
	if carSeg.index-playerSeg.index > racerDrawDistance {
		return 0
	}
	for i := 1; i < lookahead; i++ {
		seg := &s.segments[(carSeg.index+i)%len(s.segments)]
		if seg == playerSeg && car.speed > s.speed && overlap(s.playerX, playerW, car.offset, carW, 1.2) {
			dir := -1.0
			if s.playerX <= 0.5 && (s.playerX < -0.5 || car.offset > s.playerX) {
				dir = 1.0
			}
			return dir * (1.0 / float64(i)) * (car.speed - s.speed) / s.maxSpeed
		}
		for _, other := range seg.cars {
			otherW := other.sprite.w * racerPlayerScale
			if car.speed > other.speed && overlap(car.offset, carW, other.offset, otherW, 1.2) {
				dir := -1.0
				if other.offset <= 0.5 && (other.offset < -0.5 || car.offset > other.offset) {
					dir = 1.0
				}
				return dir * (1.0 / float64(i)) * (car.speed - other.speed) / s.maxSpeed
			}
		}
	}
	if car.offset < -0.9 {
		return 0.1
	} else if car.offset > 0.9 {
		return -0.1
	}
	return 0
}

func (s *racerSim) step(dt float64) {
	playerSeg := s.findSegment(s.position + s.playerZ)
	playerW := sprPlayerStraight.w * racerPlayerScale
	startPos := s.position

	s.updateCars(dt, playerSeg, playerW)
	s.position = increaseWrap(s.position, dt*s.speed, s.trackLength)

	// AI overtaking: look ahead 28 segments for cars in our path and steer cleanly around them
	bestX := 0.0
	bestScore := -1e9
	for _, candX := range []float64{-0.72, -0.36, 0.0, 0.36, 0.72} {
		minDist := 999.0
		for look := 0; look < 30; look++ {
			seg := &s.segments[(playerSeg.index+look)%len(s.segments)]
			for _, c := range seg.cars {
				cw := c.sprite.w * racerPlayerScale
				if overlap(candX, playerW, c.offset, cw, 1.35) {
					if float64(look) < minDist {
						minDist = float64(look)
					}
				}
			}
		}
		score := minDist - math.Abs(candX-s.playerX)*0.6
		if score > bestScore {
			bestScore = score
			bestX = candX
		}
	}
	s.targetX = bestX
	dx := dt * 2.1 * (s.speed / s.maxSpeed)
	diff := s.targetX - s.playerX
	if math.Abs(diff) < 0.03 {
		s.steer = 0
	} else if diff > 0 {
		s.steer = 1
		s.playerX += math.Min(diff, dx)
	} else {
		s.steer = -1
		s.playerX -= math.Min(-diff, dx)
	}
	if s.playerX < -0.85 {
		s.playerX = -0.85
	} else if s.playerX > 0.85 {
		s.playerX = 0.85
	}

	// Parallax background offsets from road curvature (exact js-racer-turbo formula)
	dPos := (s.position - startPos) / racerSegmentLength
	s.skyOffset = increaseWrap(s.skyOffset, 0.001*playerSeg.curve*dPos, 1.0)
	s.hillOffset = increaseWrap(s.hillOffset, 0.002*playerSeg.curve*dPos, 1.0)
	s.treeOffset = increaseWrap(s.treeOffset, 0.003*playerSeg.curve*dPos, 1.0)
	s.simTime += dt
}

func (s *racerSim) advanceTo(t float64) {
	if t < s.simTime {
		*s = *newRacerSim()
	}
	for s.simTime+racerSimDt <= t {
		s.step(racerSimDt)
	}
}

func projectPoint(p *projPoint, camX, camY, camZ, camDepth, w, h, roadW float64) {
	cx := p.worldX - camX
	cy := p.worldY - camY
	cz := p.worldZ - camZ
	if cz < 1 {
		cz = 1
	}
	p.screenScale = camDepth / cz
	p.screenX = math.Round((w / 2) + (p.screenScale * cx * w / 2))
	p.screenY = math.Round((h / 2) - (p.screenScale * cy * h / 2))
	p.screenW = math.Round(p.screenScale * roadW * w / 2)
}

func drawTexturedQuad(g glDraw, tex texAtlas, sr spriteRect, dx, dy, dw, dh float64, tint rgba) {
	if tex.id == 0 || dw <= 0 || dh <= 0 {
		return
	}
	u0 := float32(sr.x / tex.w)
	v0 := float32(sr.y / tex.h)
	u1 := float32((sr.x + sr.w) / tex.w)
	v1 := float32((sr.y + sr.h) / tex.h)
	g.BindTexture(tex.id)
	g.Color4(tint.r, tint.g, tint.b, tint.a)
	g.BeginQuads()
	g.TexCoord2(u0, v0)
	g.Vertex2(int32(math.Round(dx)), int32(math.Round(dy)))
	g.TexCoord2(u1, v0)
	g.Vertex2(int32(math.Round(dx+dw)), int32(math.Round(dy)))
	g.TexCoord2(u1, v1)
	g.Vertex2(int32(math.Round(dx+dw)), int32(math.Round(dy+dh)))
	g.TexCoord2(u0, v1)
	g.Vertex2(int32(math.Round(dx)), int32(math.Round(dy+dh)))
	g.End()
	g.BindTexture(0)
}

func drawBackgroundLayer(g glDraw, tex texAtlas, layer spriteRect, sceneTop, width, height, rotation, offsetY float64, tint rgba) {
	if tex.id == 0 {
		return
	}
	// Repeat/wrap horizontally across [0..width]
	srcX := layer.x + math.Floor(layer.w*rotation)
	srcW := math.Min(layer.w, layer.x+layer.w-srcX)
	if srcW <= 0 {
		srcW = layer.w
		srcX = layer.x
	}
	destW := width * (srcW / layer.w)
	drawTexturedQuad(g, tex, spriteRect{srcX, layer.y, srcW, layer.h}, 0, sceneTop+offsetY, destW, height, tint)
	if srcW < layer.w {
		remW := layer.w - srcW
		drawTexturedQuad(g, tex, spriteRect{layer.x, layer.y, remW, layer.h}, destW-1, sceneTop+offsetY, width-destW+1, height, tint)
	}
}

func drawClippedSprite(g glDraw, tex texAtlas, sr spriteRect, width, scale, destX, destY, offX, offY, clipY float64, tint rgba) {
	if tex.id == 0 {
		return
	}
	destW := (sr.w * scale * width / 2) * (racerPlayerScale * racerRoadWidth)
	destH := (sr.h * scale * width / 2) * (racerPlayerScale * racerRoadWidth)
	destX += destW * offX
	destY += destH * offY
	clipH := 0.0
	if clipY > 0 && destY+destH > clipY {
		clipH = destY + destH - clipY
	}
	if clipH >= destH || destH <= 0 || destW <= 0 {
		return
	}
	visH := destH - clipH
	srcH := sr.h * (visH / destH)
	drawTexturedQuad(g, tex, spriteRect{sr.x, sr.y, sr.w, srcH}, destX, destY, destW, visH, tint)
}

func hash01(x uint32) float64 {
	x ^= x >> 16
	x *= 0x7feb352d
	x ^= x >> 15
	x *= 0x846ca68b
	x ^= x >> 16
	return float64(x&0xffffff) / float64(0x1000000)
}

type biomeColors struct {
	fog, bg, tint, road, rumble, lane, grassA, grassB rgba
}

func getBiomeColors(biome int, cyclePulse float64) biomeColors {
	switch biome {
	case 1: // White Snow Winter
		return biomeColors{
			fog:    rgba{225, 240, 255, 255},
			bg:     rgba{232, 244, 255, 255},
			tint:   rgba{232, 244, 255, 255},
			road:   rgba{44, 52, 66, 255},
			rumble: rgba{56, 182, 255, 255},
			lane:   rgba{255, 255, 255, 255},
			grassA: lerpColor(rgba{246, 251, 255, 255}, rgba{235, 245, 255, 255}, cyclePulse),
			grassB: lerpColor(rgba{220, 236, 250, 255}, rgba{205, 226, 245, 255}, cyclePulse),
		}
	case 2: // Day / Sunset Desert
		return biomeColors{
			fog:    rgba{229, 132, 0, 255},
			bg:     rgba{113, 178, 143, 255},
			tint:   rgba{255, 255, 255, 255},
			road:   rgba{25, 25, 25, 255},
			rumble: rgba{206, 206, 206, 255},
			lane:   rgba{206, 206, 206, 255},
			grassA: lerpColor(rgba{204, 165, 0, 255}, rgba{193, 126, 0, 255}, cyclePulse),
			grassB: lerpColor(rgba{157, 127, 0, 255}, rgba{172, 66, 0, 255}, cyclePulse),
		}
	default: // Night Retrowave
		return biomeColors{
			fog:    rgba{45, 8, 70, 255},
			bg:     rgba{22, 6, 40, 255},
			tint:   rgba{255, 255, 255, 255},
			road:   rgba{9, 9, 16, 255},
			rumble: rgba{0, 255, 255, 255},
			lane:   rgba{0, 255, 255, 255},
			grassA: lerpColor(rgba{255, 0, 255, 255}, rgba{110, 0, 221, 255}, cyclePulse),
			grassB: lerpColor(rgba{93, 0, 93, 255}, rgba{40, 0, 78, 255}, cyclePulse),
		}
	}
}

func lerpBiomeColors(a, b biomeColors, u float64) biomeColors {
	if u >= 1.0 {
		return b
	}
	if u <= 0.0 {
		return a
	}
	return biomeColors{
		fog:    lerpColor(a.fog, b.fog, u),
		bg:     lerpColor(a.bg, b.bg, u),
		tint:   lerpColor(a.tint, b.tint, u),
		road:   lerpColor(a.road, b.road, u),
		rumble: lerpColor(a.rumble, b.rumble, u),
		lane:   lerpColor(a.lane, b.lane, u),
		grassA: lerpColor(a.grassA, b.grassA, u),
		grassB: lerpColor(a.grassB, b.grassB, u),
	}
}

func (s *racerSim) render(g glDraw, assets *racerAssets, w int, sceneTop, sceneBot int32, cut cutMode, t float64, plate string) {
	assets.ensureLoaded(g)
	width := float64(w)
	height := float64(sceneBot - sceneTop)
	top := float64(sceneTop)
	if height <= 10 || width <= 10 {
		return
	}

	curBiome, prevBiome, blend, _ := biomeBlend(t)
	cyclePulse := 0.5 - 0.5*math.Cos(t*1.2)
	bc := lerpBiomeColors(getBiomeColors(prevBiome, cyclePulse), getBiomeColors(curBiome, cyclePulse), blend)

	baseSeg := s.findSegment(s.position)
	basePct := math.Mod(s.position, racerSegmentLength) / racerSegmentLength
	playerSeg := s.findSegment(s.position + s.playerZ)
	playerPct := math.Mod(s.position+s.playerZ, racerSegmentLength) / racerSegmentLength
	playerY := playerSeg.p1.worldY + (playerSeg.p2.worldY-playerSeg.p1.worldY)*playerPct

	// 1. Parallax Sky, Hills, Trees with smooth cross-fade between biomes
	drawBiomeSky := func(biome int, alpha float64) {
		if alpha <= 0.01 {
			return
		}
		a := uint8(math.Round(alpha * 255))
		if biome == 1 {
			renderSnowSky(g, w, sceneTop, sceneBot, s.hillOffset, playerY, a)
			return
		}
		tex := assets.ambient
		if biome == 2 {
			tex = assets.ambientDay
		}
		tCol := rgba{bc.tint.r, bc.tint.g, bc.tint.b, a}
		drawBackgroundLayer(g, tex, sprSky, top, width, height, s.skyOffset, 0, tCol)
		drawBackgroundLayer(g, tex, sprHills, top, width, height, s.hillOffset, 0.001*-playerY*0.25, tCol)
		drawBackgroundLayer(g, tex, sprTrees, top, width, height, s.treeOffset, 0.002*-playerY*0.25, tCol)
	}

	fillRect(g, 0, sceneTop, int32(w), sceneBot, bc.bg)
	if blend < 0.999 {
		drawBiomeSky(prevBiome, 1.0)
	}
	drawBiomeSky(curBiome, blend)

	// 2. Project and draw road segments front-to-back with clipping
	maxY := top + height
	x := 0.0
	dx := -(baseSeg.curve * basePct)
	camH := racerCameraHeight
	camDepth := s.cameraDepth
	isDay := curBiome == 2 || (prevBiome == 2 && blend < 0.5)
	isSnow := curBiome == 1 || (prevBiome == 1 && blend < 0.5)
	fogCol := bc.fog
	tint := bc.tint

	nSegs := len(s.segments)
	firstDrawn := true
	for n := 0; n < racerDrawDistance; n++ {
		seg := &s.segments[(baseSeg.index+n)%nSegs]
		seg.looped = seg.index < baseSeg.index
		seg.clip = maxY
		zOff := 0.0
		if seg.looped {
			zOff = s.trackLength
		}

		p1cz := seg.p1.worldZ - s.position + zOff
		p2cz := seg.p2.worldZ - s.position + zOff
		projectPoint(&seg.p1, (s.playerX*racerRoadWidth)-x, playerY+camH, s.position-zOff, camDepth, width, height, racerRoadWidth)
		projectPoint(&seg.p2, (s.playerX*racerRoadWidth)-x-dx, playerY+camH, s.position-zOff, camDepth, width, height, racerRoadWidth)
		seg.p1.screenY += top
		seg.p2.screenY += top

		x += dx
		dx += seg.curve

		// Never project behind-camera p1 (prevents sign flip on steep hills/dips),
		// and skip occluded or inverted segments.
		if p1cz <= camDepth || p2cz <= camDepth || seg.p2.screenY >= seg.p1.screenY || seg.p2.screenY >= maxY {
			continue
		}

		y1, y2 := seg.p1.screenY, seg.p2.screenY
		x1, w1 := seg.p1.screenX, seg.p1.screenW
		x2, w2 := seg.p2.screenX, seg.p2.screenW
		if firstDrawn && y1 < top+height {
			// Extend the nearest visible segment cleanly down to the bottom edge
			// so hills, dips, and low bumper cameras never expose unpainted sky/bg.
			frac := (top + height - y2) / (y1 - y2)
			x1 = x2 + (x1-x2)*frac
			w1 = w2 + (w1-w2)*frac
			y1 = top + height
		} else if y1 > top+height {
			frac := (top + height - y2) / (y1 - y2)
			x1 = x2 + (x1-x2)*frac
			w1 = w2 + (w1-w2)*frac
			y1 = top + height
		}
		firstDrawn = false

		col := seg.color
		dark := (seg.index/racerRumbleLength)%2 == 1
		if seg.index < 3 {
			col = segColors{road: bc.grassA, grass: bc.grassA, rumble: bc.rumble, lane: bc.lane, hasLane: true}
		} else if dark {
			col = segColors{road: bc.road, grass: bc.grassB, rumble: bc.rumble, hasLane: false}
		} else {
			col = segColors{road: bc.road, grass: bc.grassA, rumble: bc.rumble, lane: bc.lane, hasLane: true}
		}

		// Grass band
		fillRect(g, 0, int32(math.Round(y2)), int32(w), int32(math.Round(y1)), col.grass)

		// Rumble strips
		r1 := w1 / math.Max(6, 2*racerLanes)
		r2 := w2 / math.Max(6, 2*racerLanes)
		fillQuad(g, x1-w1-r1, y1, x1-w1, y1, x2-w2, y2, x2-w2-r2, y2, col.rumble)
		fillQuad(g, x1+w1+r1, y1, x1+w1, y1, x2+w2, y2, x2+w2+r2, y2, col.rumble)

		// Road asphalt
		fillQuad(g, x1-w1, y1, x1+w1, y1, x2+w2, y2, x2-w2, y2, col.road)

		// Lane markers
		if col.hasLane {
			l1 := w1 / math.Max(32, 8*racerLanes)
			l2 := w2 / math.Max(32, 8*racerLanes)
			lw1 := w1 * 2 / racerLanes
			lw2 := w2 * 2 / racerLanes
			lx1, lx2 := x1-w1+lw1, x2-w2+lw2
			for lane := 1; lane < racerLanes; lane++ {
				fillQuad(g, lx1-l1/2, y1, lx1+l1/2, y1, lx2+l2/2, y2, lx2-l2/2, y2, col.lane)
				lx1 += lw1
				lx2 += lw2
			}
		}

		// Exponential distance fog
		fog := math.Exp(-math.Pow((float64(n)/float64(racerDrawDistance))*racerFogDensity, 2))
		if fog < 0.99 {
			a := uint8(math.Round((1.0 - fog) * 235))
			fillRect(g, 0, int32(math.Round(y2)), int32(w), int32(math.Round(y1)), rgba{fogCol.r, fogCol.g, fogCol.b, a})
		}

		maxY = y2
	}

	// 3. Draw traffic cars & roadside sprites back-to-front (painter's algorithm)
	for n := racerDrawDistance - 1; n > 0; n-- {
		seg := &s.segments[(baseSeg.index+n)%nSegs]
		for _, sp := range seg.sprites {
			rect := sp.rect
			spX := seg.p1.screenX + (seg.p1.screenScale * sp.offset * racerRoadWidth * width / 2)
			spY := seg.p1.screenY
			offX := 0.0
			if sp.offset < 0 {
				offX = -1.0
			}
			if isSnow {
				// Replace tropical palms/cacti/bushes with snowy pines, winter trees, and occasional snowmen
				isVeg := rect == sprPalm || rect == sprCactus || rect == sprBush1 || rect == sprBush2 ||
					rect == sprTree1 || rect == sprTree2 || rect == sprStreetlight ||
					rect == sprDeadTree1 || rect == sprDeadTree2 || rect == sprStump
				if isVeg {
					if (seg.index+int(math.Abs(sp.offset*10)))%17 == 0 {
						drawSnowman(g, width, seg.p1.screenScale, spX, spY, offX, seg.clip)
					} else if seg.index%5 == 0 {
						drawClippedSprite(g, assets.objects, sprDeadTree1, width, seg.p1.screenScale, spX, spY, offX, -1.0, seg.clip, rgba{215, 232, 248, 255})
					} else {
						drawSnowPine(g, width, seg.p1.screenScale, spX, spY, offX, seg.clip)
					}
					continue
				}
			} else if isDay {
				// Swap night streetlights/palms for desert cacti/dead trees/boulders in Day biome
				if rect == sprStreetlight {
					rect = sprDeadTree1
				} else if rect == sprPalm && seg.index%8 == 0 {
					rect = sprCactus
				} else if rect == sprTree1 {
					rect = sprDeadTree2
				}
			}
			drawClippedSprite(g, assets.objects, rect, width, seg.p1.screenScale, spX, spY, offX, -1.0, seg.clip, tint)
		}
		for _, c := range seg.cars {
			cScale := seg.p1.screenScale + (seg.p2.screenScale-seg.p1.screenScale)*c.percent
			cX := seg.p1.screenX + (seg.p2.screenX-seg.p1.screenX)*c.percent + (cScale * c.offset * racerRoadWidth * width / 2)
			cY := seg.p1.screenY + (seg.p2.screenY-seg.p1.screenY)*c.percent
			drawClippedSprite(g, assets.traffic, c.sprite, width, cScale, cX, cY, -0.5, -1.0, seg.clip, tint)
		}
	}

	// 4. Player Lamborghini sprite + custom streamer license plate
	{
		updown := playerSeg.p2.worldY - playerSeg.p1.worldY
		pSpr := sprPlayerStraight
		pu0, pu1, pv0, pv1 := 0.411, 0.598, 0.707, 0.770
		if s.steer < 0 {
			if updown > 0 {
				pSpr = sprPlayerUphillLeft
				pu0, pu1, pv0, pv1 = 0.423, 0.611, 0.696, 0.763
			} else {
				pSpr = sprPlayerLeft
				pu0, pu1, pv0, pv1 = 0.419, 0.609, 0.711, 0.774
			}
		} else if s.steer > 0 {
			if updown > 0 {
				pSpr = sprPlayerUphillRight
				pu0, pu1, pv0, pv1 = 0.419, 0.606, 0.700, 0.767
			} else {
				pSpr = sprPlayerRight
				pu0, pu1, pv0, pv1 = 0.421, 0.609, 0.722, 0.785
			}
		} else if updown > 0 {
			pSpr = sprPlayerUphillStraight
			pu0, pu1, pv0, pv1 = 0.413, 0.600, 0.689, 0.752
		}
		bounce := 1.5 * math.Sin(t*42.0) * (height / 540.0)
		pScale := camDepth / s.playerZ
		pY := top + height - (height * 0.03) + bounce
		drawClippedSprite(g, assets.player, pSpr, width, pScale, width/2, pY, -0.5, -1.0, top+height, tint)

		// Draw streamer tag on the car's rear license plate with signature brand colors
		if plate != "" {
			destW := (pSpr.w * pScale * width / 2) * (racerPlayerScale * racerRoadWidth)
			destH := (pSpr.h * pScale * width / 2) * (racerPlayerScale * racerRoadWidth)
			sprX := width/2 - destW*0.5
			sprY := pY - destH
			// Slightly widen plate horizontally (+1.5% each side) so 8-9 char bold names fit cleanly
			px0 := sprX + destW*(pu0-0.015)
			px1 := sprX + destW*(pu1+0.015)
			py0 := sprY + destH*(pv0-0.004)
			py1 := sprY + destH*(pv1+0.004)

			bg, border, fg := plateStyle(plate)
			fillRect(g, int32(px0), int32(py0), int32(px1), int32(py1), bg)
			// 2px crisp brand border
			fillRect(g, int32(px0), int32(py0), int32(px1), int32(py0+2), border)
			fillRect(g, int32(px0), int32(py1-2), int32(px1), int32(py1), border)
			fillRect(g, int32(px0), int32(py0), int32(px0+2), int32(py1), border)
			fillRect(g, int32(px1-2), int32(py0), int32(px1), int32(py1), border)

			pw := px1 - px0
			ph := py1 - py0
			textScale := int(math.Max(1, math.Floor(math.Min((pw*0.90)/float64(len(plate)*7), (ph*0.72)/7.0))))
			tw := textWidthBold(plate, textScale)
			tx := int(math.Round((px0+px1)*0.5)) - tw/2
			ty := int(math.Round((py0+py1)*0.5)) - (7*textScale)/2
			drawTextBold(g, plate, tx, ty, textScale, fg.r, fg.g, fg.b, 255)
		}
	}

	// 5. Weather (Rain / Snow) & Turbo speed streaks
	renderWeatherAndTurbo(g, w, sceneTop, sceneBot, curBiome, prevBiome, blend, t)
}

func plateStyle(plate string) (bg, border, fg rgba) {
	switch plate {
	case "PUNKTFNK":
		return rgba{24, 8, 40, 255}, rgba{255, 40, 175, 255}, rgba{255, 85, 205, 255}
	case "SUNSHINE":
		return rgba{36, 20, 4, 255}, rgba{255, 165, 10, 255}, rgba{255, 215, 45, 255}
	case "VIBEPOLLO":
		return rgba{6, 32, 24, 255}, rgba{30, 255, 155, 255}, rgba{70, 255, 185, 255}
	case "APOLLO":
		return rgba{34, 8, 20, 255}, rgba{255, 65, 65, 255}, rgba{255, 115, 95, 255}
	default: // USBRIDGE
		return rgba{10, 20, 38, 255}, rgba{0, 225, 255, 255}, rgba{0, 245, 255, 255}
	}
}

func renderWeatherAndTurbo(g glDraw, w int, sceneTop, sceneBot int32, curBiome, prevBiome int, blend, t float64) {
	width := float64(w)
	height := float64(sceneBot - sceneTop)
	top := float64(sceneTop)

	// Subtle turbo speed streaks along outer edges
	g.BeginLines()
	for i := 0; i < 20; i++ {
		fi := float64(i)
		phase := math.Mod(t*3.0+hash01(uint32(i)*17+3), 1.0)
		ang := (fi/20.0)*math.Pi*2.0 + 0.15
		r0 := 0.38 + phase*0.34
		r1 := r0 + 0.10
		x0 := width*0.5 + math.Cos(ang)*width*0.55*r0
		y0 := top + height*0.48 + math.Sin(ang)*height*0.55*r0
		x1 := width*0.5 + math.Cos(ang)*width*0.55*r1
		y1 := top + height*0.48 + math.Sin(ang)*height*0.55*r1
		if y0 < top || y0 > top+height || y1 < top || y1 > top+height {
			continue
		}
		g.Color4(0, 240, 255, uint8(70*(1.0-phase)))
		g.Vertex2(int32(x0), int32(y0))
		g.Vertex2(int32(x1), int32(y1))
	}
	g.End()

	rainAlpha := 0.0
	snowAlpha := 0.0
	if curBiome == 0 {
		rainAlpha += blend
	} else if curBiome == 1 {
		snowAlpha += blend
	}
	if prevBiome == 0 {
		rainAlpha += 1.0 - blend
	} else if prevBiome == 1 {
		snowAlpha += 1.0 - blend
	}

	if rainAlpha > 0.02 {
		sx := width / 1920.0
		sy := height / 1080.0
		g.BeginLines()
		for i := 0; i < 150; i++ {
			id := uint32(i + 1)
			h1 := hash01(id * 11)
			h2 := hash01(id*23 + 7)
			h3 := hash01(id*41 + 19)
			spd := 1100.0 + h3*750.0
			rx := math.Mod(h1*width+t*(32.0+h3*28.0)*sx, width)
			ry := top + math.Mod(h2*height+t*spd*sy, height)
			dropLen := (22.0 + h3*24.0) * sy
			y2 := ry + dropLen
			if y2 > top+height {
				y2 = top + height
			}
			a := uint8(float64(85+int(h3*85)) * rainAlpha)
			g.Color4(175, 237, 255, a)
			g.Vertex2(int32(rx), int32(ry))
			g.Vertex2(int32(rx-2.0*sx), int32(y2))
		}
		g.End()
	}

	if snowAlpha > 0.02 {
		sx := width / 1920.0
		sy := height / 1080.0
		g.BeginQuads()
		for i := 0; i < 160; i++ {
			id := uint32(i + 500)
			h1 := hash01(id * 13)
			h2 := hash01(id*29 + 5)
			h3 := hash01(id*47 + 11)
			h4 := hash01(id*61 + 23)

			layer := i % 3
			fallSpd := (34.0 + float64(layer)*22.0 + h3*22.0) * sy
			swayFreq := 0.7 + h4*1.2
			swayAmp := (18.0 + float64(layer)*14.0 + h3*18.0) * sx
			phase1 := h1 * 6.28318
			phase2 := h4 * 6.28318

			sway := swayAmp * (0.65*math.Sin(t*swayFreq+phase1) + 0.35*math.Sin(t*swayFreq*1.73+phase2))
			fx := math.Mod(h1*width+sway+width, width)
			fy := top + math.Mod(h2*height+t*fallSpd, height)

			sz := int32(math.Max(2, math.Round((2.0+float64(layer)*1.3)*sy)))
			if int32(fy)+sz > sceneBot {
				continue
			}
			a := uint8(float64(130+layer*35+int(h3*30)) * snowAlpha)
			g.Color4(255, 255, 255, a)
			ix, iy := int32(fx), int32(fy)
			g.Vertex2(ix-sz, iy-sz)
			g.Vertex2(ix+sz, iy-sz)
			g.Vertex2(ix+sz, iy+sz)
			g.Vertex2(ix-sz, iy+sz)
		}
		g.End()
	}
}

func drawSnowPine(g glDraw, width, scale, destX, destY, offX, clipY float64) {
	destW := (320.0 * scale * width / 2) * (racerPlayerScale * racerRoadWidth)
	destH := (520.0 * scale * width / 2) * (racerPlayerScale * racerRoadWidth)
	if destW < 4 || destH < 6 {
		return
	}
	x := destX + destW*offX
	y := destY - destH
	if clipY > 0 && destY > clipY {
		if y >= clipY {
			return
		}
	}
	cx := x + destW*0.5
	clampY := func(py float64) int32 {
		if clipY > 0 && py > clipY {
			py = clipY
		}
		return int32(math.Round(py))
	}

	// Trunk
	tw := destW * 0.11
	trunkTop := destY - destH*0.18
	if trunkTop < clipY || clipY <= 0 {
		fillRect(g, int32(cx-tw), int32(trunkTop), int32(cx+tw), clampY(destY), rgba{72, 48, 34, 255})
	}

	// 3 overlapping pine tiers + white snow caps
	tiers := []struct{ topF, botF, hwF float64 }{
		{0.34, 0.84, 0.48},
		{0.16, 0.60, 0.38},
		{0.00, 0.36, 0.26},
	}
	g.BeginTriangles()
	for _, tr := range tiers {
		ty := y + destH*tr.topF
		by := y + destH*tr.botF
		hw := destW * tr.hwF
		if clipY > 0 && ty >= clipY {
			continue
		}
		// Evergreen body
		g.Color4(26, 74, 62, 255)
		g.Vertex2(int32(cx), int32(ty))
		g.Vertex2(int32(cx-hw), clampY(by))
		g.Vertex2(int32(cx+hw), clampY(by))
		// Thick snow cap on upper half of tier
		sy := ty + (by-ty)*0.48
		shw := hw * 0.50
		g.Color4(242, 249, 255, 255)
		g.Vertex2(int32(cx), int32(ty))
		g.Vertex2(int32(cx-shw), clampY(sy))
		g.Vertex2(int32(cx+shw), clampY(sy))
	}
	g.End()
}

func drawSnowman(g glDraw, width, scale, destX, destY, offX, clipY float64) {
	destW := (220.0 * scale * width / 2) * (racerPlayerScale * racerRoadWidth)
	destH := (310.0 * scale * width / 2) * (racerPlayerScale * racerRoadWidth)
	if destW < 5 || destH < 7 {
		return
	}
	x := destX + destW*offX
	y := destY - destH
	if clipY > 0 && y >= clipY {
		return
	}
	cx := x + destW*0.5
	clampY := func(py float64) int32 {
		if clipY > 0 && py > clipY {
			py = clipY
		}
		return int32(math.Round(py))
	}
	drawBall := func(cy, r float64, c rgba) {
		if clipY > 0 && cy-r >= clipY {
			return
		}
		fillRect(g, int32(cx-r), int32(cy-r*0.85), int32(cx+r), clampY(cy+r*0.85), c)
		fillRect(g, int32(cx-r*0.72), int32(cy-r), int32(cx+r*0.72), clampY(cy+r), c)
	}
	// 3 stacked snowballs
	drawBall(destY-destH*0.24, destW*0.36, rgba{238, 246, 255, 255})
	drawBall(destY-destH*0.54, destW*0.27, rgba{245, 250, 255, 255})
	drawBall(destY-destH*0.78, destW*0.20, rgba{252, 254, 255, 255})

	// Red scarf
	if clipY <= 0 || destY-destH*0.66 < clipY {
		fillRect(g, int32(cx-destW*0.22), int32(destY-destH*0.67), int32(cx+destW*0.22), clampY(destY-destH*0.61), rgba{220, 40, 55, 255})
	}
	// Black top hat
	hatBot := destY - destH*0.91
	if clipY <= 0 || hatBot < clipY {
		fillRect(g, int32(cx-destW*0.24), int32(hatBot-destH*0.04), int32(cx+destW*0.24), clampY(hatBot), rgba{22, 24, 32, 255})
		fillRect(g, int32(cx-destW*0.14), int32(destY-destH*1.04), int32(cx+destW*0.14), clampY(hatBot), rgba{28, 30, 40, 255})
	}
	// Orange carrot nose & coal eyes
	headY := destY - destH*0.78
	if clipY <= 0 || headY+destH*0.04 < clipY {
		fillRect(g, int32(cx), int32(headY-destH*0.02), int32(cx+destW*0.14), clampY(headY+destH*0.02), rgba{255, 130, 20, 255})
		eyeS := math.Max(1, destW*0.04)
		fillRect(g, int32(cx-destW*0.09), int32(headY-destH*0.06), int32(cx-destW*0.09+eyeS), clampY(headY-destH*0.06+eyeS), rgba{20, 22, 28, 255})
		fillRect(g, int32(cx+destW*0.05), int32(headY-destH*0.06), int32(cx+destW*0.05+eyeS), clampY(headY-destH*0.06+eyeS), rgba{20, 22, 28, 255})
	}
}

func renderSnowSky(g glDraw, w int, sceneTop, sceneBot int32, hillOffset, playerY float64, alpha uint8) {
	height := float64(sceneBot - sceneTop)
	horY := int32(math.Round(float64(sceneTop) + height*0.52 - playerY*0.015))
	if horY < sceneTop+20 {
		horY = sceneTop + 20
	}
	if horY > sceneBot-20 {
		horY = sceneBot - 20
	}
	// Crisp icy-blue to snowy-white sky gradient
	fillGradV(g, 0, sceneTop, int32(w), horY, rgba{185, 218, 245, alpha}, rgba{242, 248, 255, alpha})
	fillRect(g, 0, horY, int32(w), sceneBot, rgba{236, 245, 255, alpha})

	// Parallax snowy mountain peaks along the horizon
	peaks := [][2]float64{
		{0.00, 65}, {0.09, 130}, {0.18, 80}, {0.29, 155}, {0.40, 75},
		{0.52, 140}, {0.63, 90}, {0.75, 160}, {0.86, 85}, {0.95, 125}, {1.00, 65},
	}
	shift := math.Mod(hillOffset, 1.0) * float64(w)
	g.BeginTriangles()
	for _, rep := range []float64{-float64(w), 0, float64(w)} {
		for i := 0; i < len(peaks)-1; i++ {
			x0 := peaks[i][0]*float64(w) - shift + rep
			y0 := float64(horY) - peaks[i][1]*(height/540.0)
			x1 := peaks[i+1][0]*float64(w) - shift + rep
			y1 := float64(horY) - peaks[i+1][1]*(height/540.0)
			g.Color4(165, 198, 228, alpha)
			g.Vertex2(int32(x0), int32(y0))
			g.Vertex2(int32(x1), int32(y1))
			g.Vertex2(int32(x1), horY)

			g.Color4(190, 218, 242, alpha)
			g.Vertex2(int32(x0), int32(y0))
			g.Vertex2(int32(x1), horY)
			g.Vertex2(int32(x0), horY)
		}
	}
	g.End()
}
