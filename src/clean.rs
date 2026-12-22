//! Nettoyage, catégorie par catégorie, sur tous les disques. Rien n'est supprimé sans clic,
//! et chaque catégorie montre d'où viennent ses fichiers.
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, time::{Duration, SystemTime}};

#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Kind { Files, /** dossiers de Windows : demande les droits administrateur */ Machine, /** composants remplacés, via l'outil DISM de Windows */ Components, Trash }

#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Pic { Temp, Crash, Windows, Web, Chat, Shader, Launcher, Driver, Code, Trash }

/// Une provenance à l'intérieur d'une catégorie : « Visual Studio Code », « Brave, profil 1 »…
pub struct Group { pub label: String, pub hint: &'static str, pub paths: Vec<PathBuf>, pub size: u64, pub files: usize, pub newest: SystemTime, pub on: bool }

pub struct Target {
    pub name: &'static str, pub note: &'static str, pub kind: Kind, pub pic: Pic, pub checked: bool, pub min_age_h: u64,
    /// (nom affiché, dossier)
    roots: Vec<(String, PathBuf)>,
    /// Vrai : on détaille le contenu du dossier. Faux : un groupe par dossier.
    deep: bool,
    pub groups: Vec<Group>,
}
impl Target {
    pub fn size(&self) -> u64 { self.groups.iter().map(|g| g.size).sum() }
    pub fn files(&self) -> usize { self.groups.iter().map(|g| g.files).sum() }
    /// Ce qui sera réellement supprimé.
    pub fn picked(&self) -> u64 { if self.checked { self.groups.iter().filter(|g| g.on).map(|g| g.size).sum() } else { 0 } }
    pub fn ready(&self) -> bool { self.checked && (self.kind == Kind::Components || self.picked() > 0) }
    pub fn job(&self) -> Job { Job { kind: self.kind, paths: self.groups.iter().filter(|g| g.on).flat_map(|g| g.paths.clone()).collect(), age: self.min_age_h, size: self.picked() } }
}
pub struct Job { kind: Kind, paths: Vec<PathBuf>, age: u64, size: u64 }

/// Dossiers de Windows : (chemin sous C:\\Windows, nom, âge minimal en heures).
#[cfg(windows)]
const MACHINE: [(&str, &str, u64); 2] = [("Temp", "Dossier temporaire de Windows", 48), (r"SoftwareDistribution\Download", "Mises à jour déjà téléchargées", 240)];
#[cfg(windows)]
fn windows_dir() -> PathBuf { std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()) }

/// Exécuté par le processus élevé : chemins fixes, aucun paramètre accepté.
pub fn clean_machine() -> i32 {
    #[cfg(windows)]
    for (d, _, h) in MACHINE { clean(&[windows_dir().join(d)], h); }
    0
}

/// Origines connues dans le dossier temporaire : (début du nom, nom affiché, explication).
const KNOWN: &[(&str, &str, &str)] = &[
    ("vscode", "Visual Studio Code", "mise à jour téléchargée"), (".net", ".NET", "bibliothèques extraites, recréées au besoin"),
    ("eos-natives", "Epic Online Services", "copies laissées par des jeux"), ("lwjgl", "Minecraft et jeux Java", "bibliothèques extraites"), ("jna", "Programmes Java", "bibliothèques extraites"), ("hotwire-", "Programmes Java", "bibliothèques extraites"),
    ("lively", "Lively Wallpaper", "fond d'écran animé"), ("discord", "Discord", ""), ("steam", "Steam", ""), ("epic", "Epic Games", ""), ("nvidia", "NVIDIA", "installation de pilote"), ("amd", "AMD", "installation de pilote"),
    ("pip-", "Python", "installation de modules"), ("tmp", "Fichiers sans nom", ""), ("npm-", "Node.js", "installation de modules"), ("rust", "Rust", "compilation"), ("cargo", "Rust", "compilation"), ("msi", "Installations Windows", "journaux d'installation"),
    ("chrome_", "Chrome et dérivés", ""), ("scoped_dir", "Chrome et dérivés", ""), ("mozilla", "Firefox", ""), ("7z", "7-Zip", "archives ouvertes"), ("rar$", "WinRAR", "archives ouvertes"), ("obs", "OBS", ""), ("medal", "Medal", ""), ("spotify", "Spotify", ""),
    ("winget", "Winget", "installateurs téléchargés"), ("onedrive", "OneDrive", ""), ("adobe", "Adobe", ""), ("unity", "Unity", ""), ("unreal", "Unreal Engine", ""), ("wer", "Rapports d'erreur Windows", ""),
];

