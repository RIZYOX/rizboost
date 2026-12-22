//! Partie Linux : sysctl, ntsync, profil d'énergie. Écrit dans /etc via pkexec.
use crate::{games::{Cores, Priority}, store::{Backup, Power, Saved}, tweaks::{Evidence::*, Status, Tweak}};
use std::{fs, path::{Path, PathBuf}, process::{Command, Stdio}};

pub const TWEAKS: &[Tweak] = &[
    Tweak { id: "max_map_count", name: "Limite de zones mémoire (vm.max_map_count)", recommended: true, admin: true, reboot: false, evidence: Proven,
        desc: "Évite les plantages de certains jeux Windows sous Proton. Valeur de CachyOS : 1048576." },
    Tweak { id: "split_lock", name: "Ne pas ralentir les « split locks »", recommended: true, admin: true, reboot: false, evidence: Situational,
        desc: "Le noyau freine volontairement les programmes qui font certains accès mémoire mal alignés, dont quelques jeux. GameMode fait la même chose pendant une partie." },
    Tweak { id: "ntsync", name: "Module ntsync au démarrage", recommended: true, admin: true, reboot: false, evidence: Situational,
        desc: "Synchronisation Windows gérée par le noyau, pour Wine et Proton récents. Aide surtout les jeux limités par le processeur." },
    Tweak { id: "zram", name: "Mémoire d'échange adaptée à zram", recommended: false, admin: true, reboot: false, evidence: Situational,
        desc: "swappiness à 100 et lecture page par page, comme CachyOS. Seulement utile avec une swap zram." },
    Tweak { id: "nmi_watchdog", name: "Couper le chien de garde NMI", recommended: false, admin: true, reboot: false, evidence: Weak,
        desc: "Moins d'interruptions et un compteur processeur libéré. Gain très faible ; vous perdez la détection des blocages du noyau." },
];

const CONF: &str = "/etc/sysctl.d/99-rizboost.conf";
const MODULE: &str = "/etc/modules-load.d/rizboost-ntsync.conf";

fn sysctls(id: &str) -> &'static [(&'static str, i64)] {
    match id {
        "max_map_count" => &[("vm.max_map_count", 1_048_576)],
        "split_lock" => &[("kernel.split_lock_mitigate", 0)],
        "zram" => &[("vm.swappiness", 100), ("vm.page-cluster", 0)],
        "nmi_watchdog" => &[("kernel.nmi_watchdog", 0)],
        _ => &[],
    }
}
fn proc_path(key: &str) -> PathBuf { Path::new("/proc/sys").join(key.replace('.', "/")) }
pub fn sysctl(key: &str) -> Option<i64> { fs::read_to_string(proc_path(key)).ok()?.trim().parse().ok() }
fn good(key: &str, want: i64) -> bool { sysctl(key).is_some_and(|v| if key == "vm.max_map_count" { v >= want } else { v == want }) }

pub fn status(id: &str) -> Status {
    let on = match id {
        "ntsync" => {
            if !Path::new("/dev/ntsync").exists() && !ok("modinfo", &["ntsync"]) { return Status::Unsupported("Absent de ce noyau (6.14 ou plus récent)"); }
            Path::new("/dev/ntsync").exists()
        }
        _ => {
            if id == "zram" && !fs::read_to_string("/proc/swaps").unwrap_or_default().contains("zram") { return Status::Unsupported("Pas de swap zram active"); }
            let s = sysctls(id);
            if s.is_empty() || s.iter().any(|(k, _)| !proc_path(k).exists()) { return Status::Unsupported("Absent de ce noyau"); }
            s.iter().all(|(k, v)| good(k, *v))
        }
    };
    if on { Status::Active { managed: Backup::load(true).0.contains_key(id) } } else { Status::Inactive }
}

/// Réécrit le fichier sysctl à partir de la liste des réglages actifs.
fn write_conf(b: &Backup) -> std::io::Result<()> {
    let lines: String = b.0.keys().flat_map(|id| sysctls(id)).map(|(k, v)| format!("{k} = {v}\n")).collect();
    if lines.is_empty() { return match fs::remove_file(CONF) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) }; }
    fs::write(CONF, format!("# Géré par RizBoost\n{lines}"))
}

