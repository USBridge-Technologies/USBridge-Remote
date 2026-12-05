# onnxruntime_go v1.22.0, patched

Upstream: github.com/yalue/onnxruntime_go v1.22.0 (MIT, see LICENSE), without
its tests and test_data.

One change: the C wrapper's `GetVersion()` is renamed `OrtGoGetVersion()`.
`GetVersion` is also a kernel32 function, and the Windows client links
-static (scripts/build_windows.sh): static OpenSSL/libusb call kernel32's
`GetVersion`, so lld rejected the duplicate symbol, and a linker that
accepted it would have handed them this wrapper's function instead. The Go
API (`onnxruntime_go.GetVersion()`) is unchanged.