/// Regroupe les noms à rallonge : « eos-natives-9629… » et « eos-natives-4263… » ont la même origine.
fn family(name: &str) -> (String, &'static str) {
    let low = name.to_lowercase();
    if let Some((_, l, h)) = KNOWN.iter().find(|k| low.starts_with(k.0)) { return ((*l).into(), h); }
    if low.starts_with('{') { return ("Installations de programmes".into(), "dossiers d'installation oubliés"); }
    // On coupe au premier morceau qui ressemble à un identifiant.
    let mut keep = String::new();
    for part in name.split_inclusive(['-', '_', '.', ' ', '~']) {
        let p = part.trim_end_matches(['-', '_', '.', ' ', '~']);
        let digits = p.chars().filter(char::is_ascii_digit).count();
        if digits >= 4 || (p.len() >= 7 && digits > 0 && p.chars().all(|c| c.is_ascii_hexdigit())) { break; }
        keep += part;
    }
    let keep = keep.trim_matches(['-', '_', '.', ' ', '~']);
    if keep.chars().filter(|c| c.is_alphabetic()).count() < 3 || keep.eq_ignore_ascii_case("tmp") { ("Fichiers sans nom".into(), "nom aléatoire, origine inconnue") } else { (keep.into(), "") }
}

pub fn targets() -> Vec<Target> {
    let t = |name, note, pic, roots: Vec<(String, PathBuf)>, min_age_h, checked| Target { name, note, kind: Kind::Files, pic, roots: roots.into_iter().filter(|d| d.1.is_dir()).collect(), deep: false, min_age_h, checked, groups: vec![] };
    let steam = crate::games::steam_libraries();
    let on = |what: &str, p: &Path| format!("{what} ({})", p.components().next().map_or("/".into(), |c| c.as_os_str().to_string_lossy().into_owned()));
    let mut steam_shaders: Vec<_> = steam.iter().map(|l| (on("Steam", l), l.join("steamapps/shadercache"))).collect();
    let steam_left: Vec<_> = steam.iter().flat_map(|l| [(on("Téléchargements interrompus", l), l.join("steamapps/downloading")), (on("Fichiers de travail", l), l.join("steamapps/temp"))]).collect();
    const SHADERS: &str = "À vider seulement après un changement de pilote ou en cas de bug graphique : les jeux saccaderont le temps de les recompiler.";
    const DEV: &str = "Bibliothèques déjà téléchargées par les outils de programmation. Elles seront téléchargées de nouveau au prochain projet.";
    const STEAM: &str = "Restes de plus de 7 jours, dans toutes vos bibliothèques. Un téléchargement en pause reprendra du début.";
    #[cfg(windows)]
    {
        let Some(l) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return vec![] };
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        let at = |b: &Path, v: &[(&str, &str)]| -> Vec<(String, PathBuf)> { v.iter().map(|(n, p)| ((*n).into(), b.join(p))).collect() };
        // Un sous-dossier par profil de navigateur.
        let mut web = vec![];
        for (n, b) in [("Brave", "BraveSoftware/Brave-Browser"), ("Chrome", "Google/Chrome"), ("Edge", "Microsoft/Edge")] {
            for p in fs::read_dir(l.join(b).join("User Data")).into_iter().flatten().flatten() {
                for c in ["Cache", "Code Cache"] { web.push((format!("{n}, profil {}", p.file_name().to_string_lossy()), p.path().join(c))); }
            }
        }
        for p in fs::read_dir(l.join("Mozilla/Firefox/Profiles")).into_iter().flatten().flatten() { web.push(("Firefox".into(), p.path().join("cache2"))); }
        let chat = [("Discord", "discord"), ("Slack", "Slack"), ("VS Code", "Code")].iter().flat_map(|(n, a)| ["Cache", "Code Cache", "GPUCache"].map(|c| ((*n).to_string(), roaming.join(a).join(c)))).collect();
        let mut launch = at(&l, &[("Steam", "Steam/htmlcache"), ("Battle.net", "Battle.net/BrowserCaches"), ("Battle.net", "Battle.net/Cache"), ("Spotify", "Spotify/Storage"), ("Spotify", "Spotify/Data"), ("GOG Galaxy", "GOG.com/Galaxy/webcache")]);
        for e in fs::read_dir(l.join("EpicGamesLauncher/Saved")).into_iter().flatten().flatten() { if e.file_name().to_string_lossy().starts_with("webcache") { launch.push(("Epic Games".into(), e.path())); } }
        let drives = crate::sys::drives();
        let drivers = drives.iter().filter(|d| !d.removable()).flat_map(|d| [("AMD", "AMD"), ("NVIDIA", "NVIDIA")].map(|(n, p)| (format!("{n} ({})", d.letter()), d.root.join(p)))).collect();
        steam_shaders.splice(0..0, at(&l, &[("DirectX", "D3DSCache"), ("AMD", "AMD/DxCache"), ("AMD", "AMD/DxcCache"), ("AMD", "AMD/VkCache"), ("NVIDIA", "NVIDIA/DXCache"), ("NVIDIA", "NVIDIA/GLCache")]));
        let mut dev = at(&l, &[("npm", "npm-cache"), ("pip", "pip/cache"), ("Yarn", "Yarn/Cache")]);
        dev.extend(at(&home, &[("Rust (cargo)", ".cargo/registry/cache"), ("Rust (cargo)", ".cargo/registry/src"), ("Gradle", ".gradle/caches"), ("NuGet", ".nuget/packages")]));
        vec![
            Target { deep: true, ..t("Fichiers temporaires", "Laissés par vos programmes et vieux de plus de 48 heures. Ceux en cours d'utilisation sont ignorés.", Pic::Temp, vec![(String::new(), l.join("Temp"))], 48, true) },
            t("Rapports de plantage", "Copies mémoire et rapports laissés par les programmes qui ont planté.", Pic::Crash, at(&l, &[("Copies mémoire", "CrashDumps"), ("Rapports envoyés", "Microsoft/Windows/WER/ReportArchive"), ("Rapports en attente", "Microsoft/Windows/WER/ReportQueue")]), 48, true),
            Target { kind: Kind::Trash, ..t("Corbeille", "Choisissez les disques à vider. Vérifiez son contenu avant.", Pic::Trash, drives.iter().map(|d| (format!("Disque {}", d.letter()), d.root.clone())).collect(), 0, false) },
            t("Cache des navigateurs", "Vos mots de passe, onglets et favoris ne sont pas touchés. Fermez le navigateur pour tout vider.", Pic::Web, web, 0, false),
            t("Cache de Discord, Slack et VS Code", "Images et pages gardées en mémoire, téléchargées de nouveau au besoin.", Pic::Chat, chat, 0, false),
            t("Cache des lanceurs et de Spotify", "Pages, images et musiques en écoute récente. Les jeux installés ne sont pas touchés.", Pic::Launcher, launch, 0, false),
            t("Restes de téléchargements Steam", STEAM, Pic::Launcher, steam_left, 168, false),
            t("Cache de shaders", SHADERS, Pic::Shader, steam_shaders, 0, false),
            t("Installateurs de pilotes", "Copies laissées à la racine des disques après l'installation d'un pilote graphique. Le pilote reste installé.", Pic::Driver, drivers, 48, false),
            t("Caches de programmation", DEV, Pic::Code, dev, 0, false),
            Target { kind: Kind::Machine, ..t("Restes de Windows", "Demande les droits administrateur. Le dossier temporaire de Windows ne peut pas être mesuré avant.", Pic::Windows, MACHINE.map(|(d, n, _)| (n.to_string(), windows_dir().join(d))).to_vec(), 48, false) },
            Target { kind: Kind::Components, ..t("Anciennes versions de composants Windows", "Lance le nettoyage prévu par Microsoft (DISM). Souvent plusieurs gigaoctets, inconnus à l'avance. Peut durer plus de 10 minutes.", Pic::Windows, vec![], 0, false) },
        ]
    }
    #[cfg(not(windows))]
    {
        let Some(h) = std::env::var_os("HOME").map(PathBuf::from) else { return vec![] };
        let at = |v: &[(&str, &str)]| -> Vec<(String, PathBuf)> { v.iter().map(|(n, p)| ((*n).into(), h.join(p))).collect() };
        steam_shaders.splice(0..0, at(&[("Mesa", ".cache/mesa_shader_cache"), ("Mesa", ".cache/mesa_shader_cache_db"), ("NVIDIA", ".cache/nvidia/GLCache")]));
        vec![
            t("Miniatures", "Aperçus d'images de plus de 48 heures, recréés au besoin.", Pic::Temp, at(&[("Aperçus", ".cache/thumbnails")]), 48, true),
            t("Corbeille", "Vérifiez son contenu avant.", Pic::Trash, at(&[("Fichiers", ".local/share/Trash/files"), ("Informations", ".local/share/Trash/info")]), 0, false),
            t("Cache des navigateurs", "Mots de passe et favoris ne sont pas touchés.", Pic::Web, at(&[("Brave", ".cache/BraveSoftware"), ("Chrome", ".cache/google-chrome"), ("Firefox", ".cache/mozilla/firefox")]), 0, false),
            t("Restes de téléchargements Steam", STEAM, Pic::Launcher, steam_left, 168, false),
            t("Cache de shaders", SHADERS, Pic::Shader, steam_shaders, 0, false),
            t("Caches de programmation", DEV, Pic::Code, at(&[("npm", ".npm/_cacache"), ("pip", ".cache/pip"), ("Rust (cargo)", ".cargo/registry/cache"), ("Gradle", ".gradle/caches")]), 0, false),
        ]
    }
}

