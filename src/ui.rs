use crate::{bench::{self, Stats}, clean, diag::{self, Level}, games::{self, Cores, Installed, Priority, Profile}, session::Engine, store::{Config, Power}, sys, theme::{self, *}, tweaks::{self, Action, Evidence, Status, Tweak}, update::{self, Update}};
use eframe::egui::{self, Align, Button, Frame, Label, Layout, Margin, RichText, Ui, vec2};
use std::{path::PathBuf, sync::{Arc, Mutex, mpsc}, time::Duration};

mod storage;
use storage::Storage;

#[derive(Clone, Copy, PartialEq)]
enum Tab { Home, Games, Fps, Ram, Clean, Diag, Bench, Myths, Settings }
const TABS: [(Tab, Icon, &str); 9] = [(Tab::Home, Icon::Home, "Accueil"), (Tab::Games, Icon::Games, "Jeux"), (Tab::Fps, Icon::Fps, "FPS"), (Tab::Ram, Icon::Ram, "Mémoire"), (Tab::Clean, Icon::Disk, "Stockage"),
    (Tab::Diag, Icon::Diag, "Diagnostic"), (Tab::Bench, Icon::Bench, "Mesurer"), (Tab::Myths, Icon::Myths, "Idées reçues"), (Tab::Settings, Icon::Options, "Options")];

struct Mem { used: u64, total: u64, apps: Vec<sys::AppMem>, startup: Vec<sys::Startup> }
struct Overview { summary: Vec<(&'static str, String, String)>, ram: (u64, u64), drives: Vec<crate::disks::Drive> }

enum Msg {
    Tweaks(Vec<(Tweak, Status)>), TweaksDone(Result<(), String>, bool), Diag(Vec<diag::Item>), Games(Vec<(Installed, Option<PathBuf>, Option<&'static str>)>),
    Scan(Vec<clean::Target>), Cleaned(u64, usize, Option<String>), Mem(Mem), Overview(Overview), Update(Result<Option<Update>, String>, bool), Installed(Result<String, String>), Sleep(f64, f64),
    Mapped(PathBuf, Option<crate::disks::Map>), GameSizes(Vec<crate::disks::GameSize>), Packed(String, crate::disks::GameSize, bool), Trimmed(String, Result<(), String>),
}

enum Upd { Checking, UpToDate, Available(Update), Installing(String), Ready(String), Error(String) }

pub struct App {
    cfg: Arc<Mutex<Config>>, engine: Engine, tx: mpsc::Sender<Msg>, rx: mpsc::Receiver<Msg>, tab: Tab,
    tweaks: Vec<(Tweak, Status)>, busy: bool, reboot: bool, notice: Option<(bool, String)>,
    diag: Option<Vec<diag::Item>>, installed: Option<Vec<(Installed, Option<PathBuf>, Option<&'static str>)>>,
    search: String, selected: Option<String>, edit: Option<Profile>, picker: Option<Vec<String>>, confirm_max: bool,
    captures: [Option<Stats>; 2], slot: usize, path: String, sleep: Option<(f64, f64)>, sleeping: bool,
    scan: Option<Vec<clean::Target>>, scanning: bool, confirm_clean: bool,
    mem: Option<Mem>, over: Option<Overview>, confirm_close: Option<(String, Vec<u32>, u64)>,
    upd: Upd, autostart: bool, eco_text: String, keep_text: String, st: Storage,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, minimized: bool) -> Self {
        theme::init(&cc.egui_ctx);
        sys::dark_title();
        if minimized { cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)); }
        let cfg = Arc::new(Mutex::new(Config::load()));
        let ctx = cc.egui_ctx.clone();
        let engine = Engine::start(cfg.clone(), move || ctx.request_repaint());
        let (tx, rx) = mpsc::channel();
        let (eco_text, keep_text) = { let c = cfg.lock().unwrap(); (c.eco_list.join("\n"), c.eco_keep.join("\n")) };
        let a = Self { cfg, engine, tx, rx, tab: Tab::Home, tweaks: vec![], busy: true, reboot: false, notice: None, diag: None, installed: None,
            search: String::new(), selected: None, edit: None, picker: None, confirm_max: false, captures: [None, None], slot: 0, path: String::new(), sleep: None, sleeping: false,
            scan: None, scanning: true, confirm_clean: false, mem: None, over: None, confirm_close: None, upd: Upd::Checking, autostart: sys::autostart(), eco_text, keep_text, st: Storage::default() };
        a.refresh(&cc.egui_ctx);
        a.job(&cc.egui_ctx, || Msg::Diag(diag::run()));
        a.overview(&cc.egui_ctx);
        a.scan_disk(&cc.egui_ctx);
        a.job(&cc.egui_ctx, || Msg::Games(games::installed().into_iter().map(|g| { let e = games::main_exe(&g.dir); let ac = e.as_deref().and_then(games::anticheat_near); (g, e, ac) }).collect()));
        a.job(&cc.egui_ctx, || Msg::Update(update::check(), true));
        a
    }

    fn job(&self, ctx: &egui::Context, f: impl FnOnce() -> Msg + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || { let _ = tx.send(f()); ctx.request_repaint(); });
    }
    fn overview(&self, ctx: &egui::Context) { self.job(ctx, || Msg::Overview(Overview { summary: sys::summary(), ram: sys::ram(), drives: sys::drives() })); }
    fn scan_disk(&self, ctx: &egui::Context) { self.job(ctx, || Msg::Scan(clean::scan())); }
    fn scan_mem(&self, ctx: &egui::Context, wait: u64) {
        let games = games::all(&self.cfg.lock().unwrap());
        self.job(ctx, move || {
            std::thread::sleep(Duration::from_millis(wait));
            let (used, total) = sys::ram();
            Msg::Mem(Mem { used, total, apps: sys::apps(|n| games.iter().any(|g| g.protected && g.matches(n))), startup: sys::startup() })
        });
    }
    fn go(&mut self, ctx: &egui::Context, t: Tab) {
        (self.tab, self.notice) = (t, None);
        match t { Tab::Ram => self.scan_mem(ctx, 0), Tab::Home | Tab::Clean => self.overview(ctx), _ => {} }
    }
    fn refresh(&self, ctx: &egui::Context) { self.job(ctx, || Msg::Tweaks(sys::TWEAKS.iter().map(|t| (*t, sys::status(t.id))).collect())); }

    fn run_tweaks(&mut self, ctx: &egui::Context, action: Action, ids: Vec<&'static str>) {
        if ids.is_empty() { self.notice = Some((true, "Tout est déjà en place.".into())); return; }
        (self.busy, self.notice) = (true, None);
        let reboot = ids.iter().any(|i| tweaks::find(i).is_some_and(|t| t.reboot));
        self.job(ctx, move || Msg::TweaksDone(tweaks::run(action, &ids), reboot));
    }
    /// Réglages encore inactifs qui répondent au critère.
    fn missing(&self, f: impl Fn(&Tweak) -> bool) -> Vec<&'static str> {
        self.tweaks.iter().filter(|(t, s)| *s == Status::Inactive && f(t)).map(|(t, _)| t.id).collect()
    }
    fn managed(&self) -> Vec<&'static str> { self.tweaks.iter().filter(|(_, s)| *s == Status::Active { managed: true }).map(|(t, _)| t.id).collect() }

