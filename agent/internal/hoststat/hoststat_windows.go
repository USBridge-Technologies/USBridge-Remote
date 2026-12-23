package hoststat

import (
	"net"
	"os"
	"unsafe"

	"golang.org/x/sys/windows"
)

var procGlobalMemoryStatusEx = windows.NewLazySystemDLL("kernel32.dll").NewProc("GlobalMemoryStatusEx")

// memoryStatusEx is MEMORYSTATUSEX.
type memoryStatusEx struct {
	length                                           uint32
	load                                             uint32
	totalPhys, availPhys                             uint64
	totalPageFile, availPageFile                     uint64
	totalVirtual, availVirtual, availExtendedVirtual uint64
}

func Read() Stat {
	s := Stat{Uptime: windows.DurationSinceBoot()}
	mem := memoryStatusEx{}
	mem.length = uint32(unsafe.Sizeof(mem))
	if ok, _, _ := procGlobalMemoryStatusEx.Call(uintptr(unsafe.Pointer(&mem))); ok != 0 {
		s.MemTotal, s.MemUsed = mem.totalPhys, mem.totalPhys-mem.availPhys
	}
	drive := os.Getenv("SystemDrive")
	if drive == "" {
		drive = "C:"
	}
	if root, err := windows.UTF16PtrFromString(drive + `\`); err == nil {
		var total, free uint64
		if windows.GetDiskFreeSpaceEx(root, nil, &total, &free) == nil {
			s.DiskTotal, s.DiskUsed = total, total-free
		}
	}
	return s
}

// hardwareInterface is MIB_IF_ROW2.InterfaceAndOperStatusFlags.HardwareInterface.
// Virtual switches and VPNs carry the same bytes a second time.
const hardwareInterface = 1

func netBytes() uint64 {
	ifaces, _ := net.Interfaces()
	var sum uint64
	for _, i := range ifaces {
		row := windows.MibIfRow2{InterfaceIndex: uint32(i.Index)}
		if windows.GetIfEntry2Ex(windows.MibIfEntryNormal, &row) == nil && row.InterfaceAndOperStatusFlags&hardwareInterface != 0 {
			sum += row.InOctets + row.OutOctets
		}
	}
	return sum
}
