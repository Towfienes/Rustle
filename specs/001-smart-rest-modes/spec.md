# Feature Specification: Smart Rest Modes (Rustle v0.2)

**Feature Branch**: `001-smart-rest-modes`

**Created**: 2026-12-04

**Status**: Approved 2026-12-05 (design: Figma page "Rustle v2")

**Input**: User description: "Rustle v0.2 (Rust, egui 0.38, Windows). Spec v0.2: (1) spike first: does
Chrome/Edge memory-saver policy apply on this non-domain PC, fallback = trim idle renderer processes +
open the browser's performance settings; (2) rest levels Light/Balanced/Deep, Deep trims at rest and
purges the standby list; (3) Game vs Everyday modes, game auto-detect (Steam/Epic/Riot/Roblox/MuMu
libraries + heavy fullscreen GPU app), tray icon and banner make the mode obvious; (4) persisted
session stats and history ('freed X GB', weekly health card); (5) Memory tab: RAM bar with floor
marker, stable tiles per app group (reorder only on >15% change), click a tile to rest/wake/trim/never
rest. Users are lazy: zero setup, sensible defaults."

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Game mode turns itself on and off (Priority: P1)

A player double-clicks a game from Steam (or Epic, Riot, Roblox, MuMu, or any game that runs
fullscreen and works the graphics card hard). Without opening Rustle, game mode switches on: idle
apps go to rest at the Deep level, the tray icon turns the game colour, and a small notice says
"Game mode on · Roblox". When the game closes, Rustle undoes everything it changed and switches back
to Everyday mode, with a notice that says how much memory the session freed.

**Why this priority**: it is the product's main promise ("idle apps rest, your game gets the RAM")
and it serves lazy users who never open the app.

**Independent Test**: on a clean install, launch a supported game and close it; check the tray, the
notices, the recorded changes and that every change is undone afterwards.

**Acceptance Scenarios**:

1. **Given** Rustle runs in Everyday mode and nothing is configured, **When** a game from a known
   launcher library starts, **Then** game mode is on within 10 seconds, the tray icon and tooltip
   show the game's name and a notice appears once.
2. **Given** game mode is on, **When** the game process exits and does not come back within the
   grace period, **Then** all changes made for the session are undone and the notice reports the
   memory freed during the session.
3. **Given** a fullscreen video or browser tab is playing, **When** it runs for a long time,
   **Then** game mode does not switch on (it is not a game).
4. **Given** game mode was switched on automatically, **When** the user chooses "End game mode" from
   the tray or the window, **Then** it ends at once and does not switch on again for that same game
   process.
5. **Given** the user starts game mode by hand with no game running, **When** they later start a
   game, **Then** that game is attached to the running session instead of starting a second one.

---

### User Story 2 - Three rest levels that free real memory (Priority: P2)

The user picks how hard Rustle works: **Light** (today's behaviour: lower priority, memory kept,
trim only when free memory falls below the floor), **Balanced** (apps idle for 10 minutes or more
are trimmed), or **Deep** (apps are trimmed the moment they rest, the system's standby cache is
cleared when free memory is low, idle language servers of agents are closed, and long-unused
browser tabs go to sleep). Everyday mode defaults to Balanced and game mode to Deep. The window shows
measured results, such as "freed 3.2 GB", taken from the system's free memory before and after.

**Why this priority**: the user reported that memory "does not go down much"; Deep is what makes the
difference visible.

**Independent Test**: with the same set of idle apps open, switch between the three levels and read
free memory before and after each switch; wake one trimmed app and time how long it takes to respond.

**Acceptance Scenarios**:

1. **Given** five apps have been idle for 15 minutes in Balanced, **When** the level is Balanced,
   **Then** those apps are trimmed and free memory rises; apps idle for less than 10 minutes are not
   trimmed.
2. **Given** the level is Deep, **When** an app goes to rest, **Then** it is trimmed in the same
   step, and when free memory is under the floor the standby cache is cleared once.
3. **Given** an app was trimmed, **When** the user focuses its window or it starts working,
   **Then** it wakes and responds within 2 seconds.