pub fn apply(id: &str) -> Result<(), String> {
    match status(id) { Status::Unsupported(why) => return Err(why.into()), Status::Active { .. } => return Ok(()), _ => {} }
    let mut b = Backup::load(true);
    b.0.entry(id.into()).or_insert_with(|| sysctls(id).iter().map(|(k, _)| Saved {
        path: "sysctl".into(), name: (*k).into(), original: fs::read(proc_path(k)).ok().map(|v| (0, v)),
    }).collect());
    b.save(true).map_err(|e| format!("sauvegarde impossible, rien n'a été changé : {e}"))?;
    let run = || -> Result<(), String> {
        if id == "ntsync" {
            fs::write(MODULE, "ntsync\n").map_err(|e| e.to_string())?;
            return if ok("modprobe", &["ntsync"]) { Ok(()) } else { Err("modprobe ntsync a échoué".into()) };
        }
        for (k, v) in sysctls(id) { fs::write(proc_path(k), v.to_string()).map_err(|e| format!("{k} : {e}"))?; }
        write_conf(&b).map_err(|e| e.to_string())
    };
    run().inspect_err(|_| { let _ = revert(id); })
}

pub fn revert(id: &str) -> Result<(), String> {
    let mut b = Backup::load(true);
    let Some(saved) = b.0.remove(id) else { return Ok(()) };
    if id == "ntsync" { let _ = fs::remove_file(MODULE); }
    // Les clés viennent du code, jamais du fichier de sauvegarde.
    for (k, _) in sysctls(id) {
        if let Some((_, v)) = saved.iter().find(|s| s.name == *k).and_then(|s| s.original.as_ref()) { fs::write(proc_path(k), v).map_err(|e| format!("{k} : {e}"))?; }
    }
    write_conf(&b).map_err(|e| e.to_string())?;
    b.save(true).map_err(|e| e.to_string())
}

fn ok(cmd: &str, args: &[&str]) -> bool { Command::new(cmd).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) }
pub fn has(cmd: &str) -> bool { std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(cmd).is_file())) }

pub fn run_elevated(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let s = Command::new("pkexec").arg(exe).args(args).status().map_err(|_| "pkexec est introuvable : installez polkit.".to_string())?;
    match s.code() { Some(0) => Ok(()), Some(126 | 127) => Err("Droits administrateur refusés : rien n'a été changé.".into()), c => Err(format!("Certains réglages ont échoué (code {c:?}).")) }
}
pub fn open(target: &str) { let _ = Command::new("xdg-open").arg(target).stderr(Stdio::null()).spawn(); }

pub fn processes() -> Vec<(u32, String)> {
    let Ok(dir) = fs::read_dir("/proc") else { return vec![] };
    dir.flatten().filter_map(|e| {
        let pid = e.file_name().to_str()?.parse().ok()?;
        // Sous Proton, le premier argument est un chemin Windows (Z:\...\jeu.exe).
        let cmd = fs::read(e.path().join("cmdline")).ok()?;
        let first = String::from_utf8_lossy(cmd.split(|b| *b == 0).next()?).to_string();
        let name = first.rsplit(['/', '\\']).next()?.to_string();
        (!name.is_empty()).then_some((pid, name))
    }).collect()
}
pub fn process_path(pid: u32) -> Option<PathBuf> { fs::read_link(format!("/proc/{pid}/exe")).ok() }

/// Sous Linux, l'indice est cherché dans la ligne de commande.
pub fn has_hint(pid: u32, hint: &str) -> bool {
    fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| crate::games::hinted(&String::from_utf8_lossy(&c), hint))
}

// Profil d'énergie : power-profiles-daemon, sans droits root dans une session graphique.
pub fn active_plan() -> Option<String> {
    let o = Command::new("powerprofilesctl").arg("get").stderr(Stdio::null()).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}
pub fn set_plan(p: String) -> bool { ok("powerprofilesctl", &["set", &p]) }
pub fn plan_name(p: String) -> Option<String> { Some(p) }
fn on_battery() -> bool {
    fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten()
        .any(|e| fs::read_to_string(e.path().join("status")).is_ok_and(|s| s.trim() == "Discharging")
            && fs::read_to_string(e.path().join("scope")).map_or(true, |s| s.trim() != "Device"))
}
pub fn wanted_plan(mode: Power) -> Option<String> {
    let want = match mode { Power::Keep => return None, Power::Auto if on_battery() => return None, Power::Balanced => "balanced", _ => "performance" };
    (active_plan()? != want).then(|| want.to_string())
}

pub struct Eco;
/// Baisser puis remonter la priorité demande root sous Linux : on ne le fait pas.
pub fn eco_on(_: &[String], _: u32) -> Vec<Eco> { vec![] }
pub fn eco_off(_: Vec<Eco>) {}
pub struct Tuned;
pub fn tune_game(_: u32, _: Priority, _: Cores) -> (Vec<String>, Option<Tuned>) { (vec![], None) }
pub fn untune_game(_: Tuned) {}
pub fn timer_on() -> bool { false }
pub fn timer_off() {}
pub fn timer_is_global() -> bool { false }
pub fn set_exe_prefs(_: &Path, _: bool, _: bool) -> Vec<String> { vec![] }
pub fn exe_prefs_count() -> usize { 0 }
pub fn revert_exe_prefs() -> Result<(), String> { Ok(()) }

