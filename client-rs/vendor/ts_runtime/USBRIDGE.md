# Patched copy of ts_runtime 0.8.1

From crates.io, BSD-3-Clause (see LICENSE). The changes are in `src/lib.rs`,
marked `USBridge:`, as tailscale-rs offers no way to set either:

- the netstack configuration: its 4 KiB UDP buffers drop video;
- the network monitor on Android and iOS, where upstream has none
  (`crates/addrmon`, a dependency added to `Cargo.toml`).

Remove this copy once upstream has settings for both. When updating
`tailscale`, copy the matching `ts_runtime` and reapply the marked lines.
