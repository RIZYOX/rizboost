//! Onglet Stockage : disques, nettoyage détaillé, carte de l'espace, taille des jeux.
use super::*;
use crate::{clean::{Kind, Pic, Target, ago, human}, disks::{self, Drive, GameSize, Map, Media, Node, Progress, drive_of}};
use eframe::egui::{Color32, FontId, Rect, Sense, Stroke, StrokeKind, pos2};
use std::{path::Path, sync::atomic::Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum View { #[default] Clean, Map, Games }

#[derive(Default)]
pub struct Storage {
    view: View,
    /// Catégorie dépliée, et si on montre toutes ses provenances.
    open: Option<(&'static str, bool)>,
    pub map: Option<Map>,
    pub mapping: Option<(PathBuf, Arc<Progress>)>,
    /// Dossiers traversés dans la carte.
    trail: Vec<usize>,
    pub games: Option<Vec<GameSize>>,
    pub working: Option<String>,
    confirm: Option<(String, PathBuf, bool)>,
}

pub fn media_icon(m: Media) -> (Icon, Color32) { match m { Media::Nvme => (Icon::Fps, TEAL), Media::Ssd => (Icon::Layers, BLUE), Media::Hdd => (Icon::Disk, SAND), Media::Usb => (Icon::Usb, MUTED), Media::Unknown => (Icon::Disk, MUTED) } }
fn pic(p: Pic) -> (Icon, Color32) {
    match p {
        Pic::Temp => (Icon::File, ACCENT), Pic::Crash => (Icon::Alert, BAD), Pic::Windows => (Icon::Windows, BLUE), Pic::Web => (Icon::Globe, TEAL), Pic::Chat => (Icon::Chat, BLUE),
        Pic::Shader => (Icon::Layers, SAND), Pic::Launcher => (Icon::Games, GOOD), Pic::Driver => (Icon::Box, SAND), Pic::Code => (Icon::Code, TEAL), Pic::Trash => (Icon::Trash, MUTED),
    }
}
/// « C: Système », « E: HDD ».
pub fn drive_name(d: &Drive) -> String { let n = if d.system { "Système" } else { d.label.as_str() }; if n.is_empty() { d.letter() } else { format!("{}  {n}", d.letter()) } }

/// Carte d'un disque. Renvoie vrai si on clique dessus.
pub fn drive_card(ui: &mut Ui, d: &Drive, on: bool) -> bool {
    let (i, c) = media_icon(d.media);
    let slot = ui.painter().add(egui::Shape::Noop);
    let r = Frame::NONE.inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            badge(ui, i, c, 34.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(Label::new(strong(drive_name(d), 15.0)).truncate());
                ui.add(Label::new(RichText::new(if d.model.is_empty() { d.media.label().into() } else { format!("{}, {}", d.media.label(), d.model) }).size(12.0).color(MUTED)).truncate());
            });
        });
        ui.add_space(4.0);
        let part = ui.ctx().animate_value_with_time(egui::Id::unique(("drive", d.letter())), d.used(), 0.7);
        bar(ui, part, heat(d.used()));
        ui.label(RichText::new(format!("{} libres sur {}", human(d.free), human(d.total))).size(12.5).color(MUTED));
    }).response.rect;
    let resp = ui.interact(r, egui::Id::unique(("drive-card", d.letter())), Sense::click()).on_hover_text("Voir ce qui prend la place");
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, drive_name(d)));
    let edge = if on || resp.has_focus() { ACCENT } else { EDGE };
    ui.painter().set(slot, egui::Shape::Vec(vec![theme::glass(ui.ctx(), r, 16, edge), theme::spotlight(ui.ctx(), r, 16)]));
    ui.add_space(6.0);
    resp.clicked()
}

