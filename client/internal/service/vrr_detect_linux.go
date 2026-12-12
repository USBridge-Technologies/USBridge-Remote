//go:build linux

package service

import (
	"os"
	"path/filepath"
	"strings"
)

func platformDisplaySupportsVRR() bool {
	matches, err := filepath.Glob("/sys/class/drm/card*-*/vrr_capable")
	if err != nil {
		return false
	}
	for _, p := range matches {
		val, err := os.ReadFile(p)
		if err != nil || strings.TrimSpace(string(val)) != "1" {
			continue
		}
		statusPath := filepath.Join(filepath.Dir(p), "status")
		if st, err := os.ReadFile(statusPath); err == nil && strings.TrimSpace(string(st)) == "connected" {
			return true
		}
	}
	return false
}