4. **Given** any level, **When** an app is in the never-touch list, is a game, or is busy, **Then**
   it is never rested or trimmed.
5. **Given** the user changes level, **When** the change is applied, **Then** the new level takes
   effect within one watcher cycle and is remembered after restart.

---

### User Story 3 - Unused browser tabs go to sleep (Priority: P3)

A user keeps 30 Chrome tabs open. In Deep (and in game mode), tabs untouched for a while stop using
memory and reload when clicked. The user can name sites that must never sleep (music, calls). Before
this is offered, Rustle checks on the real machine whether the browser accepts the setting; if it
does not, Rustle says so plainly, trims the idle browser processes instead (tabs keep their page, use
less memory) and offers a button that opens the browser's own performance settings.

**Why this priority**: browsers are one of the biggest memory users, but the mechanism must be
verified first and must never feel like Rustle took over the browser behind the user's back.

**Independent Test**: turn the option on, open 20 tabs, leave them idle, and measure the browser's
memory and whether tabs reload when clicked; turn the option off and confirm the browser is back to
its previous state.

**Acceptance Scenarios**:

1. **Given** the browser accepts the setting, **When** the user turns tab sleep on, **Then** Rustle
   explains that the browser will show it as managed, records the previous state, applies it, and
   the browser reports the setting as active.
2. **Given** tab sleep is on, **When** the user turns it off or restores, **Then** the browser
   returns exactly to its previous state and no "managed" notice remains that Rustle caused.
3. **Given** the browser ignores the setting on this machine, **When** the user opens the option,
   **Then** Rustle states that the browser does not allow it here, uses the fallback, and offers to
   open the browser's performance settings.
4. **Given** a site is on the never-sleep list, **When** its tab is idle, **Then** it is not put to
   sleep.

---

### User Story 4 - See memory at a glance and act on it (Priority: P4)

The Memory page shows one bar for total memory (in use, compressed, cache, free) with a marker at the
free-memory floor, and below it a tile for each app group (AI agents, Orca, Chrome, the game,
system, others). A tile's size is its memory, its colour is its state (working, resting, trimmed,
game, never touched). Tiles stay in place while numbers change; they only rearrange after a large
change. Clicking a tile shows its processes and offers Rest now, Wake, Trim now and Never rest.

**Why this priority**: it makes the engine visible and trustworthy, but the engine works without it.

**Independent Test**: open the Memory page while apps change state; check that tiles keep their
place for small changes, that actions take effect, and that the window costs almost nothing while
idle.

**Acceptance Scenarios**:

1. **Given** the Memory page is open, **When** a group's memory changes by less than 15%, **Then**
   its tile resizes in place and no tile changes position.
2. **Given** a tile is selected, **When** the user picks Trim now, **Then** the group is trimmed and
   the bar and tile update within 3 seconds with the measured change.
3. **Given** the user picks Never rest for a group, **When** the setting is saved, **Then** the
   group is added to the never-touch list and is visibly marked as never touched.
4. **Given** the window is minimised or closed, **When** time passes, **Then** the page does no
   work.

---

### User Story 5 - History and a weekly health card (Priority: P5)

Rustle keeps a small history of what it did: each game session (game, duration, memory freed), rest
and wake counts, trims. The Overview shows "Freed today" and "This week"; once a week a notice
summarises the week ("21 GB freed, 3 game sessions, 14 GB ready to clean") with one button to open
Rustle. History survives restore, restart and crashes.

**Why this priority**: it proves the app works for lazy users who never watch it, but nothing depends
on it.

**Independent Test**: run two game sessions, restart the PC, and check that the history and weekly
numbers still add up.

**Acceptance Scenarios**:

1. **Given** a game session ended, **When** the user opens Overview, **Then** the session appears
   with its game name, length and measured memory freed.
2. **Given** history exists, **When** Rustle restores or the PC restarts, **Then** history is kept.
3. **Given** a week has passed since the last health card, **When** the user is at the PC and not in
   a game, **Then** one weekly notice appears; it never appears during game mode.

### User Story 6 - One window that replaces Task Manager (Priority: P2)