pub fn ram() -> (u64, u64) {
    let t = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let get = |k: &str| t.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0) * 1024;
    let total = get("MemTotal:");
    (total.saturating_sub(get("MemAvailable:")), total)
}
pub struct AppMem { pub name: String, pub pids: Vec<u32>, pub bytes: u64, pub closable: bool }
/// Sous Linux la liste est en lecture seule : rien ne distingue sûrement une app d'un composant du bureau.
pub fn apps(skip: impl Fn(&str) -> bool) -> Vec<AppMem> {
    let mut map: std::collections::HashMap<String, AppMem> = Default::default();
    for (pid, name) in processes() {
        if skip(&name) { continue; }
        let s = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let kb: u64 = s.lines().find(|l| l.starts_with("RssAnon:")).and_then(|l| l.split_whitespace().nth(1)?.parse().ok()).unwrap_or(0);
        let a = map.entry(name.clone()).or_insert(AppMem { name, pids: vec![], bytes: 0, closable: false });
        a.bytes += kb * 1024;
        a.pids.push(pid);
    }
    let mut v: Vec<_> = map.into_values().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    v
}
pub fn close_app(_: &[u32]) -> usize { 0 }
pub struct Startup { pub name: String, pub enabled: bool }
pub fn startup() -> Vec<Startup> { vec![] }
pub fn set_startup(_: &str, _: bool) -> Result<(), String> { Ok(()) }
pub fn trash() -> (u64, u64) { (0, 0) }
pub fn empty_trash() -> bool { false }
pub fn dark_title() {}
/// (libre, total) de la partition racine, lu avec `df`.
pub fn disk() -> (u64, u64) {
    let o = Command::new("df").args(["-B1", "--output=avail,size", "/"]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let v: Vec<u64> = o.lines().last().unwrap_or("").split_whitespace().filter_map(|x| x.parse().ok()).collect();
    (v.first().copied().unwrap_or(0), v.get(1).copied().unwrap_or(0))
}
pub fn summary() -> Vec<(&'static str, String, String)> {
    let cpu = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let name = cpu.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split(": ").nth(1)).unwrap_or("Inconnu").replace("AMD ", "").replace("(R)", "").replace("(TM)", "");
    let threads = cpu.lines().filter(|l| l.starts_with("processor")).count();
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let os = fs::read_to_string("/etc/os-release").unwrap_or_default().lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())).unwrap_or_default();
    vec![
        ("Processeur", name.split(" w/").next().unwrap_or("").split("-Core").next().unwrap_or("").trim().into(), format!("{threads} threads")),
        ("Mémoire", format!("{:.0} Go", (ram().1 as f64 / 1073741824.0).ceil()), String::new()),
        ("Système", os, String::new()),
        ("Noyau", kernel.trim().split('-').next().unwrap_or("").into(), String::new()),
    ]
}

fn autostart_file() -> Option<PathBuf> { crate::store::user_dir().parent().map(|p| p.join("autostart/rizboost.desktop")) }
pub fn autostart() -> bool { autostart_file().is_some_and(|f| f.exists()) }
pub fn set_autostart(on: bool) -> Result<(), String> {
    let f = autostart_file().ok_or("dossier de configuration introuvable")?;
    let r = if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        fs::create_dir_all(f.parent().unwrap()).and_then(|_| fs::write(&f, format!("[Desktop Entry]\nType=Application\nName=RizBoost\nExec=\"{}\" --minimized\n", exe.display())))
    } else { fs::remove_file(&f) };
    r.map_err(|e| e.to_string())
}

pub fn steam_dir() -> Option<PathBuf> {
    let h = PathBuf::from(std::env::var_os("HOME")?);
    [".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"].iter().map(|p| h.join(p)).find(|p| p.join("steamapps").exists())
}

/// Ligne « Options de lancement » de Steam, selon les outils installés.
pub fn launch_line() -> String {
    let mut v = vec![];
    if Path::new("/dev/ntsync").exists() { v.push("PROTON_USE_NTSYNC=1"); }
    if has("gamemoderun") { v.push("gamemoderun"); }
    if has("mangohud") { v.push("mangohud"); }
    v.push("%command%");
    v.join(" ")
}