impl App {
    pub(super) fn clean_tab(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        title(ui, "Stockage", "Tous vos disques. Libérer de la place n'ajoute pas d'images par seconde, sauf sur un disque presque plein.");
        let drives = self.over.as_ref().map(|o| o.drives.clone()).unwrap_or_default();
        let shown = self.st.mapping.as_ref().map(|m| m.0.clone()).or_else(|| self.st.map.as_ref().map(|m| m.root.clone())).filter(|_| self.st.view == View::Map);
        let mut go = None;
        let per = if ui.available_width() > 1000.0 { 4 } else { 3 };
        for row in drives.chunks(per) { ui.columns(per, |c| for (ui, d) in c.iter_mut().zip(row) { if drive_card(ui, d, shown.as_ref() == Some(&d.root)) { go = Some(d.clone()); } }); }
        if let Some(d) = go { self.start_map(&ctx, &d); }
        ui.add_space(4.0);
        const V: [View; 3] = [View::Clean, View::Map, View::Games];
        let on = V.iter().position(|v| *v == self.st.view).unwrap_or(0);
        if let Some(i) = theme::segments(ui, "storage", &["Nettoyer", "Ce qui prend la place", "Jeux"], on) { self.st.view = V[i]; if V[i] == View::Games && self.st.games.is_none() { self.size_games(&ctx); } }
        ui.add_space(10.0);
        match self.st.view { View::Clean => self.clean_view(ui), View::Map => self.map_view(ui, &drives), View::Games => self.games_view(ui, &drives) }
    }

