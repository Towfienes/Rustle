# Rustle: notes for agents

Windows system companion in Rust. Rests idle worker apps (AI agents, Orca, browsers, editors) instead of
killing them, and switches to game mode by itself when a game starts. One exe, three roles:
`Rustle.exe` (egui window), `--watch` (always-on tray watcher, ~2 MB private), `--restore`,
`--uninstall` (farewell window; Windows' Installed apps runs it).

## Build and check
- Toolchain: Rust stable, MSVC target (`x86_64-pc-windows-msvc`). `cargo` lives in `%USERPROFILE%\.cargo\bin`;
  prepend it to PATH in a fresh shell.
- Before saying done: `cargo fmt`, `cargo test`, `cargo clippy --all-targets -- -D warnings`. CI runs the same
  (`.github/workflows/ci.yml`) and publishes `Rustle.exe` to Releases on `v*` tags.
- `cargo build --release` fails while a Rustle process holds the exe: run `Rustle.exe --restore` first.

## Layout
See README "Project layout". Pure, unit-tested logic lives in `src/engine/{units,brain,games,history,treemap,disk,clean,ram,install}.rs`;
keep Win32 calls out of them. Spec Kit: constitution in `.specify/memory/`, specs in `specs/`. Win32 bindings are hand-written in `src/sys/ffi.rs` (no `windows` crate).
egui is 0.38: `App::ui(&mut self, ui, frame)`; check Context7 or the crate source before using egui APIs.

## Decisions (keep unless the user changes them)
- Busy = CPU cycles (`QueryProcessCycleTime`) averaged over 30 s; default 10 ms/s for the session root,
  100 ms/s for the whole tree. Tick-based CPU time (15.6 ms steps) made idle apps look busy.
  A busy marker (cargo, vite, vitest...) counts while it is under 10 min old or its subtree works
  (> 10 ms/s, `brain::marker_busy`): a dev server or watcher idling for hours no longer keeps its
  agent awake.
- Resting = BelowNormal priority + EcoQoS + low memory priority. Rest levels: Light (memory stays;
  trim only below `free_ram_floor_gb`), Balanced (everyday default: also trims after `trim_after_secs`,
  600), Deep (game default: trims at rest, purges standby). Focus or activity wakes a unit instantly.
- The watcher always runs (sign-in task "Rustle Watch"). Modes: Everyday and Game. Game mode turns on
  only when a game from the user's list (`games`) has been in front (user, 2026-12-09: guessing
  started it for a dock and PrismLauncher). Launcher library folders, Minecraft and a fullscreen
  window without a title bar (maximized is not fullscreen) only suggest a name (`games::suggest`,
  `status.game_hints`, max 5): the Overview asks "Is this a game?", Settings › App lists
  shows them; "Not a game" goes to `not_games`, never suggested again. Off `game_gone_prompt_secs` (120) after the last
  game closes. The window talks to the watcher through `engine::command` files + event.
- Memory numbers are snapshots, never running sums (issue #4: "Freed today 29.5 GB" on a 15 GB PC,
  because the same pages were trimmed again and again). One trim or Optimize RAM is measured as the
  change in system free RAM; the Memory card shows what resting apps' caps keep out right now
  (`ram::held_back`, from `Touched::held`), history keeps each day's high (`Day::peak_held_mb`), and
  a game session keeps its lowest free RAM. Next idea from #4: the game's hard faults/s. The window samples processes/GPU only while open (`ui/monitor.rs`); pdh stays out of
  the watcher.
