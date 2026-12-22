//! Profils de jeux et détection des jeux installés.
use crate::store::{Config, Power};
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Priority { Normal, #[default] AboveNormal, High }
impl Priority {
    pub const ALL: [Priority; 3] = [Priority::Normal, Priority::AboveNormal, Priority::High];
    pub fn label(self) -> &'static str { match self { Priority::Normal => "Normale", Priority::AboveNormal => "Supérieure à la normale", Priority::High => "Haute" } }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Cores { #[default] All, Physical, Performance, VCache }
impl Cores {
    pub const ALL: [Cores; 4] = [Cores::All, Cores::Physical, Cores::Performance, Cores::VCache];
    pub fn label(self) -> &'static str {
        match self { Cores::All => "Tous les cœurs (conseillé)", Cores::Physical => "Un thread par cœur", Cores::Performance => "Cœurs performants", Cores::VCache => "Cœurs avec 3D V-Cache" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Noms d'exécutables ; `*` accepté.
    pub exes: Vec<String>,
    /// Pour un programme partagé (Java) : texte exigé dans le titre de la fenêtre (choix séparés par `|`).
    pub hint: String,
    pub steam: Option<u32>,
    /// Anti-cheat présent : RizBoost ne touche jamais au processus du jeu.
    pub protected: bool,
    pub anticheat: String,
    pub priority: Priority,
    pub cores: Cores,
    pub power: Option<Power>,
    pub timer: bool,
    pub eco: bool,
    pub high_gpu: bool,
    pub fso_off: bool,
    pub linux: String,
    pub tips: Vec<String>,
}
impl Default for Profile {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), exes: vec![], hint: String::new(), steam: None, protected: false, anticheat: String::new(), priority: Priority::AboveNormal, cores: Cores::All,
            power: None, timer: true, eco: true, high_gpu: true, fso_off: false, linux: String::new(), tips: vec![] }
    }
}
impl Profile {
    /// Le processus est bien ce jeu, et pas un autre programme du même nom.
    pub fn is_running(&self, pid: u32, exe: &str) -> bool { self.matches(exe) && (self.hint.is_empty() || crate::sys::has_hint(pid, &self.hint.to_lowercase())) }
    pub fn matches(&self, exe: &str) -> bool { self.exes.iter().any(|p| glob(p, exe)) }
}

/// `hint` est en minuscules, avec des choix séparés par `|`.
pub fn hinted(text: &str, hint: &str) -> bool { let t = text.to_lowercase(); hint.split('|').any(|h| t.contains(h)) }

fn glob(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.to_lowercase(), text.to_lowercase());
    match p.split_once('*') { Some((a, b)) => t.len() >= a.len() + b.len() && t.starts_with(a) && t.ends_with(b), None => p == t }
}

pub fn builtin() -> &'static [Profile] {
    #[derive(Deserialize)] struct File { game: Vec<Profile> }
    static P: std::sync::OnceLock<Vec<Profile>> = std::sync::OnceLock::new();
    P.get_or_init(|| toml::from_str::<File>(include_str!("../profiles/games.toml")).expect("profils intégrés valides").game)
}

/// Profils intégrés, remplacés ou complétés par ceux de l'utilisateur.
pub fn all(cfg: &Config) -> Vec<Profile> {
    let mut v: Vec<Profile> = builtin().iter().map(|p| cfg.profiles.get(&p.id).unwrap_or(p).clone()).collect();
    v.extend(cfg.profiles.values().filter(|p| builtin().iter().all(|b| b.id != p.id)).cloned());
    v.sort_by_key(|p| p.name.to_lowercase());
    v
}

/// Cherche un anti-cheat dans le dossier du jeu, même si le profil n'en signale pas.
pub fn anticheat_near(exe: &Path) -> Option<&'static str> {
    const MARKS: [(&str, &str); 8] = [("easyanticheat", "Easy Anti-Cheat"), ("easyanticheat_eos", "Easy Anti-Cheat"), ("start_protected_game.exe", "Easy Anti-Cheat"),
        ("battleye", "BattlEye"), ("gameguard", "GameGuard"), ("equ8", "EQU8"), ("anticheatexpert", "Anti-Cheat Expert"), ("eaanticheat.gameservicelauncher.exe", "EA Javelin")];
    // On remonte jusqu'à la racine du jeu, sans en sortir.
    for dir in exe.ancestors().skip(1).take(5) {
        let base = dir.file_name()?.to_string_lossy().to_lowercase();
        // Dossiers partagés : un « BattlEye » dans AppData\Local vient d'un autre jeu.
        if matches!(base.as_str(), "common" | "program files" | "program files (x86)" | "programs" | "steamapps" | "epic games" | "games" | "jeux" | "windows" | "system32"
            | "temp" | "tmp" | "local" | "roaming" | "locallow" | "appdata" | "desktop" | "downloads" | "documents" | "users" | "home") { return None; }
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if let Some(m) = MARKS.iter().find(|m| m.0 == n) { return Some(m.1); }
        }
    }
    None
}

