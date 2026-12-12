// sunshineBackend locates the Sunshine (Moonlight GameStream host) binary
// and manages the subset of sunshine.conf that the agent controls. On all
// platforms Sunshine is bundled locally next to the agent binary: as
// Sunshine.app on macOS, sunshine.exe on Windows, and sunshine.AppImage on
// Linux. The agent sets web_bind_address=127.0.0.1 before each start so the
// HTTPS admin UI only listens on localhost (requires itsme228/Sunshine fork).
package streamhost

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
)

// AdminUser is the fixed Sunshine web-UI username.
const sunshineAdminUser = "sunshine"

// sunshineProcess abstracts a running Sunshine child process regardless of
// how it was launched -- a plain exec.Cmd (the normal case on every
// platform), or a process re-homed into the active console session via
// internal/sessionlaunch (Windows only, when this agent is itself running
// as the LocalSystem USBridgeAgent service -- see useSunshineSessionBroker's
// doc comment for why that path exists at all). Mirrors rustshineProcess in
// rustshine_backend.go exactly, kept as a separate type only because
// sunshineBackend and rustshineBackend are otherwise fully independent.
type sunshineProcess interface {
	Pid() int
	Kill() error
	Wait() error
}

type sunshineExecCmdProcess struct{ cmd *exec.Cmd }

func (p sunshineExecCmdProcess) Pid() int    { return p.cmd.Process.Pid }
func (p sunshineExecCmdProcess) Kill() error { return p.cmd.Process.Kill() }
func (p sunshineExecCmdProcess) Wait() error { return p.cmd.Wait() }

// trackedSunshineProc wraps a sunshineProcess with a channel closed once
// Wait() has returned, so Start()/Stop() can tell "the kernel finished
// reaping this process" apart from "Kill() was sent but the process is
// still stuck" without blocking on Wait() themselves.
type trackedSunshineProc struct {
	sunshineProcess
	done chan struct{}
	once sync.Once
}

func newTrackedSunshineProc(p sunshineProcess) *trackedSunshineProc {
	return &trackedSunshineProc{sunshineProcess: p, done: make(chan struct{})}
}

func (t *trackedSunshineProc) Wait() error {
	err := t.sunshineProcess.Wait()
	t.once.Do(func() { close(t.done) })
	return err
}

// terminate asks the process to exit cleanly (SIGTERM) and reports whether
// the request was delivered. Windows has no SIGTERM for another process
// (Signal fails), so there it returns false and callers kill right away
// instead of waiting out sunshineStopGrace for nothing -- that wait added
// 3 s to every stop, every benchmark switch included. Sunshine restores
// its NVIDIA profile changes from its undo file on the next start.
func (t *trackedSunshineProc) terminate() bool {
	if p, ok := t.sunshineProcess.(sunshineExecCmdProcess); ok {
		return p.cmd.Process.Signal(syscall.SIGTERM) == nil
	}
	return false
}

func (t *trackedSunshineProc) exited(d time.Duration) bool {
	select {
	case <-t.done:
		return true
	case <-time.After(d):
		return false
	}
}

var (
	// sunshineHangGrace is how long the admin port may stay unreachable
	// while the process is still "running" before Start() declares it hung.
	// Generous: a legitimate cold start (encoder probing, KMS setup) can
	// take a while and must never be mistaken for a hang.
	sunshineHangGrace = 60 * time.Second
	// sunshineStopGrace is how long Stop()/hang recovery waits after
	// SIGTERM (and again after SIGKILL) before giving up on the process.
	sunshineStopGrace = 3 * time.Second
)

// errSunshineStuck means the old Sunshine process survived SIGKILL (its
// threads are in uninterruptible kernel sleep, e.g. a uinput gamepad
// teardown deadlocked against a game holding force-feedback state). It
// cannot be killed from userspace, and launching a second instance would
// only fight the first over its ports, so Start() reports this and retries
// on the next watchdog tick instead.
var errSunshineStuck = errors.New("sunshine: previous process is stuck in the kernel and cannot be killed (reboot may be required)")

// recoverHungLocked is called by Start() with b.mu held while b.proc != nil.
// It returns (true, nil) when the process looks healthy (or is still within
// its grace period) and Start() should no-op, (false, nil) when the hung
// process was killed and reaped and Start() should launch a fresh one, and
// (true, err) when the process could not be killed.
func (b *sunshineBackend) recoverHungLocked(adminPort int) (bool, error) {
	if adminPort <= 0 || portReachable(adminPort, 300*time.Millisecond) {
		b.unhealthySince = time.Time{}
		return true, nil
	}
	now := time.Now()
	if b.unhealthySince.IsZero() {
		b.unhealthySince = now
		return true, nil
	}
	if now.Sub(b.unhealthySince) < sunshineHangGrace {
		return true, nil
	}
	tp, ok := b.proc.(*trackedSunshineProc)
	if !ok {
		return true, nil
	}
	log.Printf("[sunshine] pid=%d alive but admin port %d unreachable for %s -- treating as hung, killing it",
		tp.Pid(), adminPort, now.Sub(b.unhealthySince).Round(time.Second))
	_ = tp.Kill()
	if !tp.exited(sunshineStopGrace) {
		return true, errSunshineStuck
	}
	b.proc = nil
	b.unhealthySince = time.Time{}
	return false, nil
}

// stopProcLocked stops proc gracefully (SIGTERM, bounded wait) before
// falling back to SIGKILL, so Sunshine gets to tear down its virtual
// uinput devices itself instead of being killed mid-teardown.
func stopProcLocked(proc sunshineProcess) error {
	tp, tracked := proc.(*trackedSunshineProc)
	if tracked && tp.terminate() {
		if tp.exited(sunshineStopGrace) {
			return nil
		}
		log.Printf("[sunshine] pid=%d ignored SIGTERM for %s, sending SIGKILL", tp.Pid(), sunshineStopGrace)
	}
	if err := proc.Kill(); err != nil {
		return err
	}
	// Return once it is really gone, not just signalled.
	if tracked && !tp.exited(sunshineStopGrace) {
		log.Printf("[sunshine] pid=%d still running %s after SIGKILL", tp.Pid(), sunshineStopGrace)
	}
	return nil
}

