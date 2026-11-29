//go:build windows && cgo

package service

// The PyroWave archive is C++: CLANGARM64's clang links libc++, statically
// (with the libunwind it throws through), so no libc++.dll ships.

// #cgo LDFLAGS: -Wl,-Bstatic -lc++ -lunwind -Wl,-Bdynamic
import "C"