fn stamp(m: &fs::Metadata) -> SystemTime { m.modified().unwrap_or_else(|_| SystemTime::now()) }
fn old(t: SystemTime, h: u64) -> bool { SystemTime::now().duration_since(t).unwrap_or_default() >= Duration::from_secs(h * 3600) }

/// Parcourt un dossier sans jamais suivre un lien ou une jonction.
pub fn visit(dir: &Path, f: &mut impl FnMut(&Path, u64, SystemTime)) {
    // `DirEntry::metadata` ne suit pas les liens, et ne coûte rien sous Windows.
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.file_type().is_symlink() { continue; }
        if m.is_dir() { visit(&e.path(), f); } else if m.is_file() { f(&e.path(), m.len(), stamp(&m)); }
    }
}

/// Mesure un fichier ou un dossier : (taille, fichiers, date la plus récente).
fn measure(p: &Path, age: u64) -> (u64, usize, SystemTime) {
    let mut r = (0, 0, SystemTime::UNIX_EPOCH);
    let mut add = |len, t| if old(t, age) { r.0 += len; r.1 += 1; r.2 = r.2.max(t); };
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() => add(m.len(), stamp(&m)),
        Ok(m) if m.is_dir() => visit(p, &mut |_, len, t| add(len, t)),
        _ => {}
    }
    r
}

