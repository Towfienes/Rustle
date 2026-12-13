// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Which running process is a game, and when game mode should be on. Pure: names, paths
//! and times come in, decisions come out.
//!
//! Game mode starts only for the user's own list (`games`). Guessing started it for docks,
//! launchers and tools that fill the screen (seen on the author's PC: dock_64, prismlauncher),
//! so the old signs now only suggest a name for that list, and the user decides:
//! 1. its exe lives in a launcher library (Steam, Epic, Riot, Xbox, Roblox, GOG, EA, Ubisoft),
//! 2. it is Minecraft: a java process whose command line names Minecraft or its launcher
//!    (PrismLauncher and the others start plain java.exe); the list entry is "Minecraft",
//!    so other Java apps never count,
//! 3. it has filled the screen in front for a few ticks and is not a browser, player or tool.
//!
//! `not_games` holds what the user said is not a game: never suggested again.
use crate::config::any_matches;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum GameSource {
    Listed,
    Library,
    Fullscreen,
    Minecraft,
}

impl GameSource {
    /// Why Rustle suggests it, for the window.
    pub fn reason(self) -> &'static str {
        match self {
            GameSource::Listed => "in your Games list",
            GameSource::Library => "installed in a game library",
            GameSource::Fullscreen => "filled the screen",
            GameSource::Minecraft => "Minecraft through Java",
        }
    }
}

/// A name Rustle thinks belongs in the Games list, and why.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GameHint {
    pub name: String,
    pub reason: GameSource,
}

/// The list entry that stands for Minecraft (any launcher): java is too broad to list.
pub const MINECRAFT: &str = "Minecraft";

/// Folders launchers install games into (lowercase, backslashes).
const LIBRARY_DIRS: &[&str] = &[
    r"\steamapps\common\",
    r"\epic games\",
    r"\riot games\",
    r"\xboxgames\",
    r"\roblox\versions\",
    r"\gog galaxy\games\",
    r"\ea games\",
    r"\ubisoft game launcher\games\",
];

/// Launchers, crash reporters and anti-cheat services that live next to games.
const HELPERS: &[&str] = &[
    "steam",
    "steamwebhelper",
    "steamservice",
    "epicgameslauncher",
    "epicwebhelper",
    "riotclientservices",
    "riotclientux",
    "riotclientuxrender",
    "riotclientcrashhandler",
    "robloxplayerlauncher",
    "robloxcrashhandler",
    "unitycrashhandler64",
    "unitycrashhandler32",
    "crashreportclient",
    "easyanticheat",
    "easyanticheat_eos",
    "beservice",
    "vgc",
    "gamebar",
    "gamingservices",
    // Minecraft launchers: the game runs in java next to them
    "prismlauncher",
    "multimc",
    "polymc",
    "atlauncher",
    "gdlauncher",
];

/// Apps that often run fullscreen but are not games.
const FULLSCREEN_NOT_GAMES: &[&str] = &[
    "chrome",
    "msedge",
    "brave",
    "firefox",
    "opera",
    "vlc",
    "mpc-hc64",
    "mpc-be64",
    "potplayermini64",
    "wmplayer",
    "video.ui",
    "explorer",
    "applicationframehost",
    "powerpnt",
    "code",
    "zed",
    "cursor",
    "orca",
    "windowsterminal",
    "obs64",
    "rustle",
    "lockapp",
    "searchhost",
    "startmenuexperiencehost",
    "shellexperiencehost",
];

/// Ticks a fullscreen app must stay in front before it counts (5 s ticks: ~10 s).
pub const FULLSCREEN_TICKS: u32 = 2;

pub fn in_library(path: &str) -> bool {
    let p = path.to_ascii_lowercase().replace('/', "\\");
    LIBRARY_DIRS.iter().any(|d| p.contains(d))
}

/// Words in a java command line that mean Minecraft: the game's own `-Dminecraft.*`
/// settings, its classes and game folder, and the launchers that start it.
const MINECRAFT_MARKERS: &[&str] = &[
    "minecraft",
    "prismlauncher",
    "multimc",
    "polymc",
    "atlauncher",
    "gdlauncher",
    "lunarclient",
    "tlauncher",
    "sklauncher",
];

/// Only java's command line is read, and once per process.
pub fn is_java(name: &str) -> bool {
    matches!(name, "java" | "javaw")
}