    fn clean_view(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let total: u64 = self.scan.iter().flatten().map(Target::picked).sum();
        let any = self.scan.iter().flatten().any(Target::ready);
        ui.horizontal(|ui| {
            let t = if total == 0 && any { "Nettoyer".into() } else { format!("Nettoyer {}", human(total)) };
            if ui.add_enabled(any && !self.scanning, primary(&t)).clicked() { self.confirm_clean = true; }
            if ui.add_enabled(!self.scanning, Button::new("Analyser de nouveau")).clicked() { self.scanning = true; self.scan_disk(&ctx); }
            if self.scanning { ui.spinner(); }
        });
        ui.add_space(8.0);
        let busy = self.scanning;
        let mut open = self.st.open;
        for t in self.scan.iter_mut().flatten() {
            let mine = open.filter(|o| o.0 == t.name);
            let (i, c) = pic(t.pic);
            card(ui, |ui| {
                ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled_ui(!busy, |ui| theme::switch(ui, t.checked, t.name)).inner.clicked() { t.checked = !t.checked; }
                    ui.add_space(6.0);
                    if t.kind != Kind::Components {
                        let part = if t.checked { t.picked() } else { t.size() };
                        ui.allocate_ui_with_layout(vec2(96.0, 40.0), Layout::top_down(Align::Max), |ui| { ui.set_width(96.0); ui.spacing_mut().item_spacing.y = 1.0; ui.label(strong(human(part), 18.0).color(if t.ready() { ACCENT } else { TEXT })); ui.label(RichText::new(format!("{} {}", thousands(t.files()), if t.kind == Kind::Trash { "éléments" } else { "fichiers" })).size(12.0).color(MUTED)); });
                    }
                    ui.add_space(8.0);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        badge(ui, i, c, 40.0);
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.label(strong(t.name, 16.0));
                            ui.label(RichText::new(t.note).color(MUTED));
                            if !t.groups.is_empty() && ui.add(mini(if mine.is_some() { "Masquer le détail" } else { "Voir d'où ça vient" })).clicked() { open = if mine.is_some() { None } else { Some((t.name, false)) }; }
                        });
                    });
                }));
                if let Some((_, all)) = mine && details(ui, t, all, c) { open = Some((t.name, true)); }
            });
        }
        self.st.open = open;
    }

    pub(super) fn clean_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_clean { return; }
        let list: Vec<&Target> = self.scan.iter().flatten().filter(|t| t.ready()).collect();
        let r = egui::Modal::new(egui::Id::unique("clean")).frame(theme::dialog()).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(strong("Supprimer définitivement ?", 19.0));
            ui.add_space(4.0);
            for t in &list {
                let kept = t.groups.iter().filter(|g| !g.on).count();
                let size = if t.kind == Kind::Components { "taille connue à la fin".into() } else { human(t.picked()) };
                ui.label(format!("•  {} : {size}{}", t.name, match kept { 0 => String::new(), 1 => " (1 provenance gardée)".into(), n => format!(" ({n} provenances gardées)") }));
            }
            ui.add_space(4.0);
            ui.label(RichText::new("Ces fichiers ne passent pas par la corbeille et ne pourront pas être récupérés.").color(MUTED));
            ui.add_space(8.0);
            ui.horizontal(|ui| (ui.add(primary("Supprimer")).clicked(), ui.button("Annuler").clicked())).inner
        });
        if r.inner.0 { let jobs: Vec<_> = list.iter().map(|t| t.job()).collect(); self.scanning = true; self.job(ctx, move || { let (a, b, e) = clean::run(jobs); Msg::Cleaned(a, b, e) }); }
        if r.inner.0 || r.inner.1 || r.should_close() { self.confirm_clean = false; }
    }

    // ----------------------------------------------------------- carte
    fn start_map(&mut self, ctx: &egui::Context, d: &Drive) {
        self.st.view = View::Map;
        if self.st.mapping.as_ref().is_some_and(|m| m.0 == d.root) || (self.st.mapping.is_none() && self.st.map.as_ref().is_some_and(|m| m.root == d.root)) { return; }
        if let Some((_, p)) = self.st.mapping.take() { p.stop.store(true, Relaxed); }
        let p = Arc::new(Progress::default());
        (self.st.mapping, self.st.map, self.st.trail) = (Some((d.root.clone(), p.clone())), None, vec![]);
        // Un disque dur ralentit si plusieurs lectures se croisent.
        let (root, threads) = (d.root.clone(), if matches!(d.media, Media::Nvme | Media::Ssd) { 8 } else { 2 });
        self.job(ctx, move || Msg::Mapped(root.clone(), disks::map(&root, threads, &p)));
    }

    fn map_view(&mut self, ui: &mut Ui, drives: &[Drive]) {
        let ctx = ui.ctx().clone();
        if let Some((root, p)) = &self.st.mapping {
            let d = drives.iter().find(|d| &d.root == root);
            let (files, bytes) = (p.files.load(Relaxed), p.bytes.load(Relaxed));
            let mut stop = false;
            card(ui, |ui| {
                ui.label(strong(format!("Lecture de {}", d.map_or(String::new(), Drive::letter)), 17.0));
                ui.label(RichText::new(format!("{} fichiers, {} sur {}", thousands(files as usize), human(bytes), human(d.map_or(0, |d| d.total - d.free)))).color(MUTED));
                ui.add_space(4.0);
                bar(ui, d.map_or(0.0, |d| bytes as f32 / (d.total - d.free).max(1) as f32), TEAL);
                ui.add_space(6.0);
                if d.is_some_and(|d| d.media == Media::Hdd) { ui.label(RichText::new("Un disque dur peut demander quelques minutes.").size(12.5).color(MUTED)); }
                stop = ui.button("Arrêter").clicked();
            });
            if stop { p.stop.store(true, Relaxed); }
            ctx.request_repaint_after(Duration::from_millis(150));
            return;
        }
        let Some(m) = &self.st.map else {
            card(ui, |ui| { ui.horizontal(|ui| { badge(ui, Icon::Folder, TEAL, 34.0); ui.label(strong("Choisissez un disque ci-dessus", 17.0)); }); ui.label(RichText::new("RizBoost mesure tous ses dossiers et les affiche à l'échelle : plus une case est grande, plus elle prend de place. Rien n'est modifié.").color(MUTED)); });
            return;
        };
        let (mut node, mut path, mut names) = (&m.tree, m.root.clone(), vec![m.root.to_string_lossy().into_owned()]);
        for i in &self.st.trail { let Some(k) = node.kids.get(*i) else { break }; node = k; path.push(&*k.name); names.push(k.name.to_string()); }
        let (mut trail, mut show, mut trim) = (self.st.trail.clone(), None, None);
        card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, n) in names.iter().enumerate() {
                    if i > 0 { ui.label(RichText::new("›").color(MUTED)); }
                    if i + 1 == names.len() { ui.label(strong(format!("{n}   {}", human(node.size)), 15.0)); } else if ui.add(mini(n)).clicked() { trail.truncate(i); }
                }
                if ui.add(mini("Ouvrir le dossier")).clicked() { show = Some(path.clone()); }
                // Un SSD se rafraîchit en quelques secondes (TRIM) ; un disque dur se défragmente avec l'outil de Windows.
                if let Some(d) = drives.iter().find(|d| d.root == m.root) && self.st.trail.is_empty() { match d.media {
                    Media::Nvme | Media::Ssd => if ui.add_enabled(self.st.working.is_none(), mini("Entretenir le SSD (TRIM)")).clicked() { trim = Some(d.letter()); },
                    Media::Hdd if cfg!(windows) && ui.add(mini("Défragmenter")).clicked() => sys::open("dfrgui.exe"),
                    _ => {}
                } }
            });
            ui.add_space(6.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 360.0), Sense::hover());
            if let Some(i) = tiles(ui, node, r) {
                trail.push(i);
                // Un dossier qui ne contient qu'un dossier n'apprend rien : on le traverse.
                let mut n = &node.kids[i];
                while let Some(k) = n.kids.first().filter(|k| !k.kids.is_empty() && k.size as f64 > n.size as f64 * 0.995) { trail.push(0); n = k; }
            }
            if m.denied > 0 { ui.label(RichText::new(format!("{} n'ont pas pu être lus : le total peut être inférieur à la place occupée.", if m.denied == 1 { "Certains fichiers protégés de Windows".into() } else { format!("{} dossiers protégés de Windows", thousands(m.denied)) })).size(12.5).color(MUTED)); }
        });
        card(ui, |ui| {
            ui.horizontal(|ui| { badge(ui, Icon::File, SAND, 34.0); ui.label(strong("Les plus gros fichiers", 17.0)); });
            if m.big.is_empty() { ui.label(RichText::new("Aucun fichier de plus de 256 Mo.").color(MUTED)); }
            let top = m.big.first().map_or(1, |b| b.0);
            for (size, p) in m.big.iter().take(20) { ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(mini("Afficher")).clicked() { show = Some(p.clone()); }
                ui.allocate_ui_with_layout(vec2(64.0, 20.0), Layout::right_to_left(Align::Center), |ui| { ui.set_width(64.0); ui.label(strong(human(*size), 14.0)); });
                ui.allocate_ui_with_layout(vec2(110.0, 20.0), Layout::left_to_right(Align::Center), |ui| { ui.set_width(110.0); bar(ui, *size as f32 / top as f32, SAND); });
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(Label::new(file_text(p)).truncate()).on_hover_text(p.to_string_lossy()));
            })); }
        });
        if let Some(p) = show { sys::reveal(&p); }
        if let Some(l) = trim { self.st.working = Some(l.clone()); self.job(&ctx, move || { let r = sys::run_elevated(&["--trim", &l], 15); Msg::Trimmed(l, r) }); }
        self.st.trail = trail;
    }

    // ------------------------------------------------------------ jeux
    fn size_games(&mut self, ctx: &egui::Context) {
        let list: Vec<_> = self.installed.iter().flatten().map(|(g, _, ac)| (g.name.clone(), g.dir.clone(), *ac, g.steam)).collect();
        let prof = games::all(&self.cfg.lock().unwrap());
        self.job(ctx, move || {
            let mut v: Vec<_> = list.into_iter().map(|(n, d, ac, steam)| disks::game_size(&n, &d, ac.or_else(|| prof.iter().any(|p| p.protected && steam.is_some() && p.steam == steam).then_some("Anti-cheat")))).filter(|g| g.size > 0).collect();
            v.sort_by_key(|g| std::cmp::Reverse(g.size));
            Msg::GameSizes(v)
        });
    }

    fn games_view(&mut self, ui: &mut Ui, drives: &[Drive]) {
        let Some(list) = &self.st.games else { ui.horizontal(|ui| { ui.spinner(); ui.label("Mesure des jeux installés"); }); return };
        if list.is_empty() { card(ui, |ui| { ui.label(strong("Aucun jeu Steam ou Epic trouvé", 16.0)); }); return; }
        let orphans: Vec<_> = self.installed.iter().flatten().filter(|g| g.0.orphan).map(|g| g.0.dir.clone()).collect();
        let (mut ask, mut show) = (None, None);
        for g in list {
            let d = drive_of(drives, &g.dir);
            let saved = g.size.saturating_sub(g.disk);
            let packed = saved > g.size / 100;
            card(ui, |ui| ui.horizontal(|ui| ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let block = if !d.is_some_and(|d| d.ntfs) { Some("disque non compatible") } else if g.anticheat.is_some() { Some("jeu avec anti-cheat") } else if g.direct_storage { Some("utilise DirectStorage") } else { None };
                if self.st.working.as_deref() == Some(&g.name) { ui.spinner(); }
                else if packed { if ui.add_enabled(self.st.working.is_none(), Button::new("Décompresser")).clicked() { ask = Some((g.name.clone(), g.dir.clone(), false)); } }
                else if let Some(why) = block { ui.label(RichText::new(format!("Pas de compression : {why}")).size(12.5).color(MUTED)); }
                else if ui.add_enabled(self.st.working.is_none(), Button::new("Compresser")).clicked() { ask = Some((g.name.clone(), g.dir.clone(), true)); }
                if ui.add(mini("Ouvrir")).clicked() { show = Some(g.dir.clone()); }
                ui.add_space(6.0);
                ui.label(strong(human(g.disk), 18.0).color(ACCENT));
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let (i, c) = d.map_or((Icon::Games, MUTED), |d| media_icon(d.media));
                    badge(ui, i, c, 40.0);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.add(Label::new(strong(&g.name, 16.0)).truncate());
                        ui.label(RichText::new(d.map_or(String::new(), |d| format!("{} ({})", d.letter(), d.media.label()))).color(MUTED));
                        if orphans.contains(&g.dir) { ui.label(RichText::new("Laissé par une ancienne installation d'Epic Games. Réinstallez le lanceur pour y rejouer, ou supprimez le dossier.").color(ACCENT)); }
                        if packed { ui.label(RichText::new(format!("{} gagnés par la compression", human(saved))).color(GOOD)); }
                        if d.is_some_and(|d| d.media == Media::Hdd) && drives.iter().any(|d| matches!(d.media, Media::Nvme | Media::Ssd) && d.free > g.size + (20 << 30)) { ui.label(RichText::new("Sur un disque dur : déplacez-le vers un SSD pour des chargements plus courts et moins de saccades.").color(ACCENT)); }
                    });
                });
            })));
        }
        if ask.is_some() { self.st.confirm = ask; }
        if let Some(p) = show { sys::reveal(&p); }
    }

    pub(super) fn storage_dialog(&mut self, ctx: &egui::Context) {
        let Some((name, dir, on)) = self.st.confirm.clone() else { return };
        let r = egui::Modal::new(egui::Id::unique("pack")).frame(theme::dialog()).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(strong(format!("{} {name} ?", if on { "Compresser" } else { "Décompresser" }), 19.0));
            ui.label(RichText::new(if on { "Windows compresse les fichiers sur le disque, et le jeu les lit comme avant. Fermez le jeu d'abord. Le gain va de presque rien à la moitié de la taille. Une mise à jour du jeu décompresse les fichiers qu'elle remplace. Cela peut durer longtemps." } else { "Les fichiers reprennent leur taille normale. Il faut assez de place libre sur le disque." }).color(MUTED));
            ui.add_space(8.0);
            ui.horizontal(|ui| (ui.add(primary(if on { "Compresser" } else { "Décompresser" })).clicked(), ui.button("Annuler").clicked())).inner
        });
        if r.inner.0 { self.st.working = Some(name.clone()); self.job(ctx, move || { let ok = sys::compress(&dir, on); Msg::Packed(name, disks::game_size("", &dir, None), ok) }); }
        if r.inner.0 || r.inner.1 || r.should_close() { self.st.confirm = None; }
    }
    pub(super) fn packed(&mut self, name: String, new: GameSize, ok: bool) {
        self.st.working = None;
        if let Some(g) = self.st.games.iter_mut().flatten().find(|g| g.name == name) {
            let d = g.disk as i64 - new.disk as i64;
            (g.size, g.disk) = (new.size, new.disk);
            self.notice = Some(if !ok { (false, format!("{name} : la compression ne s'est pas terminée. Le jeu reste utilisable.")) } else if d > 0 { (true, format!("{name} : {} libérés.", human(d as u64))) } else { (true, format!("{name} : terminé.")) });
        }
    }
}

