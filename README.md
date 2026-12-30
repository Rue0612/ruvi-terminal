# ruvi-terminal

[![CI](https://img.shields.io/github/actions/workflow/status/Rue0612/ruvi-terminal/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/Rue0612/ruvi-terminal/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue?style=flat-square)](./Cargo.toml)

A tool for the agents of [Ruvi's harness](https://github.com/Rue0612/ruvi-harness). It lets an agent try a program with a screen, such as Ruvi itself: open it, press keys and see what it shows.

> **Early stage:** there is no release yet. The parts are here (keys, terminal, screen, messages), but an agent can't use them yet. Linux only.

## How it works

- **The harness starts it,** inside the sandbox where the agent's tests run, and talks to it in MCP over stdio.
- **Each program gets a terminal of its own.** Closing it ends the program and the processes in its group.
- **Keys are written as in Vim:** `ihello<Esc>:w<CR>`, with `<lt>` for the character `<`.
- **The screen is read, never passed on raw.** The library that follows the program's output is [Alacritty's](https://crates.io/crates/alacritty_terminal).
- **The program gets no clipboard,** and this tool never uses the network.

## Development

`./scripts/check.sh` runs what CI runs. The design is in [docs/decisions](./docs/decisions).

## License

[Apache-2.0](./LICENSE-APACHE) or [MIT](./LICENSE-MIT), at your option.
