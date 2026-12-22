//! Nettoyage des fichiers temporaires. Rien n'est supprimé sans clic.
use std::{fs, path::{Path, PathBuf}, time::{Duration, SystemTime}};

#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Kind { Files, /** dossiers de Windows : demande les droits administrateur */ Machine, Trash }

pub struct Target { pub name: &'static str, pub note: &'static str, pub kind: Kind, pub dirs: Vec<PathBuf>, pub min_age_h: u64, pub checked: bool, pub size: u64, pub files: usize }

/// Dossiers de Windows : (chemin sous C:\\Windows, âge minimal en heures).
#[cfg(windows)]
const MACHINE: [(&str, u64); 2] = [("Temp", 48), (r"SoftwareDistribution\Download", 240)];
#[cfg(windows)]
fn windows_dir() -> PathBuf { std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()) }

/// Exécuté par le processus élevé : chemins fixes, aucun paramètre accepté.
pub fn clean_machine() -> i32 {
    #[cfg(windows)]
    clean(&MACHINE.map(|(d, h)| (vec![windows_dir().join(d)], h)));
    0
}

pub fn targets() -> Vec<Target> {
    let t = |name, note, dirs: Vec<PathBuf>, min_age_h, checked| Target { name, note, kind: Kind::Files, dirs: dirs.into_iter().filter(|d| d.is_dir()).collect(), min_age_h, checked, size: 0, files: 0 };
    const SHADERS: &str = "À vider seulement après un changement de pilote ou en cas de bug graphique : les jeux saccaderont le temps de les recompiler.";
    #[cfg(windows)]
    {
        let Some(l) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return vec![] };
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
        // Un sous-dossier par profil de navigateur.
        let browsers = ["BraveSoftware/Brave-Browser", "Google/Chrome", "Microsoft/Edge"].iter().flat_map(|b| fs::read_dir(l.join(b).join("User Data")).into_iter().flatten().flatten())
            .flat_map(|p| [p.path().join("Cache"), p.path().join("Code Cache")]).collect();
        let discord = ["discord", "Slack", "Code"].iter().flat_map(|a| ["Cache", "Code Cache", "GPUCache"].map(|c| roaming.join(a).join(c))).collect();
        vec![
            t("Fichiers temporaires", "Fichiers de plus de 48 heures. Ceux en cours d'utilisation sont ignorés.", vec![l.join("Temp")], 48, true),
            t("Rapports de plantage", "Copies mémoire et rapports laissés par les programmes qui ont planté.", vec![l.join("CrashDumps"), l.join("Microsoft/Windows/WER/ReportArchive"), l.join("Microsoft/Windows/WER/ReportQueue")], 48, true),
            Target { kind: Kind::Machine, ..t("Restes de Windows", "Dossier temporaire de Windows (48 heures) et mises à jour déjà téléchargées (10 jours). Demande les droits administrateur.", MACHINE.map(|(d, _)| windows_dir().join(d)).to_vec(), 48, false) },
            t("Cache des navigateurs", "Brave, Chrome et Edge. Vos mots de passe, onglets et favoris ne sont pas touchés. Fermez le navigateur pour tout vider.", browsers, 0, false),
            t("Cache de Discord, Slack et VS Code", "Images et pages gardées en mémoire, téléchargées de nouveau au besoin.", discord, 0, false),
            t("Cache de shaders", SHADERS, ["D3DSCache", "AMD/DxCache", "AMD/DxcCache", "AMD/VkCache", "NVIDIA/DXCache", "NVIDIA/GLCache"].map(|p| l.join(p)).to_vec(), 0, false),
            Target { kind: Kind::Trash, ..t("Corbeille", "Tout son contenu, sur tous les disques. Vérifiez-la avant.", vec![], 0, false) },
        ]
    }
    #[cfg(not(windows))]
    {
        let Some(h) = std::env::var_os("HOME").map(PathBuf::from) else { return vec![] };
        vec![
            t("Miniatures", "Aperçus d'images de plus de 48 heures, recréés au besoin.", vec![h.join(".cache/thumbnails")], 48, true),
            t("Cache des navigateurs", "Brave, Chrome et Firefox. Mots de passe et favoris ne sont pas touchés.", [".cache/BraveSoftware", ".cache/google-chrome", ".cache/mozilla/firefox"].map(|p| h.join(p)).to_vec(), 0, false),
            t("Cache de shaders", SHADERS, [".cache/mesa_shader_cache", ".cache/mesa_shader_cache_db", ".cache/nvidia/GLCache"].map(|p| h.join(p)).to_vec(), 0, false),
        ]
    }
}

