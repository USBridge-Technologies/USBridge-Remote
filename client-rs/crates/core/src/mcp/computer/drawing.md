# Drawing and exact work

`draw` takes an SVG path in places of the screen. The button is down along each stroke and up between them, so every `M` starts a new one. The pen slows in turns, so corners stay sharp.

```json
{"draw":"M150 400 L150 280 L250 200 L350 280 L350 400 Z M225 400 V330 H275 V400"}
```

## Before the first stroke

1. Picture the window once at `"width":1000`: note the canvas, the tools and the colours.
2. Choose the tool and the colour, draw something small, and look at it with `"show":true`.
3. Stay inside the canvas, also with the first point. A stroke that begins outside is lost or moves something else.

## Shapes

- Circle: `M{x-r} {y} a{r} {r} 0 1 0 {2r} 0 a{r} {r} 0 1 0 {-2r} 0 Z`
- Curves: `C` and `Q`. Half of a symmetric thing mirrors as x to 2*middle-x.
- Letters: a few lines and curves each, in one `draw`.
- Straight line, square or circle with the program's own tool: `{"drag":[[420,380],[560,310]],"hold":"shift"}`

## Filling

Draw the outline closed, then click inside with the bucket. Fill the background first and small things last: a stroke across an area divides it, and each part needs a click of its own. If a fill runs out, there is a gap: undo with ctrl+z, close it, fill again.

## Long pictures

A call may last 45 seconds, and says so before it starts if the strokes need more. Give each part of the picture a call: outlines, fills, details, words. Look at the picture after each part, not after each stroke.

## Where measures count

Let the program do the measuring. The mouse is for choosing, fields and commands are for numbers.

- Photoshop, Krita, GIMP: choose tools by their keys (b brush, g bucket, v move, ctrl+t transform), and type sizes and colours in their fields. Zoom in (ctrl+plus) for fine strokes: a point of the screen is then less of the picture.
- AutoCAD and others with a command line: type it. `{"type":"line 0,0 100,0 100,50","enter":true}`, one more enter to end, `zoom e` to see all. Click the drawing first if the command line does not have the keyboard.
- Fusion, SolidWorks, FreeCAD: click roughly, then type the dimension in the field that opens, tab for the next.
- Read the coordinates that the program shows in its status bar to check where a place is.
