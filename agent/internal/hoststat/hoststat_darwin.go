package hoststat

import (
	"os/exec"
	"strconv"
	"strings"
	"time"

	"golang.org/x/sys/unix"
)

func Read() Stat {
	var s Stat
	if boot, err := unix.SysctlTimeval("kern.boottime"); err == nil {
		s.Uptime = time.Since(time.Unix(boot.Sec, int64(boot.Usec)*1000))
	}
	if total, err := unix.SysctlUint64("hw.memsize"); err == nil {
		s.MemTotal = total
		if out, err := exec.Command("vm_stat").Output(); err == nil {
			s.MemUsed = min(parseVMStat(string(out)), total)
		}
	}
	s.DiskUsed, s.DiskTotal = rootDisk()
	return s
}

func netBytes() uint64 {
	out, err := exec.Command("netstat", "-ibn").Output()
	if err != nil {
		return 0
	}
	return parseNetstat(string(out))
}

// parseVMStat is Activity Monitor's "used": app, wired and compressed memory.
func parseVMStat(text string) uint64 {
	pageSize := uint64(4096)
	if _, rest, ok := strings.Cut(text, "page size of "); ok {
		if n, err := strconv.ParseUint(strings.Fields(rest)[0], 10, 64); err == nil {
			pageSize = n
		}
	}
	var pages uint64
	for line := range strings.Lines(text) {
		name, value, _ := strings.Cut(line, ":")
		switch name {
		case "Pages active", "Pages wired down", "Pages occupied by compressor":
			n, _ := strconv.ParseUint(strings.Trim(value, " .\n"), 10, 64)
			pages += n
		}
	}
	return pages * pageSize
}

// parseNetstat sums the link rows of the physical (en*) interfaces.
func parseNetstat(text string) uint64 {
	var sum uint64
	for line := range strings.Lines(text) {
		f := strings.Fields(line)
		if len(f) < 10 || !strings.HasPrefix(f[0], "en") || !strings.HasPrefix(f[2], "<Link") {
			continue
		}
		// Counted from the end: the address column can be empty.
		in, _ := strconv.ParseUint(f[len(f)-5], 10, 64)
		out, _ := strconv.ParseUint(f[len(f)-2], 10, 64)
		sum += in + out
	}
	return sum
}