/// Provenances d'une catégorie. Renvoie vrai si on demande à tout voir.
fn details(ui: &mut Ui, t: &mut Target, all: bool, color: Color32) -> bool {
    ui.add_space(8.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0, white(26));
    ui.add_space(4.0);
    let (n, top) = (t.groups.len(), t.groups.first().map_or(1, |g| g.size.max(1)));
    let fixed = t.kind == Kind::Machine;
    for g in t.groups.iter_mut().take(if all { usize::MAX } else { 10 }) { ui.horizontal(|ui| {
        ui.set_height(38.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(mini("Ouvrir")).on_hover_text("Montrer dans l'Explorateur").clicked() { if t.kind == Kind::Trash && cfg!(windows) { sys::open("shell:RecycleBinFolder"); } else if let Some(p) = g.paths.first() { sys::reveal(p); } }
            ui.allocate_ui_with_layout(vec2(66.0, 20.0), Layout::right_to_left(Align::Center), |ui| { ui.set_width(66.0); ui.label(strong(human(g.size), 14.0).color(if g.on { TEXT } else { MUTED })); });
            ui.allocate_ui_with_layout(vec2(130.0, 20.0), Layout::left_to_right(Align::Center), |ui| { ui.set_width(130.0); bar(ui, g.size as f32 / top as f32, if g.on { color } else { MUTED.gamma_multiply(0.5) }); });
            ui.add_space(6.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if !fixed { ui.add_enabled_ui(t.checked, |ui| ui.checkbox(&mut g.on, "").on_hover_text("Décochez pour garder")); }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add(Label::new(RichText::new(&g.label).color(if g.on { TEXT } else { MUTED })).truncate());
                    let mut s = format!("{} {}", thousands(g.files), match (t.kind, g.files) { (Kind::Trash, _) => "éléments", (_, 1) => "fichier", _ => "fichiers" });
                    if t.kind != Kind::Trash { s += &format!(", dernier {}", ago(g.newest)); }
                    if !g.hint.is_empty() { s += &format!(", {}", g.hint); }
                    ui.add(Label::new(RichText::new(s).size(12.0).color(MUTED)).truncate());
                });
            });
        });
    }); }
    !all && n > 10 && ui.add(mini(format!("Voir les {} autres", n - 10))).clicked()
}

