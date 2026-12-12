//go:build windows

package benchrender

import (
	"errors"
	"fmt"
	"runtime"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"
)

var (
	user32   = windows.NewLazySystemDLL("user32.dll")
	gdi32    = windows.NewLazySystemDLL("gdi32.dll")
	opengl32 = windows.NewLazySystemDLL("opengl32.dll")

	procRegisterClassExW              = user32.NewProc("RegisterClassExW")
	procCreateWindowExW               = user32.NewProc("CreateWindowExW")
	procDefWindowProcW                = user32.NewProc("DefWindowProcW")
	procDestroyWindow                 = user32.NewProc("DestroyWindow")
	procPeekMessageW                  = user32.NewProc("PeekMessageW")
	procTranslateMessage              = user32.NewProc("TranslateMessage")
	procDispatchMessageW              = user32.NewProc("DispatchMessageW")
	procPostQuitMessage               = user32.NewProc("PostQuitMessage")
	procGetDC                         = user32.NewProc("GetDC")
	procReleaseDC                     = user32.NewProc("ReleaseDC")
	procBeginPaint                    = user32.NewProc("BeginPaint")
	procEndPaint                      = user32.NewProc("EndPaint")
	procGetClientRect                 = user32.NewProc("GetClientRect")
	procGetSystemMetrics              = user32.NewProc("GetSystemMetrics")
	procSetCursor                     = user32.NewProc("SetCursor")
	procSetProcessDpiAwarenessContext = user32.NewProc("SetProcessDpiAwarenessContext")

	procChoosePixelFormat = gdi32.NewProc("ChoosePixelFormat")
	procSetPixelFormat    = gdi32.NewProc("SetPixelFormat")
	procSwapBuffers       = gdi32.NewProc("SwapBuffers")

	procWglCreateContext  = opengl32.NewProc("wglCreateContext")
	procWglDeleteContext  = opengl32.NewProc("wglDeleteContext")
	procWglMakeCurrent    = opengl32.NewProc("wglMakeCurrent")
	procWglGetProcAddress = opengl32.NewProc("wglGetProcAddress")

	procGlViewport     = opengl32.NewProc("glViewport")
	procGlMatrixMode   = opengl32.NewProc("glMatrixMode")
	procGlLoadIdentity = opengl32.NewProc("glLoadIdentity")
	procGlLoadMatrixf  = opengl32.NewProc("glLoadMatrixf")
	procGlEnable       = opengl32.NewProc("glEnable")
	procGlDisable      = opengl32.NewProc("glDisable")
	procGlBlendFunc    = opengl32.NewProc("glBlendFunc")
	procGlBegin        = opengl32.NewProc("glBegin")
	procGlEnd          = opengl32.NewProc("glEnd")
	procGlColor4ub     = opengl32.NewProc("glColor4ub")
	procGlVertex2i     = opengl32.NewProc("glVertex2i")
	procGlGenTextures  = opengl32.NewProc("glGenTextures")
	procGlBindTexture  = opengl32.NewProc("glBindTexture")
	procGlTexParameteri = opengl32.NewProc("glTexParameteri")
	procGlTexImage2D   = opengl32.NewProc("glTexImage2D")
	procGlTexCoord2fv  = opengl32.NewProc("glTexCoord2fv")
)

const (
	wsPopup      = 0x80000000
	wsVisible    = 0x10000000
	wsExTopmost  = 0x00000008
	csOwnDC      = 0x0020
	pmRemove     = 0x0001
	smCxScreen   = 0
	smCyScreen   = 1
	wmDestroy    = 0x0002
	wmClose      = 0x0010
	wmPaint      = 0x000F
	wmEraseBkgnd = 0x0014
	wmSetCursor  = 0x0020
	wmKeyDown    = 0x0100
	wmQuit       = 0x0012
	vkEscape     = 0x1B
	htClient     = 1

	pfdDrawToWindow = 0x00000004
	pfdSupportGL    = 0x00000020
	pfdDoubleBuffer = 0x00000001
	pfdTypeRGBA     = 0

	glLines            = 0x0001
	glTriangles        = 0x0004
	glQuads            = 0x0007
	glDepthTest        = 0x0B71
	glBlend            = 0x0BE2
	glScissorTest      = 0x0C11
	glSrcAlpha         = 0x0302
	glOneMinusSrcAlpha = 0x0303
	glModelview        = 0x1700
	glProjection       = 0x1701
	glTexture2D        = 0x0DE1
	glTextureMagFilter = 0x2800
	glTextureMinFilter = 0x2801
	glTextureWrapS     = 0x2802
	glTextureWrapT     = 0x2803
	glLinear           = 0x2601
	glClampToEdge      = 0x812F
	glRGBA             = 0x1908
	glUnsignedByte     = 0x1401

	// DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: window coordinates are
	// physical pixels, the same ones internal/monitors reports.
	dpiPerMonitorAwareV2 = ^uintptr(3) // (DPI_AWARENESS_CONTEXT)-4
)

