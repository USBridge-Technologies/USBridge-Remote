//go:build windows && cgo

package service

// The PyroWave archive is C++: UCRT64's gcc links libstdc++.

// #cgo LDFLAGS: -lstdc++
import "C"
