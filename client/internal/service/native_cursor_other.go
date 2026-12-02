//go:build !windows && !(darwin && !ios) && !(linux && !android && cgo)

package service

// SetNativeVideoHideCursor is a no-op on mobile / web / non-cgo builds.
func SetNativeVideoHideCursor(hide bool) {}
