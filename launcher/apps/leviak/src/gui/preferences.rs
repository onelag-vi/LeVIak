use std::io::Write;
use std::path::{Path, PathBuf};

use leviak_gui::Theme;
use serde::{Deserialize, Serialize};

use crate::install::{Channel, UpdateSource};
use crate::run::failure::{At, Failure};

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    notify_updates: bool,
    update_channel: Channel,
    theme: String,
    /// A code of `leviak_gui::lang::LANGUAGES`; empty follows the system's language.
    language: String,
    profile: Option<String>,
    /// The card Play last ran on, as `vendor:device` in hex.
    gpu: Option<String>,
    evidence_seen: u64,
    report_states: std::collections::BTreeMap<String, String>,
    /// Off until it has been tried: updates remove cargo's earlier builds of LeVIak's crates
    /// before building (`install.sh --clean-builds`). Set only by editing gui.json for now.
    clean_builds: bool,
    /// The card experiments run on, as `vendor:device` in hex; none means they take turns on every card.
    #[serde(default)]
    lab_gpu: Option<String>,
    /// The graphics card warning last dismissed: a different one shows again.
    card_dismissed: Option<String>,
    /// Where updates come from.
    update_source: UpdateSource,
    /// While the title is in front, the window is gone and an icon beside the clock stands for it: an open window
    /// holds some 400 MB of the card's memory.
    aside_while_playing: bool,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            notify_updates: true,
            update_channel: Channel::Stable,
            theme: String::new(),
            language: String::new(),
            profile: None,
            gpu: None,
            evidence_seen: 0,
            report_states: std::collections::BTreeMap::new(),
            clean_builds: false,
            card_dismissed: None,
            lab_gpu: None,
            update_source: UpdateSource::default(),
            aside_while_playing: true,
        }
    }
}

/// A theme's name in the file, and to the game, whose menus take the same colours.
pub fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::Red => "red",
        Theme::Neon => "neon",
        Theme::Cyan => "cyan",
        Theme::Brazil => "brazil",
    }
}

pub fn file() -> PathBuf {
    leviak_core::paths::config_home().join("gui.json")
}

/// The launcher's own choices, kept apart from config.toml: update notices and the theme.
pub struct Preferences {
    file: PathBuf,
    stored: Stored,
}

impl Preferences {
    pub fn load() -> Result<Self, Failure> {
        Self::load_from(file())
    }

    /// The defaults, saved to `file` on the first change.
    pub fn fresh(file: PathBuf) -> Self {
        Self {
            file,
            stored: Stored::default(),
        }
    }

    fn load_from(file: PathBuf) -> Result<Self, Failure> {
        let stored = read(&file)?;
        Ok(Self { file, stored })
    }

    pub fn profile(&self) -> Option<String> {
        self.stored.profile.clone()
    }

    pub fn set_profile(&mut self, profile: Option<String>) -> Result<(), Failure> {
        self.update(|stored| stored.profile = profile)
    }

    pub fn gpu(&self) -> Option<String> {
        self.stored.gpu.clone()
    }

    pub fn set_gpu(&mut self, gpu: String) -> Result<(), Failure> {
        self.update(|stored| stored.gpu = Some(gpu))
    }

    pub fn lab_gpu(&self) -> Option<String> {
        self.stored.lab_gpu.clone()
    }

    pub fn set_lab_gpu(&mut self, gpu: Option<String>) -> Result<(), Failure> {
        self.update(|stored| stored.lab_gpu = gpu)
    }

    pub fn evidence_seen(&self) -> u64 {
        self.stored.evidence_seen
    }

    pub fn set_evidence_seen(&mut self, seen: u64) -> Result<(), Failure> {
        self.update(|stored| stored.evidence_seen = stored.evidence_seen.max(seen))
    }

    pub fn report_states(&self) -> &std::collections::BTreeMap<String, String> {
        &self.stored.report_states
    }

    pub fn set_report_states(&mut self, states: std::collections::BTreeMap<String, String>) -> Result<(), Failure> {
        self.update(|stored| stored.report_states = states)
    }

    pub fn clean_builds(&self) -> bool {
        self.stored.clean_builds
    }

    pub fn card_dismissed(&self) -> Option<&str> {
        self.stored.card_dismissed.as_deref()
    }

    pub fn dismiss_card(&mut self, warning: &str) -> Result<(), Failure> {
        self.update(|stored| stored.card_dismissed = Some(warning.to_owned()))
    }

    pub fn notify_updates(&self) -> bool {
        self.stored.notify_updates
    }

    pub fn update_channel(&self) -> Channel {
        self.stored.update_channel
    }

    pub fn update_source(&self) -> &UpdateSource {
        &self.stored.update_source
    }

    pub fn set_update_source(&mut self, source: UpdateSource) -> Result<(), Failure> {
        self.update(|stored| stored.update_source = source)
    }

    pub fn set_update_channel(&mut self, channel: Channel) -> Result<(), Failure> {
        self.update(|stored| stored.update_channel = channel)
    }

    pub fn theme(&self) -> Theme {
        match self.stored.theme.as_str() {
            "neon" => Theme::Neon,
            "cyan" => Theme::Cyan,
            "brazil" => Theme::Brazil,
            // Also what the themes there were before are saved as.
            _ => Theme::Red,
        }
    }

    /// The language picked in the launcher, empty for the system's.
    pub fn language(&self) -> &str {
        &self.stored.language
    }

    pub fn set_language(&mut self, language: &str) -> Result<(), Failure> {
        self.update(|stored| stored.language = language.to_owned())
    }

