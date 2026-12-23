//go:build !windows && !linux && !darwin

package hoststat

func Read() Stat { return Stat{} }

func netBytes() uint64 { return 0 }
