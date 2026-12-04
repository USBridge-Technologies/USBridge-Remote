//go:build !android && !ios

package controller

const touchOverlayNativeSupported = false

func touchOverlayNativeShow(string, int, int, int, int) {}
func touchOverlayNativeSetLayout(string)                {}
func touchOverlayNativeSetRect(int, int, int, int)      {}
func touchOverlayNativeHide()                           {}
