package service

import (
	"net"
	"net/netip"
	"sync"
	"time"
)

// SystemTailscaleUp reports whether this machine is on a tailnet through the
// OS's own Tailscale (or any VPN handing out a 100.64.0.0/10 address): then a
// tailnet host is reached like a LAN one, through the OS route, and the
// embedded tsnet node -- with its own sign-in -- isn't needed for it.
// Cached briefly: connect paths ask several times per attempt.
func SystemTailscaleUp() bool {
	systemTailscaleMu.Lock()
	defer systemTailscaleMu.Unlock()
	if time.Since(systemTailscaleAt) < 5*time.Second {
		return systemTailscaleOK
	}
	systemTailscaleAt = time.Now()
	systemTailscaleOK = hasTailnetInterfaceAddr()
	return systemTailscaleOK
}

var (
	systemTailscaleMu sync.Mutex
	systemTailscaleAt time.Time
	systemTailscaleOK bool
)

var tailnetPrefix = netip.MustParsePrefix("100.64.0.0/10")

func hasTailnetInterfaceAddr() bool {
	ifaces, err := net.Interfaces()
	if err != nil {
		return false
	}
	for _, ifc := range ifaces {
		if ifc.Flags&net.FlagUp == 0 {
			continue
		}
		addrs, err := ifc.Addrs()
		if err != nil {
			continue
		}
		for _, a := range addrs {
			ipn, ok := a.(*net.IPNet)
			if !ok {
				continue
			}
			if ip, ok := netip.AddrFromSlice(ipn.IP); ok && tailnetPrefix.Contains(ip.Unmap()) {
				return true
			}
		}
	}
	return false
}

// needsEmbeddedTailnet: host is a tailnet address that only the embedded
// tsnet node can reach (no system Tailscale on this machine).
func needsEmbeddedTailnet(host string) bool {
	return isLikelyTailnetHost(host) && !SystemTailscaleUp()
}
