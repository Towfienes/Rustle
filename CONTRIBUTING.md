# Contributing to Rustle

Thanks for wanting to help. Rustle is created and maintained by **Lamng Ngo**
([@Towfienes](https://github.com/Towfienes)), who reviews every change and decides what goes in.

## Before you start

- **Bugs:** open an issue with the [bug form](https://github.com/Towfienes/Rustle/issues/new/choose).
  Rustle changes system settings, so the Windows version, RAM and what you did first matter.
- **Features:** open an idea issue first and wait for a yes before writing code. A change that
  was not discussed may be closed even if it works.
- **Small fixes** (typos, docs, an obvious bug with a test) can go straight to a pull request.

## Pull requests

1. Fork the repo and branch from `main`.
2. Keep the change to one purpose. Match the existing style.
3. Before opening the PR, run what CI runs:
   ```
   cargo fmt
   cargo test
   cargo clippy --all-targets -- -D warnings
   ```
4. Explain what changed, why, and how you checked it on a real Windows machine.

Every pull request needs the maintainer's approval before it is merged.

## Rules the code keeps

Read [AGENTS.md](AGENTS.md) before touching the engine. The short version:

- Record every system change before making it, so Restore works after a crash.
- Never switch off what the PC needs (battery and fan tools, input devices, sound, sign-in,
  antivirus). Never disable Windows Defender.
- No network code and no telemetry.
- Pure logic stays in `src/engine/` with unit tests; Win32 calls stay in `src/sys/`.
- New `.rs` files start with the same SPDX line and copyright notice as the others.

## License of your contribution

Contributions are welcome, from collaborators working in this repository and from anyone through
a fork and a pull request (LICENSE section 1).

Rustle is under the [Rustle License](LICENSE), Copyright (C) 2026 Lamng Ngo. By sending a pull
request you confirm you have the right to submit it, and you give Lamng Ngo a permanent licence to
use, change and relicense it as part of Rustle (section 3 of the license). You keep the copyright
in your own work, and your commits keep your name in the project's history.

## Name and logo

A fork on GitHub is for sending changes back. Publishing your own build, or using the **Rustle**
name or logo for another program, needs written permission. Linking to Rustle is welcome.
