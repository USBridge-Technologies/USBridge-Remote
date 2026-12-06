package gui

import (
	"image/color"

	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/view"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
)

// mobileFooterActionScroller is the Control footer action cluster on phones:
// a horizontal scroll of icons with small chevrons that appear when more
// content sits off-screen. Lives to the right of the burger so the menu
// button never scrolls under the icons.
type mobileFooterActionScroller struct {
	widget.BaseWidget
	scroll      *container.Scroll
	scrollHost  fyne.CanvasObject // ThemeOverride wrapping scroll (no bar)
	leftArrow   *mobileFooterScrollArrow
	rightArrow  *mobileFooterScrollArrow
	content     fyne.CanvasObject
	step        float32
}

func newMobileFooterActionScroller(content fyne.CanvasObject) *mobileFooterActionScroller {
	s := &mobileFooterActionScroller{content: content, step: 72}
	s.ExtendBaseWidget(s)
	s.scroll = container.NewHScroll(content)
	s.scroll.Direction = container.ScrollHorizontalOnly
	s.scroll.HideBars = true
	// Hide Fyne's scrollbar thumb/track — swipe + chevrons are enough on phones.
	s.scrollHost = container.NewThemeOverride(s.scroll, &footerHideScrollBarTheme{Theme: design.NewBrandTheme()})
	s.leftArrow = newMobileFooterScrollArrow(true, func() {
		s.nudge(-s.step)
	})
	s.rightArrow = newMobileFooterScrollArrow(false, func() {
		s.nudge(s.step)
	})
	s.scroll.OnScrolled = func(fyne.Position) {
		s.refreshArrows()
	}
	return s
}

// footerHideScrollBarTheme collapses the HScroll chrome so only the icon
// row (and optional chevrons) remains visible.
type footerHideScrollBarTheme struct {
	fyne.Theme
}

func (t *footerHideScrollBarTheme) Size(name fyne.ThemeSizeName) float32 {
	switch name {
	case theme.SizeNameScrollBar, theme.SizeNameScrollBarSmall:
		return 0
	}
	return t.Theme.Size(name)
}

func (t *footerHideScrollBarTheme) Color(name fyne.ThemeColorName, variant fyne.ThemeVariant) color.Color {
	switch name {
	case theme.ColorNameScrollBar, theme.ColorNameScrollBarBackground:
		return color.Transparent
	}
	return t.Theme.Color(name, variant)
}

func (s *mobileFooterActionScroller) nudge(delta float32) {
	if s.scroll == nil {
		return
	}
	off := s.scroll.Offset
	off.X += delta
	if off.X < 0 {
		off.X = 0
	}
	s.scroll.Offset = off
	s.scroll.Refresh()
	s.refreshArrows()
}

func (s *mobileFooterActionScroller) refreshArrows() {
	if s.scroll == nil || s.content == nil {
		return
	}
	viewW := s.scroll.Size().Width
	contentW := s.content.MinSize().Width
	if viewW <= 0 {
		viewW = s.Size().Width
	}
	overflow := contentW > viewW+1
	leftOn := overflow && s.scroll.Offset.X > 1
	rightOn := overflow && s.scroll.Offset.X+viewW < contentW-1
	if s.leftArrow != nil {
		if leftOn {
			s.leftArrow.Show()
		} else {
			s.leftArrow.Hide()
		}
		s.leftArrow.Refresh()
	}
	if s.rightArrow != nil {
		if rightOn {
			s.rightArrow.Show()
		} else {
			s.rightArrow.Hide()
		}
		s.rightArrow.Refresh()
	}
}

func (s *mobileFooterActionScroller) CreateRenderer() fyne.WidgetRenderer {
	return &mobileFooterActionScrollerRenderer{s: s}
}

func (s *mobileFooterActionScroller) MinSize() fyne.Size {
	s.ExtendBaseWidget(s)
	h := float32(32)
	if s.content != nil {
		if ch := s.content.MinSize().Height; ch > h {
			h = ch
		}
	}
	// Prefer filling remaining footer width; MinSize width stays small so
	// Border/layout can expand the scroller into leftover space.
	return fyne.NewSize(48, h)
}

type mobileFooterActionScrollerRenderer struct {
	s *mobileFooterActionScroller
}

