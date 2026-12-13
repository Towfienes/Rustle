// SPDX-License-Identifier: LicenseRef-Rustle
// Copyright (C) 2026 Lamng Ngo. Part of Rustle: https://github.com/Towfienes/Rustle
//! Store apps Windows ships that most people never open. Removed for the current user with
//! Remove-AppxPackage; each one comes back from the Microsoft Store.

#[derive(Clone, Debug)]
pub struct BloatApp {
    pub display: &'static str,
    pub package: String,
    pub bytes: u64,
    /// Ticked by the Recommended preset. Useful little apps (Calculator, Clock...) never are.
    pub junk: bool,
}

/// Package name -> (what people call it, plain junk?). Only these are ever offered.
const KNOWN: &[(&str, &str, bool)] = &[
    ("Microsoft.BingNews", "News", true),
    ("Microsoft.BingWeather", "Weather", true),
    ("Microsoft.BingSearch", "Bing Search", true),
    ("Microsoft.MicrosoftSolitaireCollection", "Solitaire", true),
    ("Clipchamp.Clipchamp", "Clipchamp", true),
    ("Microsoft.GetHelp", "Get Help", true),
    ("Microsoft.Getstarted", "Tips", true),
    ("Microsoft.WindowsFeedbackHub", "Feedback Hub", true),
    ("Microsoft.MicrosoftOfficeHub", "Microsoft 365 hub", true),
    ("Microsoft.ZuneVideo", "Movies & TV", true),
    ("Microsoft.WindowsMaps", "Maps", true),
    ("Microsoft.549981C3F5F10", "Cortana", true),
    ("Microsoft.PowerAutomateDesktop", "Power Automate", true),
    (
        "Microsoft.MixedReality.Portal",
        "Mixed Reality Portal",
        true,
    ),
    ("Microsoft.SkypeApp", "Skype", true),
    ("Microsoft.People", "People", true),
    ("Microsoft.Microsoft3DViewer", "3D Viewer", true),
    ("Microsoft.Todos", "To Do", false),
    ("Microsoft.WindowsAlarms", "Clock", false),
    ("Microsoft.WindowsSoundRecorder", "Sound Recorder", false),
    ("Microsoft.MicrosoftStickyNotes", "Sticky Notes", false),
    ("Microsoft.WindowsCalculator", "Calculator", false),
    ("Microsoft.YourPhone", "Phone Link", false),
    ("Microsoft.ZuneMusic", "Media Player", false),
];

/// What we call a package, and whether Recommended ticks it. None: not ours to offer.
pub fn classify(name: &str) -> Option<(&'static str, bool)> {
    KNOWN
        .iter()
        .find(|k| k.0.eq_ignore_ascii_case(name))
        .map(|k| (k.1, k.2))
}

fn folder_bytes(path: &str) -> u64 {
    let mut total = 0;
    let mut stack = vec![std::path::PathBuf::from(path)];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                stack.push(e.path());
            } else {
                total += m.len();
            }
        }
    }
    total
}

/// Installed packages we know, measured. Slow-ish (PowerShell): run off the UI thread.
pub fn list() -> Vec<BloatApp> {
    let script = "Get-AppxPackage | Where-Object { -not $_.NonRemovable } | \
                  ForEach-Object { $_.Name + '|' + $_.PackageFullName + '|' + $_.InstallLocation }";
    let Some(out) = super::system::powershell(script) else {
        return vec![];
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut v: Vec<BloatApp> = text
        .lines()
        .filter_map(|l| {
            let mut parts = l.trim().splitn(3, '|');
            let (name, full, dir) = (parts.next()?, parts.next()?, parts.next().unwrap_or(""));
            let (display, junk) = classify(name)?;
            Some(BloatApp {
                display,
                package: full.to_string(),
                bytes: folder_bytes(dir),
                junk,
            })
        })
        .collect();
    v.sort_by(|a, b| b.junk.cmp(&a.junk).then(a.display.cmp(b.display)));
    v.dedup_by(|a, b| a.display == b.display);
    v
}

/// Remove one package for the current user. The full name comes from `list`, never typed.
pub fn remove(package: &str) -> bool {
    // full package names are letters, digits, dots, underscores and dashes only
    if package.is_empty()
        || !package
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~'))
    {
        return false;
    }
    super::system::powershell(&format!("Remove-AppxPackage -Package '{package}'"))
        .is_some_and(|o| o.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_packages_and_handy_ones_unticked() {
        assert_eq!(classify("Microsoft.BingNews"), Some(("News", true)));
        assert_eq!(
            classify("microsoft.windowscalculator"),
            Some(("Calculator", false))
        );
        assert_eq!(
            classify("Microsoft.WindowsStore"),
            None,
            "the Store is never offered"
        );
        assert_eq!(classify("Microsoft.Windows.Photos"), None);
    }

    #[test]
    fn refuses_odd_package_names() {
        assert!(!remove("x'; Remove-Item C:\\ -Recurse; '"));
        assert!(!remove(""));
    }
}