// useSunshineSessionBroker reports whether Start should launch Sunshine via
// sunshineSessionBrokerLaunch (re-homing it into the active console
// session) instead of as a plain child of this process. Always false except
// on Windows when this agent is itself running as the LocalSystem
// USBridgeAgent service (see sunshine_process_windows.go's init) --
// everywhere else Start()'s own session already has real desktop/display
// access, so the plain exec.Command path works fine.
//
// Why this exists at all: Sunshine enumerates monitors via the Windows CCD
// API (QueryDisplayConfig), which requires access to the calling process's
// window station. A LocalSystem service lives permanently in the
// non-interactive Session 0 (see internal/sessionlaunch's package doc), so
// QueryDisplayConfig fails there with ERROR_ACCESS_DENIED and Sunshine logs
// "Currently available display devices: []", falling back to a single fake
// 1024x768 virtual monitor -- confirmed live on this exact machine.
// rustshineBackend already re-homes gamestream-server into the active
// session for the analogous reason (its DXGI enumeration also needs a real
// session, just for a different underlying API); Sunshine's launch path
// never got the same treatment until now.
var useSunshineSessionBroker = func() bool { return false }

// sunshineSessionBrokerLaunch launches Sunshine inside the currently active
// console session. Set by sunshine_process_windows.go's init on Windows;
// nil (never called, since useSunshineSessionBroker() is always false) on
// every other platform.
var sunshineSessionBrokerLaunch func(exe string, args []string, workDir string, stdout, stderr *os.File) (sunshineProcess, error)

// errSunshineNoActiveSessionMarker lets Start() recognize "no active
// console session yet" (nobody has reached the logon screen, or a fast-
// user-switch is mid-transition) without importing internal/sessionlaunch
// directly -- mirrors errNoActiveSessionMarker in rustshine_backend.go.
var errSunshineNoActiveSessionMarker = fmt.Errorf("sunshine: no active console session")

// sunshineBackend implements Backend against a bundled Sunshine instance.
// All state that used to live as package-level globals is an instance field
// here instead, so a Backend value is self-contained and safe to construct
// more than once (e.g. in tests).
type sunshineBackend struct {
	// vibepollo: this instance runs Vibepollo (Nonary's Sunshine fork, from Streamers-Forks)
	// instead of Sunshine. Same config file, state file, admin API and pairing -- Vibepollo
	// is a Sunshine fork, and the two are never running at once -- so everything but the
	// binary and the name is shared.
	vibepollo bool
	// rubylight: this instance runs Rubylight (RamazanKara/Rubylight, from Streamers-Forks,
	// Windows x64). Uses --config-dir/--no-tray/--web-bind and MttVDD + USB broker.
	rubylight bool

	mu          sync.Mutex
	exeDir      string
	stateDir    string
	launchPath  string
	capExecPath string
	logPath     string
	proc        sunshineProcess
	// adminPort is set by Start; SessionActive needs it despite taking no
	// args itself -- mirrors rustshineBackend.adminPort exactly.
	adminPort int
	// sessionTracker is SessionActive's fallback for a staged Sunshine build
	// that predates /api/session-status (see SessionActive's doc comment).
	sessionTracker sessionActiveTracker
	// watchdog is only used on macOS (see sunshine_process_other.go) — a
	// detached helper process that kills Sunshine if the agent disappears.
	// Left nil, and never referenced, on Linux/Windows where the OS itself
	// (Pdeathsig / a Job Object) enforces the same guarantee.
	watchdog *exec.Cmd
	onExit   func() // see SetOnExit
	// unhealthySince is when the admin port was first seen unreachable
	// while proc was still tracked; zero while healthy. See recoverHungLocked.
	unhealthySince time.Time

	// activeAdminPassword holds the per-session randomly generated admin
	// password. Set in Start() via --creds before Sunshine launches.
	activeAdminPassword string

	// windowsDir holds the directory containing sunshine.exe. Only used for
	// legacyDataDir (one-time migration off Sunshine's pre-sunshineDataDir
	// default location, ./config/sunshine.conf next to the exe on Windows)
	// — every other path now comes from sunshineDataDir instead.
	windowsDir string

	supportedCodecsCache struct {
		mu        sync.Mutex
		codecs    []string
		flags     int // raw ServerCodecModeSupport behind codecs
		fetchedAt time.Time
	}
}

var _ Backend = (*sunshineBackend)(nil)

// forgetSupportedCodecs drops the cached /serverinfo codec list: a (re)started
// stream host is asked again (see supportedCodecsCacheTTL).
func (b *sunshineBackend) forgetSupportedCodecs() {
	b.supportedCodecsCache.mu.Lock()
	b.supportedCodecsCache.fetchedAt = time.Time{}
	b.supportedCodecsCache.mu.Unlock()
}

// supportedCodecsCacheTTL is documented on SupportedVideoCodecs. Short, and the
// cache is dropped on every (re)start (forgetSupportedCodecs): a stream host asked
// right after it starts answers before its encoder probe is through (Vibepollo
// probes PyroWave last: 0x301 for a minute, 0x01010301 after), and 30 minutes kept
// PyroWave and AV1 off the client's codec list.
const supportedCodecsCacheTTL = time.Minute

// NewSunshine constructs the Sunshine-backed Backend implementation. exeDir
// is the agent binary's own directory (used to locate the bundled Sunshine
// tree); stateDir is the agent's persistent state directory (used to stage
// a writable copy of Sunshine when running from a read-only AppImage mount,
// and to persist the admin password across restarts); logPath captures
// Sunshine's stdout/stderr.
func NewSunshine(exeDir, stateDir, logPath string) Backend {
	b := &sunshineBackend{
		exeDir:   exeDir,
		stateDir: stateDir,
		logPath:  logPath,
	}
	b.launchPath = b.runtimeBinaryPath()
	if runtime.GOOS == "windows" && b.launchPath != "" {
		b.windowsDir = filepath.Dir(b.launchPath)
	}
	return b
}

// adminPass returns the in-memory admin password set this session (internal).
func (b *sunshineBackend) adminPass() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.activeAdminPassword
}

// AdminUser returns the fixed Sunshine web-UI username.
func (b *sunshineBackend) AdminUser() string { return sunshineAdminUser }

