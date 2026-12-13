<p align="center">
  <img src="docs/logo.png" width="96" height="96" alt="Rustle logo: a copper coin stamped with a leaf holding a sleeping moon">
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
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-source%20available-1c1a1e" alt="Source available"></a>
  <img src="https://img.shields.io/badge/status-beta-ebba6a" alt="Beta">
</p>

<p align="center">
  <img src="docs/screenshot-overview.png" width="760" alt="Rustle's Overview: live CPU, memory and GPU, and a process table grouped by app">
</p>

> **Beta.** Rustle has been used every day on one Windows 11 PC and is now being tried on others.
> Everything it changes can be put back: **Debloat > Undo last Apply**, or **Quit Rustle (put everything
> back)** in the tray. Something odd? [Report it](https://github.com/Towfienes/Rustle/issues/new/choose).
> What changed in each version: [CHANGELOG](CHANGELOG.md).

## Why

Classic game boosters free memory by closing everything. That is fine until "everything" includes
an AI agent halfway through a refactor, a browser with forty tabs, or the editor you will come back to
after the match.

Rustle treats those apps as **workers**. While a worker is busy it keeps full speed. Once it has been
quiet for a few minutes it **rests**: lower CPU priority, Windows efficiency mode, low memory priority,
and its memory handed back and held down so it cannot pull it straight back in. An idle AI agent goes
further and **sleeps**: frozen until you type into its terminal. The moment you click back into an app,
or it starts working again, everything returns to normal in about a second.

## Features

- **Always on, zero setup.** Rustle starts with Windows and watches from the tray, using about 2 MB
  of private memory. The window opens on demand; closing it frees its memory.
- **The tray tells you what is going on.** Hover it for the mode, what rests, what is held back and
  free RAM; right-click to wake a resting app, optimize RAM or switch game mode.
- **Updates in one click.** A new version shows up in the tray, a one-time notice and the window;
  Update now downloads, checks and installs it, then restarts Rustle by itself.
- **Game mode turns itself on for your games.** Add a game in Settings › App lists, or right-click
  it on the Overview; Rustle also suggests apps that look like games (installed by Steam, Epic, Riot, Xbox,
  Roblox, GOG, EA or Ubisoft, Minecraft, or anything that fills the screen) and you answer once.
  When a listed game comes to the front, Rustle frees memory from every other process,
  closes updaters and helpers, pauses nine background services (Search indexing, SysMain, the print
  spooler and others), switches to its own power plan with every CPU core awake (plugged in only),
  turns off the Sticky Keys shortcut, unloads the local AI models Ollama keeps in graphics memory
  and gives the game High priority. A card shows each step as it
  really finishes and ends on the measured result. Two minutes after the game closes, everything comes
  back. The tray icon turns amber while it is on, and you can switch it by hand any time.
- **Three rest levels.** *Light* lowers an idle app's priority and keeps its memory (instant to switch
  back). *Balanced*, the everyday default, also hands back the memory of apps idle for 10 minutes.
  *Deep*, the game default, does it as soon as an app rests.
- **Work-aware resting.** Every AI agent session (Claude Code, Codex, Gemini, OpenCode, agy), Orca,
  each browser and each editor is watched on its own, together with its child processes. A build or
  test running underneath (cargo, npm, vitest, msbuild...) keeps it busy. A sleeping agent's dev
  server or build keeps running; only the agent itself is frozen.
- **Sleeping browser tabs.** One switch turns on Chrome's Memory Saver, Edge's sleeping tabs and
  Brave's, through the browsers' own policy settings. No extension. Call and music sites
  (Meet, Teams, YouTube Music, Spotify, Discord) never sleep, and the list is yours to edit.
  Off removes it again.
- **A Task Manager that doesn't lag.** Overview shows live CPU, memory and GPU with history, and every
  process grouped by app, with rest, wake, trim and end task one click away.
- **See where RAM goes.** Memory has two shelves: apps that are awake, and apps Rustle has put to rest.
  Rest one and it slides down while its bar shrinks to what it really gave back. **Optimize RAM**
  frees memory from every process except your game and the app in front, then shows what it got.
- **Numbers that are real.** Every Rest, Trim and Optimize RAM is measured as the change in memory,
  and Optimize RAM also says how much the apps took back two minutes later. The Memory page shows
  what resting apps are held back from right now, a number that can never be more than your RAM;
  Rustle never adds up "freed" memory, because the same memory gets trimmed again and again. If
  something could not be done, Rustle says why. History is kept for 90 days.
