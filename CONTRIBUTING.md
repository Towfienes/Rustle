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

Rustle is under the [MIT License](LICENSE), Copyright (C) 2026 Lamng Ngo. By sending a pull
request you agree that your contribution is licensed under the same MIT License, and that you
have the right to submit it. Your commits keep your name in the project's history.

## Name and logo

The MIT License covers the code, not the **Rustle** name or the logo. If you publish a fork or a
modified build, give it a different name and icon so people do not mistake it for the official
Rustle. Linking to Rustle, or saying your project is based on it, is welcome.
