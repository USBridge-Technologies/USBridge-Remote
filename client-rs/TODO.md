# Rust client and agent: to do

What the Rust client (`client-rs`) and agent (`agent-rs`) still need, by system.

## MCP: local models and AI Vision

Works on Windows: `ui.parse` and `screen.get_image` are answered from the video
on this computer (`crates/vision`, `crates/core/src/mcp.rs`).

- [ ] **Windows:** try `scripts/package_client_rs.sh` on a computer without
      MSYS2, the VC++ runtime and `~/.usbridge`. It puts ONNX Runtime and
      DirectML beside the program.
- [ ] **macOS:** see below.
- [ ] **Linux:** see below; needs the video first.
- [ ] **Android:** ONNX Runtime is not part of the app, so the window says "Not
      available on Android yet". Either ship it, or hide the two switches.
- [ ] `ui.parse` through a real agent and a real assistant; so far with a
      stand-in agent.
- [ ] The Go client also confirms a click by comparing the picture before and
      after (`mouse_click_diff.go`). Not brought over.
- [ ] A setting for the models to run on the processor only, as the Go client has.

## macOS

The code is written, but the newest parts were never compiled on a Mac.

- [ ] Build the client (`scripts/build_client_rs.sh`); needs Homebrew's FFmpeg
      and Opus, and `client/scripts/build_pyrowave_macos.sh`.
- [ ] Check what was added since: the statistics over the picture, the boxes of
      AI Vision (`metal_video_set_overlay`), and frames for `ui.parse`.
- [ ] Local models with Core ML: compare speed and results with the Go client.
- [ ] Package: an `.app` with the libraries and `libonnxruntime.dylib` in
      `Contents/Frameworks` (`client/scripts/fetch_onnxruntime.sh`, where the
      client looks for it), signed and notarised, as a `.dmg`.
- [ ] Scanning a QR code with the camera (`crates/app/src/platform/camera` is
      for Windows only).
- [ ] Agent: try input, screens, sound and autostart on a real Mac, with the
      permissions for screen recording and accessibility.
- [ ] Agent: reporting the keyboard layout is not supported.

## Linux

The client cannot stream here yet: `crates/stream` has no video and no input for
Linux.

- [ ] Video: a backend next to `video/windows.rs`, with the C code of the Go
      client (`vk_video_impl_linux.c`), on X11 and Wayland.
- [ ] Input: `MouseCapture` and `KeyGrab` in `crates/stream/src/input`.
- [ ] The parts of `build.rs` for FFmpeg, Opus and PyroWave.
- [ ] Local models: CUDA, and OpenVINO on Intel graphics; ONNX Runtime and its
      libraries in the package.
- [ ] Scanning a QR code with the camera.
- [ ] Packages: deb, rpm, Arch, Flatpak, Snap, AppImage, as for the Go client.
- [ ] Agent: try it on GNOME, KDE and X11. Pictures of the screen are for the
      streamer only, since the desktop asks the user each time.

## Windows

- [ ] Installer and signing for the client; now there is a zip.
- [ ] ARM64.
- [ ] Agent: reporting the keyboard layout is not supported.

## Android and iOS

- [ ] Android: try the new menus, the benchmark and the statistics on a phone.
- [ ] iOS: the client does not exist yet. `crates/stream` has no video for it.

## Every system

- [ ] Session: gamepads, game mode, microphone, camera, MIDI.
- [ ] Wi-Fi mode on macOS, Linux and Android; on Windows it works.
- [ ] Typing characters of the local layout through a KVM, which knows only the
      keys of the machine's layout.
- [ ] Clipboard sync between two real computers, with files and pictures; so far
      with a stand-in agent.
- [ ] Machines: USB passthrough, ISO upload, editing scripts, guest invitations
      by email.
- [ ] App: installing an update by itself, translations, articles of the
      Resource Hub, dragging in Toolbar Appearance.
- [ ] Web version.
- [ ] Release builds in GitHub Actions for the Rust client and agent.