// AdminPass returns the current session admin password. Falls back to the
// persisted file from the previous session if bootstrap is still in
// progress (it waits up to 20s for Sunshine to start).
func (b *sunshineBackend) AdminPass() string {
	if p := b.adminPass(); p != "" {
		return p
	}
	if pf := b.adminPassFile(); pf != "" {
		if data, err := os.ReadFile(pf); err == nil {
			if p := strings.TrimSpace(string(data)); p != "" {
				return p
			}
		}
	}
	return ""
}

// adminPassFile returns the path where the current admin password is
// persisted so the next launch can use it to rotate to a new one.
func (b *sunshineBackend) adminPassFile() string {
	cp := b.ConfigPath()
	if cp == "" {
		return ""
	}
	return filepath.Join(filepath.Dir(cp), "usbridge_admin_pass")
}

// generatePassword creates a cryptographically-random 20-character hex
// password. crypto/rand.Read never fails on supported OS (macOS/Linux/
// Windows all provide a reliable entropy source), so no fallback to a known
// string is needed.
func generatePassword() string {
	b := make([]byte, 10)
	if _, err := rand.Read(b); err != nil {
		// Should be unreachable: OS-level RNG failure is fatal.
		log.Panicf("[sunshine] crypto/rand unavailable: %v", err)
	}
	return hex.EncodeToString(b)
}

// sunshineStageBinary is the Sunshine the agent downloaded from
// Streamers-Forks (forkrelease.SunshineBinary), set by the app wherever the
// agent no longer ships one. Once there it is preferred over a
// bundled one an older agent install still has.
var sunshineStageBinary atomic.Value // string

// SetSunshineStageBinary tells binaryPath where the agent's own downloaded
// Sunshine is.
func SetSunshineStageBinary(path string) { sunshineStageBinary.Store(path) }

// vibepolloStageBinary is the Vibepollo the agent downloaded from Streamers-Forks
// (forkrelease.VibepolloBinary), set by the app; there is no bundled one.
var vibepolloStageBinary atomic.Value // string

// SetVibepolloStageBinary tells a Vibepollo backend where the agent's downloaded
// Vibepollo is.
func SetVibepolloStageBinary(path string) { vibepolloStageBinary.Store(path) }

// VibepolloAvailable reports whether a downloaded Vibepollo is on disk.
func VibepolloAvailable() bool {
	p, _ := vibepolloStageBinary.Load().(string)
	if p == "" {
		return false
	}
	info, err := os.Stat(p)
	return err == nil && !info.IsDir()
}

var rubylightStageBinary atomic.Value // string

// SetRubylightStageBinary registers a downloaded Rubylight binary (butterpollo.exe) for NewRubylight.
func SetRubylightStageBinary(path string) { rubylightStageBinary.Store(path) }

// RubylightAvailable reports whether a downloaded Rubylight binary is on disk.
func RubylightAvailable() bool {
	if runtime.GOOS != "windows" {
		return false
	}
	p, _ := rubylightStageBinary.Load().(string)
	if p == "" {
		return false
	}
	info, err := os.Stat(p)
	return err == nil && !info.IsDir()
}

// NewRubylight constructs the Rubylight-backed Backend (Windows x64).
func NewRubylight(exeDir, stateDir, logPath string) Backend {
	b := &sunshineBackend{
		exeDir:    exeDir,
		stateDir:  stateDir,
		logPath:   logPath,
		rubylight: true,
	}
	b.launchPath = b.runtimeBinaryPath()
	if runtime.GOOS == "windows" && b.launchPath != "" {
		b.windowsDir = filepath.Dir(b.launchPath)
	}
	return b
}

// IsRubylight reports whether this is the Rubylight flavour of the backend.
func (b *sunshineBackend) IsRubylight() bool { return b.rubylight }

// NewVibepollo constructs the Vibepollo-backed Backend: the Sunshine backend run on the
// agent's downloaded Vibepollo. Its USB devices go through the USBridge USB broker when the
// build carries the patch (`--usbridge-bridge` probe), like the Sunshine fork.
func NewVibepollo(exeDir, stateDir, logPath string) Backend {
	b := &sunshineBackend{
		exeDir:    exeDir,
		stateDir:  stateDir,
		logPath:   logPath,
		vibepollo: true,
	}
	b.launchPath = b.runtimeBinaryPath()
	if runtime.GOOS == "windows" && b.launchPath != "" {
		b.windowsDir = filepath.Dir(b.launchPath)
	}
	return b
}

// IsVibepollo reports whether this is the Vibepollo flavour of the backend.
func (b *sunshineBackend) IsVibepollo() bool { return b.vibepollo }

// binaryPath returns the path to the sunshine binary, or "" if it can't be
// found (not installed/bundled, or unsupported OS).
func (b *sunshineBackend) binaryPath() string {
	if b.vibepollo {
		if p, _ := vibepolloStageBinary.Load().(string); p != "" {
			if info, err := os.Stat(p); err == nil && !info.IsDir() {
				return p
			}
		}
		return ""
	}
	if b.rubylight {
		if p, _ := rubylightStageBinary.Load().(string); p != "" {
			if info, err := os.Stat(p); err == nil && !info.IsDir() {
				return p
			}
		}
		return ""
	}
	if p, _ := sunshineStageBinary.Load().(string); p != "" {
		if info, err := os.Stat(p); err == nil && !info.IsDir() {
			return p
		}
	}
	exeDir := b.exeDir
	switch runtime.GOOS {
	case "linux":
		// Bundled alongside agent (cmake install tree: sunshine/usr/bin/sunshine).
		// Built with SUNSHINE_BUILD_APPIMAGE=ON — assets are relative to cwd.
		local := filepath.Join(exeDir, "sunshine", "usr", "bin", "sunshine")
		if _, err := os.Stat(local); err == nil {
			return local
		}
		// Inside our AppImage: both binaries share usr/bin/ under $APPDIR.
		inBin := filepath.Join(exeDir, "sunshine")
		if info, err := os.Stat(inBin); err == nil && !info.IsDir() {
			return inBin
		}
		// A previously-staged runtime copy (see stageSunshineRuntime) is still
		// our own bundled build, just relocated out of a read-only AppImage
		// mount — prefer it over anything on system PATH. This also covers
		// dev/test runs of the agent binary launched from outside its normal
		// install tree (e.g. /tmp), where neither check above finds anything,
		// but a real bundled binary was staged here by an earlier run.
		if b.stateDir != "" {
			staged := filepath.Join(b.stateDir, "sunshine-runtime", "usr", "bin", "sunshine")
			if info, err := os.Stat(staged); err == nil && !info.IsDir() {
				return staged
			}
		}
		// Never a system-installed sunshine (an apt/distro package on PATH):
		// only our signed fork, bundled or staged, is ever run.
		return ""
	case "windows":
		return filepath.Join(exeDir, "sunshine", "sunshine.exe")
	case "darwin":
		return filepath.Join(exeDir, "sunshine", "Sunshine.app", "Contents", "MacOS", "sunshine")
	default:
		return ""
	}
}