pub fn is_minecraft(command_line: &str) -> bool {
    let c = command_line.to_ascii_lowercase();
    MINECRAFT_MARKERS.iter().any(|m| c.contains(m))
}

/// Is this process one of the user's games? `name` is the normalized process name
/// (lowercase, no ".exe"); `minecraft` is `is_minecraft` of its command line (false for
/// anything but java). "No" always wins.
pub fn is_listed(name: &str, minecraft: bool, games: &[String], not_games: &[String]) -> bool {
    if any_matches(not_games, name) || (minecraft && any_matches(not_games, "minecraft")) {
        return false;
    }
    any_matches(games, name) || (minecraft && any_matches(games, "minecraft"))
}

/// Should Rustle suggest adding it to the Games list? Never for listed or refused names,
/// launchers and their helpers, or apps that often fill the screen (browsers, players, tools).
/// Returns the list entry to suggest and why.
pub fn suggest(
    name: &str,
    path: Option<&str>,
    minecraft: bool,
    fullscreen_long_enough: bool,
    games: &[String],
    not_games: &[String],
) -> Option<GameHint> {
    let key = if minecraft { "minecraft" } else { name };
    if is_listed(name, minecraft, games, not_games)
        || any_matches(not_games, key)
        || any_matches(games, key)
        || HELPERS.contains(&name)
    {
        return None;
    }
    let reason = if minecraft {
        GameSource::Minecraft
    } else if path.is_some_and(in_library) {
        GameSource::Library
    } else if fullscreen_long_enough && !FULLSCREEN_NOT_GAMES.contains(&name) {
        GameSource::Fullscreen
    } else {
        return None;
    };
    Some(GameHint {
        name: if minecraft { MINECRAFT } else { name }.to_string(),
        reason,
    })
}

/// Keep the newest `max` hints, each name once, none the user has decided on since.
pub fn add_hint(
    hints: &mut Vec<GameHint>,
    hint: GameHint,
    games: &[String],
    not_games: &[String],
    max: usize,
) -> bool {
    prune_hints(hints, games, not_games);
    if hints
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case(&hint.name))
        || decided(&hint.name, games, not_games)
    {
        return false;
    }
    hints.push(hint);
    if hints.len() > max {
        hints.remove(0);
    }
    true
}

/// Drop hints the user has since added to Games or refused.
pub fn prune_hints(hints: &mut Vec<GameHint>, games: &[String], not_games: &[String]) {
    hints.retain(|h| !decided(&h.name, games, not_games));
}

fn decided(name: &str, games: &[String], not_games: &[String]) -> bool {
    let n = name.to_ascii_lowercase();
    any_matches(games, &n) || any_matches(not_games, &n)
}

/// Counts how long the same process has filled the screen in front.
#[derive(Default)]
pub struct FullscreenWatch {
    pid: Option<u32>,
    ticks: u32,
}

