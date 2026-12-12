//go:build !darwin && !linux

package service

func platformDisplaySupportsVRR() bool {
	return false
}
