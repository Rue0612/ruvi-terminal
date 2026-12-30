# ruvi-terminal

[![CI](https://img.shields.io/github/actions/workflow/status/Rue0612/ruvi-terminal/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Rue0612/ruvi-terminal/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square)](./Cargo.toml)

A tool for the agents of [Ruvi's harness](https://github.com/Rue0612/ruvi-harness). It lets an agent try a program with a screen, such as Ruvi itself: open it, press keys and see what it shows.

> **Early stage:** there is no release yet. It shows the screen as text; a picture of it comes next. Linux only.

## What an agent can do

| Action | Does |
| :--- | :--- |
| `open` | Starts a program that the project built, by its name, and shows its screen |
| `keys` | Presses keys written as in Vim (`ihello<Esc>:w<CR>`) and shows the rows that changed |
| `screen` | Shows the whole screen |
| `close` | Ends the program |

The first three can wait for a text to appear. The terminal always has 100 columns and 28 rows, and one program is open at a time.

## What it can and can't do

- **The harness starts it,** inside the sandbox where the agent's tests run, and talks to it in MCP over stdio. That sandbox is the guard: it holds this tool and the programs it opens.
- **The screen is read, never passed on raw.** The library that follows the program's output is [Alacritty's](https://crates.io/crates/alacritty_terminal).
- **The program gets no clipboard,** and this tool never uses the network.
- **Some programs don't run in that sandbox,** such as `top`, and the harness with its agents.

## Install

It needs Ruvi and its harness. After the first release, in `~/.config/ruvi/config.toml`, then run `ruvi --sync`:

```toml
[plugin.ruvi-harness.config.tools.terminal]
url     = "https://github.com/Rue0612/ruvi-terminal"
version = "0.1"
allow   = ["terminal", "run-project"]
```

`terminal` lets it open terminals in its sandbox, and `run-project` lets it run what the agent built.

## Development

`./scripts/check.sh` runs what CI runs. The design is in [docs/decisions](./docs/decisions), and what agents are told is in [ruvi-sidecar.toml](./ruvi-sidecar.toml).

**Release:** bump `version` in `Cargo.toml`, merge, then push a signed tag like `v0.1.0`.

## License

[Apache-2.0](./LICENSE-APACHE) or [MIT](./LICENSE-MIT), at your option.