type wndClassEx struct {
	Size       uint32
	Style      uint32
	WndProc    uintptr
	ClsExtra   int32
	WndExtra   int32
	Instance   windows.Handle
	Icon       windows.Handle
	Cursor     windows.Handle
	Background windows.Handle
	MenuName   *uint16
	ClassName  *uint16
	IconSm     windows.Handle
}

type winRect struct{ Left, Top, Right, Bottom int32 }

type winMsg struct {
	Hwnd    windows.HWND
	Message uint32
	WParam  uintptr
	LParam  uintptr
	Time    uint32
	Pt      struct{ X, Y int32 }
	Private uint32
}

type paintStruct struct {
	Hdc         windows.Handle
	Erase       int32
	Paint       winRect
	Restore     int32
	IncUpdate   int32
	RgbReserved [32]byte
}

type pixelFormatDescriptor struct {
	Size           uint16
	Version        uint16
	Flags          uint32
	PixelType      byte
	ColorBits      byte
	RedBits        byte
	RedShift       byte
	GreenBits      byte
	GreenShift     byte
	BlueBits       byte
	BlueShift      byte
	AlphaBits      byte
	AlphaShift     byte
	AccumBits      byte
	AccumRedBits   byte
	AccumGreenBits byte
	AccumBlueBits  byte
	AccumAlphaBits byte
	DepthBits      byte
	StencilBits    byte
	AuxBuffers     byte
	LayerType      byte
	Reserved       byte
	LayerMask      uint32
	VisibleMask    uint32
	DamageMask     uint32
}

type winGL struct{}

func (winGL) BeginFrame(w, h int) {
	procGlViewport.Call(0, 0, uintptr(w), uintptr(h))
	procGlDisable.Call(glScissorTest)
	procGlDisable.Call(glDepthTest)
	procGlMatrixMode.Call(glProjection)
	// Column-major 2D orthographic projection for (0, w, h, 0, -1, 1).
	mat := [16]float32{
		2 / float32(w), 0, 0, 0,
		0, -2 / float32(h), 0, 0,
		0, 0, -1, 0,
		-1, 1, 0, 1,
	}
	procGlLoadMatrixf.Call(uintptr(unsafe.Pointer(&mat[0])))
	procGlMatrixMode.Call(glModelview)
	procGlLoadIdentity.Call()
}

func (winGL) SetBlend(enable bool) {
	if enable {
		procGlEnable.Call(glBlend)
		procGlBlendFunc.Call(glSrcAlpha, glOneMinusSrcAlpha)
	} else {
		procGlDisable.Call(glBlend)
	}
}

func (winGL) LoadTextureRGBA(w, h int, pix []byte) uint32 {
	var tex uint32
	procGlGenTextures.Call(1, uintptr(unsafe.Pointer(&tex)))
	procGlBindTexture.Call(glTexture2D, uintptr(tex))
	procGlTexParameteri.Call(glTexture2D, glTextureMinFilter, glLinear)
	procGlTexParameteri.Call(glTexture2D, glTextureMagFilter, glLinear)
	procGlTexParameteri.Call(glTexture2D, glTextureWrapS, glClampToEdge)
	procGlTexParameteri.Call(glTexture2D, glTextureWrapT, glClampToEdge)
	procGlTexImage2D.Call(glTexture2D, 0, glRGBA, uintptr(w), uintptr(h), 0, glRGBA, glUnsignedByte, uintptr(unsafe.Pointer(&pix[0])))
	procGlBindTexture.Call(glTexture2D, 0)
	return tex
}

func (winGL) BindTexture(tex uint32) {
	if tex == 0 {
		procGlDisable.Call(glTexture2D)
		procGlBindTexture.Call(glTexture2D, 0)
	} else {
		procGlEnable.Call(glTexture2D)
		procGlBindTexture.Call(glTexture2D, uintptr(tex))
	}
}

func (winGL) BeginQuads()             { procGlBegin.Call(glQuads) }
func (winGL) BeginTriangles()         { procGlBegin.Call(glTriangles) }
func (winGL) BeginLines()             { procGlBegin.Call(glLines) }
func (winGL) End()                    { procGlEnd.Call() }
func (winGL) Color4(r, g, b, a uint8) { procGlColor4ub.Call(uintptr(r), uintptr(g), uintptr(b), uintptr(a)) }
func (winGL) TexCoord2(u, v float32) {
	uv := [2]float32{u, v}
	procGlTexCoord2fv.Call(uintptr(unsafe.Pointer(&uv[0])))
}
func (winGL) Vertex2(x, y int32)      { procGlVertex2i.Call(uintptr(x), uintptr(y)) }

func disableVSync() {
	name, _ := windows.BytePtrFromString("wglSwapIntervalEXT")
	addr, _, _ := procWglGetProcAddress.Call(uintptr(unsafe.Pointer(name)))
	if addr != 0 {
		syscall.SyscallN(addr, 0)
	}
}

