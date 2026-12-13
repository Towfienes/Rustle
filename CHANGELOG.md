# Changelog

Rustle is in **beta**: it has been used daily on one Windows 11 PC. Reports from other PCs are
welcome; see [Report a problem](https://github.com/Towfienes/Rustle/issues/new/choose).

## 0.8.2 (unreleased)

- **Disk keeps up with your drive.** Once a built-in or external NTFS drive has been read, Rustle
  asks Windows what changed and reads only that: under a second here, where a full read of 2.4
  million files took 26 to 39. A drive that was resized is read again by itself, the free space is
  always the current one, and a map that is out of date is dimmed and says so.
- **Every drive, and USB.** With more than one drive, Disk opens on "This PC": each drive with what
  it is and how full. USB drives and memory cards show up when plugged in, are only read when you
  open them, and unplugging one halfway no longer leaves an empty map behind. Two USB drives that
  take the same letter are never mixed up.
- **Biggest files.** A new view lists the 100 biggest files where you are, without opening folder
  after folder. Double-click shows one in File Explorer.
- **What grew.** The side panel names the folders that grew most since an earlier scan.
- **Safer deleting on other drives.** Windows and program folders on D: and other drives, and the
  folders of installed apps anywhere, can no longer be deleted from Disk. USB sticks and memory
  cards have no Recycle Bin, so Disk says so and always asks you to hold the button.
- **Deleting is harder to get wrong.** Disk leaves a folder alone when a git repo with changes not
  committed sits anywhere inside it (not only at its top), or when it holds files that live only in
  the cloud. Deleting from OneDrive, Dropbox or Google Drive always asks first and says it goes from
  the cloud too. The Recycle Bin now counts a whole delete: Windows would empty the first items for
  good to make room for the last. Deleting for good goes file by file, so one file in use no longer
  stops the rest, read-only files go too, and what really went is counted and logged.
- Clean now says when something was too big for the Recycle Bin and was kept.
- **New license.** From 0.8.2 Rustle is source available under the Rustle License: free to use and
  to read, but its code may not be copied into other projects, by hand or with AI. 0.8.1 and earlier
  stay MIT.
- "Small items" opens when clicked, folders keep their colour between scans, and Windows' own files
  have plain names: Recycle Bin, Virtual memory, Hibernation.

## 0.8.1 (2026-12-12)

- **No more spinning pointer while an agent sleeps.** Rustle checks a sleeping agent's terminal with
  a small helper, sometimes several times a minute, and Windows could show the "app starting"
  spinner for it with nothing opening. The helper now starts with that spinner switched off.

## 0.8.0 (2026-12-10)

- **Updates in one click.** Once a day Rustle asks GitHub whether a newer version is out (Settings
  can turn this off; nothing about your PC is sent). A new version shows up once as a notice, as a
  dot on the tray icon and as a line in the window. Update now downloads it, checks it against
  GitHub's SHA-256 digest, waits until you are out of game mode, and restarts Rustle by itself.
- **A tray that tells you more.** Hover it: mode, how many apps rest, what they are held back from,
  and free RAM. Right-click: wake a resting app, optimize RAM now, switch game mode, or update.
- **Game mode starts only for your games.** It used to guess, and a dock or a launcher that filled
  the screen could switch it on. Now only the Games list starts it. Apps that look like games
  (from a game library, Minecraft, or filling the screen) are suggested on the Overview: Add to
  Games, or Not a game and it is never asked again. Right-click any app to add or remove it.
  "javaw" in the list becomes "Minecraft", so other Java apps are no longer treated as games.
- Quit in the tray closes the window too.
- Installing over a version whose window is still open no longer stops halfway.
- **The window fits every size.** Side panels no longer run off the edge when it is narrow or
  maximized, long paths and names are cut with "…" (hover for the rest), table columns no longer
  collide, the scroll bar has its own room, and the disk map fills its panel (free space is named
  at the top of the page).
- **Rustle never empties your Recycle Bin unless you tick it.** It is not part of "Clean junk" on
  first run, and Clean lists it unticked.
- Sleeping agents stay on the Memory page. They hold only a few MB, so they dropped off it and the
  Asleep shelf said "Nothing resting yet".
- **Claude Code can tell Rustle when it waits** (Settings, off by default): with its hooks on, an
  agent rests only while it waits for you with no background task or scheduled /loop pending,
  instead of Rustle guessing from CPU (#14, by bminhnemhoi).
- The Recycle Bin no longer swallows what it cannot keep. Windows deletes for good, without a
  word, anything bigger than a drive's Recycle Bin (or everything when the bin is off there);
  Rustle now leaves such items alone and says so, and Windows asks before any other delete for
  good.
- "Never rest this app" takes back apps that already rest, the session record forgets processes
  that have exited, and game mode never leaves the PC on Rustle's own power plan (#16, by
  yuutosolonely).
- Sleeping agents now wake when their terminal gets input, including prompts sent by tools like
  Orca, which cost too little console work to be noticed before.

## 0.7.2 (2026-12-07)

With fixes and a feature from bminhnemhoi, Rustle's first outside contributor.

- **Honest memory numbers.** "Freed today" added up every trim, so the same memory trimmed again
  and again showed 29.5 GB on a 15 GB laptop. The Memory page now shows what idle apps are held
  back from right now, which can never be more than your RAM; history keeps each day's high, and
  a game session reports the lowest free RAM it had (#4).
- **Local AI hands its graphics memory to the game.** Game mode unloads the models Ollama keeps
  in VRAM for 5 minutes after use (1.7 GB back in 70 ms on a 6 GB laptop GPU). Nothing happens
  without Ollama; Settings can turn it off (#11).
- Game mode starts again the services that stopping another one took down with it (#9), and in
  game, Optimize RAM under the floor waits longer while passes give little back (#10).
- A dev server or watcher idling under an agent no longer keeps it awake forever (#8), and an
  MCP server is never closed as an idle language server (#7).
- Disk refuses files inside other accounts, not only their top folder (#6).

## 0.7.1 (2026-12-07)

- **The window costs far less CPU.** On this laptop the graphics driver ignored vsync, so while
  a bar glided the Memory page drew about 430 frames a second (362 ms of CPU per second, 381
  behind other windows). Rustle now draws at most 60 frames a second in front and 20 behind, and
  reads the process list every 10 s behind other windows and not at all minimized: 37.5 ms/s in
  front, 13 behind, 3 minimized.
- **One window only.** Clicking Open in the tray, or the Start menu entry, several times while
  the window started used to open one window per click. Now the first one comes to the front.
- **Minecraft counts as a game** when started from PrismLauncher, MultiMC, the official launcher
  and others (they run plain java.exe in a normal window): game mode, High priority, and Optimize
  RAM leaves it alone.
- The watcher writes status.json every 20 s while the window is closed (every tick while it is
  open), and no longer trims sleeping agents a second time. deletions.log rolls over at 4 MB.

## 0.7.0 (2026-12-06)

- **Tune this PC**: the first launch offers, ticked, the Recommended Debloat preset (a restore
  point first, every switch undoable) and the safe junk clean. Tab sleep is offered, not ticked.
  "Not now" keeps both in the sidebar.
- A new install fits the PC's RAM: 16 GB or less rests idle apps at the Deep level every day; the
  free-RAM floor is about 30% of RAM (2-8 GB).

## 0.6.1 (2026-12-06)

- New mark: a copper coin stamped with a leaf holding a sleeping moon. The tray icon turns patina
  green while apps rest and amber in game mode.

## 0.6.0 (2026-12-06)

- **Optimize RAM** trims only apps that are idle. Apps that are working are left alone, and apps
  that take their memory straight back are skipped for 30 minutes. The Memory page says how much
  came back. (Trimming everything freed 1.1 GB and 0.9 GB came back within 3 minutes.)
- **Debloat** switches off only startup apps and tasks it knows (browser and vendor updaters);
  others are marked Unknown and can be switched by hand. It never switches off what the PC needs
  (laptop fan and battery tools, mouse and keyboard apps, Vietnamese typing, sign-in, antivirus).
- Each Apply is measured before and after, can be undone on its own, and is followed by a check
  of network, sound and sign-in, again after the next restart.
- Switches that Windows turned back on are listed, with one button to switch them off again.
- Optimize RAM never trims virtual machines or Android emulators.

## 0.5.0 (2026-12-05)

- Installs itself on first run, appears in Windows' Installed apps, and says goodbye on uninstall,
  putting everything back.
- Resting apps are held under a memory cap so what they handed back stays handed back.
- Game mode boost: idle apps trimmed, background services paused, an all-cores power plan on AC
  power, everything back when the game closes.
- A sleeping AI agent wakes when you type in its terminal, not on its terminal's idle redraws.
- Disk: opens at once from the last scan; tick blocks to delete them.

## 0.4.0 (2026-12-05)

- Idle AI agents sleep instead of only resting.
- New pages: Disk, Clean, Startup and Debloat.

## 0.2.0 (2026-12-05)

- An always-on watcher in the tray, rest levels (Light, Balanced, Deep) and automatic game mode.

## 0.1.0 (2026-12-04)

- First release.
