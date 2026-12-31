# 0002. One tool with four actions, and the screen as text

Accepted, 2026-12-30

**Decision:**
- **One tool, `terminal`, with `open`, `keys`, `screen` and `close`.** Agents pay for each tool's description in every conversation.
- **It opens what the project built, by name,** from `CARGO_TARGET_DIR`, and the newest build when there are several. This keeps an agent on its project. It is no guard: the harness's sandbox is.
- **One program at a time.** Opening another ends the one before it.
- **The screen is always 100 by 28,** and comes as numbered rows without the empty ones. `keys` shows only the rows that changed since the agent last looked.
- **An answer comes when the screen rests** for 300 ms. After `open`, the program must have shown something first: keys sent before that get lost.
- **`wait_for` waits for a text,** up to 30 seconds. One that was on the screen before the keys counts only if it stays there. It is a text in one row, not a pattern.
- **`Esc` goes alone.** The next key waits 120 ms: bytes that come together with it mean `Alt`, and a person always leaves a gap.
- **Nothing waits without a limit.** Keys go to the program from a thread of their own, so one that never reads them holds nobody up, and the agent is told.

**Why:** over ten steps the changed rows cost about 1,400 tokens, and whole screens 3,500. A quiet screen alone doesn't say that a program is done, and only the agent knows what should come next.

**Limits:**
- Text said nothing of colors or of what is selected. [0003](./0003-a-picture-is-a-print-of-the-users-terminal.md) adds both.
- The system keeps about 64 KiB of keys for a program. Only beyond that is it known that the program doesn't read them.
- A program of a workspace that builds for another target, in a directory of its own, isn't found.

**Rejected:**
- A tool for each action: four descriptions instead of one.
- A path instead of a name: longer, and it invites programs that aren't the project's.
- The size as an argument: one more thing to choose, and a picture would cost more.