fn fill(t: &mut Target) {
    let mut map: BTreeMap<String, Group> = BTreeMap::new();
    let mut put = |label: String, hint, path, (size, files, newest): (u64, usize, SystemTime)| {
        if files == 0 { return; }
        let g = map.entry(label.to_lowercase()).or_insert_with(|| Group { label, hint, paths: vec![], size: 0, files: 0, newest: SystemTime::UNIX_EPOCH, on: true });
        g.paths.push(path); g.size += size; g.files += files; g.newest = g.newest.max(newest);
    };
    for (label, root) in &t.roots {
        if t.kind == Kind::Trash { let (b, n) = crate::sys::trash(root); put(label.clone(), "", root.clone(), (b, n as usize, SystemTime::now())); }
        else if t.deep { for e in fs::read_dir(root).into_iter().flatten().flatten() { let (l, h) = family(&e.file_name().to_string_lossy()); put(l, h, e.path(), measure(&e.path(), t.min_age_h)); } }
        else { put(label.clone(), "", root.clone(), measure(root, t.min_age_h)); }
    }
    t.groups = map.into_values().collect();
    t.groups.sort_by_key(|g| std::cmp::Reverse(g.size));
}

/// Mesure toutes les catégories, en parallèle.
pub fn scan() -> Vec<Target> {
    let mut v = targets();
    std::thread::scope(|s| for t in &mut v { s.spawn(|| fill(t)); });
    v.retain(|t| t.kind == Kind::Components || t.kind == Kind::Machine || t.files() > 0);
    v
}