pub struct Installed {
    pub name: String, pub steam: Option<u32>, pub dir: PathBuf,
    /// Laissé sur un disque par une ancienne installation du lanceur Epic.
    pub orphan: bool,
}

/// Jeux Epic encore présents sous un dossier : Epic laisse un `.egstore` dans chacun.
#[cfg(any(windows, test))]
fn epic_left(root: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        if !e.file_type().is_ok_and(|t| t.is_dir()) || e.file_name().to_string_lossy().starts_with(['$', '.']) { continue; }
        let p = e.path();
        if p.join(".egstore").is_dir() { out.push(p); } else if depth > 0 { epic_left(&p, depth - 1, out); }
    }
}
/// Nom d'un jeu d'après son dossier, avec les espaces du profil connu s'il y en a un.
#[cfg(any(windows, test))]
fn folder_name(dir: &Path) -> String {
    let n = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let key = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    builtin().iter().find(|p| key(&p.name) == key(&n)).map_or(n, |p| p.name.clone())
}

/// Valeur d'une clé dans un fichier texte Valve (`"clé"  "valeur"`).
fn vdf<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |l| {
        let mut p = l.trim().split('"').skip(1).step_by(2);
        (p.next()? == key).then(|| p.next().map(|v| v.replace("\\\\", "\\"))).flatten()
    })
}

/// Bibliothèques Steam de tous les disques.
pub fn steam_libraries() -> Vec<PathBuf> {
    let Some(steam) = crate::sys::steam_dir() else { return vec![] };
    let mut libs: Vec<PathBuf> = fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).map(|t| vdf(&t, "path").map(PathBuf::from).collect()).unwrap_or_default();
    if libs.is_empty() { libs.push(steam); }
    libs
}

pub fn installed() -> Vec<Installed> {
    let mut out = vec![];
    for lib in steam_libraries() {
        for e in fs::read_dir(lib.join("steamapps")).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !n.starts_with("appmanifest_") { continue; }
            let Ok(t) = fs::read_to_string(e.path()) else { continue };
            let one = |k| vdf(&t, k).next();
            let (Some(id), Some(name), Some(dir)) = (one("appid").and_then(|s| s.parse().ok()), one("name"), one("installdir")) else { continue };
            // Redistribuables, SteamVR, Proton et environnements ne sont pas des jeux.
            if id == 228980 || id == 250820 || name.starts_with("Proton ") || name.starts_with("Steam Linux Runtime") { continue; }
            out.push(Installed { name: name.trim().into(), steam: Some(id), dir: lib.join("steamapps/common").join(dir), orphan: false });
        }
    }
    #[cfg(windows)]
    if let Some(pd) = std::env::var_os("ProgramData") {
        for e in fs::read_dir(PathBuf::from(pd).join("Epic/EpicGamesLauncher/Data/Manifests")).into_iter().flatten().flatten() {
            let Some(j) = fs::read_to_string(e.path()).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { continue };
            if let (Some(n), Some(d)) = (j["DisplayName"].as_str(), j["InstallLocation"].as_str()) { out.push(Installed { name: n.into(), steam: None, dir: d.into(), orphan: false }); }
        }
        // Lanceur désinstallé ou Windows réinstallé : les jeux restent, plus personne ne les liste.
        let mut left = vec![];
        for d in crate::sys::drives().iter().filter(|d| !d.removable()) { epic_left(&d.root, 1, &mut left); }
        if let Some(pf) = std::env::var_os("ProgramFiles") { epic_left(&PathBuf::from(pf).join("Epic Games"), 0, &mut left); }
        let low = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
        left.retain(|p| !out.iter().any(|g| low(&g.dir) == low(p)));
        out.extend(left.into_iter().map(|dir| Installed { name: folder_name(&dir), steam: None, dir, orphan: true }));
    }
    out.sort_by_key(|g| g.name.to_lowercase());
    out
}