- **Idle language servers go home.** Resting agent sessions can close their tsserver and other language
  servers, which often hold 300 MB or more each. They restart by themselves the next time they are needed.
- **A map of your disk.** Disk shows a drive as solid blocks sized by space, with the free space
  named above the map. Click a block to go inside, use back and forward (or your mouse's side
  buttons), and right-click a folder to send it to the Recycle Bin or delete it for good. The last
  scan opens at once and refreshes itself in the background once it is a day old.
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
2. Run it and accept the Windows prompt once.
3. On the **Tune this PC** page, press **Tune this PC**.

That is all. Rustle installs itself to `%LOCALAPPDATA%\Programs\Rustle\`, adds itself to the Start
menu and to Windows' **Installed apps**, and starts with Windows from then on. Running a newer
download later updates it in place.

Resting and game mode are on from the start, set for the PC's RAM (16 GB or less rests Deep every
day). **Tune this PC** adds, ticked, what changes Windows itself: the Recommended Debloat preset
(a restore point first, every switch undoable) and the safe junk clean. Skip it and both stay in the
sidebar.

The executable is not code-signed, so Windows SmartScreen may warn on first launch.
Choose **More info → Run anyway**, or build it yourself.

## How it decides

| State | When | What Rustle does |
| --- | --- | --- |
| **Working** | In front, running a build or test, or using CPU | Nothing. Full speed. |
| **Resting** | Quiet for its idle time (3 min for agents and editors, 2 min for browsers) | Below-normal priority, efficiency mode, low memory priority. An idle agent is frozen (asleep). |
| **Trimmed** | Balanced: idle 10 min. Deep: as soon as it rests. Any level: free RAM below the floor | Its memory goes back and is held under a cap (a quarter of what it had, 48-256 MB) until it wakes. |

A unit wakes up the instant it is focused or busy again; a sleeping agent wakes when you type into
its terminal.

"Busy" means the session itself averaged more than 10 ms of CPU per second over the last 30 seconds
(20 ms/s for agents), or its whole process tree more than 100 ms/s. CPU is measured in exact cycles, not in Windows' 15.6 ms
timer steps, which make idle apps look busy. Measured on a real machine: an idle Claude Code session
sits around 0.5 to 8 ms/s with an occasional redraw spike; one that is thinking or writing stays at
20 to 30 ms/s, because its spinner and output keep redrawing. The threshold is adjustable.

## Screenshots

| Memory | First run |
| --- | --- |
| <img src="docs/screenshot-memory.png" alt="Memory page: a RAM bar with the floor marked, apps awake on one shelf and resting apps on the shelf below"> | <img src="docs/screenshot-welcome.png" alt="Tune this PC: what Rustle already set for this PC, then Debloat, junk clean and tab sleep, one button"> |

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
| `Rustle.exe --uninstall` | The farewell window: puts everything back and removes Rustle |
| `Rustle.exe --agent-event` | Run by Claude Code's hooks (when switched on): tells the watcher what an agent does |

A build from `target\` never installs itself. For UI work, `RUSTLE_NO_ELEVATE=1` opens the window
without admin rights (system changes will fail), `RUSTLE_PAGE=memory|disk|debloat|settings|lists`
opens a specific page, and `RUSTLE_FAREWELL_DEMO=1` with `--uninstall` plays the farewell without
removing anything.

### Project layout

```
src/
  main.rs          roles, elevation, scheduled-task hand-off
  config.rs        settings and whitelists (TOML)
  art.rs           the mark: embedded renders of assets/logo (build.rs packs the .ico)
  watcher.rs       background process: tray, tick loop, commands, stop event
  debloat.rs       scan, apply and undo
  engine/
    units.rs       groups the process tree into worker units        (pure, tested)
    brain.rs       rest / wake / trim policy and rest levels         (pure, tested)
    games.rs       game detection and game mode on/off               (pure, tested)
    history.rs     memory held back, rests and game sessions over time   (pure, tested)
    ram.rs         memory caps for resting apps, click results       (pure, tested)
    disk.rs        disk tree, blocks, saved scans, navigation        (pure, tested)
    clean.rs       clean-up tiers and the blocklist                  (pure, tested)
    install.rs     install folder, Installed apps entry, goodbye     (pure, tested)
    treemap.rs     squarified treemap and stable row order           (pure, tested)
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
    scan.rs        parallel disk scan, and reading only what changed
    journal.rs     the NTFS change journal
    drives.rs      drives in this PC, USB included
    clean.rs       finding and deleting clean-up items
    installed.rs   installed apps and their own uninstallers
    install.rs     installing Rustle, Installed apps entry, self-removal
    tray.rs        notification-area icon, menu and balloons
  ui/              egui window: theme, pages, game mode card, farewell
