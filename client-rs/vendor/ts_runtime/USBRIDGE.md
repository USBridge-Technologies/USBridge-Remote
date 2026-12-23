# Patched copy of ts_runtime 0.8.1

From crates.io, BSD-3-Clause (see LICENSE). The only change is the netstack
configuration in `src/lib.rs`, marked `USBridge:`. tailscale-rs offers no way
to set it, and its 4 KiB UDP buffers drop video.

Remove this copy once upstream makes these sizes configurable. When updating
`tailscale`, copy the matching `ts_runtime` and reapply the marked lines.