The window uses the new Patina look from Figma: graphite background, copper for working, patina
green for resting, amber for games, Inter type. The sidebar groups pages into Monitor (Overview,
Memory, Disk) and Optimize (Clean, Startup, Debloat), with Settings at the bottom. Overview shows
live CPU, memory and GPU with a small history chart, and a process table grouped by app that the
user can sort and filter (All, Apps, Agents, Games, Windows) and act on (Rest, Wake, Trim; End task
behind a right-click with a confirmation, never for Windows processes).

**Acceptance Scenarios**:

1. **Given** the window is open, **When** the user looks at Overview, **Then** CPU, memory and GPU
   update every 2 seconds and the table lists apps with their process count, state, CPU and memory.
2. **Given** the window is closed, **Then** no sampling for the table happens at all.
3. **Given** a page that is not built yet (Disk, Clean, Startup in v0.2), **Then** its sidebar entry
   says so instead of opening an empty page.

### Edge Cases

- A game crashes and relaunches within the grace period: the session continues instead of
  restoring and starting again.
- Two games run at once: one session covers both; it ends when the last one exits.
- Rustle is killed or the PC loses power during game mode or with tab sleep on: the next start (or
  `--restore`) undoes everything from the records.
- Nothing is idle and memory is still low: Rustle does not trim busy or protected apps; it reports
  that nothing more can be freed safely.
- The page file is disabled or tiny: trimming still works but frees less; numbers shown stay measured.
- A launcher (Steam itself, Epic launcher) is open without a game: it is not treated as a game.
- A fullscreen app that is not a game but uses the graphics card heavily (video editor, 3D tool):
  the user can mark it "not a game" once and it is remembered.
- The user edits the config by hand while Rustle runs: the new values apply on the next cycle; an
  invalid file keeps the previous settings and shows why.
- A browser is not installed or uses a profile Rustle does not know: tab sleep is simply not offered
  for it.

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: System MUST detect game starts without user setup, from installed launcher libraries
  (Steam, Epic, Riot, Roblox, MuMu, Xbox) and from apps that run fullscreen with sustained heavy
  graphics use, excluding browsers, video players and launchers on their own.
- **FR-002**: System MUST let the user mark an app as "game" or "not a game" and remember it.
- **FR-003**: System MUST switch game mode on automatically within 10 seconds of a detected game
  starting and off after the game has been gone for a grace period (default 2 minutes).
- **FR-004**: System MUST make the current mode obvious at all times: tray icon colour and tooltip,
  the mode card at the top of the sidebar, and one notice when game mode starts and when it ends.
  There is no separate banner or top-bar switch.
- **FR-005**: System MUST offer three rest levels, Light, Balanced and Deep, with the behaviour
  described in User Story 2; defaults are Balanced for Everyday and Deep for game mode, and both are
  user-changeable.
- **FR-006**: System MUST never rest or trim an app that is busy, focused, a game, or in the
  never-touch list, at any level.
- **FR-007**: System MUST wake a rested or trimmed app as soon as it is focused or becomes busy.
- **FR-008**: System MUST clear the standby cache only in Deep (or game mode), only when free memory
  is below the floor, and no more than once per 5 minutes.
- **FR-009**: System MUST verify on the user's machine whether each installed browser accepts the
  tab-sleep setting before offering it, and MUST show the result in plain words.
- **FR-010**: System MUST apply tab sleep only after the user turns it on, MUST record the browser's
  previous state first, MUST support a never-sleep site list, and MUST undo it fully on turn-off and
  on restore.
- **FR-011**: When a browser does not accept tab sleep, System MUST fall back to trimming the idle
  browser processes and MUST offer to open the browser's own performance settings.
- **FR-012**: System MUST show a Memory page with a total-memory bar (in use, compressed, cache,
  free, floor marker) and one tile per app group sized by memory and coloured by state.
- **FR-013**: Memory tiles MUST keep their positions unless a group's share changes by more than
  15% or groups appear or disappear; size changes MUST animate smoothly.
- **FR-014**: Users MUST be able to Rest now, Wake, Trim now or Never rest an app group from its
  tile.
- **FR-015**: System MUST report memory freed as the measured change in system free memory, not as a
  sum of per-app estimates.
