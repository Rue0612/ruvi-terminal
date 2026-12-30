# 0003. A picture is a print of the user's terminal

Accepted, 2026-12-30. Adds to [0002](./0002-one-tool-with-four-actions.md). Needs ruvi-harness decision 0120.

**Decision:**
- **`picture` is a fifth action.** Its answer says what to draw, and the harness starts this program again with `--picture` in a sandbox for that alone.
- **The user's Alacritty draws it,** with their settings and fonts, on a display that only exists in memory (`Xvfb`). The picture is what that display holds, and `ffmpeg` only writes it as a PNG.
- **Only what `src/screen.rs` read is drawn:** text, colors, styles and the cursor. It is read again before Alacritty gets it, because it comes from where the project's code runs.
- **Colors that the program leaves to the user stay the user's.**
- **It is taken once the window rests:** Alacritty answers that it read everything, and then the display stays the same for 80 ms.
- **Text says where the background differs,** by color, row and columns. That shows a selection without a picture. `keys` says it only when it changed.
- **Nothing is bundled or installed.** Without one of the three programs, the agent hears which one the user has to install.

**Why:** agents have to judge what the user would see, so it must be 1:1 (Rue). Against a window on a desktop the picture had 0 different pixels.

**Limits:**
- Only Alacritty, and only from the system's folders.
- Always opaque, without padding, at scale 1: 800x560 pixels cost an agent about 600 tokens, and twice the scale 2,400.
- A program that asks for the background color before it chooses its own is told a dark one, whatever the user has.
- About a second for each picture. A window larger than 4096x2304 is refused.

**Rejected:**
- Draw with a font of our own: it isn't what the user sees (Rue).
- A print of the user's desktop: it shows what else is open.
- `ffmpeg` reading the display: one start for each look, only to learn whether the window rests.
