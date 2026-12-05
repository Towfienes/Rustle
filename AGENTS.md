# Rustle: notes for agents

Windows system companion in Rust. Rests idle worker apps (AI agents, Orca, browsers, editors) instead of
killing them, and switches to game mode by itself when a game starts. One exe, three roles:
`Rustle.exe` (egui window), `--watch` (always-on tray watcher, ~2 MB private), `--restore`.

## Build and check
- Toolchain: Rust stable, MSVC target (`x86_64-pc-windows-msvc`). `cargo` lives in `%USERPROFILE%\.cargo\bin`;
  prepend it to PATH in a fresh shell.
- Before saying done: `cargo fmt`, `cargo test`, `cargo clippy --all-targets -- -D warnings`. CI runs the same
  (`.github/workflows/ci.yml`) and publishes `Rustle.exe` to Releases on `v*` tags.
- `cargo build --release` fails while a Rustle process holds the exe: run `Rustle.exe --restore` first.

## Layout
See README "Project layout". Pure, unit-tested logic lives in `src/engine/{units,brain,games,history,treemap,disk,clean}.rs`;
keep Win32 calls out of them. Spec Kit: constitution in `.specify/memory/`, specs in `specs/`. Win32 bindings are hand-written in `src/sys/ffi.rs` (no `windows` crate).
egui is 0.38: `App::ui(&mut self, ui, frame)`; check Context7 or the crate source before using egui APIs.

## Decisions (keep unless the user changes them)
- Busy = CPU cycles (`QueryProcessCycleTime`) averaged over 30 s; default 10 ms/s for the session root,
  100 ms/s for the whole tree. Tick-based CPU time (15.6 ms steps) made idle apps look busy.
- Resting = BelowNormal priority + EcoQoS + low memory priority. Rest levels: Light (memory stays;
  trim only below `free_ram_floor_gb`), Balanced (everyday default: also trims after `trim_after_secs`,
  600), Deep (game default: trims at rest, purges standby). Focus or activity wakes a unit instantly.
- The watcher always runs (sign-in task "Rustle Watch"). Modes: Everyday and Game. Game mode turns on
  when a detected game has been in front (lists, launcher library folders, or a fullscreen window
  without a title bar: maximized windows are not fullscreen), and off `game_gone_prompt_secs` (120)
  after the last game closes. The window talks to the watcher through `engine::command` files + event.
- "Freed" numbers are measured as the change in system free RAM after a trim or purge, never summed
  per process. The window samples processes/GPU only while open (`ui/monitor.rs`); pdh stays out of
  the watcher.
- Tab sleep writes HKCU browser policies (Chrome/Edge/Brave) after backing up the old values; unverified
  whether Chrome honours them on a non-domain PC (check chrome://policy).
- Idle agents' language servers (tsserver etc.) may be killed: verified they restart on next use.
- Never disable Windows Defender (Tamper Protection); only folder exclusions via the Debloat tab.
- Elevation once: a scheduled task "Rustle" (highest privileges) must point at the running exe
  (`task_matches_exe`); otherwise one UAC prompt re-registers it.
- Every system change is recorded first (`session.json`, `debloat-backup.json`) so restore survives crashes.
- Deleting (Clean) follows `engine::clean` tiers: Safe (rebuildable, one click, permanent), Review
  (user's own files, never pre-ticked, Recycle Bin or a 1.5 s hold to delete forever), and a hard
  blocklist (Windows, Program Files, ProgramData, drive roots, installed apps' AppData, cloud-only
  files, dirty git repos). Every deletion goes to deletions.log. Apps are only removed by their own
  uninstaller (`sys/installed.rs`); Store apps by Remove-AppxPackage from a fixed list (`sys/appx.rs`).
- Debloat presets (WinUtil-based) only add switches and never touch startup apps or services;
  Apply makes a restore point first (Windows allows one a day; failure is reported, not fatal).
- Resting agents sleep: their root process is suspended, only when its console host is known
  (recorded in session.json first). While any agent sleeps the watcher polls that console's CPU
  cycles every 0.5 s; typing into the terminal makes it work and thaws the agent at once. The
  first 2 s after a freeze are ignored (the last frame drains and used to wake it at once).
- Disk can delete ticked blocks (Recycle Bin or for good; "don't ask again" lives in Settings).
  Every path is resolved to its long name and checked against the blocklist again right before
  deleting: 8.3 names like `TOWFIE~1` once slipped past the AppData rule.
- Game mode flips play a short card in the window (`ui/boost.rs`); `RUSTLE_BOOST=enter|leave`
  plays it at start.
- No network code. No telemetry.
- Named Lullaram before 0.1.0; `config::data_dir` moves `%APPDATA%\Lullaram` to `Rustle` once.
- Brand "Patina" (Figma page "Rustle v2"): graphite surfaces, copper = working/primary, verdigris =
  resting, amber = game, Inter embedded (OFL). Mark: three bars on a copper tile (amber in game mode),
  drawn in `src/art.rs`. README is English only; "Made by Lamng" appears in the README footer.

## Dev tricks
- `RUSTLE_NO_ELEVATE=1` opens the window (or `--watch`) without admin;
  `RUSTLE_PAGE=memory|debloat|settings|lists` opens a page.
- Live state for debugging: `%APPDATA%\Rustle\status.json` (units, phases, log). Config: `config.toml` there;
  a saved config overrides new defaults, so check it after changing a default.
- Screenshots for docs/: capture the window with `PrintWindow` (works when it is behind other windows).