- **FR-016**: System MUST keep a local history of game sessions, rests, wakes and trims, kept across
  restores, restarts and crashes, and show "Freed today", "This week" and per-session results.
- **FR-017**: System MUST show at most one weekly health notice, never during game mode.
- **FR-018**: Every system change made by this feature (priorities, trims, standby clearing, browser
  settings, power plan, services) MUST be recorded before it is applied and MUST be undone by
  restore, including after a crash.
- **FR-019**: System MUST work with zero setup on a fresh install; every new behaviour MUST have a
  sensible default and be visible and undoable.

- **FR-020**: The window MUST follow the "Rustle v2" Figma design (Patina tokens, Inter, sidebar
  groups, mode card, Freed today card).
- **FR-021**: Overview MUST show CPU, memory and GPU usage with a 15-minute history, and a process
  table grouped by app with sort, filter and per-row Rest/Wake/Trim.
- **FR-022**: End task MUST sit behind a right-click and a confirmation and MUST be unavailable for
  Windows and protected processes.
- **FR-023**: The window MUST redraw only when data changes, input arrives or an animation runs;
  animations MUST be off when Windows animation effects are off.
- **FR-024**: The background watcher MUST run in Everyday mode at all times (Balanced by default)
  and turn game mode on and off by itself; the user can still switch modes from the sidebar card or
  the tray.

### Key Entities

- **Mode**: Everyday or Game; the active rest level; when it started; what started it (auto or user).
- **Rest level**: Light, Balanced or Deep; the rules for trimming, standby clearing, language-server
  closing and tab sleep.
- **App group (unit)**: a set of processes watched together (an agent session, a browser, an
  editor, the game); its state (working, resting, trimmed, game, never touched), memory and idle time.
- **Game rule**: how a game was recognised (launcher library, fullscreen heuristic, user mark) and
  user overrides ("game", "not a game").
- **Browser capability**: per installed browser, whether tab sleep is accepted here, the recorded
  previous state, and the never-sleep sites.
- **Change record**: every system change with what is needed to undo it.
- **History entry**: a game session or an action, with time, app, and measured memory change.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: In 9 of 10 launches of games from the supported launchers, game mode is on within
  10 seconds with no user action; in a 1-hour test of fullscreen video, it never switches on.
- **SC-002**: After a game exits, 100% of the session's recorded changes are undone within the grace
  period plus 10 seconds, also when Rustle was force-killed during the session and restarted.
- **SC-003**: On the reference PC (15.3 GB memory, AI agents, Orca, a browser and an editor left
  idle), switching from Light to Deep raises free memory by at least 2 GB within 1 minute.
- **SC-004**: A trimmed app responds to input within 2 seconds of being focused.
- **SC-005**: With tab sleep active in a 20-tab test, the browser's memory falls by at least 30%
  after the tabs have been idle; every slept tab reloads when clicked. If the browser does not accept
  it, the user is told so within the same screen.
- **SC-006**: On the Memory page, no tile changes position when every group's share changes by less
  than 15%; numbers refresh at least every 3 seconds while visible.
- **SC-007**: The background watcher stays at or under 3 MB private memory; the closed window uses no
  processor time.
- **SC-008**: A new user reaches a working game session without opening settings (zero required
  setup steps).
- **SC-009**: History totals match the sum of recorded sessions after a restart and after a forced
  restore.

## Assumptions

- Target users run Windows 10 or 11 on a personal (not domain-joined) PC with admin rights granted
  once through Rustle's existing one-time approval.
- "Grace period" keeps today's default of 2 minutes; Balanced trims after
  10 minutes idle; both can be changed in settings.
- The free-memory floor keeps the user's configured value (the reference PC uses 8 GB); new installs
  keep 3 GB.
- Browsers in scope are Chrome, Edge and Brave; others are left untouched.
- Disk map, cleaning, uninstalling, startup timeline and debloat are out of scope (v0.3 and v0.4);
  v0.2 ships the new design for the window shell, Overview, Memory, Debloat and Settings; the Disk,
  Clean and Startup pages arrive with their features.
- The history keeps 90 days and stays small (well under 1 MB).
- No network access is used or needed for any part of this feature.