/// Exécutable principal probable : le plus gros .exe qui n'est pas un outil.
pub fn main_exe(dir: &Path) -> Option<PathBuf> {
    fn walk(d: &Path, depth: u8, best: &mut Option<(u64, PathBuf)>) {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(t) = e.file_type() else { continue };
            let n = e.file_name().to_string_lossy().to_lowercase();
            if t.is_dir() && depth < 5 { walk(&e.path(), depth + 1, best); }
            else if t.is_file() && n.ends_with(".exe") && !["unins", "setup", "redist", "crash", "launcher", "anticheat", "beservice", "dxweb", "report"].iter().any(|b| n.contains(b)) {
                let size = e.metadata().map_or(0, |m| m.len());
                if best.as_ref().is_none_or(|b| size > b.0) { *best = Some((size, e.path())); }
            }
        }
    }
    let mut best = None;
    walk(dir, 0, &mut best);
    best.map(|b| b.1)
}

pub fn slug(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    format!("perso-{}", s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn retrouve_les_jeux_epic() {
        let d = std::env::temp_dir().join(format!("rizboost-epic-{}", std::process::id()));
        fs::create_dir_all(d.join("EPIC GAME/rocketleague/.egstore")).unwrap();
        fs::create_dir_all(d.join("Photos/vacances")).unwrap();
        let mut v = vec![];
        epic_left(&d, 1, &mut v);
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(v, [d.join("EPIC GAME").join("rocketleague")]);
        assert_eq!(folder_name(&v[0]), "Rocket League");
    }
    #[test] fn profils_integres_valides() {
        let mut ids = std::collections::HashSet::new();
        for p in builtin() {
            assert!(!p.id.is_empty() && !p.name.is_empty() && !p.exes.is_empty(), "{p:?}");
            assert!(ids.insert(&p.id), "id en double : {}", p.id);
            assert_eq!(p.protected, !p.anticheat.is_empty(), "{} : anti-cheat et protection doivent aller ensemble", p.id);
        }
        assert!(ids.len() >= 30);
    }
    #[test] fn glob_simple() {
        assert!(glob("FiveM_*GTAProcess.exe", "FiveM_b3095_GTAProcess.exe"));
        assert!(glob("cs2.exe", "CS2.EXE"));
        assert!(!glob("cs2.exe", "cs2.exe.bak"));
        assert!(!glob("ab*bc", "abc"));
    }
    #[test] fn minecraft_mais_pas_tout_java() {
        let m = builtin().iter().find(|p| p.id == "minecraft").unwrap().hint.to_lowercase();
        assert!(hinted("Minecraft 1.21.8", &m) && hinted("Lunar Client 26.3 (v2.23.43-2651)", &m));
        assert!(!hinted("Apache NetBeans", &m) && !hinted("", &m));
    }
    #[test] fn lit_vdf() {
        let t = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Jeux\\\\Steam\"\n\t}\n}";
        assert_eq!(vdf(t, "path").collect::<Vec<_>>(), ["D:\\Jeux\\Steam"]);
    }
    #[test] fn detecte_anticheat() {
        let d = std::env::temp_dir().join(format!("rizboost-ac-{}", std::process::id()));
        let bin = d.join("Jeu/Binaries/Win64");
        fs::create_dir_all(&bin).unwrap();
        assert_eq!(anticheat_near(&bin.join("jeu.exe")), None);
        fs::create_dir_all(d.join("Jeu/EasyAntiCheat")).unwrap();
        assert_eq!(anticheat_near(&bin.join("jeu.exe")), Some("Easy Anti-Cheat"));
        // L'anti-cheat d'un autre jeu, dans un dossier partagé, ne compte pas.
        fs::create_dir_all(d.join("Local/BattlEye")).unwrap();
        fs::create_dir_all(d.join("Local/AutreJeu")).unwrap();
        assert_eq!(anticheat_near(&d.join("Local/AutreJeu/jeu.exe")), None);
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn profil_utilisateur_remplace() {
        let mut c = Config::default();
        let mut p = builtin()[0].clone(); p.name = "Modifié".into();
        c.profiles.insert(p.id.clone(), p);
        assert_eq!(all(&c).len(), builtin().len());
        assert!(all(&c).iter().any(|p| p.name == "Modifié"));
    }
}
