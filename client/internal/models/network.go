package models

import "time"

// KVM network settings and event log (/api/network/*, /api/events): the
// device menu's Network settings and Event log, for boards without a
// screen.

// NetIPConfig is DHCP or a static address.
type NetIPConfig struct {
	Mode    string `json:"mode"` // "dhcp" or "static"
	IP      string `json:"ip,omitempty"`
	Netmask string `json:"netmask,omitempty"`
	Gateway string `json:"gateway,omitempty"`
	DNS     string `json:"dns,omitempty"`
}

type EthernetStatus struct {
	Available bool        `json:"available"`
	Interface string      `json:"interface,omitempty"`
	Connected bool        `json:"connected"`
	IP        string      `json:"ip,omitempty"`
	MAC       string      `json:"mac,omitempty"`
	Gateway   string      `json:"gateway,omitempty"`
	Speed     string      `json:"speed,omitempty"`
	Config    NetIPConfig `json:"config"`
}

type WiFiStatus struct {
	Available  bool        `json:"available"`
	Interface  string      `json:"interface,omitempty"`
	Enabled    bool        `json:"enabled"`
	Connected  bool        `json:"connected"`
	Connecting bool        `json:"connecting"`
	SSID       string      `json:"ssid,omitempty"`
	Signal     int         `json:"signal"`
	IP         string      `json:"ip,omitempty"`
	LastError  string      `json:"last_error,omitempty"`
	Config     NetIPConfig `json:"config"`
}

type NetworkStatus struct {
	Ethernet EthernetStatus `json:"ethernet"`
	WiFi     WiFiStatus     `json:"wifi"`
}

type WiFiNetwork struct {
	SSID      string `json:"ssid"`
	Signal    int    `json:"signal"`
	Security  string `json:"security"`
	Connected bool   `json:"connected"`
}

// KVMEvent is one entry of the KVM's event log.
type KVMEvent struct {
	Timestamp  time.Time `json:"timestamp"`
	Type       string    `json:"type"`
	ShortDesc  string    `json:"short_desc"`
	DetailDesc string    `json:"detail_desc"`
	ExtraData  string    `json:"extra_data"`
}

// KVM power & performance (/api/settings/power).
type PowerStep struct {
	Value int    `json:"value"`
	Label string `json:"label"`
}

type PowerRow struct {
	Key     string      `json:"key"`
	Label   string      `json:"label"`
	Steps   []PowerStep `json:"steps"`
	Value   int         `json:"value"`
	Default int         `json:"default"`
}

type PowerSettings struct {
	Available bool       `json:"available"`
	Rows      []PowerRow `json:"rows"`
}

// KVM firmware updates (/api/settings/update).
type UpdateStatus struct {
	Version  string `json:"version"`
	Checking bool   `json:"checking"` // a check or an update is running
	Updating bool   `json:"updating"` // an update is being downloaded and written
	Progress int    `json:"progress"` // 0-100 while updating, -1 unknown
	Status   string `json:"status,omitempty"`
	Message  string `json:"message,omitempty"`
	At       string `json:"at,omitempty"`
}

type SnapshotTiming struct {
	QuietPeriodSec         int `json:"quiet_period_sec"`
	MinSnapshotGapSec      int `json:"min_snapshot_gap_sec"`
	MaxSnapshotIntervalSec int `json:"max_snapshot_interval_sec"`
}

// KVM SD card (/api/settings/sdcard).
type SDCardStatus struct {
	Present         bool           `json:"present"`
	Mounted         bool           `json:"mounted"`
	FileSystem      string         `json:"filesystem,omitempty"`
	TotalBytes      uint64         `json:"total_bytes"`
	UsedBytes       uint64         `json:"used_bytes"`
	FreeBytes       uint64         `json:"free_bytes"`
	FormatAllowed   bool           `json:"format_allowed"`
	FormatBlockedBy string         `json:"format_blocked_by,omitempty"`
	Formatting      bool           `json:"formatting"`
	FormatStep      string         `json:"format_step,omitempty"`
	FormatError     string         `json:"format_error,omitempty"`
	Snapshots       SnapshotTiming `json:"snapshots"`
}

// What the KVM shows the PC (usbridge web/identity_api.go): the monitor's
// EDID and the USB device's identity.
type EDIDPreset struct {
	ID     string `json:"id"`
	Label  string `json:"label"`
	MaxRes string `json:"max_res,omitempty"`
	MaxHz  int    `json:"max_hz,omitempty"`
	Audio  bool   `json:"audio,omitempty"`
}

type EDIDStatus struct {
	Supported  bool         `json:"supported"`
	Presets    []EDIDPreset `json:"presets"`
	Selected   string       `json:"selected"`
	PowerCycle bool         `json:"power_cycle_required"`
	// An MS2130 capture card (chip "ms2130") is written in the background:
	// Writing with the preset Pending, Phase and Progress (0..100); Error is
	// the last write's failure.
	Chip     string `json:"chip,omitempty"`
	Writing  bool   `json:"writing,omitempty"`
	Pending  string `json:"pending,omitempty"`
	Phase    string `json:"phase,omitempty"`
	Progress int    `json:"progress,omitempty"`
	Error    string `json:"error,omitempty"`
}

type USBIdentity struct {
	ID       string `json:"id"`
	Label    string `json:"label"`
	Audio    bool   `json:"audio"`
	Absolute bool   `json:"absolute,omitempty"`
}

type USBIdentityStatus struct {
	Identities []USBIdentity `json:"identities"`
	KBM        string        `json:"kbm"`
	Audio      string        `json:"audio"`
	Profile    string        `json:"profile,omitempty"`
}

// The KVM describes its settings menu itself (/api/settings/menu); a "rows"
// section is a read-only page drawn from /api/settings/section?id=.
type MenuSection struct {
	ID    string `json:"id"`
	Title string `json:"title"`
	Kind  string `json:"kind"`
}

type InfoRow struct {
	Label string `json:"label"`
	Value string `json:"value"`
	Level string `json:"level,omitempty"` // ok, warn, crit
}