func (r *mobileFooterActionScrollerRenderer) Layout(size fyne.Size) {
	s := r.s
	arrowW := float32(18)
	contentW := float32(0)
	contentH := float32(32)
	if s.content != nil {
		ms := s.content.MinSize()
		contentW = ms.Width
		if ms.Height > 0 {
			contentH = ms.Height
		}
	}
	y := (size.Height - contentH) / 2
	if y < 0 {
		y = 0
	}
	host := s.scrollHost
	if host == nil {
		host = s.scroll
	}
	if contentW > 0 && contentW <= size.Width {
		// Fits: pin the cluster to the right (same as the old footer pack),
		// vertically centered with the Tabs / burger baseline.
		s.scroll.Offset = fyne.NewPos(0, 0)
		host.Move(fyne.NewPos(size.Width-contentW, y))
		host.Resize(fyne.NewSize(contentW, contentH))
	} else {
		host.Move(fyne.NewPos(0, y))
		host.Resize(fyne.NewSize(size.Width, contentH))
	}
	s.leftArrow.Resize(fyne.NewSize(arrowW, contentH))
	s.leftArrow.Move(fyne.NewPos(0, y))
	s.rightArrow.Resize(fyne.NewSize(arrowW, contentH))
	s.rightArrow.Move(fyne.NewPos(size.Width-arrowW, y))
	s.refreshArrows()
}

func (r *mobileFooterActionScrollerRenderer) MinSize() fyne.Size {
	return r.s.MinSize()
}

func (r *mobileFooterActionScrollerRenderer) Refresh() {
	r.s.refreshArrows()
	canvas.Refresh(r.s)
}

func (r *mobileFooterActionScrollerRenderer) Objects() []fyne.CanvasObject {
	host := r.s.scrollHost
	if host == nil {
		host = r.s.scroll
	}
	return []fyne.CanvasObject{host, r.s.leftArrow, r.s.rightArrow}
}

func (r *mobileFooterActionScrollerRenderer) Destroy() {}

type mobileFooterScrollArrow struct {
	widget.BaseWidget
	left     bool
	onTap    func()
	hovered  bool
	label    *canvas.Text
	bg       *canvas.Rectangle
}

func newMobileFooterScrollArrow(left bool, onTap func()) *mobileFooterScrollArrow {
	a := &mobileFooterScrollArrow{left: left, onTap: onTap}
	a.ExtendBaseWidget(a)
	a.Hide()
	return a
}

func (a *mobileFooterScrollArrow) CreateRenderer() fyne.WidgetRenderer {
	glyph := "›"
	if a.left {
		glyph = "‹"
	}
	a.label = canvas.NewText(glyph, design.ColorConnectionBadgeText)
	a.label.TextSize = 16
	a.label.TextStyle = fyne.TextStyle{Bold: true}
	a.label.Alignment = fyne.TextAlignCenter
	a.bg = canvas.NewRectangle(color.NRGBA{R: 0x12, G: 0x14, B: 0x16, A: 0xe6})
	a.bg.CornerRadius = 4
	return widget.NewSimpleRenderer(container.NewStack(a.bg, a.label))
}

func (a *mobileFooterScrollArrow) MinSize() fyne.Size {
	return fyne.NewSize(18, 32)
}

func (a *mobileFooterScrollArrow) Tapped(*fyne.PointEvent) {
	if a.onTap != nil {
		a.onTap()
	}
}

// TappedSecondary: on a phone Fyne turns a tap whose up event the busy UI
// goroutine reaches after 300ms into a secondary tap; it is a tap there.
func (a *mobileFooterScrollArrow) TappedSecondary(ev *fyne.PointEvent) {
	if view.IsMobile() {
		a.Tapped(ev)
	}
}

func (a *mobileFooterScrollArrow) Cursor() desktop.Cursor {
	return desktop.PointerCursor
}

func (a *mobileFooterScrollArrow) MouseIn(*desktop.MouseEvent) {
	a.hovered = true
	if a.label != nil {
		a.label.Color = design.ColorTextLight
		a.label.Refresh()
	}
}

func (a *mobileFooterScrollArrow) MouseOut() {
	a.hovered = false
	if a.label != nil {
		a.label.Color = design.ColorConnectionBadgeText
		a.label.Refresh()
	}
}

func (a *mobileFooterScrollArrow) MouseMoved(*desktop.MouseEvent) {}