/// Parcourt un dossier sans jamais suivre un lien ou une jonction.
fn visit(dir: &Path, f: &mut impl FnMut(&Path, u64, SystemTime)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = fs::symlink_metadata(e.path()) else { continue };
        if m.file_type().is_symlink() { continue; }
        if m.is_dir() { visit(&e.path(), f); } else if m.is_file() { f(&e.path(), m.len(), m.modified().unwrap_or_else(|_| SystemTime::now())); }
    }
}

fn old(t: SystemTime, h: u64) -> bool { SystemTime::now().duration_since(t).unwrap_or_default() >= Duration::from_secs(h * 3600) }

pub fn scan() -> Vec<Target> {
    let mut v = targets();
    for t in &mut v {
        if t.kind == Kind::Trash { let (b, n) = crate::sys::trash(); (t.size, t.files) = (b, n as usize); continue; }
        let (mut s, mut n) = (0, 0);
        for d in &t.dirs { visit(d, &mut |_, len, m| if old(m, t.min_age_h) { s += len; n += 1; }); }
        (t.size, t.files) = (s, n);
    }
    v
}

/// Traite les catégories choisies. Renvoie (octets libérés, fichiers ignorés, erreur éventuelle).
pub fn run(list: Vec<(Kind, Vec<PathBuf>, u64, u64)>) -> (u64, usize, Option<String>) {
    let (mut freed, mut busy, mut err) = (0, 0, None);
    for (kind, dirs, age, size) in list {
        match kind {
            Kind::Files => { let (a, b) = clean(&[(dirs, age)]); freed += a; busy += b; }
            Kind::Trash => if crate::sys::empty_trash() { freed += size; },
            Kind::Machine => {
                // Certains fichiers résistent : on mesure l'espace réellement rendu par le disque.
                let before = crate::sys::disk().0;
                match crate::sys::run_elevated(&["--clean-machine"]) { Ok(()) => freed += crate::sys::disk().0.saturating_sub(before), Err(e) => err = Some(e) }
            }
        }
    }
    (freed, busy, err)
}

/// Supprime et renvoie (octets libérés, fichiers ignorés car utilisés).
pub fn clean(list: &[(Vec<PathBuf>, u64)]) -> (u64, usize) {
    let (mut freed, mut busy) = (0, 0);
    for (dirs, age) in list {
        for d in dirs { visit(d, &mut |p, len, m| if old(m, *age) { if fs::remove_file(p).is_ok() { freed += len } else { busy += 1 } }); }
    }
    (freed, busy)
}

pub fn human(b: u64) -> String {
    match b { 0..1_048_576 => format!("{} Ko", b / 1024), 1_048_576..1_073_741_824 => format!("{:.0} Mo", b as f64 / 1048576.0), _ => { let g = b as f64 / 1073741824.0; if g >= 100.0 { format!("{g:.0} Go") } else { format!("{g:.1} Go").replace('.', ",") } } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn respecte_l_age() {
        let d = std::env::temp_dir().join(format!("rizboost-clean-{}", std::process::id()));
        fs::create_dir_all(d.join("sous")).unwrap();
        fs::write(d.join("recent.tmp"), "x").unwrap();
        let f = fs::File::create(d.join("sous/vieux.tmp")).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(72 * 3600)).unwrap(); drop(f);
        clean(&[(vec![d.clone()], 48)]);
        assert!(d.join("recent.tmp").exists() && !d.join("sous/vieux.tmp").exists());
        fs::remove_dir_all(d).unwrap();
    }
}