impl FullscreenWatch {
    /// Feed the fullscreen foreground pid of this tick; returns it once it has held long enough.
    pub fn update(&mut self, fullscreen_pid: Option<u32>) -> Option<u32> {
        match fullscreen_pid {
            Some(p) if self.pid == Some(p) => self.ticks += 1,
            Some(p) => {
                self.pid = Some(p);
                self.ticks = 1;
            }
            None => {
                self.pid = None;
                self.ticks = 0;
            }
        }
        self.pid.filter(|_| self.ticks >= FULLSCREEN_TICKS)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Mode {
    #[default]
    Everyday,
    Game,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    EnterGame,
    LeaveGame,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Manual {
    #[default]
    None,
    /// The user turned game mode on: it stays until they turn it off.
    Forced,
    /// The user turned game mode off while a game ran: stay off until no game is seen.
    Suppressed,
}

/// Game mode on as soon as a game shows up, off once every game has been gone for `grace`.
pub struct ModeCtl {
    pub mode: Mode,
    pub grace: u64,
    pub auto: bool,
    last_game: Option<u64>,
    manual: Manual,
}

impl ModeCtl {
    pub fn new(grace: u64, auto: bool) -> ModeCtl {
        ModeCtl {
            mode: Mode::Everyday,
            grace,
            auto,
            last_game: None,
            manual: Manual::None,
        }
    }

    pub fn update(&mut self, now: u64, game_present: bool) -> Option<Change> {
        if game_present {
            self.last_game = Some(now);
        } else if self.manual == Manual::Suppressed {
            self.manual = Manual::None;
        }
        match self.mode {
            Mode::Everyday if game_present && self.auto && self.manual == Manual::None => {
                self.mode = Mode::Game;
                Some(Change::EnterGame)
            }
            Mode::Game if self.manual != Manual::Forced => {
                let gone_for = self.last_game.map_or(u64::MAX, |t| now.saturating_sub(t));
                (gone_for >= self.grace).then(|| {
                    self.mode = Mode::Everyday;
                    Change::LeaveGame
                })
            }
            _ => None,
        }
    }

    /// The user picked a mode from the sidebar card or the tray.
    pub fn user_set(&mut self, mode: Mode, game_present: bool) -> Option<Change> {
        if mode == self.mode {
            return None;
        }
        self.mode = mode;
        match mode {
            Mode::Game => {
                self.manual = Manual::Forced;
                Some(Change::EnterGame)
            }
            Mode::Everyday => {
                self.manual = if game_present {
                    Manual::Suppressed
                } else {
                    Manual::None
                };
                Some(Change::LeaveGame)
            }
        }
    }
}

/// A local AI model held in memory, from `ollama ps`: its name and size as Ollama prints it.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedModel {
    pub name: String,
    /// "1.7 GB"
    pub size: String,
}

/// The models `ollama ps` lists. Ollama keeps a model in VRAM for 5 minutes after its last
/// use (measured: qwen3:1.7b held 1.7 GB of a 6 GB laptop GPU); a game started in that window
/// gets that much less. Cloud models hold nothing here and are left out.
pub fn parse_ollama_ps(out: &str) -> Vec<LoadedModel> {
    out.lines()
        .filter_map(|line| {
            let t: Vec<&str> = line.split_whitespace().collect();
            let name = *t.first()?;
            if name == "NAME" || name.ends_with(":cloud") || name.ends_with("-cloud") {
                return None;
            }
            // NAME ID SIZE UNIT PROCESSOR...; a size of "-" means nothing local
            let size = match (t.get(2), t.get(3)) {
                (Some(&"-"), _) | (None, _) => return None,
                (Some(n), Some(u)) if n.parse::<f64>().is_ok() => format!("{n} {u}"),
                (Some(n), _) => n.to_string(),
            };
            Some(LoadedModel {
                name: name.to_string(),
                size,
            })
        })
        .collect()
}

/// Every service that depends on `name`, directly or through another, given each service's
/// `DependOnService` list. `net stop /y` stops all of them with it, so game mode has to know
/// them to start them again. Names compare case-insensitively; dependents come out in the
/// order found, each once, never `name` itself.
pub fn dependents_of(name: &str, depends_on: &[(String, Vec<String>)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut queue = vec![name.to_ascii_lowercase()];
    while let Some(next) = queue.pop() {
        for (svc, deps) in depends_on {
            let svc_lc = svc.to_ascii_lowercase();
            if deps.iter().any(|d| d.eq_ignore_ascii_case(&next))
                && !svc.eq_ignore_ascii_case(name)
                && !out.iter().any(|o| o.eq_ignore_ascii_case(svc))
            {
                out.push(svc.clone());
                queue.push(svc_lc);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deps(list: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        list.iter()
            .map(|(s, d)| (s.to_string(), d.iter().map(|x| x.to_string()).collect()))
            .collect()
    }

    #[test]
    fn dependents_are_found_through_each_other() {
        // measured on a Windows 11 PC: FDResPub depends on fdPHost; WSearch has
        // WMPNetworkSvc and workfolderssvc
        let map = deps(&[
            ("FDResPub", &["RpcSs", "http", "fdPHost"]),
            ("WMPNetworkSvc", &["http", "WSearch"]),
            ("workfolderssvc", &["RpcSs", "wsearch"]),
            ("Fax", &["TapiSrv", "Spooler"]),
            ("PrinterHelper", &["fax"]),
            ("Audiosrv", &["AudioEndpointBuilder"]),
        ]);
        assert_eq!(dependents_of("fdPHost", &map), vec!["FDResPub"]);
        assert_eq!(
            dependents_of("WSearch", &map),
            vec!["WMPNetworkSvc", "workfolderssvc"]
        );
        assert_eq!(
            dependents_of("spooler", &map),
            vec!["Fax", "PrinterHelper"],
            "through Fax, any case"
        );
        assert!(dependents_of("SysMain", &map).is_empty());
    }

    #[test]
    fn a_dependency_loop_ends() {
        let map = deps(&[("A", &["B"]), ("B", &["A"]), ("C", &["A"])]);
        assert_eq!(dependents_of("A", &map), vec!["B", "C"]);
    }

    #[test]
    fn reads_loaded_models_from_ollama_ps() {
        // captured from Ollama 0.40.21 on Windows 11
        let out = "NAME          ID              SIZE      PROCESSOR    CONTEXT    RUNNER      UNTIL              \n\
                   qwen3:1.7b    8f68893c685c    1.7 GB    100% GPU     4096       llamacpp    9 minutes from now    \n\
                   llama3.1:8b   46e0c10c039e    6.2 GB    48%/52% CPU/GPU    8192    llamacpp    4 minutes from now\n";
        assert_eq!(
            parse_ollama_ps(out),
            vec![
                LoadedModel {
                    name: "qwen3:1.7b".into(),
                    size: "1.7 GB".into()
                },
                LoadedModel {
                    name: "llama3.1:8b".into(),
                    size: "6.2 GB".into()
                },
            ]
        );
    }

    #[test]
    fn nothing_loaded_or_cloud_only_is_empty() {
        let empty = "NAME    ID    SIZE    PROCESSOR    CONTEXT    RUNNER    UNTIL \n";
        assert!(parse_ollama_ps(empty).is_empty());
        assert!(parse_ollama_ps("").is_empty());
        let cloud = "NAME ID SIZE PROCESSOR UNTIL\ngemma4:31b-cloud ef09f235533c - - -\n";
        assert!(parse_ollama_ps(cloud).is_empty());
    }

    fn none() -> Vec<String> {
        vec![]
    }

    #[test]
    fn minecraft_from_any_launcher_is_a_game_but_other_java_is_not() {
        // PrismLauncher on this PC: plain javaw.exe, Minecraft's settings on the command line
        let prism = r#"C:\Program Files\Java\bin\javaw.exe -Xmx4G -Duser.language=en -Dminecraft.api.auth.host=https://nope.invalid -Djava.library.path=C:\Users\me\AppData\Roaming\PrismLauncher\instances\x\natives org.prismlauncher.EntryPoint"#;
        let official = r#""C:\Program Files\Minecraft\runtime\java-runtime-gamma\bin\javaw.exe" -cp C:\Users\me\AppData\Roaming\.minecraft\libraries net.minecraft.client.main.Main --gameDir C:\Users\me\AppData\Roaming\.minecraft"#;
        let ide = r#""C:\Program Files\JetBrains\jbr\bin\java.exe" -jar idea.jar"#;
        assert!(is_minecraft(prism) && is_minecraft(official));
        assert!(!is_minecraft(ide));
        assert!(is_java("javaw") && is_java("java") && !is_java("javascript"));
        // "Minecraft" in the list means Minecraft only: an IDE on java stays out
        let list = vec![MINECRAFT.to_string()];
        assert!(is_listed("javaw", true, &list, &none()));
        assert!(!is_listed("java", false, &list, &none()));
        assert!(
            !is_listed("javaw", true, &list, &["Minecraft".into()]),
            "the user's no still wins"
        );
        assert_eq!(
            suggest("javaw", None, true, false, &none(), &none()),
            Some(GameHint {
                name: MINECRAFT.into(),
                reason: GameSource::Minecraft
            })
        );
        assert_eq!(suggest("javaw", None, true, false, &list, &none()), None);
        assert_eq!(suggest("java", None, false, false, &none(), &none()), None);
    }

    #[test]
    fn only_the_list_starts_game_mode() {
        // seen on the author's PC: a dock and a launcher filled the screen and started it
        let steam = r"D:\SteamLibrary\steamapps\common\Hades\Hades.exe";
        assert!(!is_listed("hades", false, &none(), &none()));
        assert!(!is_listed("dock_64", false, &none(), &none()));
        let games = vec!["Hades".to_string(), "Roblox*".to_string()];
        assert!(is_listed("hades", false, &games, &none()));
        assert!(is_listed("robloxplayerbeta", false, &games, &none()));
        assert!(!is_listed("hades", false, &games, &["hades".into()]));
        assert_eq!(
            suggest("hades", Some(steam), false, true, &games, &none()),
            None
        );
    }

    #[test]
    fn library_and_fullscreen_apps_are_suggested_but_launchers_are_not() {
        let steam = r"D:\SteamLibrary\steamapps\common\Hades\Hades.exe";
        assert_eq!(
            suggest("hades", Some(steam), false, false, &none(), &none()).map(|h| h.reason),
            Some(GameSource::Library)
        );
        let launcher = r"C:\Program Files (x86)\Steam\steam.exe";
        assert_eq!(
            suggest("steam", Some(launcher), false, true, &none(), &none()),
            None
        );
        let helper = r"C:\Riot Games\Riot Client\RiotClientServices.exe";
        assert_eq!(
            suggest(
                "riotclientservices",
                Some(helper),
                false,
                false,
                &none(),
                &none()
            ),
            None
        );
        assert!(in_library("C:/Program Files/Epic Games/Fortnite/x.exe"));
        assert_eq!(
            suggest("indiegame", None, false, true, &none(), &none()).map(|h| h.reason),
            Some(GameSource::Fullscreen)
        );
        assert_eq!(suggest("chrome", None, false, true, &none(), &none()), None);
        assert_eq!(
            suggest("indiegame", None, false, false, &none(), &none()),
            None
        );
        assert_eq!(
            suggest("dock_64", None, false, true, &none(), &["dock_64".into()]),
            None,
            "not a game: never asked again"
        );
    }

    #[test]
    fn hints_stay_few_and_leave_once_decided() {
        let hint = |n: &str| GameHint {
            name: n.into(),
            reason: GameSource::Fullscreen,
        };
        let mut hints = Vec::new();
        assert!(add_hint(&mut hints, hint("a"), &none(), &none(), 2));
        assert!(
            !add_hint(&mut hints, hint("A"), &none(), &none(), 2),
            "once"
        );
        assert!(add_hint(&mut hints, hint("b"), &none(), &none(), 2));
        assert!(add_hint(&mut hints, hint("c"), &none(), &none(), 2));
        assert_eq!(hints, vec![hint("b"), hint("c")], "the newest stay");
        assert!(!add_hint(&mut hints, hint("d"), &none(), &["d".into()], 2));
        prune_hints(&mut hints, &["b".into()], &none());
        assert_eq!(hints, vec![hint("c")]);
        let mut mc = vec![GameHint {
            name: MINECRAFT.into(),
            reason: GameSource::Minecraft,
        }];
        prune_hints(&mut mc, &["Minecraft".into()], &none());
        assert!(mc.is_empty(), "list names match in any case");
    }

    #[test]
    fn fullscreen_needs_a_while_in_front() {
        let mut w = FullscreenWatch::default();
        assert_eq!(w.update(Some(7)), None);
        assert_eq!(w.update(Some(7)), Some(7));
        assert_eq!(w.update(Some(8)), None);
        assert_eq!(w.update(None), None);
    }

    #[test]
    fn game_mode_follows_the_game_with_a_grace_period() {
        let mut m = ModeCtl::new(120, true);
        assert_eq!(m.update(0, false), None);
        assert_eq!(m.update(5, true), Some(Change::EnterGame));
        assert_eq!(m.update(10, true), None);
        // game crashes and comes back inside the grace period: no flapping
        assert_eq!(m.update(60, false), None);
        assert_eq!(m.update(70, true), None);
        assert_eq!(m.update(185, false), None);
        assert_eq!(m.update(190, false), Some(Change::LeaveGame));
        assert_eq!(m.mode, Mode::Everyday);
    }

    #[test]
    fn auto_off_never_enters_by_itself() {
        let mut m = ModeCtl::new(120, false);
        assert_eq!(m.update(0, true), None);
        assert_eq!(m.mode, Mode::Everyday);
    }

    #[test]
    fn user_choices_are_respected() {
        let mut m = ModeCtl::new(120, true);
        // forced on with no game: stays on past the grace period
        assert_eq!(m.user_set(Mode::Game, false), Some(Change::EnterGame));
        assert_eq!(m.update(500, false), None);
        assert_eq!(m.user_set(Mode::Everyday, false), Some(Change::LeaveGame));

        // turned off while a game runs: stays off until that game is gone
        assert_eq!(m.update(600, true), Some(Change::EnterGame));
        assert_eq!(m.user_set(Mode::Everyday, true), Some(Change::LeaveGame));
        assert_eq!(m.update(605, true), None);
        assert_eq!(m.update(610, false), None);
        assert_eq!(m.update(615, true), Some(Change::EnterGame));
    }
}