func run(o options) error {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()

	if procSetProcessDpiAwarenessContext.Find() == nil {
		procSetProcessDpiAwarenessContext.Call(dpiPerMonitorAwareV2)
	}
	area := o.rect
	if area == nil {
		w, _, _ := procGetSystemMetrics.Call(smCxScreen)
		h, _, _ := procGetSystemMetrics.Call(smCyScreen)
		area = &Rect{0, 0, int(w), int(h)}
	}

	quit := false
	wndProc := windows.NewCallback(func(hwnd windows.HWND, msg uint32, wp, lp uintptr) uintptr {
		switch msg {
		case wmEraseBkgnd:
			return 1
		case wmPaint:
			var ps paintStruct
			procBeginPaint.Call(uintptr(hwnd), uintptr(unsafe.Pointer(&ps)))
			procEndPaint.Call(uintptr(hwnd), uintptr(unsafe.Pointer(&ps)))
			return 0
		case wmSetCursor:
			if lp&0xffff == htClient {
				procSetCursor.Call(0)
				return 1
			}
		case wmKeyDown:
			if wp == vkEscape {
				procDestroyWindow.Call(uintptr(hwnd))
				return 0
			}
		case wmClose:
			procDestroyWindow.Call(uintptr(hwnd))
			return 0
		case wmDestroy:
			quit = true
			procPostQuitMessage.Call(0)
			return 0
		}
		ret, _, _ := procDefWindowProcW.Call(uintptr(hwnd), uintptr(msg), wp, lp)
		return ret
	})

	className, _ := windows.UTF16PtrFromString("USBridgeBenchRender")
	title, _ := windows.UTF16PtrFromString(WindowTitle)
	var inst windows.Handle
	_ = windows.GetModuleHandleEx(0, nil, &inst)
	wc := wndClassEx{
		Style:     csOwnDC,
		WndProc:   wndProc,
		Instance:  inst,
		ClassName: className,
	}
	wc.Size = uint32(unsafe.Sizeof(wc))
	if atom, _, err := procRegisterClassExW.Call(uintptr(unsafe.Pointer(&wc))); atom == 0 {
		return fmt.Errorf("RegisterClassEx: %v", err)
	}
	hwnd, _, err := procCreateWindowExW.Call(
		wsExTopmost,
		uintptr(unsafe.Pointer(className)),
		uintptr(unsafe.Pointer(title)),
		wsPopup|wsVisible,
		uintptr(area.X), uintptr(area.Y), uintptr(area.W), uintptr(area.H),
		0, 0, uintptr(inst), 0)
	if hwnd == 0 {
		return fmt.Errorf("CreateWindowEx: %v", err)
	}
	hdc, _, _ := procGetDC.Call(hwnd)
	if hdc == 0 {
		return errors.New("GetDC failed")
	}
	defer procReleaseDC.Call(hwnd, hdc)

	pfd := pixelFormatDescriptor{
		Size:      uint16(unsafe.Sizeof(pixelFormatDescriptor{})),
		Version:   1,
		Flags:     pfdDrawToWindow | pfdSupportGL | pfdDoubleBuffer,
		PixelType: pfdTypeRGBA,
		ColorBits: 32,
	}
	pf, _, err := procChoosePixelFormat.Call(hdc, uintptr(unsafe.Pointer(&pfd)))
	if pf == 0 {
		return fmt.Errorf("ChoosePixelFormat: %v", err)
	}
	if ok, _, err := procSetPixelFormat.Call(hdc, pf, uintptr(unsafe.Pointer(&pfd))); ok == 0 {
		return fmt.Errorf("SetPixelFormat: %v", err)
	}
	hglrc, _, err := procWglCreateContext.Call(hdc)
	if hglrc == 0 {
		return fmt.Errorf("wglCreateContext: %v", err)
	}
	defer procWglDeleteContext.Call(hglrc)
	if ok, _, err := procWglMakeCurrent.Call(hdc, hglrc); ok == 0 {
		return fmt.Errorf("wglMakeCurrent: %v", err)
	}
	defer procWglMakeCurrent.Call(0, 0)
	disableVSync()

	var g winGL
	scene := newSceneState()
	scene.plate = o.plate
	period := time.Second / time.Duration(o.fps)
	next := time.Now()
	var msg winMsg
	for {
		for {
			ok, _, _ := procPeekMessageW.Call(uintptr(unsafe.Pointer(&msg)), 0, 0, 0, pmRemove)
			if ok == 0 {
				break
			}
			if msg.Message == wmQuit {
				return nil
			}
			procTranslateMessage.Call(uintptr(unsafe.Pointer(&msg)))
			procDispatchMessageW.Call(uintptr(unsafe.Pointer(&msg)))
		}
		if quit {
			return nil
		}

		var rc winRect
		procGetClientRect.Call(hwnd, uintptr(unsafe.Pointer(&rc)))
		scene.render(g, int(rc.Right-rc.Left), int(rc.Bottom-rc.Top), o.fps, stampNow())
		procSwapBuffers.Call(hdc)

		next = next.Add(period)
		if d := time.Until(next); d > 0 {
			time.Sleep(d)
		} else if d < -4*period {
			next = time.Now()
		}
	}
}