    fn change(&mut self, f: impl FnOnce(&mut Config)) {
        let mut c = self.cfg.lock().unwrap();
        f(&mut c);
        if let Err(e) = c.save() { self.notice = Some((false, format!("Enregistrement impossible : {e}"))); }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Tweaks(v) => { self.tweaks = v; self.busy = false; }
                Msg::TweaksDone(r, reboot) => {
                    match r { Ok(()) => { self.reboot |= reboot; self.notice = Some((true, "C'est fait.".into())); } Err(e) => self.notice = Some((false, e)) }
                    self.refresh(ctx);
                }
                Msg::Diag(d) => self.diag = Some(d),
                Msg::Games(g) => self.installed = Some(g),
                Msg::Scan(s) => { self.scan = Some(s); self.scanning = false; }
                Msg::Cleaned(b, n, err) => {
                    let skipped = if n > 0 { format!(" {n} fichiers en cours d'utilisation ont été laissés.") } else { String::new() };
                    self.notice = Some(match err { None => (true, format!("{} libérés.{skipped}", clean::human(b))), Some(e) => (false, format!("{} libérés.{skipped} {e}", clean::human(b))) });
                    self.scan_disk(ctx);
                    self.overview(ctx);
                }
                Msg::Mem(m) => self.mem = Some(m),
                Msg::Overview(o) => self.over = Some(o),
                Msg::Update(r, silent) => match r {
                    Ok(None) => self.upd = Upd::UpToDate,
                    Ok(Some(u)) => { self.upd = Upd::Available(u.clone()); if silent && self.cfg.lock().unwrap().auto_update { self.install(ctx, u); } }
                    Err(e) => self.upd = Upd::Error(e),
                },
                Msg::Installed(r) => self.upd = match r { Ok(v) => Upd::Ready(v), Err(e) => Upd::Error(e) },
                // Une lecture remplacée par une autre entre-temps est ignorée.
                Msg::Mapped(root, m) => if self.st.mapping.as_ref().is_some_and(|x| x.0 == root) && (m.is_some() || self.st.mapping.as_ref().is_some_and(|x| x.1.stop.load(std::sync::atomic::Ordering::Relaxed))) { (self.st.map, self.st.mapping) = (m, None); },
                Msg::GameSizes(g) => self.st.games = Some(g),
                Msg::Trimmed(l, r) => { self.st.working = None; self.notice = Some(match r { Ok(()) => (true, format!("Entretien de {l} terminé.")), Err(e) => (false, e) }); }
                Msg::Packed(n, g, ok) => { self.packed(n, g, ok); self.overview(ctx); }
                Msg::Sleep(a, b) => { self.sleep = Some((a, b)); self.sleeping = false; }
            }
        }
    }
    fn install(&mut self, ctx: &egui::Context, u: Update) {
        self.upd = Upd::Installing(u.version.clone());
        self.job(ctx, move || Msg::Installed(update::install(&u).map(|_| u.version)));
    }
    fn restart(&mut self, ctx: &egui::Context) {
        match std::env::current_exe().and_then(|e| std::process::Command::new(e).arg("--restarted").spawn()) {
            Ok(_) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.notice = Some((false, format!("Redémarrage impossible : {e}. Fermez puis rouvrez RizBoost."))),
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.receive(ctx);
        let dropped = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| !p.as_os_str().is_empty()));
        if let Some(p) = dropped { if self.tab == Tab::Bench { self.load_capture(p); } else { self.add_game(&p); } }
        // Le chrono de session avance ; sinon l'app ne redessine rien.
        if self.engine.shared.lock().unwrap().active.is_some() { ctx.request_repaint_after(Duration::from_secs(20)); }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        theme::background(ui);
        let slot = ui.painter().add(egui::Shape::Noop);
        let side = egui::Panel::left("nav").exact_size(224.0).resizable(false).show_separator_line(false).frame(Frame::NONE.outer_margin(Margin { left: 16, right: 0, top: 16, bottom: 16 }).inner_margin(Margin::symmetric(12, 18))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                theme::badge(ui, Icon::Fps, ACCENT, 38.0);
                ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 0.0; ui.label(strong("RizBoost", 21.0)); ui.label(RichText::new(format!("version {}", env!("CARGO_PKG_VERSION"))).size(12.0).color(MUTED)); });
            });
            ui.add_space(14.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            theme::nav_cursor(ui, TABS.iter().position(|t| t.0 == self.tab).unwrap_or(0), 44.0);
            for (t, i, name) in TABS { if theme::nav(ui, self.tab == t, i, name) { self.go(&ctx, t); } }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                if let Upd::Ready(v) = &self.upd {
                    let v = v.clone();
                    if ui.add(primary(&format!("Redémarrer en {v}"))).clicked() { self.restart(&ctx); }
                    ui.label(RichText::new("Mise à jour installée").size(12.5).color(GOOD));
                }
                if self.reboot { ui.label(RichText::new("Redémarrez le PC pour finir d'appliquer les réglages.").size(12.5).color(ACCENT)); }
            });
        });
        let mut plate = side.response.rect;
        plate.min += vec2(16.0, 16.0);
        plate.max.y -= 16.0;
        ui.painter().set(slot, theme::glass(&ctx, plate, 22, EDGE));
        egui::CentralPanel::default().frame(Frame::NONE.inner_margin(Margin { left: 24, right: 10, top: 20, bottom: 12 })).show(ui, |ui| {
            // Fondu court au changement d'onglet.
            let fade = ctx.animate_bool_with_time(egui::Id::unique(("fade", self.tab as u8)), true, 0.18);
            for (t, ..) in TABS { if t != self.tab { ctx.animate_bool_with_time(egui::Id::unique(("fade", t as u8)), false, 0.0); } }
            ui.set_opacity(fade.max(0.05));
            if let Some((good, m)) = self.notice.clone() {
                Frame::NONE.outer_margin(Margin { right: 14, ..Margin::ZERO }).show(ui, |ui| card_edge(ui, if good { GOOD } else { BAD }.gamma_multiply(0.7), |ui| {
                    ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Fermer").clicked() { self.notice = None; }
                        ui.with_layout(Layout::left_to_right(Align::Center).with_main_wrap(true), |ui| ui.label(m));
                    }));
                }));
            }
            egui::ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).show(ui, |ui| Frame::NONE.inner_margin(Margin { left: 2, right: 16, top: 0, bottom: 12 }).show(ui, |ui| match self.tab {
                Tab::Home => self.home(ui), Tab::Games => self.games(ui), Tab::Fps => self.fps(ui), Tab::Ram => self.ram(ui), Tab::Diag => self.diag_tab(ui),
                Tab::Bench => self.bench_tab(ui), Tab::Clean => self.clean_tab(ui), Tab::Myths => myths(ui), Tab::Settings => self.settings(ui),
            }));
        });
        self.dialogs(&ctx);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) { self.engine.shutdown(); }
}