// runtimeBinaryPath returns the path Sunshine should actually be launched
// from, and the path `setcap` should target for KMS capture. On Linux, when
// running from inside an AppImage, the bundled binary lives on the
// squashfs/FUSE mount that the AppImage runtime sets up — which is
// read-only, so `pkexec setcap` on it always fails silently (the pkexec
// prompt succeeds, but the capability is never actually written). To fix
// that, the bundled Sunshine tree is copied once into stateDir, which is a
// normal writable directory, and that copy is used instead.
func (b *sunshineBackend) runtimeBinaryPath() string {
	src := b.binaryPath()
	if runtime.GOOS != "linux" || src == "" || b.stateDir == "" {
		return src
	}
	if b.vibepollo || b.rubylight {
		return src
	}
	if staged, _ := sunshineStageBinary.Load().(string); staged != "" && src == staged {
		// The agent's own download already lives in the writable state dir.
		return src
	}
	if os.Getenv("APPIMAGE") == "" {
		// Not running from an AppImage mount — the bundled path is already
		// on a normal writable filesystem.
		return src
	}
	dst, err := stageSunshineRuntime(src, b.stateDir)
	if err != nil {
		log.Printf("[sunshine] failed to stage writable copy for KMS setcap: %v", err)
		return src
	}
	return dst
}

// stageSunshineRuntime copies the bundled Sunshine binary, its usr/local/assets
// (shaders/web UI/config templates), and its usr/lib (shared libraries bundled
// by linuxdeploy, which the binary's RPATH=$ORIGIN/../lib resolves against)
// from src's read-only AppImage mount into stateDir/sunshine-runtime, skipping
// the copy if a matching one is already there (compared by size + mtime).
// Omitting usr/lib here would leave the staged binary unable to resolve its
// bundled dependencies (e.g. libminiupnpc.so.17) once it's copied outside the
// AppImage mount, since RPATH is resolved relative to the binary's own path.
func stageSunshineRuntime(src, stateDir string) (string, error) {
	root := filepath.Join(stateDir, "sunshine-runtime")
	dstBin := filepath.Join(root, "usr", "bin", "sunshine")

	srcInfo, err := os.Stat(src)
	if err != nil {
		return "", err
	}
	if dstInfo, err := os.Stat(dstBin); err == nil &&
		dstInfo.Size() == srcInfo.Size() && dstInfo.ModTime().Equal(srcInfo.ModTime()) {
		return dstBin, nil
	}

	// Build the whole tree in a private tmp dir first and only make it
	// visible at `root` via a final rename, instead of RemoveAll(root) +
	// copy-in-place. Two agent instances (e.g. a locally built AppImage and
	// the downloaded release, or two copies of the same one launched by
	// mistake) can both reach this point around the same time; with
	// copy-in-place, one instance's RemoveAll could fire while a Sunshine
	// process spawned by the OTHER instance was mid-read of these same
	// shader/asset files, handing it truncated/empty content (the
	// "ConvertUV.frag: syntax error, unexpected end of file" corruption).
	// Building off to the side means `root` is always either the prior
	// complete tree or the new one, never a partially-written mix.
	tmpRoot, err := os.MkdirTemp(stateDir, "sunshine-runtime.tmp-")
	if err != nil {
		return "", err
	}
	defer os.RemoveAll(tmpRoot) // no-op once renamed into place below

	tmpBin := filepath.Join(tmpRoot, "usr", "bin", "sunshine")
	if err := os.MkdirAll(filepath.Dir(tmpBin), 0o755); err != nil {
		return "", err
	}
	if err := copyFile(src, tmpBin, srcInfo.Mode()); err != nil {
		return "", err
	}
	if err := os.Chtimes(tmpBin, srcInfo.ModTime(), srcInfo.ModTime()); err != nil {
		return "", err
	}

	// usr/local/assets and usr/lib sit 3 dirs up from usr/bin/sunshine in the
	// source tree (see Start()'s cwd handling, which relies on the same layout).
	appDir := filepath.Dir(filepath.Dir(filepath.Dir(src)))
	srcAssets := filepath.Join(appDir, "usr", "local", "assets")
	if info, err := os.Stat(srcAssets); err == nil && info.IsDir() {
		if err := copyDir(srcAssets, filepath.Join(tmpRoot, "usr", "local", "assets")); err != nil {
			return "", err
		}
	}
	srcLib := filepath.Join(appDir, "usr", "lib")
	if info, err := os.Stat(srcLib); err == nil && info.IsDir() {
		if err := copyDir(srcLib, filepath.Join(tmpRoot, "usr", "lib")); err != nil {
			return "", err
		}
	}

	// Swap the fully-built tree into place. os.Rename is atomic when both
	// paths are on the same filesystem (guaranteed: both under stateDir),
	// but can't replace a non-empty directory, so the old tree has to be
	// removed first — this still leaves a brief window where `root` doesn't
	// exist, but it's a single fast syscall pair rather than the many
	// milliseconds a full asset copy used to hold `root` half-written for.
	if err := os.RemoveAll(root); err != nil {
		return "", err
	}
	if err := os.Rename(tmpRoot, root); err != nil {
		return "", err
	}

	return dstBin, nil
}

func copyFile(src, dst string, mode os.FileMode) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := os.OpenFile(dst, os.O_CREATE|os.O_TRUNC|os.O_WRONLY, mode)
	if err != nil {
		return err
	}
	defer out.Close()
	_, err = io.Copy(out, in)
	return err
}