    pub fn aside_while_playing(&self) -> bool {
        self.stored.aside_while_playing
    }

    pub fn set_aside_while_playing(&mut self, aside: bool) -> Result<(), Failure> {
        self.update(|stored| stored.aside_while_playing = aside)
    }

    pub fn set_notify_updates(&mut self, enabled: bool) -> Result<(), Failure> {
        self.update(|stored| stored.notify_updates = enabled)
    }

    pub fn set_theme(&mut self, theme: Theme) -> Result<(), Failure> {
        self.update(|stored| stored.theme = theme_name(theme).to_owned())
    }

    /// One change, made to what the file holds now rather than to what this window read before, so a change from
    /// another launcher window is kept. Windows take turns through a lock beside the file. This window takes the
    /// result only once it is written: a change that fails leaves nothing behind for a later save to write.
    fn update(&mut self, change: impl FnOnce(&mut Stored)) -> Result<(), Failure> {
        let folder = self.file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(folder).at(folder.display())?;
        let lock_file = self.file.with_extension("json.lock");
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_file)
            .at(lock_file.display())?;
        lock.lock().at(lock_file.display())?;
        let mut stored = read(&self.file)?;
        change(&mut stored);
        let mut temporary = tempfile::NamedTempFile::new_in(folder).at(folder.display())?;
        let text = serde_json::to_string_pretty(&stored).unwrap_or_default();
        writeln!(temporary, "{text}").at(self.file.display())?;
        leviak_core::persist(temporary, &self.file)
            .at(self.file.display())?;
        self.stored = stored;
        Ok(())
    }
}

/// What the file holds, or the defaults when there is no file yet.
fn read(file: &Path) -> Result<Stored, Failure> {
    match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str::<Stored>(&text).map_err(|error| Failure::Config(format!("{}: {error}", file.display()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
        Err(error) => Err(error).at(file.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_preferences_keep_their_choices_when_new_warnings_are_dismissed() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("gui.json");

        let mut preferences = Preferences::load_from(file.clone()).unwrap();
        assert_eq!(preferences.theme(), Theme::Red, "no file");
        preferences.set_notify_updates(false).unwrap();
        preferences.set_theme(Theme::Neon).unwrap();
        let reloaded = Preferences::load_from(file.clone()).unwrap();
        assert_eq!(reloaded.theme(), Theme::Neon);
        assert!(
            !reloaded.notify_updates(),
            "saving the theme keeps the notice choice"
        );

        std::fs::write(&file, r#"{"notify_updates": false, "theme": "gold"}"#).unwrap();
        let mut unknown = Preferences::load_from(file.clone()).unwrap();
        assert_eq!(unknown.theme(), Theme::Red, "unknown value");
        assert!(!unknown.notify_updates());
        assert_eq!(unknown.card_dismissed(), None);
        unknown.dismiss_card("PCIe").unwrap();
        unknown.dismiss_card("ReBAR").unwrap();
        let saved = Preferences::load_from(file).unwrap();
        assert_eq!(saved.card_dismissed(), Some("ReBAR"));
        assert!(!saved.notify_updates());
    }

    #[test]
    fn a_change_that_fails_to_save_is_not_saved_by_a_later_one() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("gui.json");
        let mut preferences = Preferences::load_from(file.clone()).unwrap();
        preferences.set_theme(Theme::Neon).unwrap();

        #[cfg(not(windows))]
        let allow = |mode| {
            let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
            std::fs::set_permissions(folder.path(), mode).unwrap();
        };
        #[cfg(not(windows))]
        allow(0o555);
        // On Windows, the file takes no new one in its place while it is held.
        #[cfg(windows)]
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::File::options().read(true).share_mode(1).open(&file).unwrap()
        };
        let refused = preferences.set_notify_updates(false);
        #[cfg(not(windows))]
        allow(0o755);
        #[cfg(windows)]
        drop(held);
        assert!(refused.is_err(), "the folder takes no new file");
        assert!(preferences.notify_updates(), "the window keeps what is saved");

        preferences.set_theme(Theme::Cyan).unwrap();
        let reloaded = Preferences::load_from(file).unwrap();
        assert_eq!(reloaded.theme(), Theme::Cyan);
        assert!(reloaded.notify_updates(), "the refused change stays unsaved");
    }

    #[test]
    fn two_windows_keep_each_others_changes() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("gui.json");
        let mut first = Preferences::load_from(file.clone()).unwrap();
        let mut second = Preferences::load_from(file.clone()).unwrap();

        first.set_notify_updates(false).unwrap();
        second.set_theme(Theme::Cyan).unwrap();

        let reloaded = Preferences::load_from(file).unwrap();
        assert!(!reloaded.notify_updates(), "the second window kept the first one's change");
        assert_eq!(reloaded.theme(), Theme::Cyan);
        assert!(!second.notify_updates(), "the second window took what the file held");
    }

    #[test]
    fn every_theme_is_kept_and_an_earlier_one_reads_as_the_first() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("gui.json");
        for theme in [Theme::Neon, Theme::Cyan, Theme::Brazil, Theme::Red] {
            Preferences::load_from(file.clone()).unwrap().set_theme(theme).unwrap();
            assert_eq!(Preferences::load_from(file.clone()).unwrap().theme(), theme);
        }
        for before in ["christmas", "light", "dark", "original"] {
            let text = format!(r#"{{"theme": "{before}", "snow": false, "christmas_splash": true, "christmas_year": 2026}}"#);
            std::fs::write(&file, text).unwrap();
            assert_eq!(Preferences::load_from(file.clone()).unwrap().theme(), Theme::Red, "{before}");
        }
    }
}