// ------------------------------------------------------------------- onglets
impl App {
    fn home(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (active, manual, log) = {
            let s = self.engine.shared.lock().unwrap();
            (s.active.as_ref().map(|a| (a.game.clone(), a.since.elapsed().as_secs() / 60, a.notes.clone())), s.manual, s.log.iter().take(14).cloned().collect::<Vec<_>>())
        };
        title(ui, "Accueil", "Lancez un jeu : son profil s'applique tout seul, et tout revient comme avant à la fermeture.");
        let mut all = self.cfg.lock().unwrap().eco_all;
        let was = all;
        card_edge(ui, if active.is_some() { GOOD.gamma_multiply(0.8) } else { EDGE }, |ui| {
            ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if manual { if ui.button("Arrêter la session").clicked() { self.engine.shared.lock().unwrap().manual = false; } }
                else if active.is_none() && ui.button("Démarrer à la main").clicked() { self.engine.shared.lock().unwrap().manual = true; }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    theme::badge(ui, Icon::Games, if active.is_some() { GOOD } else { TEAL }, 52.0);
                    ui.add_space(8.0);
                    ui.vertical(|ui| match &active {
                        Some((g, min, notes)) => {
                            ui.label(strong(g.as_str(), 21.0).color(GOOD));
                            ui.label(RichText::new(format!("Optimisé depuis {min} min")).color(MUTED));
                            for n in notes { ui.label(format!("•  {n}")); }
                        }
                        None => {
                            let auto = self.cfg.lock().unwrap().auto_session;
                            ui.label(strong(if auto { "En attente d'un jeu" } else { "Détection des jeux coupée" }, 21.0));
                            ui.label(RichText::new(if auto { "Gardez RizBoost ouvert ou réduit pendant que vous jouez." } else { "Réactivez-la dans Options, ou démarrez une session à la main." }).color(MUTED));
                        }
                    });
                });
            }));
            if cfg!(windows) {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(i) = theme::segments(ui, "level", &["Équilibré", "Maximum"], all as usize) { all = i == 1; }
                    ui.add_space(6.0);
                    ui.add(Label::new(RichText::new(if all { "En jeu, tous vos programmes ouverts passent au ralenti, sauf la voix, l'enregistrement et les périphériques." } else { "En jeu, seuls les programmes de la liste d'Options passent au ralenti." }).color(MUTED)).wrap());
                });
            }
        });
        if all != was { self.change(|c| c.eco_all = all); }

        let (rec, usable) = (self.missing(|t| t.recommended), self.tweaks.iter().filter(|(t, s)| !matches!(s, Status::Unsupported(_)) && t.evidence != Evidence::Weak).count());
        let done = self.tweaks.iter().filter(|(t, s)| matches!(s, Status::Active { .. }) && t.evidence != Evidence::Weak).count();
        let (used, total) = self.over.as_ref().map_or((0, 0), |o| o.ram);
        let drives = self.over.as_ref().map(|o| o.drives.clone()).unwrap_or_default();
        let (free, disk) = drives.iter().filter(|d| !d.removable()).fold((0, 0), |a, d| (a.0 + d.free, a.1 + d.total));
        let junk: u64 = self.scan.iter().flatten().map(clean::Target::picked).sum();
        let pct = |a: u64, b: u64| if b == 0 { 0.0 } else { a as f32 / b as f32 };
        let mut act = None;
        ui.columns(3, |c| {
            tile(&mut c[0], "FPS", |ui| {
                ring(ui, 132.0, done as f32 / usable.max(1) as f32, &format!("{done}/{usable}"), "réglages actifs", ACCENT);
                ui.add_space(6.0);
                if rec.is_empty() { if ui.button("Voir les réglages").clicked() { act = Some(3); } }
                else if ui.add_enabled(!self.busy, primary(&format!("Optimiser ({})", rec.len()))).clicked() { act = Some(0); }
            });
            tile(&mut c[1], "Mémoire", |ui| {
                ring(ui, 132.0, pct(used, total), &format!("{:.0} %", pct(used, total) * 100.0), "utilisée", heat(pct(used, total)));
                ui.add_space(6.0);
                if ui.button("Voir ce qui consomme").clicked() { act = Some(1); }
            });
            tile(&mut c[2], "Stockage", |ui| {
                ring(ui, 132.0, pct(disk - free, disk), &clean::human(free), "libres en tout", BLUE);
                ui.add_space(6.0);
                if ui.add_enabled(!self.scanning, Button::new(if self.scanning { "Analyse en cours".into() } else { format!("Nettoyer {}", clean::human(junk)) })).clicked() { act = Some(2); }
            });
        });
        ui.add_space(4.0);
        match act { Some(0) => self.run_tweaks(&ctx, Action::Apply, rec), Some(1) => self.go(&ctx, Tab::Ram), Some(2) => self.go(&ctx, Tab::Clean), Some(_) => self.go(&ctx, Tab::Fps), None => {} }

        if let Some(o) = &self.over && !o.summary.is_empty() { ui.columns(o.summary.len(), |c| for (ui, (k, v, d)) in c.iter_mut().zip(&o.summary) { card(ui, |ui| {
            ui.label(RichText::new(*k).size(12.5).color(MUTED));
            ui.add(Label::new(strong(v.as_str(), 16.0)).truncate());
            ui.add(Label::new(RichText::new(d).size(12.5).color(MUTED)).truncate());
        }); }); }
        let mut pick = false;
        for row in drives.chunks(4) { ui.columns(if drives.len() > 3 { 4 } else { 3 }, |c| for (ui, d) in c.iter_mut().zip(row) { pick |= storage::drive_card(ui, d, false); }); }
        if pick { self.go(&ctx, Tab::Clean); }
        if let Some(w) = self.diag.as_ref().map(|d| d.iter().filter(|i| i.level == Level::Warn).count()).filter(|n| *n > 0) {
            let mut open = false;
            card_edge(ui, ACCENT.gamma_multiply(0.7), |ui| {
                ui.label(strong(format!("{w} point{} à corriger à la main", if w > 1 { "s" } else { "" }), 17.0).color(ACCENT));
                ui.label(RichText::new("Souvent plus rentable que tous les réglages de Windows réunis.").color(MUTED));
                open = ui.button("Voir le diagnostic").clicked();
            });
            if open { self.go(&ctx, Tab::Diag); }
        }
        if !log.is_empty() { card(ui, |ui| { ui.label(strong("Journal", 17.0)); for l in log { ui.label(RichText::new(l).color(MUTED)); } }); }
    }

    fn fps(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        title(ui, "FPS", "Réglages permanents et tous annulables : la valeur d'origine est sauvegardée avant chaque changement.");
        let (rec, max, mine) = (self.missing(|t| t.recommended), self.missing(|t| t.evidence != Evidence::Weak), self.managed());
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!self.busy && !rec.is_empty(), primary(&if rec.is_empty() { "Recommandé : en place".into() } else { format!("Appliquer le recommandé ({})", rec.len()) })).clicked() { self.run_tweaks(&ctx, Action::Apply, rec); }
            if ui.add_enabled(!self.busy && !max.is_empty(), Button::new(format!("Aller au maximum ({})", max.len()))).clicked() { self.confirm_max = true; }
            if ui.add_enabled(!self.busy && !mine.is_empty(), Button::new("Tout annuler")).clicked() { self.run_tweaks(&ctx, Action::Revert, mine); }
            if self.busy { ui.spinner(); }
        });
        ui.add_space(8.0);
        let mut todo = None;
        for (name, i, color) in [("Jeu et affichage", Icon::Games, TEAL), ("Noyau", Icon::Code, TEAL), ("Arrière-plan", Icon::Layers, BLUE), ("Système et disques", Icon::Disk, SAND)] {
        let list: Vec<_> = self.tweaks.iter().filter(|(t, _)| tweaks::section(t.id) == name).collect();
        if list.is_empty() { continue; }
        ui.add_space(8.0);
        ui.horizontal(|ui| { theme::badge(ui, i, color, 32.0); ui.label(strong(name, 18.0)); let on = list.iter().filter(|(_, s)| matches!(s, Status::Active { .. })).count(); ui.label(RichText::new(format!("{on} sur {} en place", list.len())).color(MUTED)); });
        ui.add_space(6.0);
        for (t, s) in list {
            card(ui, |ui| ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match s {
                    Status::Inactive => if ui.add_enabled_ui(!self.busy, |ui| theme::switch(ui, false, t.name)).inner.clicked() { todo = Some((Action::Apply, t.id)); },
                    Status::Active { managed: true } => if ui.add_enabled_ui(!self.busy, |ui| theme::switch(ui, true, t.name)).inner.clicked() { todo = Some((Action::Revert, t.id)); },
                    Status::Active { managed: false } => chip(ui, "Déjà en place", GOOD),
                    Status::Unsupported(why) => { ui.label(RichText::new(*why).size(12.5).color(MUTED)); }
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(strong(t.name, 16.0));
                        chip(ui, t.evidence.label(), match t.evidence { Evidence::Proven => GOOD, Evidence::Situational => ACCENT, Evidence::Weak => BAD });
                        let usable = !matches!(s, Status::Unsupported(_));
                        if t.admin && usable { chip(ui, "Administrateur", MUTED); }
                        if t.reboot && usable { chip(ui, "Redémarrage", MUTED); }
                    });
                    ui.label(RichText::new(t.desc).color(MUTED));
                });
            })));
        }
        }
        if let Some((a, id)) = todo { self.run_tweaks(&ctx, a, vec![id]); }
        let n = sys::exe_prefs_count();
        if n > 0 { card(ui, |ui| {
            ui.label(strong("Préférences posées sur des jeux", 16.0));
            ui.label(RichText::new(format!("{n} réglage(s) : carte graphique dédiée ou plein écran classique.")).color(MUTED));
            if ui.button("Tout retirer").clicked() { self.notice = Some(match sys::revert_exe_prefs() { Ok(()) => (true, "Préférences d'origine rétablies.".into()), Err(e) => (false, e) }); }
        }); }
    }

    fn ram(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        title(ui, "Mémoire", "Fermer un programme inutile libère vraiment de la mémoire. Vider le cache de Windows, non : cela fait saccader les jeux.");
        let Some(m) = &self.mem else { ui.spinner(); return };
        let (mut close, mut start, mut again) = (None, None, false);
        card(ui, |ui| ui.horizontal(|ui| {
            let f = m.used as f32 / m.total.max(1) as f32;
            ring(ui, 118.0, f, &format!("{:.0} %", f * 100.0), "utilisée", heat(f));
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.add_space(18.0);
                ui.label(strong(format!("{} sur {}", clean::human(m.used), clean::human(m.total)), 20.0));
                ui.label(RichText::new(if f > 0.85 { "La mémoire est presque pleine : fermez les programmes les plus lourds avant de jouer." } else { "Il reste assez de place pour jouer. Fermer des programmes n'ajoutera pas d'images par seconde." }).color(MUTED));
                again = ui.button("Actualiser").clicked();
            });
        }));
        card(ui, |ui| {
            ui.label(strong("Les plus gourmands", 17.0));
            ui.add_space(4.0);
            let top = m.apps.first().map_or(1, |a| a.bytes.max(1));
            for a in m.apps.iter().take(12) {
                ui.horizontal(|ui| {
                    ui.set_height(34.0);
                    ui.allocate_ui_with_layout(vec2(190.0, 32.0), Layout::left_to_right(Align::Center), |ui| { ui.set_width(190.0); ui.add(Label::new(a.name.trim_end_matches(".exe")).truncate()); });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.allocate_ui_with_layout(vec2(76.0, 32.0), Layout::right_to_left(Align::Center), |ui| { ui.set_width(76.0); if a.closable && ui.button("Fermer").clicked() { close = Some((a.name.clone(), a.pids.clone(), a.bytes)); } });
                        ui.allocate_ui_with_layout(vec2(64.0, 20.0), Layout::right_to_left(Align::Center), |ui| { ui.set_width(64.0); ui.label(strong(clean::human(a.bytes), 14.0)) });
                        bar(ui, a.bytes as f32 / top as f32, BLUE);
                    });
                });
            }
            if cfg!(windows) { ui.label(RichText::new("Les composants de Windows et les programmes sans fenêtre n'ont pas de bouton.").size(12.5).color(MUTED)); }
        });
        if cfg!(windows) { card(ui, |ui| {
            ui.label(strong("Au démarrage de Windows", 17.0));
            ui.label(RichText::new("Un programme coupé ici s'ouvre toujours normalement quand vous le lancez.").color(MUTED));
            ui.add_space(4.0);
            for s in &m.startup { let mut on = s.enabled; if toggle(ui, &mut on, &s.name) { start = Some((s.name.clone(), on)); } }
            if m.startup.is_empty() { ui.label("Aucun programme pour votre compte."); }
            if ui.button("Voir toute la liste dans Windows").clicked() { sys::open("ms-settings:startupapps"); }
        }); }
        if again { self.scan_mem(&ctx, 0); }
        if close.is_some() { self.confirm_close = close; }
        if let Some((n, on)) = start { if let Err(e) = sys::set_startup(&n, on) { self.notice = Some((false, e)); } self.scan_mem(&ctx, 0); }
    }

    fn games(&mut self, ui: &mut Ui) {
        if self.edit.is_some() { return self.editor(ui); }
        title(ui, "Jeux", "Choisissez un jeu pour voir ses conseils et ajuster son profil.");
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Rechercher un jeu").desired_width(240.0));
            if ui.button("Ajouter depuis les programmes ouverts").clicked() {
                let mut v: Vec<String> = sys::processes().into_iter().map(|p| p.1).filter(|n| !cfg!(windows) || n.to_lowercase().ends_with(".exe")).collect();
                v.sort_by_key(|n| n.to_lowercase()); v.dedup();
                self.picker = Some(v);
            }
            ui.label(RichText::new("ou déposez un .exe dans la fenêtre").color(MUTED));
        });
        ui.add_space(8.0);
        let cfg = self.cfg.lock().unwrap().clone();
        let q = self.search.to_lowercase();
        let all: Vec<Profile> = games::all(&cfg).into_iter().filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q)).collect();
        let empty = vec![];
        let inst = self.installed.as_ref().unwrap_or(&empty);
        let is_inst = |p: &Profile| inst.iter().any(|(g, e, _)| (g.steam.is_some() && g.steam == p.steam) || e.as_ref().and_then(|e| e.file_name()).is_some_and(|e| p.matches(&e.to_string_lossy())));
        let (here, others): (Vec<_>, Vec<_>) = all.iter().partition(|p| is_inst(p) || p.id.starts_with("perso-"));
        // Jeux installés sans profil : on propose d'en créer un.
        let unknown: Vec<(String, String, bool, Option<u32>, &'static str)> = inst.iter().filter(|(g, e, _)| q.is_empty() && e.is_some() && !here.iter().any(|p| (g.steam.is_some() && g.steam == p.steam) || p.matches(&e.as_ref().unwrap().file_name().unwrap_or_default().to_string_lossy())))
            .map(|(g, e, ac)| (g.name.clone(), e.as_ref().unwrap().file_name().unwrap_or_default().to_string_lossy().into_owned(), ac.is_some(), g.steam, ac.unwrap_or(""))).collect();
        let mut open = None;
        if self.installed.is_none() { ui.horizontal(|ui| { ui.spinner(); ui.label("Recherche des jeux installés"); }); }
        if !here.is_empty() { section(ui, "Sur ce PC"); for p in here { if game_row(ui, p, self.selected.as_deref() == Some(&p.id), &cfg) { open = Some(p.id.clone()); } self.details(ui, p); } }
        for (name, exe, ac, steam, label) in unknown {
            card(ui, |ui| ui.horizontal(|ui| {
                ui.label(strong(name.as_str(), 15.5));
                ui.label(RichText::new(format!("{exe}, pas encore de profil")).color(MUTED));
                if ui.button("Créer un profil").clicked() { self.edit = Some(Profile { id: games::slug(&name), name: name.clone(), exes: vec![exe.clone()], steam, protected: ac, anticheat: label.into(), ..Default::default() }); }
            }));
        }
        if !others.is_empty() { section(ui, "Autres profils inclus"); for p in others { if game_row(ui, p, self.selected.as_deref() == Some(&p.id), &cfg) { open = Some(p.id.clone()); } self.details(ui, p); } }
        if let Some(id) = open { self.selected = if self.selected.as_ref() == Some(&id) { None } else { Some(id) }; }
    }

    fn details(&mut self, ui: &mut Ui, p: &Profile) {
        if self.selected.as_ref() != Some(&p.id) { return; }
        card(ui, |ui| {
            if p.protected { ui.label(RichText::new(format!("{} : RizBoost ne touche jamais au processus de ce jeu. Seuls l'alimentation, la minuterie et l'arrière-plan changent.", p.anticheat)).color(ACCENT)); }
            else { ui.label(format!("Priorité : {}. Cœurs : {}.", p.priority.label(), p.cores.label())); }
            if !p.linux.is_empty() { ui.label(RichText::new(format!("Sous Linux : {}", p.linux)).color(MUTED)); }
            if !p.tips.is_empty() { ui.add_space(4.0); ui.label(strong("Conseils dans le jeu", 14.5)); for t in &p.tips { ui.label(format!("•  {t}")); } }
            #[cfg(not(windows))]
            { let l = sys::launch_line(); ui.add_space(4.0); ui.label(strong("Options de lancement Steam", 14.5)); ui.horizontal(|ui| { ui.code(&l); if ui.button("Copier").clicked() { ui.ctx().copy_text(l.clone()); } }); }
            ui.add_space(6.0);
            if ui.button("Modifier le profil").clicked() { self.edit = Some(p.clone()); }
        });
    }

    fn editor(&mut self, ui: &mut Ui) {
        let mut p = self.edit.take().unwrap();
        title(ui, &p.name.clone(), "Ce profil s'applique dès que l'un de ces programmes est lancé.");
        let mut keep = true;
        card(ui, |ui| {
            egui::Grid::new("edit").num_columns(2).spacing([18.0, 12.0]).show(ui, |ui| {
                ui.label("Nom"); ui.add(egui::TextEdit::singleline(&mut p.name).desired_width(320.0)); ui.end_row();
                ui.label("Programmes"); let mut e = p.exes.join(", "); if ui.add(egui::TextEdit::singleline(&mut e).desired_width(320.0)).changed() { p.exes = e.split(',').map(|s| s.trim_start().to_string()).collect(); } ui.end_row();
                ui.label("Anti-cheat"); if toggle(ui, &mut p.protected, "Ce jeu a un anti-cheat : ne pas toucher à son processus") { p.anticheat = if p.protected { "Anti-cheat".into() } else { String::new() }; } ui.end_row();
                if cfg!(windows) {
                    ui.label("Priorité"); ui.add_enabled_ui(!p.protected, |ui| egui::ComboBox::from_id_salt("prio").width(320.0).selected_text(p.priority.label()).show_ui(ui, |ui| for v in Priority::ALL { ui.selectable_value(&mut p.priority, v, v.label()); })); ui.end_row();
                    ui.label("Cœurs"); ui.add_enabled_ui(!p.protected, |ui| egui::ComboBox::from_id_salt("cores").width(320.0).selected_text(p.cores.label()).show_ui(ui, |ui| for v in Cores::ALL { ui.selectable_value(&mut p.cores, v, v.label()); })); ui.end_row();
                }
                ui.label("Alimentation"); egui::ComboBox::from_id_salt("power").width(320.0).selected_text(p.power.map_or("Comme dans Options", Power::label)).show_ui(ui, |ui| { ui.selectable_value(&mut p.power, None, "Comme dans Options"); for v in Power::ALL { ui.selectable_value(&mut p.power, Some(v), v.label()); } }); ui.end_row();
                if cfg!(windows) {
                    ui.label("Pendant le jeu"); ui.vertical(|ui| {
                        toggle(ui, &mut p.timer, "Minuterie précise (si activée dans FPS)");
                        toggle(ui, &mut p.eco, "Arrière-plan calmé");
                        toggle(ui, &mut p.high_gpu, "Imposer la carte graphique dédiée");
                        toggle(ui, &mut p.fso_off, "Couper les optimisations plein écran (vieux jeux DX9 à DX11)");
                    }); ui.end_row();
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let ok = !p.name.trim().is_empty() && p.exes.iter().any(|e| !e.trim().is_empty());
                if ui.add_enabled(ok, primary("Enregistrer")).clicked() {
                    p.exes = p.exes.iter().map(|e| e.trim().to_string()).filter(|e| !e.is_empty() && e != "*").collect();
                    let q = p.clone(); self.selected = Some(q.id.clone());
                    self.change(|c| { c.profiles.insert(q.id.clone(), q); }); keep = false;
                }
                if ui.button("Fermer sans enregistrer").clicked() { keep = false; }
                let known = self.cfg.lock().unwrap().profiles.contains_key(&p.id);
                if known && ui.button(if p.id.starts_with("perso-") { "Supprimer le profil" } else { "Revenir au profil d'origine" }).clicked() { let id = p.id.clone(); self.change(|c| { c.profiles.remove(&id); }); keep = false; }
            });
        });
        if keep { self.edit = Some(p); }
    }

    fn add_game(&mut self, path: &std::path::Path) {
        let Some(exe) = path.file_name().map(|n| n.to_string_lossy().to_string()) else { return };
        if cfg!(windows) && !exe.to_lowercase().ends_with(".exe") { self.notice = Some((false, "Déposez le fichier .exe du jeu, pas un raccourci.".into())); return; }
        let ac = games::anticheat_near(path);
        self.new_profile(exe, ac);
    }
    fn new_profile(&mut self, exe: String, ac: Option<&str>) {
        self.tab = Tab::Games;
        let cfg = self.cfg.lock().unwrap().clone();
        let stem = exe.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
        self.edit = Some(games::all(&cfg).into_iter().find(|p| p.matches(&exe)).unwrap_or_else(|| Profile { id: games::slug(&stem), name: stem, exes: vec![exe], protected: ac.is_some(), anticheat: ac.unwrap_or("").into(), ..Default::default() }));
    }

    fn diag_tab(&mut self, ui: &mut Ui) {
        title(ui, "Diagnostic", "Ce que RizBoost ne peut pas régler seul, mais qui compte souvent le plus.");
        if ui.button("Relancer").clicked() { self.diag = None; self.job(ui.ctx(), || Msg::Diag(diag::run())); }
        ui.add_space(6.0);
        let Some(d) = &self.diag else { ui.spinner(); return };
        for i in d {
            card(ui, |ui| {
                let (c, tag) = match i.level { Level::Warn => (ACCENT, "À corriger"), Level::Info => (MUTED, "Info"), Level::Ok => (GOOD, "Bon") };
                ui.horizontal(|ui| {
                    theme::badge(ui, match i.level { Level::Warn => Icon::Alert, Level::Info => Icon::Diag, Level::Ok => Icon::Fps }, c, 40.0);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| { ui.label(strong(i.title.as_str(), 16.0)); chip(ui, tag, c); });
                        ui.label(RichText::new(&i.detail).color(MUTED));
                        if let Some((name, target)) = i.link && ui.button(name).clicked() { sys::open(target); }
                    });
                });
            });
        }
    }

    fn load_capture(&mut self, p: PathBuf) {
        match bench::read(&p) { Ok(s) => { self.captures[self.slot] = Some(s); self.slot = 1 - self.slot; self.notice = None; } Err(e) => self.notice = Some((false, format!("{} : {e}", p.display()))) }
    }
    fn bench_tab(&mut self, ui: &mut Ui) {
        title(ui, "Mesurer", "La seule façon de savoir si un réglage aide sur votre PC : comparer deux captures de la même scène.");
        card(ui, |ui| {
            ui.label("Enregistrez une minute de jeu avec CapFrameX ou PresentMon (Windows), ou MangoHud (Linux), avant puis après un changement. Déposez ensuite les fichiers CSV dans la fenêtre.");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (i, n) in ["Avant", "Après"].iter().enumerate() { ui.radio_value(&mut self.slot, i, *n); }
                ui.add(egui::TextEdit::singleline(&mut self.path).hint_text("ou collez le chemin du CSV").desired_width(300.0));
                if ui.add_enabled(!self.path.trim().is_empty(), Button::new("Charger")).clicked() { let p = PathBuf::from(self.path.trim().trim_matches('"')); self.path.clear(); self.load_capture(p); }
            });
        });
        if self.captures.iter().any(Option::is_some) { card(ui, |ui| {
            let [a, b] = &self.captures;
            egui::Grid::new("cmp").num_columns(4).spacing([34.0, 10.0]).show(ui, |ui| {
                for h in ["", "Avant", "Après", "Écart"] { ui.label(RichText::new(h).color(MUTED)); } ui.end_row();
                let rows: [(&str, fn(&Stats) -> f64, &str, bool); 4] = [("Moyenne", |s| s.avg, "i/s", true), ("1 % les plus lentes", |s| s.low1, "i/s", true), ("0,1 % les plus lentes", |s| s.low01, "i/s", true), ("Pire image", |s| s.worst_ms, "ms", false)];
                for (name, f, unit, up) in rows {
                    ui.label(name);
                    for s in [a, b] { ui.label(RichText::new(s.as_ref().map_or("–".into(), |s| format!("{:.1} {unit}", f(s)).replace('.', ","))).size(16.0).strong()); }
                    if let (Some(a), Some(b)) = (a, b) {
                        let d = (f(b) / f(a) - 1.0) * 100.0;
                        let c = if d.abs() < 3.0 { MUTED } else if (d > 0.0) == up { GOOD } else { BAD };
                        ui.label(RichText::new(format!("{d:+.1} %").replace('.', ",")).strong().color(c));
                    }
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Sous 3 %, l'écart se confond avec les variations d'une partie à l'autre : refaites trois captures avant de conclure.").color(MUTED));
            if ui.button("Effacer").clicked() { self.captures = [None, None]; self.slot = 0; }
        }); }
        card(ui, |ui| {
            ui.label(strong("Précision de la minuterie", 16.0));
            ui.label(RichText::new("Durée réelle d'une attente demandée de 1 ms. Proche de 1 : précis. Autour de 15 : minuterie par défaut de Windows.").color(MUTED));
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.sleeping, Button::new("Mesurer")).clicked() { self.sleeping = true; self.job(ui.ctx(), || { let (a, b) = bench::sleep_test(); Msg::Sleep(a, b) }); }
                if self.sleeping { ui.spinner(); } else if let Some((m, w)) = self.sleep { ui.label(RichText::new(format!("{m:.2} ms en général, {w:.2} ms au pire").replace('.', ",")).strong()); }
            });
        });
    }

    fn settings(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        title(ui, "Options", "");
        let mut c = self.cfg.lock().unwrap().clone();
        let mut changed = false;
        card(ui, |ui| {
            ui.label(strong("Sessions de jeu", 17.0));
            changed |= toggle(ui, &mut c.auto_session, "Détecter les jeux et appliquer leur profil");
            if cfg!(windows) {
                changed |= toggle(ui, &mut c.timer, "Minuterie à 0,5 ms pendant le jeu (demande le réglage « Minuterie précise »)");
                changed |= toggle(ui, &mut c.eco_background, "Calmer l'arrière-plan pendant le jeu");
            }
            ui.horizontal(|ui| { ui.label("Alimentation pendant le jeu"); egui::ComboBox::from_id_salt("gpower").width(260.0).selected_text(c.power.label()).show_ui(ui, |ui| for v in Power::ALL { changed |= ui.selectable_value(&mut c.power, v, v.label()).changed(); }); });
            if toggle(ui, &mut self.autostart, "Lancer RizBoost réduit à l'ouverture de session") && let Err(e) = sys::set_autostart(self.autostart) { self.autostart = !self.autostart; self.notice = Some((false, e)); }
        });
        if cfg!(windows) { card(ui, |ui| {
            ui.label(strong("Arrière-plan pendant le jeu", 17.0));
            changed |= toggle(ui, &mut c.eco_all, "Calmer tous les programmes ouverts, pas seulement la liste");
            ui.label(RichText::new("Un nom par ligne. La voix, l'enregistrement, les périphériques et les anti-cheats connus ne sont jamais ralentis.").color(MUTED));
            ui.add_space(4.0);
            let lines = |t: &str| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>();
            ui.columns(2, |u| {
                u[0].label("Toujours calmés");
                if u[0].add(egui::TextEdit::multiline(&mut self.eco_text).desired_rows(7).desired_width(f32::INFINITY)).changed() { c.eco_list = lines(&self.eco_text); changed = true; }
                u[1].label("Jamais calmés");
                if u[1].add(egui::TextEdit::multiline(&mut self.keep_text).hint_text("exemple : mon-serveur.exe").desired_rows(7).desired_width(f32::INFINITY)).changed() { c.eco_keep = lines(&self.keep_text); changed = true; }
            });
        }); }
        card(ui, |ui| {
            ui.label(strong("Mises à jour", 17.0));
            changed |= toggle(ui, &mut c.auto_update, "Installer automatiquement les nouvelles versions depuis GitHub");
            let mut act = None;
            match &self.upd {
                Upd::Checking => { ui.horizontal(|ui| { ui.spinner(); ui.label("Vérification"); }); }
                Upd::UpToDate => { ui.label(RichText::new("Vous avez la dernière version.").color(GOOD)); }
                Upd::Available(u) => { ui.label(format!("Version {} disponible.", u.version)); if !u.notes.trim().is_empty() { ui.label(RichText::new(u.notes.trim()).color(MUTED)); }
                    if ui.add(primary("Installer")).clicked() { act = Some(u.clone()); } }
                Upd::Installing(v) => { ui.horizontal(|ui| { ui.spinner(); ui.label(format!("Installation de la version {v}")); }); }
                Upd::Ready(v) => { ui.label(RichText::new(format!("Version {v} installée. Elle démarrera au prochain lancement.")).color(GOOD)); }
                Upd::Error(e) => { ui.label(RichText::new(format!("Mise à jour impossible : {e}")).color(BAD)); }
            }
            if let Some(u) = act { self.install(&ctx, u); }
            ui.horizontal(|ui| {
                if !matches!(self.upd, Upd::Checking | Upd::Installing(_) | Upd::Ready(_)) && ui.button("Vérifier maintenant").clicked() { self.upd = Upd::Checking; self.job(&ctx, || Msg::Update(update::check(), false)); }
                if ui.button("Page GitHub").clicked() { sys::open(&format!("https://github.com/{}", update::REPO)); }
            });
        });
        if changed { self.change(|x| *x = c); }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.confirm_max {
            let ids = self.missing(|t| t.evidence != Evidence::Weak);
            let r = egui::Modal::new(egui::Id::unique("max")).frame(theme::dialog()).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(strong("Appliquer tous les réglages utiles", 18.0));
                ui.add_space(4.0);
                for t in ids.iter().filter_map(|i| tweaks::find(i)) { ui.label(format!("•  {}", t.name)); }
                ui.add_space(4.0);
                ui.label(RichText::new("Leur effet dépend du PC et des jeux : mesurez avant et après. Certains demandent les droits administrateur et un redémarrage. Ceux dont le gain n'est pas prouvé ne sont pas inclus.").color(MUTED));
                ui.add_space(8.0);
                ui.horizontal(|ui| (ui.add(primary("Appliquer")).clicked(), ui.button("Annuler").clicked())).inner
            });
            if r.inner.0 { self.run_tweaks(ctx, Action::Apply, ids); }
            if r.inner.0 || r.inner.1 || r.should_close() { self.confirm_max = false; }
        }
        self.clean_dialog(ctx);
        self.storage_dialog(ctx);
        if let Some((name, pids, bytes)) = self.confirm_close.clone() {
            let r = egui::Modal::new(egui::Id::unique("close")).frame(theme::dialog()).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(strong(format!("Fermer {} ?", name.trim_end_matches(".exe")), 19.0));
                ui.label(RichText::new(format!("Libère environ {}. Le programme peut vous demander d'enregistrer. Certains se réduisent seulement près de l'horloge.", clean::human(bytes))).color(MUTED));
                ui.add_space(8.0);
                ui.horizontal(|ui| (ui.add(primary("Fermer")).clicked(), ui.button("Annuler").clicked())).inner
            });
            if r.inner.0 { sys::close_app(&pids); self.scan_mem(ctx, 1500); }
            if r.inner.0 || r.inner.1 || r.should_close() { self.confirm_close = None; }
        }
        if let Some(list) = self.picker.take() {
            let mut choice = None;
            let r = egui::Modal::new(egui::Id::unique("pick")).frame(theme::dialog()).show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(strong("Quel programme est le jeu ?", 18.0));
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| for n in &list { if ui.selectable_label(false, n).clicked() { choice = Some(n.clone()); } });
                ui.button("Annuler").clicked()
            });
            if let Some(n) = choice {
                let ac = sys::processes().into_iter().find(|p| p.1 == n).and_then(|p| sys::process_path(p.0)).and_then(|p| games::anticheat_near(&p));
                self.new_profile(n, ac);
            } else if !r.inner && !r.should_close() { self.picker = Some(list); }
        }
    }
}