func copyDir(src, dst string) error {
	return filepath.WalkDir(src, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		target := filepath.Join(dst, rel)
		if d.IsDir() {
			return os.MkdirAll(target, 0o755)
		}
		info, err := d.Info()
		if err != nil {
			return err
		}
		return copyFile(path, target, info.Mode())
	})
}

// DisplayName identifies this backend for display purposes only (GUI
// status, /api/status, logs) — see streamhost.Identity.
func (b *sunshineBackend) DisplayName() string {
	if b.vibepollo {
		return "Vibepollo (Open Source)"
	}
	return "Sunshine (Open Source)"
}

// BinaryPath returns the (staged-if-needed) path Sunshine is launched from.
func (b *sunshineBackend) BinaryPath() string { return b.launchPath }

// CapExecPath returns what the Linux KMS grant targets for Sunshine: the
// root of the bundled (staged-if-needed) Sunshine install tree, which
// permissions copies into the root-owned streamerlaunch.SunshineDir. ""
// off Linux or when no bundled Sunshine is found.
//
// This used to be a user-writable sunshine_capexec with cap_sys_admin that
// exec'd whatever path it was given -- i.e. CAP_SYS_ADMIN for any process
// running as this user, no password needed. See internal/streamerlaunch.
func (b *sunshineBackend) CapExecPath() string {
	if runtime.GOOS != "linux" {
		return ""
	}
	bin := b.runtimeBinaryPath()
	if bin == "" || filepath.Base(filepath.Dir(bin)) != "bin" {
		return ""
	}
	return filepath.Dir(filepath.Dir(filepath.Dir(bin)))
}

// SetCapExecPath sets the installed usbridge-streamer-launch path Start
// uses (`<launcher> --run-sunshine -- <args>`, which execs the root-owned
// Sunshine tree with CAP_SYS_ADMIN) when the capture mode is "kms". ""
// means Start launches the bundled Sunshine directly.
func (b *sunshineBackend) SetCapExecPath(capExecPath string) {
	b.mu.Lock()
	defer b.mu.Unlock()
	b.capExecPath = capExecPath
}

// Running reports whether this backend's Sunshine instance is currently alive.
func (b *sunshineBackend) Running() bool {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.proc != nil
}

// Pid returns the running Sunshine process's PID, or 0 if not running.
func (b *sunshineBackend) Pid() int {
	b.mu.Lock()
	defer b.mu.Unlock()
	if b.proc == nil {
		return 0
	}
	return b.proc.Pid()
}

