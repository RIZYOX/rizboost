//! Chemins, configuration et sauvegarde des valeurs d'origine.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, fs, io, path::{Path, PathBuf}};

use crate::games::Profile;

/// Dossier propre à l'utilisateur (config, sauvegarde des réglages utilisateur).
pub fn user_dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("RizBoost")
}

/// Dossier machine, écrit seulement par le processus élevé.
pub fn machine_dir() -> PathBuf {
    #[cfg(windows)]
    return std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| "C:\\ProgramData".into()).join("RizBoost");
    #[cfg(not(windows))]
    return PathBuf::from("/var/lib/rizboost");
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(text) = fs::read_to_string(path) else { return T::default() };
    match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            // Fichier abîmé : on le garde de côté plutôt que de l'écraser.
            let _ = fs::rename(path, path.with_extension("corrompu.json"));
            T::default()
        }
    }
}

/// Écriture atomique : une coupure ne peut pas laisser un fichier à moitié écrit.
pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() { fs::create_dir_all(dir)?; }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, path)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Power { #[default] Auto, High, Balanced, Keep }

impl Power {
    pub const ALL: [Power; 4] = [Power::Auto, Power::High, Power::Balanced, Power::Keep];
    pub fn label(self) -> &'static str {
        match self {
            Power::Auto => "Automatique (selon le processeur)",
            Power::High => "Performances élevées",
            Power::Balanced => "Équilibré",
            Power::Keep => "Ne pas changer",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub auto_session: bool,
    pub power: Power,
    pub timer: bool,
    pub eco_background: bool,
    pub eco_list: Vec<String>,
    /// Mode maximum : tout l'arrière-plan passe en éco, pas seulement la liste.
    pub eco_all: bool,
    /// Programmes jamais ralentis, en plus de ceux que l'app connaît.
    pub eco_keep: Vec<String>,
    pub auto_update: bool,
    /// Profils créés ou modifiés par l'utilisateur ; ils remplacent ceux fournis (même id).
    pub profiles: BTreeMap<String, Profile>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_session: true,
            power: Power::Auto,
            timer: true,
            eco_background: true,
            eco_list: ["chrome.exe", "brave.exe", "msedge.exe", "firefox.exe", "opera.exe", "msedgewebview2.exe",
                "steamwebhelper.exe", "EpicGamesLauncher.exe", "EpicWebHelper.exe", "GalaxyClient Helper.exe",
                "OneDrive.exe", "Dropbox.exe", "GoogleDriveFS.exe", "ms-teams.exe", "PhoneExperienceHost.exe",
                "SearchIndexer.exe", "Widgets.exe"].map(String::from).to_vec(),
            eco_all: true,
            eco_keep: vec![],
            auto_update: true,
            profiles: BTreeMap::new(),
        }
    }
}

impl Config {
    fn path() -> PathBuf { user_dir().join("config.json") }
    pub fn load() -> Self { load(&Self::path()) }
    pub fn save(&self) -> io::Result<()> { save(&Self::path(), self) }
}

/// Valeur d'origine d'un réglage. `original: None` = la valeur n'existait pas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub path: String,
    pub name: String,
    pub original: Option<(u32, Vec<u8>)>,
}

/// Sauvegarde : identifiant du réglage -> valeurs d'origine.
#[derive(Default, Serialize, Deserialize)]
pub struct Backup(pub BTreeMap<String, Vec<Saved>>);

impl Backup {
    fn path(machine: bool) -> PathBuf {
        if machine { machine_dir().join("backup.json") } else { user_dir().join("backup.json") }
    }
    pub fn load(machine: bool) -> Self { load(&Self::path(machine)) }
    pub fn save(&self, machine: bool) -> io::Result<()> { save(&Self::path(machine), self) }
}
