<p align="center">
  <img src="docs/logo.png" width="96" height="96" alt="Rustle logo: three stacked bars on a copper tile">
</p>

<h1 align="center">Rustle</h1>

<p align="center"><b>Idle apps rest. Your game gets the RAM.</b><br>
A quiet system companion for Windows: it rests the apps you are not using instead of killing the work
you left open, and turns into a game mode by itself the moment a game starts.</p>

<p align="center">
  <a href="https://github.com/Towfienes/Rustle/actions/workflows/ci.yml"><img src="https://github.com/Towfienes/Rustle/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/Towfienes/Rustle/releases/latest"><img src="https://img.shields.io/github/v/release/Towfienes/Rustle?color=e58a60&label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-1c1a1e" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/written%20in-Rust-1c1a1e" alt="Written in Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-1c1a1e" alt="MIT license"></a>
</p>

<p align="center">
  <img src="docs/screenshot-overview.png" width="760" alt="Rustle's Overview: live CPU, memory and GPU, and a process table grouped by app">
</p>

## Why

Classic game boosters free memory by closing everything. That is fine until "everything" includes
an AI agent halfway through a refactor, a browser with forty tabs, or the editor you will come back to
after the match.

Rustle treats those apps as **workers**. While a worker is busy it keeps full speed. Once it has been
quiet for a few minutes it **rests**: lower CPU priority, Windows efficiency mode and low memory priority.
Its memory stays where it is, so switching back is instant. Only when your game actually runs short of RAM
does Rustle **trim** the longest-idle worker. The moment you click back into it, or it starts working
again, everything returns to normal.

## Features

- **Always on, zero setup.** Rustle starts with Windows and watches from the tray, using about 2 MB
  of private memory. The window opens on demand; closing it frees its memory.
- **Game mode turns itself on.** When a game from Steam, Epic, Riot, Xbox, Roblox, GOG, EA or Ubisoft
  starts, or an app fills the screen for a while, Rustle closes the background apps on your list,
  pauses Search indexing, SysMain and the print spooler, switches to the High performance power plan,
  keeps the PC awake and gives the game High priority. Two minutes after the game closes, everything
  comes back. The tray icon turns amber while it is on, and you can switch it by hand any time.
- **Three rest levels.** *Light* lowers an idle app's priority and keeps its memory (instant to switch
  back). *Balanced*, the everyday default, also trims apps that stay idle for 10 minutes. *Deep*, the
  game default, trims as soon as an app rests and clears Windows' standby cache.
- **Work-aware resting.** Every AI agent session (Claude Code, Codex, Gemini, OpenCode, agy), Orca,
  each browser and each editor is watched on its own, together with its child processes. A build or
  test running underneath (cargo, npm, vitest, msbuild...) keeps it busy.
- **Sleeping browser tabs.** One switch turns on Chrome's Memory Saver, Edge's sleeping tabs and
  Brave's, through the browsers' own policy settings. No extension. Call and music sites
  (Meet, Teams, YouTube Music, Spotify, Discord) never sleep, and the list is yours to edit.
  Off removes it again.
- **A Task Manager that doesn't lag.** Overview shows live CPU, memory and GPU with history, and every
  process grouped by app, with rest, wake, trim and end task one click away.
- **See where RAM goes.** Memory shows tiles sized by RAM and coloured by what Rustle is doing with
  each app. Tiles keep their place until a change is over 15%, so the map does not jump.
- **Numbers that are real.** "Freed today" is measured as the change in system free memory after each
  trim, not a sum of guesses. History is kept for 90 days.
- **Idle language servers go home.** Resting agent sessions can close their tsserver and other language
  servers, which often hold 300 MB or more each. They restart by themselves the next time they are needed.
- **A map of your disk.** Disk scans a drive in seconds and shows it as solid blocks sized by space.
  Point at a block and it opens into its folders; click to go inside. Free space wraps the map as
  an L, so you see at a glance how much room is left.
- **Clean, carefully.** Temporary files, caches and leftovers Windows rebuilds go in one click. Your own
  files (old downloads, `node_modules` and `target` folders of idle projects) are only listed, never
  pre-ticked; "Delete forever" has to be held. Windows, Program Files and AppData of installed apps
  are blocked outright, and every deletion is logged. "Apps you rarely open" lists installed apps by
  last use, and Uninstall only ever starts the app's own uninstaller.
- **Startup as a timeline.** Every app that starts with Windows is a block; drag it down to the sleep
  shelf to stop it starting, drag it back to undo. Nothing is uninstalled.
- **Debloat, the safe way.** Recommended, Gaming and Minimal presets (built on Chris Titus Tech's
  WinUtil lists) or your own switches; nothing changes until Apply, which makes a restore point
  first. Every switch is undoable, and junk Store apps can be removed (they come back from the
  Store). Defender, BitLocker and Windows Update are never turned off.
- **Restores everything.** Every system change is saved before it is made, so quitting Rustle, a crash
  or a reboot can always be undone.


## Install

