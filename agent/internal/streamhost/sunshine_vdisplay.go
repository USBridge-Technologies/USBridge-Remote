package streamhost

import (
	"encoding/json"
	"errors"
	"fmt"
	"log"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"

	"usbridge_agent/internal/displaypower"
)

// The virtual monitor for Sunshine and Vibepollo on Windows. Neither has one the agent
// can use (Sunshine has none; Vibepollo's is SudoVDA, and the agent keeps it off -- see
// Start), so the agent attaches the shared MttVDD monitor itself, the way RustShine does
// in-process: in the mode of the "virtual:WxH@HZ" output, made the primary display
// unless turned off, the only display if asked. It goes on right before the stream host
// starts and comes off when it stops, and the stream host's output_name is pointed at
// it. The display calls themselves are displaypower's, run in the user's session
// (runDisplayHelper).

// sunshineVirtualDisplay is the agent's own choice for the next virtual monitor, kept
// next to sunshine.conf (not in it: neither host knows these keys).
type sunshineVirtualDisplay struct {
	// Spec is "WxH@HZ" while a virtual display is the selected output, else "".
	Spec string `json:"spec,omitempty"`
	// Primary: make it the primary display. nil means yes, like RustShine's
	// virtual_display_primary.
	Primary *bool `json:"primary,omitempty"`
	// Exclusive: switch the other monitors off while it is attached.
	Exclusive bool `json:"exclusive,omitempty"`
	// LinuxAdapter: the DRM card adapter_name was pointed at for the vkms
	// monitor (Linux), so it is cleared again when a physical one is picked.
	LinuxAdapter string `json:"linux_adapter,omitempty"`
}

func (v sunshineVirtualDisplay) primary() bool { return v.Primary == nil || *v.Primary }

func (b *sunshineBackend) virtualDisplayPath(name string) string {
	dir := b.sunshineDataDir()
	if dir == "" {
		return ""
	}
	return filepath.Join(dir, name)
}

// virtualDisplayConfigPath holds sunshineVirtualDisplay.
func (b *sunshineBackend) virtualDisplayConfigPath() string {
	return b.virtualDisplayPath("usbridge_virtual_display.json")
}

// virtualDisplayStatePath holds displaypower's VirtualState of the attached monitor:
// what to undo, even after a crash.
func (b *sunshineBackend) virtualDisplayStatePath() string {
	return b.virtualDisplayPath("usbridge_virtual_display_state.json")
}

func (b *sunshineBackend) loadVirtualDisplay() sunshineVirtualDisplay {
	var v sunshineVirtualDisplay
	if p := b.virtualDisplayConfigPath(); p != "" {
		if data, err := os.ReadFile(p); err == nil {
			_ = json.Unmarshal(data, &v)
		}
	}
	return v
}

func (b *sunshineBackend) saveVirtualDisplay(v sunshineVirtualDisplay) error {
	p := b.virtualDisplayConfigPath()
	if p == "" {
		return fmt.Errorf("no state dir")
	}
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		return err
	}
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	return os.WriteFile(p, data, 0o644)
}

// VirtualDisplaySupported: Windows with the MttVDD driver installed.
func (b *sunshineBackend) VirtualDisplaySupported() bool {
	switch runtime.GOOS {
	case "windows":
		return virtualDriverInstalled()
	case "linux":
		// The agent's vkms monitor, captured by KMS connector name.
		return agentVirtualDisplays()
	}
	return false
}

// VirtualDisplayPrimary reports the saved "make the virtual monitor the primary display"
// choice (on unless turned off).
func (b *sunshineBackend) VirtualDisplayPrimary() bool { return b.loadVirtualDisplay().primary() }

// SetVirtualDisplayExclusive saves whether the next virtual monitor is the only display.
func (b *sunshineBackend) SetVirtualDisplayExclusive(exclusive bool) error {
	v := b.loadVirtualDisplay()
	v.Exclusive = exclusive
	return b.saveVirtualDisplay(v)
}