// Start launches Sunshine if it isn't already running (by this backend, or
// reachable on adminPort — e.g. a system-installed Sunshine service). No-op
// if the launch path doesn't exist.
func (b *sunshineBackend) Start(adminPort int) error {
	b.mu.Lock()
	defer b.mu.Unlock()
	b.adminPort = adminPort
	if b.proc != nil {
		if handled, err := b.recoverHungLocked(adminPort); handled {
			return err
		}
	}
	if b.proc == nil {
		// The agent may have downloaded Sunshine since this backend was
		// built (first run, or an update replacing a bundled one).
		if p := b.runtimeBinaryPath(); p != "" && p != b.launchPath {
			if _, err := os.Stat(p); err == nil {
				log.Printf("[sunshine] using %s", p)
				b.launchPath = p
				if runtime.GOOS == "windows" && b.windowsDir == "" {
					b.windowsDir = filepath.Dir(p)
				}
			}
		}
	}
	if b.launchPath == "" {
		return nil
	}
	if _, err := os.Stat(b.launchPath); err != nil {
		log.Printf("[sunshine] launch path not found, skipping auto-start: %s", b.launchPath)
		return nil
	}
	if adminPort > 0 && portReachable(adminPort, 300*time.Millisecond) {
		// Something is answering on adminPort, but b.proc == nil (checked
		// above) means it's definitely not a process THIS backend object
		// spawned and is tracking. It used to be tempting to assume "must be
		// Sunshine, already running from a previous life of this same
		// backend" and just adopt whatever password was last persisted to
		// adminPassFile -- but nothing actually verifies that assumption,
		// and when it's wrong (a leftover RustShine gamestream-server, or a
		// Sunshine/RustShine instance owned by a *different* agent process
		// entirely) every SubmitPIN/ListClients/UnpairClient call sends a
		// password that has nothing to do with whatever's actually
		// listening, and gets rejected with 401 on every single request --
		// confirmed live, this exact bug. Kill it by name instead (covers
		// both backends' known process names) and fall through to a normal
		// fresh launch below: deterministic and always ends with a Sunshine
		// this backend actually knows the credentials for, at the cost of a
		// brief stream interruption in the rare case where it really was our
		// own still-healthy Sunshine surviving an agent restart.
		log.Printf("[sunshine] admin port %d is reachable but not tracked by this process -- clearing it instead of adopting unverified credentials", adminPort)
		killOrphanStreamerProcesses()
		deadline := time.Now().Add(3 * time.Second)
		for portReachable(adminPort, 200*time.Millisecond) && time.Now().Before(deadline) {
			time.Sleep(100 * time.Millisecond)
		}
		if portReachable(adminPort, 200*time.Millisecond) {
			return fmt.Errorf("sunshine: admin port %d still occupied by an unrecognized process after attempting to clear it", adminPort)
		}
	}

	// One-time, copy-only migration from Sunshine's own default config
	// location (shared with any independently-installed standalone
	// Sunshine on the same machine — the actual bug being fixed here) into
	// this agent's own isolated sunshineDataDir. See migrateLegacyData's
	// doc comment for why this is safe to run unconditionally on every
	// Start(): it's a no-op once already migrated (or on a fresh install).
	b.migrateLegacyData()
	if dir := b.sunshineDataDir(); dir != "" {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			log.Printf("[sunshine] warning: could not create %s: %v", dir, err)
		}
	}

	// Pin web_bind_address to 127.0.0.1 so the HTTPS admin UI is only reachable
	// on localhost, independently of bind_address (which restricts streaming ports
	// to the VPN/LAN interface). Requires our itsme228/Sunshine fork.
	if err := b.setConfigKey("web_bind_address", "127.0.0.1"); err != nil {
		log.Printf("[sunshine] warning: could not set web_bind_address: %v", err)
	}
	if b.vibepollo {
		// Vibepollo brings its own virtual display driver (SudoVDA) and a per-client
		// virtual monitor. The agent's display is the one every streamer shares (MttVDD,
		// installed by vdisplay and attached by applyVirtualDisplayLocked below), so
		// Vibepollo captures the configured output like Sunshine does.
		if err := b.setConfigKey("virtual_display_mode", "disabled"); err != nil {
			log.Printf("[vibepollo] warning: could not set virtual_display_mode: %v", err)
		}
		// Its display helper (a separate process that re-modes the captured display per
		// client) is not wanted either: the agent sets the virtual monitor's mode. Left
		// on, it only fails to launch under the session broker (ERROR_ACCESS_DENIED) on
		// every session start and arms retry cooldowns.
		if err := b.setConfigKey("dd_configuration_option", "disabled"); err != nil {
			log.Printf("[vibepollo] warning: could not set dd_configuration_option: %v", err)
		}
		// Desktop Duplication, unless a capture was picked: Vibepollo's default is
		// Windows.Graphics.Capture through its tools\sunshine_wgc_capture.exe helper,
		// which the Streamers-Forks build doesn't ship -- every session failed to
		// launch it (error 2) and streamed nothing, physical monitor or virtual.
		if runtime.GOOS == "windows" && strings.TrimSpace(b.ConfigKey("capture")) == "" {
			if err := b.setConfigKey("capture", "ddx"); err != nil {
				log.Printf("[vibepollo] warning: could not set capture: %v", err)
			}
		}
	}
	if b.rubylight {
		if err := b.setConfigKey("virtual_display_mode", "disabled"); err != nil {
			log.Printf("[rubylight] warning: could not set virtual_display_mode: %v", err)
		}
		if err := b.setConfigKey("dd_configuration_option", "disabled"); err != nil {
			log.Printf("[rubylight] warning: could not set dd_configuration_option: %v", err)
		}
		if err := b.setConfigKey("gamepad", "none"); err != nil {
			log.Printf("[rubylight] warning: could not set gamepad: %v", err)
		}
		if err := b.setConfigKey("file_state", b.credentialsFilePath()); err != nil {
			log.Printf("[rubylight] warning: could not set file_state: %v", err)
		}
		if err := b.setConfigKey("credentials_file", b.credentialsFilePath()); err != nil {
			log.Printf("[rubylight] warning: could not set credentials_file: %v", err)
		}
		if err := b.setConfigKey("file_apps", b.appsFilePath()); err != nil {
			log.Printf("[rubylight] warning: could not set file_apps: %v", err)
		}
		if err := b.setConfigKey("cert", b.certPath()); err != nil {
			log.Printf("[rubylight] warning: could not set cert: %v", err)
		}
		if err := b.setConfigKey("pkey", b.pkeyPath()); err != nil {
			log.Printf("[rubylight] warning: could not set pkey: %v", err)
		}
	}
	// The agent's own virtual monitor, when it is the selected output (Windows).
	b.applyVirtualDisplayLocked()

	// The portable build expects sunshine_state.json to already
	// exist before --creds can write into it; create an empty-but-valid
	// template so the file is there when --creds runs. This also heals
	// 0-byte corrupt files on Linux that cause --creds to fail silently.
	if err := b.ensureSunshineStateFile(); err != nil {
		log.Printf("[sunshine] warning: could not pre-create sunshine_state.json: %v", err)
	}

	// Provisions the shared TLS identity (see shared_auth.go) into
	// pkey.pem/cert.pem and root.uniqueid, and converges root.named_devices
	// with rust-shine's/punktfunk's own trust lists -- so a Moonlight
	// client already paired with whichever backend was active before this
	// Start() stays paired here too, instead of needing a fresh PIN just
	// because the active backend changed. Best-effort: never blocks Start
	// over it, same discipline as ensureSunshineStateFile above.
	b.importLegacySunshinePairings()
	ReconcileSharedAuth(b.stateDir)

	// Set a fresh random admin password before starting Sunshine so the
	// process always starts with credentials we generated (not a stale or
	// default password). --creds writes directly to sunshine_state.json.
	// sunshineConfigArgs pins every path Sunshine touches (config,
	// sunshine_state.json, apps.json, its own log, TLS keypair) to
	// sunshineDataDir instead of Sunshine's own default resolution — see
	// its doc comment for why the config path must come first, before
	// --creds.
	newPass := generatePassword()
	credsCmd := exec.Command(b.launchPath, append(b.sunshineConfigArgs(), "--creds", sunshineAdminUser, newPass)...)
	configureProcess(credsCmd)
	// Sunshine resolves config paths (including sunshine_state.json) relative
	// to its process CWD on Windows, not its exe path. Without setting Dir,
	// --creds runs from the agent's CWD and writes to the wrong location while
	// the main Sunshine process (which has Dir set below) reads from a different
	// path — the credentials never match.
	if sunshineDir := filepath.Dir(b.launchPath); sunshineDir != "" && sunshineDir != "." {
		credsCmd.Dir = sunshineDir
	}
	if out, err := credsCmd.CombinedOutput(); err != nil {
		log.Printf("[sunshine] --creds failed: %v: %s", err, out)
	} else {
		b.activeAdminPassword = newPass
		if pf := b.adminPassFile(); pf != "" {
			_ = os.WriteFile(pf, []byte(newPass), 0600)
		}
		log.Printf("[sunshine] admin password set (user=%s)", sunshineAdminUser)
	}

	// With the launcher set (Linux KMS capture only — see SetCapExecPath),
	// run the root-owned Sunshine tree through it: CAP_SYS_ADMIN arrives
	// via the ambient set, so Sunshine never carries a file capability
	// (which would break its RPATH-based library resolution). The launcher
	// chdirs into that tree itself.
	var launchExe string
	var launchArgs []string
	if b.capExecPath != "" {
		launchExe = b.capExecPath
		// Vibepollo's own root-owned tree, never Sunshine's.
		runFlag := "--run-sunshine"
		if b.vibepollo {
			runFlag = "--run-vibepollo"
		}
		launchArgs = append([]string{runFlag, "--"}, b.sunshineConfigArgs()...)
	} else {
		launchExe = b.launchPath
		launchArgs = b.sunshineConfigArgs()
	}

	var launchDir string
	switch runtime.GOOS {
	case "linux":
		// Sunshine built with SUNSHINE_BUILD_APPIMAGE=ON uses ./usr/local/assets
		// relative to cwd. Set cwd to the root of the install tree (3 dirs up from
		// usr/bin/sunshine), which is either the AppImage $APPDIR or the staging dir.
		launchDir = filepath.Dir(filepath.Dir(filepath.Dir(b.launchPath)))
	default:
		// Windows (and macOS) Sunshine resolves assets/ relative to its process
		// cwd, not its own exe path. Without this, launching from the agent
		// (whose own cwd may differ) breaks shader/asset lookup with
		// ERROR_PATH_NOT_FOUND while double-clicking sunshine.exe directly
		// works by accident (Explorer sets cwd to the exe's own folder).
		launchDir = filepath.Dir(b.launchPath)
	}

	var logFile *os.File
	if b.logPath != "" {
		if err := os.MkdirAll(filepath.Dir(b.logPath), 0o755); err != nil {
			log.Printf("[sunshine] failed to create log dir for %s: %v", b.logPath, err)
		} else if f, err := os.OpenFile(b.logPath, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o644); err != nil {
			log.Printf("[sunshine] failed to open log file %s: %v", b.logPath, err)
		} else {
			logFile = f
		}
	}

	var proc sunshineProcess
	if useSunshineSessionBroker() {
		sp, err := sunshineSessionBrokerLaunch(launchExe, launchArgs, launchDir, logFile, logFile)
		if err != nil {
			if errors.Is(err, errSunshineNoActiveSessionMarker) {
				// Nobody has reached the logon screen's active session yet
				// (fresh boot, fast-user-switch mid-transition, ...). Not a
				// failure -- Start() gets called again on the next
				// sunshineWatchdog tick, so this quietly waits rather than
				// logging a "failure" every 15s until someone logs in.
				log.Printf("[sunshine] no active console session yet, deferring start")
				return nil
			}
			return err
		}
		log.Printf("[sunshine] started (session-broker) pid=%d launch=%s", sp.Pid(), launchExe)
		b.forgetSupportedCodecs()
		proc = sp
	} else {
		cmd := exec.Command(launchExe, launchArgs...)
		configureProcess(cmd)
		cmd.Env = append(os.Environ(), usbBrokerEnviron())
		if launchDir != "" && launchDir != "." {
			cmd.Dir = launchDir
		}
		if logFile != nil {
			cmd.Stdout = logFile
			cmd.Stderr = logFile
		}
		if err := cmd.Start(); err != nil {
			return err
		}
		log.Printf("[sunshine] started pid=%d launch=%s", cmd.Process.Pid, launchExe)
		b.forgetSupportedCodecs()
		afterStart(b, cmd)
		proc = sunshineExecCmdProcess{cmd}
	}

	tracked := newTrackedSunshineProc(proc)
	b.proc = tracked
	b.unhealthySince = time.Time{}
	go b.watchProcessExit(tracked)

	return nil
}

