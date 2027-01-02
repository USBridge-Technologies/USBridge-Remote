# Patched copy of ts_runtime 0.8.1

From crates.io, BSD-3-Clause (see LICENSE). The changes are marked `USBridge:`.
In `src/lib.rs`, as tailscale-rs offers no way to set either:

- the netstack configuration: its 4 KiB UDP buffers drop video;
- the network monitor on Android and iOS, where upstream has none
  (`crates/addrmon`, a dependency added to `Cargo.toml`).

`src/direct.rs` gives its sockets 4 MiB buffers, as a phone's own do not hold the
burst of a video frame (`socket2` added to `Cargo.toml`).

For speed, `src/netstack_actor.rs` passes on all packets that are ready at once
instead of one by one.

To show who is signed in, which upstream does not tell, `src/login.rs` reads
it from the control server's answers on their way through
`src/control_runner.rs` (`serde` and `serde_json` added to `Cargo.toml`).

And for phones, which cut an app in the background off the network:

- `src/control_runner.rs` dials the control server until it answers;
- `src/multiderp/uniderp.rs` ends a stopped node's relay connections, which
  otherwise reconnect or keep a processor core busy forever, one per region.

Remove this copy once upstream does all of it. When updating
`tailscale`, copy the matching `ts_runtime` and reapply the marked lines.