/// Traite les catégories choisies. Renvoie (octets libérés, fichiers ignorés, erreur éventuelle).
pub fn run(list: Vec<Job>) -> (u64, usize, Option<String>) {
    let (mut freed, mut busy, mut errs) = (0, 0, vec![]);
    // Certains fichiers résistent : on mesure l'espace réellement rendu par le disque.
    let elevated = |arg: &str, minutes: u32| { let before = crate::sys::disk().0; crate::sys::run_elevated(&[arg], minutes).map(|_| crate::sys::disk().0.saturating_sub(before)) };
    for j in list {
        let r = match j.kind {
            Kind::Files => { let (a, b) = clean(&j.paths, j.age); busy += b; Ok(a) }
            Kind::Trash => { let ok = j.paths.iter().filter(|p| crate::sys::empty_trash(p)).count(); if ok == j.paths.len() { Ok(j.size) } else { Err("La corbeille n'a pas pu être entièrement vidée.".into()) } }
            Kind::Machine => elevated("--clean-machine", 10),
            Kind::Components => elevated("--clean-components", 60),
        };
        match r { Ok(b) => freed += b, Err(e) => errs.push(e) }
    }
    (freed, busy, (!errs.is_empty()).then(|| errs.join(" ")))
}

/// Supprime les fichiers assez vieux, puis les dossiers vides qui restent.
/// Renvoie (octets libérés, fichiers ignorés car utilisés).
fn clean(paths: &[PathBuf], age: u64) -> (u64, usize) {
    fn file(p: &Path, m: &fs::Metadata, age: u64, r: &mut (u64, usize)) { if old(stamp(m), age) { if fs::remove_file(p).is_ok() { r.0 += m.len() } else { r.1 += 1 } } }
    fn dir(d: &Path, age: u64, r: &mut (u64, usize)) {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.file_type().is_symlink() { continue; }
            if m.is_file() { file(&e.path(), &m, age, r); }
            // La date est lue avant : vider un dossier la change. `remove_dir` refuse un dossier non vide.
            else if m.is_dir() { let gone = old(stamp(&m), age); dir(&e.path(), age, r); if gone { let _ = fs::remove_dir(e.path()); } }
        }
    }
    let mut r = (0, 0);
    for p in paths { match fs::symlink_metadata(p) { Ok(m) if m.is_file() => file(p, &m, age, &mut r), Ok(m) if m.is_dir() => dir(p, age, &mut r), _ => {} } }
    r
}

