# Steps for common things

Open a program:

```json
[{"key":"super"},{"wait":1},{"type":"calc"},{"wait":1},{"key":"enter"}]
```

`super` opens the start menu of Windows, KDE and GNOME. On a Mac: `{"key":"super+space"}`.

Open a page in a tab of its own, and wait for something only the page has:

```json
[{"key":"ctrl+t"},{"type":"example.com/search?q=cats","enter":true},{"wait":"Filters","seconds":12}]
```

Fill in a form:

```json
[{"into":"Email","type":"a@example.com"},{"key":"tab"},{"type":"Anna"},{"click":"Send"},{"wait":"Thank you"}]
```

Change a field that has something in it:

```json
[{"click":[899,440]},{"key":"ctrl+a"},{"type":"217"},{"key":"tab"}]
```

Menus, one step each: `[{"click":"Image"},{"click":"Canvas size"}]`

Look further down: `[{"at":[640,400],"scroll":8}]`

# When a step fails

- "is not on the screen": look at the picture that came with it. Covered, scrolled away, in another language, or read wrongly? `screen.read` with `find` shows what is like it. Otherwise click the place.
- "is there 2 times": take the number of the right one.
- "is only where it was typed": the page is not there yet. Wait for something else.
- A click did nothing: picture the area around it. Small targets want an `area` picture and decimals.
- The wrong thing opened: `esc`, or undo, and read the screen before going on.
- A key does nothing: some programs in a page take ctrl+l and others for themselves. Use a new tab or the menu.
