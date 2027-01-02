# Patched copy of i-slint-backend-android-activity 1.19.1

From crates.io, with its licenses in `LICENSES`. The changes are marked
`USBridge:`:

- `java/SlintAndroidJavaHelper.java`: the keyboard stays up when another field
  is tapped. Upstream hides it and shows it again, and the window jumps along.
- `androidwindowadapter.rs`: texts are measured again when the window is back,
  after the app was in the background. Upstream drops what it knew of them
  without telling what depends on it (`TextLayoutCache::clear_all` in
  `i-slint-core`), and a text that then changes is cut to the room of the old.

Remove this copy once upstream does both. When updating `slint`, copy the
matching version and reapply the marked lines.
