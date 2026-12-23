package hoststat

import "testing"

func TestParsers(t *testing.T) {
	vm := "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 9.\nPages active: 2.\nPages wired down: 3.\nPages occupied by compressor: 1.\n"
	if got := parseVMStat(vm); got != 6*16384 {
		t.Errorf("memory = %d", got)
	}
	netstat := "Name Mtu Network Address Ipkts Ierrs Ibytes Opkts Oerrs Obytes Coll\n" +
		"lo0 16384 <Link#1> 1 0 99 1 0 99 0\n" +
		"en0 1500 <Link#4> aa:bb 1 0 10 1 0 5 0\n" +
		"en0 1500 192.168.1 192.168.1.2 1 - 10 1 - 5 -\n"
	if got := parseNetstat(netstat); got != 15 {
		t.Errorf("net = %d", got)
	}
}
