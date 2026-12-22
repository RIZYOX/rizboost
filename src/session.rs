//! Session de jeu : détecte un jeu, applique son profil, remet tout à la fermeture.
use crate::{games::{self, Profile}, store::{self, Config}, sys};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, thread, time::{Duration, Instant}};

#[cfg(windows)] type Plan = u128;
#[cfg(not(windows))] type Plan = String;

pub struct Active { pub game: String, pub since: Instant, pub notes: Vec<String> }

#[derive(Default)]
pub struct Shared {
    pub active: Option<Active>,
    pub log: VecDeque<String>,
    /// Session lancée à la main, sans jeu détecté.
    pub manual: bool,
}

/// Trace sur disque : si l'app est tuée en pleine session, on répare au démarrage suivant.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Journal { before: Option<Plan>, during: Option<Plan>, eco: Vec<sys::Eco> }

fn journal() -> std::path::PathBuf { store::user_dir().join("session.json") }

struct Running { pid: Option<u32>, plan: Option<Plan>, set: Option<Plan>, timer: bool, /** l'arrière-plan est géré pendant cette session */ calm: bool, eco: Vec<sys::Eco>, tuned: Option<sys::Tuned>, seen: Instant }
impl Running {
    fn save(&self) -> bool { store::save(&journal(), &Journal { before: self.plan.clone(), during: self.set.clone(), eco: self.eco.clone() }).is_ok() }
    /// Met en éco ce qui ne l'est pas encore. Renvoie le nombre d'ajouts.
    fn calm_down(&mut self, cfg: &Config) -> usize {
        let games = games::all(cfg);
        let new = sys::eco_on(&cfg.eco_list, cfg.eco_all, |n| never_slow(n) || cfg.eco_keep.iter().any(|k| k.eq_ignore_ascii_case(n)) || games.iter().any(|g| g.protected && g.matches(n)), self.pid.unwrap_or(0));
        let n = new.len();
        self.eco.extend(new);
        if n > 0 { self.save(); }
        n
    }
}

/// Voix, enregistrement, périphériques, affichage par-dessus le jeu, anti-cheats : les ralentir se verrait.
fn never_slow(exe: &str) -> bool {
    const KEEP: &[&str] = &["discord", "ts3client", "teamspeak", "mumble", "obs", "streamlabs", "medal", "action", "voicemeeter", "voicemod", "nvidia broadcast", "steelseries", "sonar", "wavelink", "goxlr",
        "steam.exe", "gameoverlayui", "rtss", "msiafterburner", "hwinfo", "capframex", "presentmon", "fpsmonitor", "nvcontainer", "nvsphelper", "nvidia", "radeon", "amdrsserv", "amdow",
        "lghub", "logi", "razer", "rzsynapse", "icue", "corsair", "wooting", "synapse", "armoury", "dts", "nahimic", "realtek", "ravcpl", "rtkauduservice", "asio", "equalizer", "parsec", "sunshine", "moonlight", "vban",
        "easyanticheat", "beservice", "vgtray", "vgc", "faceit", "eaanticheat", "crosshair", "lossless", "xboxgamebar", "gamebar", "autohotkey", "rewasd", "ds4windows", "joytokey", "steamvr", "vrserver", "vrcompositor", "ovrserver", "virtualdesktop"];
    let n = exe.to_lowercase();
    KEEP.iter().any(|k| n.starts_with(k))
}

pub struct Engine { pub shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>, thread: Option<thread::JoinHandle<()>> }

