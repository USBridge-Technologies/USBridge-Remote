//go:build (!darwin && !linux) || ios || (!cgo && darwin)

package service

func platformDisplaySupportsVRR() bool {
	return false
}