1. Download `Rustle.exe` from the [latest release](https://github.com/Towfienes/Rustle/releases/latest).
2. Put it somewhere permanent, for example `%LOCALAPPDATA%\Programs\Rustle\`.
3. Run it and accept the Windows prompt once. From then on it starts with Windows by itself.

The executable is not code-signed, so Windows SmartScreen may warn on first launch.
Choose **More info → Run anyway**, or build it yourself.

## How it decides

| State | When | What Rustle does |
| --- | --- | --- |
| **Working** | In front, running a build or test, or using CPU | Nothing. Full speed. |
| **Resting** | Quiet for its idle time (3 min for agents and editors, 2 min for browsers) | Below-normal priority, efficiency mode, low memory priority. Memory stays in RAM. |
| **Trimmed** | Balanced: idle 10 min. Deep: as soon as it rests. Any level: free RAM below the floor | Its pages move out of RAM, longest-idle unit first, one every 15 s. |

A unit wakes up the instant it is focused or busy again.

"Busy" means the session itself averaged more than 10 ms of CPU per second over the last 30 seconds,
or its whole process tree more than 100 ms/s. CPU is measured in exact cycles, not in Windows' 15.6 ms
timer steps, which make idle apps look busy. Measured on a real machine: an idle Claude Code session
sits around 0.5 to 8 ms/s with an occasional redraw spike; one that is thinking or writing stays at
20 to 30 ms/s, because its spinner and output keep redrawing. The threshold is adjustable.

## Screenshots

| Memory | Settings |
| --- | --- |
| <img src="docs/screenshot-memory.png" alt="Memory page: a RAM bar with the floor marked and tiles sized by RAM"> | <img src="docs/screenshot-settings.png" alt="Settings page with rest levels and game mode"> |

## Build from source

Requires Windows 10 or 11 and Rust with the MSVC toolchain.

```powershell
git clone https://github.com/Towfienes/Rustle
cd Rustle
cargo test
cargo build --release
.\target\release\Rustle.exe
```

Command-line roles of the same executable:

| Command | Does |
| --- | --- |
| `Rustle.exe` | Opens the window |
| `Rustle.exe --watch` | Starts the background watcher in the tray |
| `Rustle.exe --restore` | Stops the watcher and puts everything back |

For UI work, `RUSTLE_NO_ELEVATE=1` opens the window without admin rights (system changes will fail),
and `RUSTLE_PAGE=memory|debloat|settings|lists` opens a specific page.

### Project layout

```
src/
  main.rs          roles, elevation, scheduled-task hand-off
  config.rs        settings and whitelists (TOML)
  art.rs           the mark, drawn in code (also used by build.rs for the .ico)
  watcher.rs       background process: tray, tick loop, commands, stop event
  debloat.rs       scan, apply and undo
  engine/
    units.rs       groups the process tree into worker units        (pure, tested)
    brain.rs       rest / wake / trim policy and rest levels         (pure, tested)
    games.rs       game detection and game mode on/off               (pure, tested)
    history.rs     freed memory, rests and game sessions over time   (pure, tested)
    treemap.rs     squarified treemap and stable tile order          (pure, tested)
    command.rs     requests from the window to the watcher
    session.rs     applies the policy to the system
    status.rs      files shared between the watcher and the window
  sys/
    ffi.rs         hand-written Win32 bindings
    process.rs     snapshots, CPU, priority, efficiency mode, trimming
    memory.rs      free RAM, privileges, standby purge
    system.rs      elevation, tasks, services, power plans, drives
    browsers.rs    tab sleep through browser policies, with backup
    gpu.rs         GPU load from performance counters (window only)
    tray.rs        notification-area icon, menu and balloons
  ui/              egui window: theme, overview, memory, debloat, settings, lists
assets/fonts/      Inter (SIL Open Font License)
```

## Files

Everything Rustle writes lives in `%APPDATA%\Rustle\`:

- `config.toml`: your settings and lists
- `session.json`: what Rustle changed right now (deleted on restore)
- `status.json`: live state for the window
- `history.json`: freed memory, rests and game sessions, 90 days
- `tab-sleep-backup.json`: browser policy values from before tab sleep was turned on
- `commands\`: requests from the window, picked up by the watcher at once
- `debloat-backup.json`: every debloat change with its previous value

## Uninstall

1. **Settings → Browser tabs** off, then **Debloat → Undo all** if you want every change reverted.
2. **Settings → Start with Windows** and **Skip the UAC prompt** off, which remove both scheduled tasks.
3. Right-click the tray icon, **Quit Rustle (put everything back)**.
4. Delete `Rustle.exe` and `%APPDATA%\Rustle\`.

## FAQ

**Does it close my agents?** No. Resting agents are frozen or trimmed, never closed. In game mode only updaters and helpers on your "closed in game mode" list are closed, and they reopen after.

**Will switching back to a trimmed app be slow?** About a second while Windows pages it back in.
On the Light level nothing is trimmed until memory actually runs short.

**Why does my browser say "Managed by your organization"?** That is how browsers show policies, and
tab sleep is one. Turn tab sleep off in Settings and the message goes away.

**Does it turn off Windows Defender?** No. The Debloat tab can add your game folders to Defender's
exclusions, so scans do not slow down game loading. Protection stays on.

**Does it phone home?** No. There is no network code in Rustle at all.

## License

[MIT](LICENSE). Inter is © The Inter Project Authors, under the SIL Open Font License
(`assets/fonts/Inter-LICENSE.txt`). The Debloat presets follow the tweak lists of
[WinUtil](https://github.com/ChrisTitusTech/winutil) by Chris Titus Tech (MIT). Made by **Lamng**.
