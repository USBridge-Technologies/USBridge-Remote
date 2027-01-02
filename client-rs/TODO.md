# Rust client and agent: to do

What the Rust client (`client-rs`) and agent (`agent-rs`) still need, by system.

## MCP: local models and AI Vision

Works on Windows: `ui.parse` and `screen.get_image` are answered from the video
on this computer (`crates/vision`, `crates/core/src/mcp.rs`).

- [ ] **Windows:** try `scripts/package_client_rs.sh` on a computer without
      MSYS2, the VC++ runtime and `~/.usbridge`. It puts ONNX Runtime and
      DirectML beside the program.
- [ ] **macOS:** see below.
- [ ] **Linux:** see below.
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

The client streams on X11 and on Wayland, with Vulkan, or OpenGL where that
does not work. `scripts/package_client_rs.sh` packs it as AppImage, deb, rpm,
Arch package, Flatpak and snap; GitHub does the same (`client-rs-linux`).

- [ ] The packages are new: install and try each of them.
- [ ] Publishing the packages: the release workflows still take the Go client.
- [ ] Local models on NVIDIA cards need ONNX Runtime with CUDA, which is too
      large to pack: `client/scripts/fetch_onnxruntime_cuda.sh`, and CUDA 12 with
      cuDNN 9 from the system. The client could get them by itself.
- [ ] Local models on Intel graphics (OpenVINO, packed): not tried on such a
      computer yet.
- [ ] Scanning a QR code: cameras that only send MJPEG; try some real cameras.
- [ ] Agent: pictures of the screen on Wayland are for the streamer only, since
      the desktop asks the user each time. On X11 everybody gets them.
- [ ] Agent on GNOME: it tells the language of the keyboard, but nobody except
      the user may switch it.
- [ ] Agent: a whole day of use on a real GNOME and a real X11 desktop; so far
      with a compositor and an X server started for it.

## Windows

- [ ] Installer and signing for the client; now there is a zip.
- [ ] ARM64.
- [ ] Agent: reporting the keyboard layout is not supported.

## Android and iOS

- [ ] Android: try the new menus, the benchmark and the statistics on a phone.
- [ ] Android: shrink and rename the Kotlin code of release builds (R8,
      `isMinifyEnabled` in `android/app/build.gradle.kts`). Google Play warns
      that less than 25% of it is obfuscated (1% in the Go app 3.2.109) and
      wants it fixed by February 2027. Needs rules that keep what native code
      calls by name, as in `client/android/app/proguard-rules.pro`, and a try
      on a real phone: what is missing only shows as a crash there.
- [ ] iOS: runs and streams in the Simulator (`ios/build.sh simulator --run`,
      after `ios/build_deps.sh`): Skia on Metal draws the UI, the Go client's
      `metal_video_impl_ios.m` the picture. Still to do: try it on a phone,
      a release workflow for TestFlight (`ios/build.sh device` signs with
      `IOS_SIGN_IDENTITY` and `IOS_PROFILE`), scanning QR codes, the keyboard
      of the system for typing, coming back by itself after a sign-in (it is
      done in Safari; a `SFSafariViewController` could be closed), the touchpad and gamepad modes, and
      `usbridge://` links.

## Every system: what the Go client has and this one does not

Compared on 2026-12-24.

Devices of this computer for the machine:

- [ ] USB passthrough: written (`crates/usb`, `crates/app/src/session/usb.rs`),
      not yet tried with a real device against a real machine. On Windows a
      device needs the WinUSB driver, except Wacom tablets and Xbox pads.
      Missing: other HID devices without WinUSB, sound and video devices,
      asking for access on Linux (now it takes a udev rule), Android and iOS.
- [ ] Gamepads: Windows has them (XInput and WinMM), with rumble on Xbox pads.
      Missing: rumble, gyroscope, touchpad, light, triggers and sound of
      PlayStation pads, and macOS, Linux, Android and iOS (`crates/stream/src/pads`).
- [ ] Pens (Wacom), with pressure: on Windows with USB passthrough, or with the
      stream when the streamer takes them. Missing: other makers, other systems.
- [ ] Microphone and MIDI on macOS and Linux; these and the camera on Android
      and iOS. Windows has them all; the others need an `uplink/<system>.rs` in
      `crates/stream` for the sources in `client/internal/platform/uplink_*`,
      and their permissions.
- [ ] Camera on Linux: try it with a real one.
- [ ] Disk images of a phone, with its picker of files. Computers have them.
      Missing everywhere: VMDK, QCOW2 and VDI, which need `qemu-nbd`, and images
      the machine can write to.

Session:

- [ ] Phone: the gyroscope as a mouse. Android has a cursor that a finger moves,
      scrolling with two fingers and zoom, or a finger that is the mouse; on iOS
      and in the browser of a phone it is only that.
- [ ] Black bars that the streamer adds are only cut off on Android; elsewhere
      the mouse knows of them, but they are seen.
- [ ] Game Mode: try it on a phone against a real streamer, with several
      fingers. Also on a Windows tablet.
- [ ] Android holds no Wi-Fi lock while streaming; the tips on Wi-Fi settings.
- [ ] Error correction (FEC): `set_fec` is there, the setting is not.
- [ ] Phase sync, part of the screen as the source, scroll speed.
- [ ] macOS: a choice of upscaling, and AWDL off while streaming.
- [ ] Linux: the larger UDP buffer.
- [ ] Text through a KVM: the layout of the target (`remote_layouts_gen.go`).
- [ ] Clipboard sync between two real computers, with files and pictures; so far
      with a stand-in agent.

Machines:

- [ ] Guests: joining by an invitation. Inviting is there, not yet tried with a
      real mail.
- [ ] Scripts: writing and editing (`save_script` is there, the editor is not).
- [ ] The changes in a snapshot.

Browser (`web/build.sh`; with the USBridge Streamer, over WebTransport or WebRTC):

- [ ] HDR.
- [ ] USB devices of this computer: gamepads go with the stream, but a pen tablet
      (WebHID, as in `pen_capture_wasm.go`) does not.
- [ ] MCP with the models in the page (onnxruntime-web, as in the Go client): now
      every request goes on to the machine. And Safari, which lets no page with
      https connect to the bridge.
- [ ] Files from this computer's clipboard: browsers do not give them to a page.
      Those of the machine are downloaded.

App:

- [ ] Opening `usbridge://` links from the system; now they are pasted or scanned.
- [ ] Installing an update by itself, and older versions.
- [ ] Spanish and Ukrainian.
- [ ] To decide: usage statistics, "What's new", the list view of connections.
- [ ] Articles of the Resource Hub, dragging in Toolbar Appearance.
- [ ] Release builds in GitHub Actions for the Rust client and agent.