impl Engine {
    pub fn start(cfg: Arc<Mutex<Config>>, wake: impl Fn() + Send + 'static) -> Self {
        let (shared, stop) = (Arc::new(Mutex::new(Shared::default())), Arc::new(AtomicBool::new(false)));
        let (s, q) = (shared.clone(), stop.clone());
        let thread = thread::spawn(move || {
            recover(&s);
            let mut run: Option<Running> = None;
            while !q.load(Relaxed) {
                if tick(&cfg, &s, &mut run) { wake(); }
                for _ in 0..10 { if q.load(Relaxed) { break; } thread::sleep(Duration::from_millis(200)); }
            }
            if let Some(r) = run { end(r, &s); }
        });
        Self { shared, stop, thread: Some(thread) }
    }
    /// Arrête la surveillance et attend que tout soit remis en place.
    pub fn shutdown(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
}

fn recover(s: &Mutex<Shared>) {
    let j: Journal = store::load(&journal());
    if !j.eco.is_empty() { sys::eco_off(j.eco); log(s, "Programmes d'arrière-plan remis à pleine vitesse après un arrêt brutal"); }
    if let (Some(before), Some(during)) = (j.before, j.during) {
        // Si l'utilisateur a changé de plan entre-temps, on garde son choix.
        if sys::active_plan().is_some_and(|p| p == during) && sys::set_plan(before) { log(s, "Mode d'alimentation d'origine rétabli après un arrêt brutal"); }
    }
    let _ = std::fs::remove_file(journal());
}

fn log(s: &Mutex<Shared>, m: impl Into<String>) {
    let mut s = s.lock().unwrap();
    s.log.push_front(m.into());
    s.log.truncate(60);
}

/// Un passage de surveillance. Renvoie vrai si l'état a changé.
fn tick(cfg: &Mutex<Config>, s: &Mutex<Shared>, run: &mut Option<Running>) -> bool {
    let cfg = cfg.lock().unwrap().clone();
    let manual = s.lock().unwrap().manual;
    let procs = sys::processes();
    if let Some(r) = run {
        let keep = match r.pid { Some(p) => cfg.auto_session && procs.iter().any(|x| x.0 == p), None => manual };
        if keep {
            // Un programme lancé pendant la partie est calmé à son tour.
            if r.calm && r.seen.elapsed() > Duration::from_secs(20) { r.seen = Instant::now(); r.calm_down(&cfg); }
            return false;
        }
        end(run.take().unwrap(), s);
        return true;
    }
    let found = cfg.auto_session.then(|| {
        let all = games::all(&cfg);
        procs.iter().find_map(|(pid, n)| all.iter().find(|p| p.is_running(*pid, n)).map(|p| (*pid, p.clone())))
    }).flatten();
    let (pid, profile) = match found {
        Some((pid, p)) => (Some(pid), p),
        None if manual => (None, Profile { name: "Session manuelle".into(), ..Default::default() }),
        None => return false,
    };
    *run = Some(begin(pid, &profile, &cfg, s));
    true
}

fn begin(pid: Option<u32>, p: &Profile, cfg: &Config, s: &Mutex<Shared>) -> Running {
    let mut notes = vec![];
    let mut r = Running { pid, plan: None, set: None, timer: false, calm: false, eco: vec![], tuned: None, seen: Instant::now() };

    if let Some(want) = sys::wanted_plan(p.power.unwrap_or(cfg.power)) {
        (r.plan, r.set) = (sys::active_plan(), Some(want.clone()));
        if r.save() && sys::set_plan(want.clone()) { notes.push(format!("Alimentation : {}", sys::plan_name(want).unwrap_or_default())); } else { (r.plan, r.set) = (None, None); }
    }
    if cfg.timer && p.timer && sys::timer_is_global() && sys::timer_on() { r.timer = true; notes.push("Minuterie système : 0,5 ms".into()); }
    if cfg.eco_background && p.eco {
        r.calm = true;
        let n = r.calm_down(cfg);
        if n > 0 { notes.push(format!("{n} processus d'arrière-plan calmés")); }
    }
    if let Some(pid) = pid {
        let path = sys::process_path(pid);
        let found = path.as_deref().and_then(games::anticheat_near);
        if p.protected || found.is_some() {
            notes.push(format!("{} : processus du jeu laissé intact", found.unwrap_or(&p.anticheat)));
        } else if path.is_none() {
            notes.push("Chemin du jeu illisible : processus laissé intact".into());
        } else {
            let (n, t) = sys::tune_game(pid, p.priority, p.cores);
            notes.extend(n);
            r.tuned = t;
        }
        // Préférences de Windows (registre utilisateur) : ne touchent pas au processus.
        if let Some(path) = path { notes.extend(sys::set_exe_prefs(&path, p.high_gpu, p.fso_off)); }
    }
    if notes.is_empty() { notes.push("Rien à changer : le système est déjà bien réglé".into()); }
    log(s, format!("Session : {}", p.name));
    for n in notes.iter() { log(s, format!("   {n}")); }
    s.lock().unwrap().active = Some(Active { game: p.name.clone(), since: Instant::now(), notes });
    r
}

fn end(r: Running, s: &Mutex<Shared>) {
    sys::eco_off(r.eco);
    // Utile quand on ferme RizBoost alors que le jeu tourne encore.
    if let Some(t) = r.tuned { sys::untune_game(t); }
    if r.timer { sys::timer_off(); }
    if let (Some(before), Some(set)) = (r.plan, r.set) && sys::active_plan().is_some_and(|p| p == set) { sys::set_plan(before); }
    let _ = std::fs::remove_file(journal());
    let a = s.lock().unwrap().active.take();
    if let Some(a) = a { log(s, format!("Fin de session : {} ({} min), réglages d'origine rétablis", a.game, a.since.elapsed().as_secs() / 60)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn voix_et_peripheriques_proteges() {
        for n in ["Discord.exe", "obs64.exe", "Steam.exe", "RTSS.exe", "LGHUB_agent.exe", "vgtray.exe"] { assert!(never_slow(n), "{n}"); }
        for n in ["brave.exe", "OneDrive.exe", "javaw.exe", "steamwebhelper.exe"] { assert!(!never_slow(n), "{n}"); }
    }
    /// Un ancien fichier de session, sans liste éco, reste lisible.
    #[test] fn ancien_journal() { let j: Journal = serde_json::from_str("{\"before\":null,\"during\":null}").unwrap(); assert!(j.eco.is_empty()); }
}