// --------------------------------------------------------------- petits blocs
fn myths(ui: &mut Ui) {
    title(ui, "Idées reçues", "Des réglages très partagés que RizBoost n'applique pas, et pourquoi.");
    for (t, d) in diag::MYTHS { card(ui, |ui| { ui.label(strong(*t, 16.0)); ui.label(RichText::new(*d).color(MUTED)); }); }
}
fn game_row(ui: &mut Ui, p: &Profile, open: bool, cfg: &Config) -> bool {
    let mut s = p.name.clone();
    if cfg.profiles.contains_key(&p.id) && !p.id.starts_with("perso-") { s += "  (modifié)"; }
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &s));
    let h = ui.ctx().animate_bool(resp.id, resp.hovered());
    let q = ui.painter();
    if ui.is_rect_visible(r) { q.add(theme::plate(ui.ctx(), r, 14, if open || resp.has_focus() { ACCENT } else { white(30 + (50.0 * h) as u8) })); }
    if h > 0.0 { q.rect_filled(r, 14, white((14.0 * h) as u8)); }
    q.text(r.left_center() + vec2(18.0, 0.0), egui::Align2::LEFT_CENTER, s, bold(15.0), if open { ACCENT } else { TEXT });
    q.text(r.right_center() - vec2(18.0, 0.0), egui::Align2::RIGHT_CENTER, if p.protected { p.anticheat.as_str() } else { "sans anti-cheat" }, egui::FontId::proportional(12.5), MUTED);
    resp.clicked()
}
fn tile(ui: &mut Ui, name: &str, f: impl FnOnce(&mut Ui)) { card(ui, |ui| ui.vertical_centered(|ui| { ui.label(strong(name, 16.0)); ui.add_space(4.0); f(ui); })); }
fn title(ui: &mut Ui, t: &str, sub: &str) {
    ui.label(strong(t, 28.0));
    if !sub.is_empty() { ui.label(RichText::new(sub).color(MUTED)); }
    ui.add_space(12.0);
}
fn section(ui: &mut Ui, t: &str) { ui.add_space(8.0); ui.label(RichText::new(t).color(MUTED)); }
