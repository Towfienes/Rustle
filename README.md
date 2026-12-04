<p align="center">
  <img src="docs/logo.png" width="96" height="96" alt="Lullaram logo: a teal crescent on a navy tile">
</p>

<h1 align="center">Lullaram</h1>

<p align="center"><b>A lullaby for your RAM.</b><br>
A gaming mode for Windows that rests the apps you are not using, instead of killing the work you left open.</p>

<p align="center">
  <a href="https://github.com/Towfienes/Lullaram/actions/workflows/ci.yml"><img src="https://github.com/Towfienes/Lullaram/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/Towfienes/Lullaram/releases/latest"><img src="https://img.shields.io/github/v/release/Towfienes/Lullaram?color=6ee7d6&label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0f1b38" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/written%20in-Rust-0f1b38" alt="Written in Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-0f1b38" alt="MIT license"></a>
</p>

<p align="center">
  <img src="docs/screenshot-gaming.png" width="760" alt="Lullaram's gaming mode page: free memory, workers resting or working, and an activity log">
</p>

## Why

Classic game boosters free memory by closing everything. That is fine until "everything" includes
an AI agent halfway through a refactor, a browser with forty tabs, or the editor you will come back to
after the match.

Lullaram treats those apps as **workers**. While a worker is busy it keeps full speed. Once it has been
quiet for a few minutes it **rests**: lower CPU priority, Windows efficiency mode and low memory priority.
Its memory stays where it is, so switching back is instant. Only when your game actually runs short of RAM
does Lullaram **trim** the longest-idle worker. The moment you click back into it, or it starts working
again, everything returns to normal.

## Features

- **One-click gaming mode.** Closes the background apps on your list, pauses Search indexing,
  SysMain and the print spooler, switches to the High performance power plan, keeps the PC awake,
  gives your games High priority, and clears the standby cache.
- **Work-aware resting.** Every AI agent session (Claude Code, Codex, Gemini, OpenCode, agy), Orca,
  each browser and each editor is watched on its own, together with its child processes. A build or
  test running underneath (cargo, npm, vitest, msbuild...) keeps it busy.
- **Trim only under pressure.** Resting costs nothing. Real trimming starts only when free memory drops
  below a floor you choose (3 GB by default), longest-idle first.
- **Idle language servers go home.** Resting agent sessions can close their tsserver and other language
  servers, which often hold 300 MB or more each. They restart by themselves the next time they are needed.
- **Whitelists.** Games, never-touch apps, apps to close, and the MAX list, all editable in the app,
  with a picker for apps that are running right now.
- **Debloat tab.** Scans *your* PC for startup entries, updater tasks, auto-start services, Game Bar
  background recording and Windows suggestions. Every switch can be flipped back, and every change is
  recorded with its previous value.
- **Light.** In gaming mode Lullaram is a tray icon and a watcher using about 2 MB of private memory.
  The window opens on demand and closes itself once gaming mode is running.
- **Asks for admin once.** The first elevated run registers a scheduled task, so later launches skip
  the UAC prompt. You can remove it in Settings.
- **Restores everything.** Ending gaming mode restarts the paused services, brings back your power plan,
  returns every process to its original priority and reopens the apps that were closed. The changes are
  saved as they happen, so even a crash or a reboot can be undone.

## Install

1. Download `Lullaram.exe` from the [latest release](https://github.com/Towfienes/Lullaram/releases/latest).
2. Put it somewhere permanent, for example `%LOCALAPPDATA%\Programs\Lullaram\`.
3. Run it and accept the Windows prompt once.

The executable is not code-signed, so Windows SmartScreen may warn on first launch.
Choose **More info → Run anyway**, or build it yourself.

## How it decides

| State | When | What Lullaram does |
| --- | --- | --- |
| **Working** | In front, running a build or test, or using CPU | Nothing. Full speed. |
| **Resting** | Quiet for its idle time (3 min for agents and editors, 2 min for browsers) | Below-normal priority, efficiency mode, low memory priority. Memory stays in RAM. |
| **Trimmed** | Resting, and free RAM is below the floor | Its pages move out of RAM, longest-idle unit first, one every 15 s, after a cheap standby-cache purge. |

A unit wakes up the instant it is focused or busy again.

"Busy" means the session itself averaged more than 10 ms of CPU per second over the last 30 seconds,
or its whole process tree more than 100 ms/s. CPU is measured in exact cycles, not in Windows' 15.6 ms
timer steps, which make idle apps look busy. Measured on a real machine: an idle Claude Code session
sits around 0.5 to 8 ms/s with an occasional redraw spike; one that is thinking or writing stays at
20 to 30 ms/s, because its spinner and output keep redrawing. The threshold is adjustable.

## Screenshots

| Lists | Debloat |
| --- | --- |
| <img src="docs/screenshot-lists.png" alt="Lists page with games, never-touch and close lists"> | <img src="docs/screenshot-debloat.png" alt="Debloat page with startup apps and recommended switches"> |

## Build from source

Requires Windows 10 or 11 and Rust with the MSVC toolchain.

```powershell
git clone https://github.com/Towfienes/Lullaram
cd Lullaram
cargo test
cargo build --release
.\target\release\Lullaram.exe
```

Command-line roles of the same executable:

| Command | Does |
| --- | --- |
| `Lullaram.exe` | Opens the window |
| `Lullaram.exe --watch` | Starts gaming mode in the tray |
| `Lullaram.exe --restore` | Ends gaming mode and restores everything |

For UI work, `LULLARAM_NO_ELEVATE=1` opens the window without admin rights (system changes will fail),
and `LULLARAM_PAGE=lists|debloat|settings` opens a specific page.

### Project layout

```
src/
  main.rs          roles, elevation, scheduled-task hand-off
  config.rs        settings and whitelists (TOML)
  art.rs           the crescent mark, drawn in code (also used by build.rs for the .ico)
  watcher.rs       gaming mode: tray, tick loop, stop event
  debloat.rs       scan, apply and undo
  engine/
    units.rs       groups the process tree into worker units        (pure, tested)
    brain.rs       rest / wake / trim policy                         (pure, tested)
    session.rs     applies the policy to the system
    status.rs      files shared between the watcher and the window
  sys/
    ffi.rs         hand-written Win32 bindings
    process.rs     snapshots, CPU, priority, efficiency mode, trimming
    memory.rs      free RAM, privileges, standby purge
    system.rs      elevation, services, power plans, sleep
    tray.rs        notification-area icon, menu and balloons
  ui/              egui window: theme, gaming mode, lists, debloat, settings
```

## Files

Everything Lullaram writes lives in `%APPDATA%\Lullaram\`:

- `config.toml`: your settings and lists
- `session.json`: what the current gaming mode changed (deleted on restore)
- `status.json`: live state for the window
- `debloat-backup.json`: every debloat change with its previous value

## Uninstall

1. End gaming mode, then **Debloat → Undo all** if you want every debloat change reverted.
2. **Settings → Skip the UAC prompt** off, which removes the scheduled task.
3. Delete `Lullaram.exe` and `%APPDATA%\Lullaram\`.

## FAQ

**Does it close my agents?** No. Only the MAX boost does, and it asks first.

**Will switching back to a trimmed app be slow?** A second or two while Windows pages it back in.
Resting apps are not trimmed until memory actually runs short.

**Does it turn off Windows Defender?** No. The Debloat tab can add your game folders to Defender's
exclusions, so scans do not slow down game loading. Protection stays on.

**Does it phone home?** No. There is no network code in Lullaram at all.

## License

[MIT](LICENSE). Made by **Lamng**.
