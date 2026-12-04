# Rustle: notes for agents

Windows gaming mode in Rust. Rests idle worker apps (AI agents, Orca, browsers, editors) instead of
killing them; trims memory only when free RAM drops below a floor. One exe, three roles:
`Rustle.exe` (egui window), `--watch` (tray watcher, ~2 MB private), `--restore`.

## Build and check
- Toolchain: Rust stable, MSVC target (`x86_64-pc-windows-msvc`). `cargo` lives in `%USERPROFILE%\.cargo\bin`;
  prepend it to PATH in a fresh shell.
- Before saying done: `cargo fmt`, `cargo test`, `cargo clippy --all-targets -- -D warnings`. CI runs the same
  (`.github/workflows/ci.yml`) and publishes `Rustle.exe` to Releases on `v*` tags.
- `cargo build --release` fails while a Rustle process holds the exe: run `Rustle.exe --restore` first.

## Layout
See README "Project layout". Pure, unit-tested logic lives in `src/engine/units.rs` and `src/engine/brain.rs`;
keep Win32 calls out of them. Win32 bindings are hand-written in `src/sys/ffi.rs` (no `windows` crate).
egui is 0.38: `App::ui(&mut self, ui, frame)`; check Context7 or the crate source before using egui APIs.

## Decisions (keep unless the user changes them)
- Busy = CPU cycles (`QueryProcessCycleTime`) averaged over 30 s; default 10 ms/s for the session root,
  100 ms/s for the whole tree. Tick-based CPU time (15.6 ms steps) made idle apps look busy.
- Resting = BelowNormal priority + EcoQoS + low memory priority; memory stays. Trim only below
  `free_ram_floor_gb` (3 GB), longest-idle unit first. Focus or activity wakes a unit instantly.
- Idle agents' language servers (tsserver etc.) may be killed: verified they restart on next use.
- Never disable Windows Defender (Tamper Protection); only folder exclusions via the Debloat tab.
- Elevation once: a scheduled task "Rustle" (highest privileges) must point at the running exe
  (`task_matches_exe`); otherwise one UAC prompt re-registers it.
- Every system change is recorded first (`session.json`, `debloat-backup.json`) so restore survives crashes.
- No network code. No telemetry.
- Named Lullaram before 0.1.0; `config::data_dir` moves `%APPDATA%\Lullaram` to `Rustle` once.
- Brand: navy + teal crescent (`src/art.rs`) is temporary; a new look (directions A-D in Figma) lands in v0.5.
  README is English only; "Made by Lamng" appears in the README footer.

## Dev tricks
- `RUSTLE_NO_ELEVATE=1` opens the window without admin; `RUSTLE_PAGE=lists|debloat|settings` opens a page.
- Live state for debugging: `%APPDATA%\Rustle\status.json` (units, phases, log). Config: `config.toml` there;
  a saved config overrides new defaults, so check it after changing a default.
- Screenshots for docs/: capture the window with `PrintWindow` (works when it is behind other windows).