assets/fonts/      Inter (SIL Open Font License)
```

## Files

Everything Rustle writes lives in `%APPDATA%\Rustle\`:

- `config.toml`: your settings and lists
- `session.json`: what Rustle changed right now (deleted on restore)
- `status.json`: live state for the window
- `history.json`: memory held back, rests and game sessions, 90 days
- `tab-sleep-backup.json`: browser policy values from before tab sleep was turned on
- `commands\`: requests from the window, picked up by the watcher at once
- `boost.json`: the steps of the last game mode switch, for the card
- `debloat-backup.json`: every debloat change with its previous value
- `disk-<letter>-<serial>.bin`: the last scan of each drive, so Disk opens at once; `.prev` is an
  older one, to say what grew
- `deletions.log`: everything Clean or Disk deleted

## Uninstall

Open **Settings → Apps → Installed apps**, find Rustle and choose **Uninstall**. Rustle wakes every
resting app, puts services and the power plan back, turns tab sleep off, then removes its tasks, its
data, its Installed apps entry, its shortcuts and finally itself. Nothing stays behind.

Your Debloat changes stay unless you tick **Also undo the Windows tweaks** in that window: you chose
them, so removing Rustle does not undo them on its own.

## FAQ

**Does it close my agents?** No. Idle agents are frozen (asleep) and wake the moment you type into
their terminal; nothing they were doing is lost. In game mode only updaters and helpers on your
"closed in game mode" list are closed, and they reopen after.

**What if Claude Code is waiting on a `/loop`, a background task or a subagent?** It uses almost no
CPU then, so by CPU alone it looks idle. Switch on **Settings → Let Claude Code tell Rustle when it
waits**: Rustle adds its hooks to `~/.claude/settings.json` (backed up first, your own hooks stay) and
freezes a Claude Code session only when it is waiting for you with nothing pending (sessions started
after you switch it on; Claude Code reads its hooks when a session starts). Switching it off, or
uninstalling Rustle, takes exactly Rustle's entries out again.

**Will switching back to a trimmed app be slow?** About a second while Windows pages it back in.
On the Light level nothing is trimmed until memory actually runs short.

**Why does my browser say "Managed by your organization"?** That is how browsers show policies, and
tab sleep is one. Turn tab sleep off in Settings and the message goes away.

**Does it turn off Windows Defender?** No. The Debloat tab can add your game folders to Defender's
exclusions, so scans do not slow down game loading. Protection stays on.

**Does it phone home?** No. Once a day Rustle asks GitHub whether a newer version is out
(Settings can turn this off); nothing about your PC is sent. Updating is always your click: Rustle
downloads the new exe from its GitHub releases, checks it against GitHub's SHA-256 digest, and
installs it once you are out of game mode. It uses Windows' own `curl.exe`; there is no other
network code and no telemetry.

## License

[Rustle License](LICENSE), Copyright (C) 2026 Lamng Ngo. All rights reserved. Rustle is free to
use, and its source is public so you can see what it does on your PC. You may read it and send
changes back as pull requests, but not copy it into another project, by hand or with AI, nor
publish your own builds or use the Rustle name and logo. Learning from it and writing your own
program your own way is fine. Versions up to 0.8.1 were MIT and stay MIT.

Inter is © The Inter Project Authors (SIL Open Font License). The Debloat presets follow the tweak
lists of [WinUtil](https://github.com/ChrisTitusTech/winutil) and
[Win11Debloat](https://github.com/Raphire/Win11Debloat) (MIT); see
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). Made by **Lamng**.

## Contributing

Rustle is created and maintained by Lamng Ngo. Bug reports, ideas and pull requests are welcome:
see [CONTRIBUTING.md](CONTRIBUTING.md). Every change is reviewed by the maintainer before it is merged.