/// Cases à l'échelle. Renvoie le dossier cliqué.
fn tiles(ui: &mut Ui, node: &Node, area: Rect) -> Option<usize> {
    let mut hit = None;
    const HUES: [Color32; 5] = [TEAL, BLUE, ACCENT, GOOD, SAND];
    let w: Vec<f32> = node.kids.iter().map(|k| k.size as f32).collect();
    if w.is_empty() { ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, "Dossier vide", FontId::proportional(14.0), MUTED); return None; }
    for (i, (k, r)) in node.kids.iter().zip(disks::treemap(&w, [area.left(), area.top(), area.width(), area.height()])).enumerate() {
        let r = Rect::from_min_size(pos2(r[0], r[1]), vec2(r[2], r[3])).shrink(1.5);
        if r.width() < 3.0 || r.height() < 3.0 { continue; }
        let enter = k.dir && !k.kids.is_empty();
        let resp = ui.interact(r, egui::Id::unique(("tile", i)), if enter { Sense::click() } else { Sense::hover() });
        if enter { resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &*k.name)); }
        let h = ui.ctx().animate_bool(resp.id, resp.hovered());
        let c = if k.dir { HUES[i % HUES.len()] } else { MUTED };
        let round = if r.width().min(r.height()) > 24.0 { 9 } else { 3 };
        let p = ui.painter().with_clip_rect(r);
        // Intensité selon le poids : les gros dossiers ressortent.
        let a = 0.14 + 0.26 * (k.size as f32 / node.kids[0].size.max(1) as f32).sqrt() + 0.12 * h;
        p.rect_filled(r, round, theme::mix(Color32::from_rgb(20, 27, 42), c, a));
        // Aperçu du niveau suivant.
        if enter && r.width() > 90.0 && r.height() > 80.0 {
            let inner = Rect::from_min_max(r.min + vec2(7.0, 42.0), r.max - vec2(7.0, 7.0));
            let w: Vec<f32> = k.kids.iter().map(|k| k.size as f32).collect();
            for (k, q) in k.kids.iter().zip(disks::treemap(&w, [inner.left(), inner.top(), inner.width(), inner.height()])) { let q = Rect::from_min_size(pos2(q[0], q[1]), vec2(q[2], q[3])).shrink(1.0); if q.width() > 3.0 && q.height() > 3.0 { p.rect(q, 4, c.gamma_multiply(0.10 + 0.05 * h), Stroke::new(1.0, c.gamma_multiply(0.22)), StrokeKind::Inside); if q.width() > 60.0 && q.height() > 24.0 { p.with_clip_rect(q.shrink2(vec2(5.0, 0.0))).text(q.min + vec2(7.0, 4.0), egui::Align2::LEFT_TOP, &*k.name, FontId::proportional(12.0), MUTED); } } }
        }
        p.rect_stroke(r, round, Stroke::new(1.0, if h > 0.0 && enter { white(60 + (120.0 * h) as u8) } else { c.gamma_multiply(0.5) }), StrokeKind::Inside);
        if r.width() > 52.0 && r.height() > 22.0 {
            let p = p.with_clip_rect(r.shrink2(vec2(6.0, 0.0)));
            p.text(r.min + vec2(9.0, 5.0), egui::Align2::LEFT_TOP, &*k.name, bold(13.0), TEXT);
            if r.height() > 40.0 { p.text(r.min + vec2(9.0, 21.0), egui::Align2::LEFT_TOP, human(k.size), FontId::proportional(12.0), MUTED); }
        }
        let resp = resp.on_hover_text(format!("{}\n{}{}", k.name, human(k.size), if k.files > 1 { format!(", {} fichiers", thousands(k.files as usize)) } else { String::new() }));
        if enter && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { hit = Some(i); }
    }
    hit
}

/// Nom du fichier, puis son dossier en gris.
fn file_text(p: &Path) -> egui::text::LayoutJob {
    let mut j = egui::text::LayoutJob::default();
    let f = |c| egui::TextFormat { font_id: FontId::proportional(14.0), color: c, ..Default::default() };
    j.append(&p.file_name().unwrap_or_default().to_string_lossy(), 0.0, f(TEXT));
    j.append(&p.parent().unwrap_or(p).to_string_lossy(), 10.0, f(MUTED));
    j
}
/// Petit bouton secondaire.
fn mini<'a>(t: impl Into<String>) -> Button<'a> { Button::new(RichText::new(t).size(13.0)).min_size(vec2(0.0, 28.0)).corner_radius(9).small() }
/// 13354 → « 13 354 ».
pub fn thousands(n: usize) -> String { let s = n.to_string(); let mut o = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i).is_multiple_of(3) { o.push('\u{a0}'); } o.push(c); } o }

#[cfg(test)]
mod tests { #[test] fn milliers() { assert_eq!(super::thousands(1234567), "1\u{a0}234\u{a0}567"); assert_eq!(super::thousands(12), "12"); } }
