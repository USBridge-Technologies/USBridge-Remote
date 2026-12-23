//go:build linux || darwin

package hoststat

import "golang.org/x/sys/unix"

func rootDisk() (used, total uint64) {
	var fs unix.Statfs_t
	if unix.Statfs("/", &fs) != nil {
		return 0, 0
	}
	block := uint64(fs.Bsize)
	return (fs.Blocks - fs.Bfree) * block, fs.Blocks * block
}