// watchProcessExit blocks until proc exits (however it exits — clean
// shutdown, killed by Stop(), or a crash such as the ENet null-pointer-
// dereference bug in Sunshine's host_create) and then clears b.proc, so
// Start()'s "already running, no-op" fast path stops believing a dead
// process is still alive. Without this, a crashed Sunshine can only be
// recovered by restarting the whole agent, since nothing else ever notices
// the child died.
//
// Only clears b.proc if it's still THIS proc: a concurrent Stop() or a
// newer Start() may have already replaced it with a different process, and
// this stale watcher must not clobber that.
func (b *sunshineBackend) watchProcessExit(proc sunshineProcess) {
	err := proc.Wait()
	log.Printf("[sunshine] process exited: %v", err)
	b.mu.Lock()
	wasOurs := b.proc == proc
	if wasOurs {
		b.proc = nil
	}
	onExit := b.onExit
	b.mu.Unlock()
	// Fires outside the lock -- onExit (see SetOnExit) is app.startSunshine,
	// which itself calls back into Start() and takes this same mutex;
	// calling it while still holding b.mu here would deadlock.
	if wasOurs && onExit != nil {
		onExit()
	}
}

// SetOnExit registers a callback fired the instant watchProcessExit notices
// this backend's own child process has died (any reason: a normal Stop() or
// a crash). Without this, nothing actually restarts a crashed Sunshine until
// app.sunshineWatchdog's own next periodic tick -- up to
// sunshineWatchdogInterval (15s) of a client staring at a frozen stream
// after every crash, even though this backend itself knew the process had
// died essentially instantly via cmd.Wait(). The periodic watchdog still
// runs as a backstop, just no longer the *only* path to recovery.
func (b *sunshineBackend) SetOnExit(fn func()) {
	b.mu.Lock()
	defer b.mu.Unlock()
	b.onExit = fn
}

// Stop terminates a Sunshine instance started by this backend. If this
// backend never actually spawned it (b.proc is nil -- e.g. Start() never
// ran on this object, or this is a fresh Backend value constructed just to
// switch away from Sunshine), it still kills any orphaned sunshine/
// gamestream-server/usbridge-streamer process by name so a caller that
// expects Stop() to leave the ports free (SetStreamBackend, in particular)
// can actually rely on that -- mirrors rustshineBackend.Stop()'s identical
// fallback, added for the same reason: a blank b.proc used to mean Stop()
// silently did nothing, which is exactly what let a stale Sunshine or
// RustShine instance survive a backend switch and keep answering PIN
// submissions with credentials that no longer matched what the new backend
// was sending.
func (b *sunshineBackend) Stop() error {
	b.mu.Lock()
	defer b.mu.Unlock()
	var err error
	if b.proc != nil {
		log.Printf("[sunshine] stopping pid=%d", b.proc.Pid())
		err = stopProcLocked(b.proc)
		if err != nil && isAccessDenied(err) {
			// See rustshine_backend.go's Stop() for why: our handle lacks
			// PROCESS_TERMINATE, most likely because sunshine.exe is
			// running with higher privilege than the agent has right now.
			// Ask Windows to prompt for elevation (UAC) and retry through
			// that instead of silently leaving it running.
			if elevErr := elevatedKillByPID(b.proc.Pid()); elevErr != nil {
				log.Printf("[sunshine] elevated kill also failed: %v", elevErr)
			} else {
				err = nil
			}
		}
		b.proc = nil
	} else {
		log.Printf("[sunshine] stopping orphaned process by name")
		killOrphanStreamerProcesses()
	}
	if b.watchdog != nil && b.watchdog.Process != nil {
		// Stop the watchdog too: we're already terminating Sunshine
		// ourselves, and leaving the watchdog running risks it waking up
		// later and killing an unrelated process if that PID gets reused.
		_ = b.watchdog.Process.Kill()
		b.watchdog = nil
	}
	b.releaseVirtualDisplayLocked()
	return err
}

