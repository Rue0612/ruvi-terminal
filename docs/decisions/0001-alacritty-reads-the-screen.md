# 0001. Alacritty's library reads the screen

Accepted, 2026-12-30

**Decision:**
- **`alacritty_terminal` from crates.io follows what a program writes,** and holds the screen. No default features.
- **Only `src/screen.rs` knows it.** Another library would change that file and no other.
- **It never starts a program.** `src/program.rs` does, with `rustix` and no `unsafe`: this program starts itself with `--inside`, takes the new terminal, and becomes the program.
- **The clipboard is off,** and there is no scrollback.
- **Output is read in small pieces,** with a look at the clock between them, so a busy program can't hold the tool past its limit.

**Why:** Alacritty is a terminal that many people use every day, and Zed uses the same library for its own. It handles wide characters, both screens, pictures that a program holds back until they are whole, and the questions that programs ask a terminal.

**Limits:**
- It brings about 25 small libraries. All of them offer MIT or Apache-2.0.
- Some of them are for starting programs and reading events, which this tool doesn't use.
- A process that leaves the program's group doesn't end with it. It ends with the harness's sandbox.
- A program that never reads its keys can still hold up the one who sends them. The actions for agents need a limit there.

**Rejected:**
- Zed's copy of the library: it differs only in how it starts a program.
- `vt100`: smaller, but with less use behind it.
- Our own parser: a lot of code that reads hostile input.