- Tab sleep writes HKCU browser policies (Chrome/Edge/Brave) after backing up the old values; unverified
  whether Chrome honours them on a non-domain PC (check chrome://policy).
- Idle agents' language servers (tsserver etc.) may be killed: verified they restart on next use.
- Never disable Windows Defender (Tamper Protection); only folder exclusions via the Debloat tab.
- Elevation once: a scheduled task "Rustle" (highest privileges) must point at the running exe
  (`task_matches_exe`); otherwise one UAC prompt re-registers it.
- Every system change is recorded first (`session.json`, `debloat-backup.json`) so restore survives crashes.
- Deleting (Clean) follows `engine::clean` tiers: Safe (rebuildable, one click, permanent; the
  Recycle Bin sits there but is never pre-ticked, `Target::pre_ticked`), Review (user's own files,
  never pre-ticked, Recycle Bin or a 1.5 s hold to delete forever), and a hard
  blocklist (Windows, Program Files, ProgramData, drive roots, other accounts' files, installed apps' AppData, cloud-only
  files, dirty git repos). Every deletion goes to deletions.log. "Recycle Bin" never deletes for
  good: what the drive's bin will not keep (bigger than BitBucket `MaxCapacity`, or `NukeOnDelete`)
  is left alone and reported (`clean::bin_takes`), and FOF_WANTNUKEWARNING covers the rest. Apps are only removed by their own
  uninstaller (`sys/installed.rs`); Store apps by Remove-AppxPackage from a fixed list (`sys/appx.rs`).
- Debloat never switches off what the PC needs (`debloat::NEEDED`: laptop battery/fan tools like G-Helper,
  mouse/keyboard/touchpad/sound apps, Vietnamese typing, sign-in, antivirus): `optimize` refuses it, the
  switch is locked, and if it is off already a banner offers it back. `PERSONAL` (VPN, passwords, file sync)
  is never suggested but may be switched by hand. Learned when the "helper" heuristic took GHelper.
- Debloat presets (WinUtil-based) only add switches and never touch startup apps or services;
  Apply makes a restore point first (Windows allows one a day; failure is reported, not fatal).
- Claude Code hooks (`engine::hooks`, `sys::claude`; Settings switch `claude_hooks`, off by default,
  agreed in #2): Rustle adds async, shell-less entries (`Rustle.exe --agent-event`) for
  UserPromptSubmit, Stop, SubagentStart/Stop, Notification `idle_prompt` and SessionEnd to
  `~/.claude/settings.json` (or `%CLAUDE_CONFIG_DIR%`), backing the file up to
  `claude-settings-backup.json` first; only entries whose exe is Rustle.exe with that one argument are
  ever touched, so off (and uninstall, always) gives the user's file back byte for byte (keys keep
  their order: serde_json `preserve_order`). The hook finds its agent as the nearest agent-named
  ancestor (a `claude -p` under another claude is its own session). With hooks, an agent is frozen
  only after `idle_prompt` with the last Stop's `background_tasks` and `session_crons` empty; a turn
  or subagent counts as working (15 min without word: CPU again); hooks silent 6 h, or no hooks:
  CPU decides as before. Verified end to end with Claude Code 2.1.337 (`claude -p` in a temp project).
- Resting agents sleep: their root process is suspended, only when its console host is known
  (recorded in session.json first). While any agent sleeps the watcher polls that console's CPU
  cycles every 0.5 s and thaws the agent on typing: one burst over 1 M cycles, or work in two
  polls within 3 s. Measured on Orca: idle terminals blip once (0.3-0.7 M) about every 50 s;
  the first 2 s after a freeze are ignored (the last frame drains). Input to a frozen raw-mode
  agent costs the host only 0.08-0.26 M cycles (an idle blip is 0.28 M), so when a poll shows any console
  work the watcher runs `Rustle.exe --peek-console <root pid>` (`sys/console.rs`: attach, `PeekConsoleInputW`,
  exit 1 = a key-down waits; a helper because an attached process dies with its terminal) and wakes on a
  key; the host's cycles are re-read afterwards (the attach costs 0.4-1 M), and the next 4 polls only re-baseline
  (`PeekGate`: the attach leaves one 130-175 K burst in the 3rd poll after, which looked like input and made every peek
  cause the next: 59 runs in 2 min before). The cycle test stays as fallback. Only the root freezes (dev
  servers and builds under it keep running); while asleep its children's CPU never wakes it.
- Game mode boost, learned by measuring Razer Cortex before/after on this PC: Clean RAM trims
  every process but games, `keep_in_ram` and Rustle (`Session::optimize_ram`, also the
  Optimize RAM button and, in game, under the floor every 2 min, backing off to 16 min while passes free under 0.2 GB: `ram::pressure_wait`); `GAME_SERVICES` (Cortex's list
  minus wlidsvc, NgcSvc, VaultSvc); power plan "Rustle Game" (`system::GAME_PLAN`, no core
  parking, CPU min 100%) on AC only; Sticky Keys shortcut off; Ollama models unloaded through its CLI
  (`ollama ps` / `ollama stop`, no network code; measured 1.7 GB of VRAM back in 70 ms). Every switch writes
  `boost.json` step by step and the window's card (`ui/boost.rs`) follows it.
- Config has a `version`; `Config::upgrade` moves old saved configs forward once, keeping edits.
- Disk (0.8.2, agreed with the user): drives come from `sys::drives::Watch` (every 2 s on a worker;
  the UI thread never asks a drive itself). One drive opens by itself, more start on "This PC"
  (`ui/drives.rs`). Fixed, external, USB and cards; no network or CD. USB is only read when opened.
  NTFS refreshes from the USN journal (`sys/journal.rs`, `scan::refresh`: 0.1-0.5 s against a 26-39 s
  full read); no journal, a reset one or "Scan again" reads everything. Saved scans are keyed by letter
  and volume serial; a cancelled or unplugged scan is never saved. Off the Windows drive
  `disk_refusal` also guards Windows, Program Files, ProgramData, Users and installed apps' folders
  (`Places::apps`); sticks (`Places::sticks`) only Windows' hidden ones, and deleting there always
  needs the hold.
- Disk can delete ticked blocks (Recycle Bin or for good; "don't ask again" lives in Settings).
  Every path is resolved to its long name and checked against the blocklist again right before
  deleting: 8.3 names like `TOWFIE~1` once slipped past the AppData rule.
- Memory page is two shelves (Awake / Asleep), not a treemap; the mode card opens a menu on
  click, it never flips the mode by itself.
- Resting apps are trimmed and held under a hard working-set cap (`engine::ram::cap_for`: a
  quarter of what they held, 48-256 MB), recorded in session.json first, lifted on wake or
  restore; never the app in front. Optimize RAM skips the app in front and flushes the modified
  list; the standby cache is only purged under 1 GB free. Every Rest/Trim/Wake click gets a
  measured answer or the reason it failed (`status.actions`).
- Install: run from anywhere but `%LOCALAPPDATA%\Programs\Rustle` (and not a cargo build under
  `target\`), the exe copies itself there, adds a Start menu shortcut and an HKCU Installed apps
  entry (`sys/install.rs`), then starts the installed copy. Updates rename the running exe to
  Rustle.old.exe; the window restarts a watcher whose `status.version` differs. Uninstall is the
  farewell window (`ui/farewell.rs`): stop the watcher (puts everything back), tab sleep off,
  Debloat undo only if ticked (off by default), tasks, `%APPDATA%\Rustle`, entry and shortcuts,
  then a `cmd` deletes Rustle's two exe files and the folder if empty once the window closes.
- New-install defaults are generic (updaters, helpers, background downloaders); saved configs keep
  their lists. A new install fits the RAM (`Config::fit_to_ram`: 16 GB or less rests Deep every day,
  floor ~30% of RAM, 2-8 GB) and opens on "Tune this PC" (`ui/welcome.rs`, once, `welcomed`):
  Recommended Debloat (same `apply_changes` as the Debloat page) and Safe clean ticked, tab sleep
  not (browsers show "Managed by your organization"). Configs from before v3 count as welcomed.
  Goal (user, 2026-12-06): someone who downloads Rustle ends up tuned like the author's PC. No MAX boost. The window reloads config.toml when its mtime changes, so an edit
  made elsewhere is not overwritten by the next Settings change.
- Optimize RAM trims only processes that are idle: two CPU readings 1 s apart, over
  `ram::BUSY_MS_PER_SEC` (10 ms/s) is working and left alone. Two minutes later `check_regrow`
  measures what came back; a name that took back over half is skipped for 30 min (`ram::Regrow`).
  Measured on this PC: trimming everything freed 1.1 GB and 0.9 GB came back within 3 min, from
  running apps. Same idea as Process Lasso's SmartTrim. The window shows the share that came back.
- The window draws at most 60 frames a second in front and 20 behind (`App::pace_frames`): the
  driver on this laptop ignores vsync, and the Memory page's gliding bars drew ~430 fps (362 ms
  CPU/s). The sampler reads the process list every 2 s in front, 10 s behind, never minimized
  (`monitor::Pace`); CPU/RAM chart points stay every 2 s. Measure with frames, not screenshots:
  screen captures of a non-elevated egui window come out white on this PC.
- One window: a named lock (`Local\Rustle.Window`) taken before the window shows (`claim_window`);
  a second launch brings the first to the front. The tray ignores Open clicks for 1.5 s.
- The watcher writes status.json every tick only while the window is open or something changed,
  else every 20 s (`status::write_due`, inside `is_live`'s 30 s).
- Minecraft: java/javaw whose command line has a Minecraft or launcher marker
  (`games::is_minecraft`, read once per pid) matches the list entry "Minecraft"; "javaw" in the
  list made every Java app a game, so config v4 renames it. PrismLauncher runs plain javaw.exe.
- Optimize RAM never trims VMs or Android emulators (`engine::ram::is_vm_host`: qemu-system-*, vmmem,
  VirtualBox, VMware, BlueStacks, LDPlayer, Nox, MEmu): trimming a guest OS makes it page for minutes.
- License: "Rustle License", source available, all rights reserved, from 0.8.2 (user, 2026-12-13:
  friends may contribute, nobody may take the code into their own project, by hand or with AI).
  0.8.1 and earlier stay MIT. bminhnemhoi and yuutosolonely agreed to relicense their earlier
  contributions (told the user, 2026-12-13). Contributions grant Lamng a relicensable licence (LICENSE section 3).
  Third-party MIT notices (WinUtil, Win11Debloat) live in THIRD-PARTY-NOTICES.md. Every .rs file
  starts with `// SPDX-License-Identifier: LicenseRef-Rustle` and "Copyright (C) 2026 Lamng Ngo";
  keep it on new files. Settings > About shows it.
- Tests must not write to the user's data folder (`sys::clean::log` goes to temp under `cfg(test)`).
- Network: only the update check (once a day, `check_updates`, GitHub Releases API) and the download
  the user clicks, both through System32 `curl.exe` (`sys/update.rs`); no HTTP code, no telemetry.
  The download URL must pass `update::trusted_url` (this repo's releases) and match GitHub's asset
  `digest` (SHA-256 by CNG `BCryptHash`). `Rustle.exe --update` waits out game mode, closes the window
  (WM_CLOSE) and starts the new exe, which installs itself; the window then restarts the watcher.
  CI puts the version's CHANGELOG section in the release body; the banner shows its bold leads.
- Tray: tooltip from `status::tray_tip` (3 lines), menu lists up to 8 resting apps (click wakes),
  Optimize RAM now, Game mode, Update to X; a light dot on the coin means an update is ready
  (`art::with_update_dot`). One toast per version, never in game (`UpdateState::toast`).
- Named Lullaram before 0.1.0; `config::data_dir` moves `%APPDATA%\Lullaram` to `Rustle` once.
- Brand "Patina" (Figma page "Rustle v2"): graphite surfaces, copper = working/primary, verdigris =
  resting, amber = game, Inter embedded (OFL). Mark: a copper coin stamped with a leaf holding a sleeping
  moon (picks 1+2 from Claude Design). Tray: copper, patina green while apps rest, amber in game
  mode; the farewell fades copper into patina. Source in `assets/logo` (`gen.py` writes SVGs,
  `render.ps1` renders them with headless Chrome to `png/` for the .ico and raw `rgba/` that
  `src/art.rs` embeds). Up to 24 px the flat version is used. Re-render and commit after an edit. README is English only; "Made by Lamng" appears in the README footer.

## Dev tricks
- `RUSTLE_NO_ELEVATE=1` opens the window (or `--watch`) without admin;
  `RUSTLE_PAGE=memory|disk|debloat|settings|lists` opens a page;
  `RUSTLE_FAREWELL_DEMO=1` with `--uninstall` plays the farewell steps without touching anything.
  Never click Remove in the farewell without the demo flag on a real machine.
- Live state for debugging: `%APPDATA%\Rustle\status.json` (units, phases, log). Config: `config.toml` there;
  a saved config overrides new defaults, so check it after changing a default.
- Screenshots for docs/: capture the window with `PrintWindow` (works when it is behind other windows).