func portReachable(port int, timeout time.Duration) bool {
	conn, err := net.DialTimeout("tcp", net.JoinHostPort(adminHost(), strconv.Itoa(port)), timeout)
	if err != nil {
		return false
	}
	_ = conn.Close()
	return true
}

// WaitReady polls adminPort until Sunshine's HTTPS/NvHTTP listener (the same
// one the client's Launch()/GetServerInfo() calls hit) accepts a connection,
// or the deadline passes. Start only waits for the OS to fork the process,
// not for Sunshine's own bootstrap (config parse, KMS/Wayland enumeration,
// binding its listeners) to finish — a caller that restarts Sunshine and
// then immediately lets a client reconnect (e.g. switching the captured
// monitor) races that bootstrap. Returns true once reachable, false if it
// never became reachable within deadline.
func (b *sunshineBackend) WaitReady(adminPort int, deadline time.Duration) bool {
	if adminPort <= 0 {
		return true
	}
	start := time.Now()
	for time.Since(start) < deadline {
		if portReachable(adminPort, 250*time.Millisecond) {
			return true
		}
		time.Sleep(100 * time.Millisecond)
	}
	return false
}

// adminHost returns the host for Sunshine admin API calls. web_bind_address
// is always set to 127.0.0.1 before Sunshine starts, so the admin HTTPS
// server only listens on localhost.
func adminHost() string { return "127.0.0.1" }

// ensureSunshineStateFile creates sunshine_state.json with a valid template
// if it does not already exist, or if the existing file is corrupt (fails to
// parse as a JSON object). On Windows the portable Sunshine build will not
// create this file itself — --creds only *updates* an existing one, so the
// file must pre-exist with valid JSON or credential bootstrap silently
// no-ops: confirmed live on a machine where this file had somehow been
// zeroed out (265 bytes, all NUL -- exact cause unconfirmed, but plausibly
// an interrupted write from a prior crash/AV scan) -- every subsequent
// --creds run reported success (exit 0, activeAdminPassword and
// usbridge_admin_pass both updated) while sunshine_state.json's mtime never
// moved, because Sunshine's --creds merges into the existing file rather
// than overwriting it wholesale and silently gives up when that file isn't
// parseable JSON. The result: Sunshine's real on-disk username/password
// never changed, every admin API call (including the PIN pairing relay)
// failed Basic Auth ("Web UI: [127.0.0.1] -- not authorized" in Sunshine's
// own log) forever after, and the Moonlight client fell back to showing the
// PIN on-screen for manual entry instead of auto-pairing. A stat-only
// existence check can never catch or heal this -- validate the content too.
//
// uniqueid must be a non-empty UUID: Sunshine treats an empty uniqueid as
// "first run" and regenerates the entire file on startup, wiping any
// credentials that --creds wrote before the main process started.
func (b *sunshineBackend) ensureSunshineStateFile() error {
	stateFile := b.credentialsFilePath()
	if stateFile == "" {
		return nil
	}
	if data, err := os.ReadFile(stateFile); err == nil {
		var probe map[string]any
		if json.Unmarshal(data, &probe) == nil && len(probe) > 0 {
			return nil // already exists and is valid JSON
		}
		// Corrupt: back up for forensics (best-effort) before overwriting so
		// a fresh template can replace it below.
		backup := stateFile + ".corrupt-" + strconv.FormatInt(time.Now().Unix(), 10)
		if err := os.Rename(stateFile, backup); err != nil {
			log.Printf("[sunshine] warning: could not back up corrupt %s to %s: %v", stateFile, backup, err)
		} else {
			log.Printf("[sunshine] %s was corrupt (invalid JSON) -- backed up to %s and regenerating", stateFile, backup)
		}
	}
	if err := os.MkdirAll(filepath.Dir(stateFile), 0o755); err != nil {
		return err
	}
	uid, err := randomUUID()
	if err != nil {
		return err
	}
	content := `{
    "username": "sunshine",
    "salt": "",
    "password": "",
    "root": {
        "uniqueid": "` + uid + `",
        "named_devices": []
    }
}
`
	return os.WriteFile(stateFile, []byte(content), 0o644)
}

// randomUUID returns a random UUID v4 string (xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx).
func randomUUID() (string, error) {
	b := make([]byte, 16)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	b[6] = (b[6] & 0x0f) | 0x40 // version 4
	b[8] = (b[8] & 0x3f) | 0x80 // variant bits
	return hex.EncodeToString(b[0:4]) + "-" + hex.EncodeToString(b[4:6]) + "-" +
		hex.EncodeToString(b[6:8]) + "-" + hex.EncodeToString(b[8:10]) + "-" + hex.EncodeToString(b[10:16]), nil
}

// Ports returns Sunshine's fixed TCP ports (HTTPS, HTTP, web-UI HTTPS, RTSP)
// and UDP ports (video, control, audio, mic) relative to its NvHTTP base
// port (Sunshine's "port" config value), per Sunshine's documented
// port-offset scheme.
func (b *sunshineBackend) Ports(basePort int) (tcp []int, udp []int) {
	tcp = []int{basePort - 5, basePort, basePort + 1, basePort + 21}
	udp = []int{basePort + 9, basePort + 10, basePort + 11, basePort + 13}
	return tcp, udp
}