pub fn human(b: u64) -> String {
    match b { 0..1_048_576 => format!("{} Ko", b / 1024), 1_048_576..1_073_741_824 => format!("{:.0} Mo", b as f64 / 1048576.0), _ => { let g = b as f64 / 1073741824.0; if g >= 1000.0 { format!("{:.1} To", g / 1024.0).replace('.', ",") } else if g >= 100.0 { format!("{g:.0} Go") } else { format!("{g:.1} Go").replace('.', ",") } } }
}
/// « aujourd'hui », « il y a 3 jours »…
pub fn ago(t: SystemTime) -> String {
    match SystemTime::now().duration_since(t).unwrap_or_default().as_secs() / 86400 { 0 => "aujourd'hui".into(), 1 => "hier".into(), d @ 2..60 => format!("il y a {d} jours"), d @ 60..730 => format!("il y a {} mois", d / 30), d => format!("il y a {} ans", d / 365) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn aged(p: &Path, hours: u64) { let f = fs::File::create(p).unwrap(); f.set_len(10).unwrap(); f.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap(); }
    fn temp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("rizboost-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    #[test] fn respecte_l_age() {
        let d = temp("age");
        fs::create_dir_all(d.join("sous")).unwrap();
        fs::write(d.join("recent.tmp"), "x").unwrap();
        aged(&d.join("sous/vieux.tmp"), 72);
        assert_eq!(clean(std::slice::from_ref(&d), 48), (10, 0));
        assert!(d.join("recent.tmp").exists() && !d.join("sous/vieux.tmp").exists());
        assert!(d.join("sous").exists(), "dossier récent gardé");
        clean(std::slice::from_ref(&d), 0);
        assert!(d.exists() && fs::read_dir(&d).unwrap().next().is_none(), "vidé, mais la racine reste");
        fs::remove_dir_all(d).unwrap();
    }
    /// Décocher une provenance doit vraiment la protéger.
    #[test] fn seules_les_provenances_cochees() {
        let d = temp("choix");
        for n in ["vscode-a", "discord-b", "eos-natives-123456", "eos-natives-987654"] { aged(&d.join(n), 100); }
        let mut t = Target { name: "", note: "", kind: Kind::Files, pic: Pic::Temp, checked: true, min_age_h: 48, roots: vec![(String::new(), d.clone())], deep: true, groups: vec![] };
        fill(&mut t);
        assert_eq!((t.groups.len(), t.files(), t.size()), (3, 4, 40), "les deux « eos-natives » sont regroupés");
        t.groups.iter_mut().for_each(|g| g.on = g.label == "Epic Online Services");
        assert_eq!(t.picked(), 20);
        assert_eq!(run(vec![t.job()]).0, 20);
        assert!(d.join("vscode-a").exists() && d.join("discord-b").exists() && !d.join("eos-natives-123456").exists());
        t.checked = false;
        assert!(!t.ready());
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn noms_lisibles() {
        let f = |n| family(n).0;
        assert_eq!(f("vscode-stable-user-x64"), "Visual Studio Code");
        assert_eq!(f("{10D10640-A2E9-424E-A572-8DFAAAEF8F69}"), "Installations de programmes");
        assert_eq!(f("0eb35b16-d021-4fa1-b10b-ebbb3489ba75.tmp"), "Fichiers sans nom");
        assert_eq!(f("oneclient-update-50c4d5ff-b7c6"), "oneclient-update");
        assert_eq!(f("Mon Jeu"), "Mon Jeu");
    }
    #[test] fn durees() { assert_eq!(ago(SystemTime::now()), "aujourd'hui"); assert_eq!(ago(SystemTime::now() - Duration::from_secs(5 * 86400)), "il y a 5 jours"); }
}