// TakeLegacyVirtualExclusive reports an Exclusive saved before the agent took "only the
// virtual monitor" over for every stream host (app.virtualOthersWatchdog), and turns
// it off.
func (b *sunshineBackend) TakeLegacyVirtualExclusive() bool {
	v := b.loadVirtualDisplay()
	if !v.Exclusive {
		return false
	}
	v.Exclusive = false
	return b.saveVirtualDisplay(v) == nil
}

// SetVirtualDisplayPrimary saves the choice for the next virtual monitor and applies it
// to the attached one right away. live reports whether one was attached.
func (b *sunshineBackend) SetVirtualDisplayPrimary(primary bool) (live bool, err error) {
	v := b.loadVirtualDisplay()
	v.Primary = &primary
	if err := b.saveVirtualDisplay(v); err != nil {
		return false, err
	}
	state := b.virtualDisplayStatePath()
	if runtime.GOOS != "windows" || displaypower.LoadState(state) == nil {
		return false, nil
	}
	res, err := runDisplayHelper("primary", state, boolArg(primary))
	if err != nil {
		return true, err
	}
	if res.Error != "" {
		return true, errors.New(res.Error)
	}
	return true, nil
}

func boolArg(v bool) string {
	if v {
		return "1"
	}
	return "0"
}

// applyVirtualDisplayLocked runs right before the stream host launches (b.mu held): it
// points output_name at the virtual monitor when that is the selected output. The
// monitor itself is the agent's, up for a session only (app.virtualOthersWatchdog);
// one an agent from before that left attached is taken off here.
func (b *sunshineBackend) applyVirtualDisplayLocked() {
	if runtime.GOOS == "linux" {
		b.applyLinuxVirtualDisplayLocked()
		return
	}
	if runtime.GOOS != "windows" {
		return
	}
	b.releaseVirtualDisplayLocked()
	v := b.loadVirtualDisplay()
	if v.Spec == "" {
		b.adaptOutputNameLocked()
		return
	}
	if !virtualDriverInstalled() {
		log.Printf("[sunshine] virtual display %s selected but the MttVDD driver is not installed -- streaming the configured monitor", v.Spec)
		return
	}
	res, err := runDisplayHelper("vname", "-")
	if err != nil || res.State == nil || res.State.FriendlyName == "" {
		log.Printf("[sunshine] virtual display %s: no name for it (%v %s) -- streaming the configured monitor", v.Spec, err, res.Error)
		return
	}
	// The friendly name, which both forks map to the display (Vibepollo upstream,
	// Sunshine through the Streamers-Forks patch in display_device.cpp); it is up by
	// the time a session asks for it. Rubylight matches no friendly name, only its
	// own device id, the device path ('#' starts a comment in sunshine.conf) or the
	// GDI name, so it gets the GDI name the monitor will come up under.
	name := res.State.FriendlyName
	if b.rubylight {
		if res.State.GDIName == "" {
			log.Printf("[rubylight] virtual display %s: no GDI name for it -- streaming the configured monitor", v.Spec)
			return
		}
		name = res.State.GDIName
	}
	log.Printf("[sunshine] virtual display %s is %q (up for sessions only)", v.Spec, name)
	if err := b.setConfigKey("output_name", name); err != nil {
		log.Printf("[sunshine] could not point output_name at the virtual display: %v", err)
	}
}

