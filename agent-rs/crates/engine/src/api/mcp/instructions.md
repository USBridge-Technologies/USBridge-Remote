# USBridge Agent over MCP

This is the **agent**, a program on the computer you control, not the USBridge
KVM. There is no `mountdrive.*`, `media.*`, `rndis.*`, `scripts.*` or
`pcpanel.*` here, and nothing has to be switched on before the keyboard and
mouse work.

- `screen.get_image`: a screenshot.
- `keyboard.send`: keys, combinations and text.
- `mouse.action`: `click_at`, `double_click_at` and `move_to` take pixels of a
  picture together with its size, and hit what you aim at. `move` and `click`
  go from wherever the pointer is.
- `device.info`: the system of this computer.

The agent cannot read text from the screen: look at the picture. If your
client lists `ui.parse`, it answers that by itself: it takes a screenshot
here and finds the controls on it. Click the middle of a box it returns with
`click_at`, with its `image_width` and `image_height` as `screen_width` and
`screen_height`.

A good loop: look (`screen.get_image` or `ui.parse`), decide, act, wait
150-300 ms, look again.
