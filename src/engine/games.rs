// SPDX-License-Identifier: MIT
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Which running process is a game, and when game mode should be on. Pure: names, paths
//! and times come in, decisions come out.
//!
//! A game is found these ways, cheapest first:
//! 1. the user's lists (`games` says yes, `not_games` says no, and "no" always wins),
//! 2. its exe lives in a launcher library (Steam, Epic, Riot, Xbox, Roblox, GOG, EA, Ubisoft),
//!    or it is Minecraft: a java process whose command line names Minecraft or its launcher
//!    (PrismLauncher and the others start plain java.exe, and play in a normal window),
//! 3. it has filled the screen in front for a few ticks and is not a browser, player or tool.
use crate::config::any_matches;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum GameSource {
    Listed,
    Library,
    Fullscreen,
}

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

/// `name` is the normalized process name (lowercase, no ".exe"); `minecraft` is
/// `is_minecraft` of its command line (false for anything but java).
pub fn classify(
    name: &str,
    path: Option<&str>,
    minecraft: bool,
    fullscreen_long_enough: bool,
    games: &[String],
    not_games: &[String],
) -> Option<GameSource> {
    if any_matches(not_games, name) {
        return None;
    }
    if any_matches(games, name) {
        return Some(GameSource::Listed);
    }
    if HELPERS.contains(&name) {
        return None;
    }
    if path.is_some_and(in_library) || minecraft {
        return Some(GameSource::Library);
    }
    if fullscreen_long_enough && !FULLSCREEN_NOT_GAMES.contains(&name) {
        return Some(GameSource::Fullscreen);
    }
    None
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
        assert_eq!(
            classify("javaw", None, true, false, &none(), &none()),
            Some(GameSource::Library)
        );
        assert_eq!(classify("java", None, false, false, &none(), &none()), None);
        assert_eq!(
            classify("javaw", None, true, false, &none(), &["javaw".into()]),
            None,
            "the user's no still wins"
        );
    }

    #[test]
    fn library_paths_are_games_and_launchers_are_not() {
        let steam = r"D:\SteamLibrary\steamapps\common\Hades\Hades.exe";
        assert_eq!(
            classify("hades", Some(steam), false, false, &none(), &none()),
            Some(GameSource::Library)
        );
        let launcher = r"C:\Program Files (x86)\Steam\steam.exe";
        assert_eq!(
            classify("steam", Some(launcher), false, false, &none(), &none()),
            None
        );
        let helper = r"C:\Riot Games\Riot Client\RiotClientServices.exe";
        assert_eq!(
            classify(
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
    }

    #[test]
    fn user_lists_win_and_no_beats_yes() {
        let games = vec!["javaw".to_string()];
        assert_eq!(
            classify("javaw", None, false, false, &games, &none()),
            Some(GameSource::Listed)
        );
        assert_eq!(classify("javaw", None, false, false, &games, &games), None);
        let steam = r"E:\steamapps\common\Tool\tool.exe";
        assert_eq!(
            classify("tool", Some(steam), false, true, &none(), &["tool".into()]),
            None
        );
    }

    #[test]
    fn fullscreen_counts_only_for_non_browsers_after_a_while() {
        assert_eq!(
            classify("indiegame", None, false, true, &none(), &none()),
            Some(GameSource::Fullscreen)
        );
        assert_eq!(
            classify("chrome", None, false, true, &none(), &none()),
            None
        );
        assert_eq!(
            classify("indiegame", None, false, false, &none(), &none()),
            None
        );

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