// applyLinuxVirtualDisplayLocked points KMS capture at the agent's vkms
// monitor (up for sessions only) when it is the selected output: output_name
// takes the connector's name ("Virtual-1"), which Sunshine's and Vibepollo's
// kmsgrab map to their monitor index, adapter_name its card.
func (b *sunshineBackend) applyLinuxVirtualDisplayLocked() {
	v := b.loadVirtualDisplay()
	if v.Spec == "" {
		if v.LinuxAdapter != "" {
			if b.ConfigKey("adapter_name") == v.LinuxAdapter {
				_ = b.setConfigKey("adapter_name", "")
			}
			v.LinuxAdapter = ""
			_ = b.saveVirtualDisplay(v)
		}
		return
	}
	if !agentVirtualDisplays() {
		return
	}
	connector, card, err := displaypower.PlannedVirtual()
	if err != nil {
		log.Printf("[sunshine] virtual display %s: %v -- streaming the configured monitor", v.Spec, err)
		return
	}
	log.Printf("[sunshine] virtual display %s is %s %s (up for sessions only)", v.Spec, card, connector)
	if err := b.setConfigKey("output_name", connector); err != nil {
		log.Printf("[sunshine] could not point output_name at the virtual display: %v", err)
	}
	if err := b.setConfigKey("adapter_name", card); err != nil {
		log.Printf("[sunshine] could not point adapter_name at the virtual display: %v", err)
	}
	v.LinuxAdapter = card
	_ = b.saveVirtualDisplay(v)
}

// releaseVirtualDisplayLocked takes off a monitor an agent from before session-long
// virtual monitors left attached (b.mu held).
func (b *sunshineBackend) releaseVirtualDisplayLocked() {
	if runtime.GOOS != "windows" {
		return
	}
	state := b.virtualDisplayStatePath()
	if state == "" || displaypower.LoadState(state) == nil {
		return
	}
	if res, err := runDisplayHelper("apply", state); err != nil || res.Error != "" {
		log.Printf("[sunshine] taking the virtual display off: %v %s", err, res.Error)
		return
	}
	log.Printf("[sunshine] virtual display detached, desktop restored")
}

// virtualDriverInstalled reports whether the MttVDD driver is there; set on Windows
// (vdisplay.DriverInstalled).
var virtualDriverInstalled = func() bool { return false }

// sessionDisplayHelperRun runs the display helper in the active console session; set on
// Windows (the service lives in session 0, where display changes are refused).
var sessionDisplayHelperRun func(exe string, args []string) ([]byte, error)

// runDisplayHelper runs `<agent exe> vdisplay-helper args...` and returns its result. A
// package var so tests can stand in for it.
var runDisplayHelper = func(args ...string) (displaypower.HelperResult, error) {
	exe, err := os.Executable()
	if err != nil {
		return displaypower.HelperResult{}, err
	}
	full := append([]string{displaypower.HelperArg}, args...)
	var out []byte
	if useSunshineSessionBroker() && sessionDisplayHelperRun != nil {
		out, err = sessionDisplayHelperRun(exe, full)
	} else {
		cmd := exec.Command(exe, full...)
		configureProcess(cmd)
		out, err = cmd.CombinedOutput()
	}
	res, perr := displaypower.ParseHelperOutput(out)
	if perr != nil {
		if err != nil {
			return res, fmt.Errorf("%v: %v", err, perr)
		}
		return res, perr
	}
	return res, nil
}

// sessionDisplayHelperStart starts the display helper in the active console session
// without waiting for it; set on Windows and Linux.
var sessionDisplayHelperStart func(exe string, args []string) error

// StartDisplayWatcher starts `vdisplay-helper watch` for state in the user's session:
// it puts the displays back if this agent dies mid-session and stays down
// (displaypower.WatchAgent). For the Windows service, on Linux and macOS; elsewhere a no-op.
func StartDisplayWatcher(state, service string) error {
	if (runtime.GOOS == "windows" && !useSunshineSessionBroker()) || sessionDisplayHelperStart == nil {
		return nil
	}
	exe, err := os.Executable()
	if err != nil {
		return err
	}
	return sessionDisplayHelperStart(exe, []string{displaypower.HelperArg, "watch", state, strconv.Itoa(os.Getpid()), service})
}

// RunDisplayHelper runs a displaypower helper command in the user's session (see
// runDisplayHelper), for the agent's own display changes around a stream host's
// virtual monitor.
func RunDisplayHelper(args ...string) (displaypower.HelperResult, error) {
	return runDisplayHelper(args...)
}
