//! Style « verre dépoli ». Le fond est une image calculée au démarrage ; les
//! cartes affichent la même image, floutée, exactement à leur place : on voit
//! donc le décor à travers, comme derrière une vitre. Aucun coût par image.
use eframe::egui::{self, Align2, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, Widget, epaint::{RectShape, Shadow}, pos2, vec2};
use std::sync::OnceLock;

pub const TEXT: Color32 = Color32::from_rgb(240, 243, 248);
pub const MUTED: Color32 = Color32::from_rgb(186, 196, 212);
pub const ACCENT: Color32 = Color32::from_rgb(255, 194, 77);
pub const GOOD: Color32 = Color32::from_rgb(110, 224, 168);
pub const BAD: Color32 = Color32::from_rgb(255, 138, 122);
const INK: Color32 = Color32::from_rgb(38, 26, 4);

/// Blanc plus ou moins transparent.
pub fn white(a: u8) -> Color32 { Color32::from_white_alpha(a) }

struct Textures { back: TextureHandle, glass: TextureHandle, shine: TextureHandle, amber: TextureHandle }
static T: OnceLock<Textures> = OnceLock::new();

const W: usize = 1120;
const H: usize = 700;

/// Couleur du décor en un point : dégradé sombre et trois disques.
fn scene(x: f32, y: f32) -> [f32; 3] {
    let (u, v) = (x / W as f32, y / H as f32);
    let mut c = [11.0 + 9.0 * u, 15.0 + 7.0 * (1.0 - v), 26.0 + 12.0 * (1.0 - v)];
    // (centre, rayon, couleur claire, couleur sombre, opacité)
    const ORBS: [(f32, f32, f32, [f32; 3], [f32; 3], f32); 3] = [
        (1010.0, 205.0, 170.0, [52.0, 186.0, 194.0], [14.0, 62.0, 104.0], 0.74),
        (300.0, 640.0, 190.0, [255.0, 172.0, 76.0], [150.0, 54.0, 44.0], 0.58),
        (850.0, 640.0, 120.0, [92.0, 134.0, 255.0], [30.0, 40.0, 128.0], 0.62),
    ];
    for (cx, cy, r, light, dark, a) in ORBS {
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        let cover = (r - d + 0.5).clamp(0.0, 1.0) * a;
        // Lumière venant du haut à gauche.
        let l = (0.5 - ((x - cx) + (y - cy)) / (2.6 * r)).clamp(0.0, 1.0);
        // Halo doux autour du disque.
        let glow = (1.0 - ((d - r) / (r * 0.9)).clamp(0.0, 1.0)).powi(3) * 0.16 * a;
        for i in 0..3 {
            c[i] += light[i] * glow * (1.0 - cover);
            c[i] = c[i] * (1.0 - cover) + (dark[i] + (light[i] - dark[i]) * l) * cover;
        }
    }
    c
}

fn blur(src: &[[f32; 3]], w: usize, h: usize, r: isize) -> Vec<[f32; 3]> {
    let pass = |s: &[[f32; 3]], dx: isize, dy: isize| -> Vec<[f32; 3]> {
        (0..w * h).map(|i| {
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            let mut t = [0.0; 3];
            for k in -r..=r {
                let p = s[((y + dy * k).clamp(0, h as isize - 1) as usize) * w + (x + dx * k).clamp(0, w as isize - 1) as usize];
                for c in 0..3 { t[c] += p[c]; }
            }
            t.map(|v| v / (2 * r + 1) as f32)
        }).collect()
    };
    let mut v = src.to_vec();
    for _ in 0..3 { v = pass(&pass(&v, 1, 0), 0, 1); }
    v
}

/// Bruit infime contre les bandes visibles dans les dégradés sombres.
fn dither(i: usize) -> f32 { ((i as u32).wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0 - 0.5 }
fn image(w: usize, h: usize, px: impl Iterator<Item = [f32; 3]>) -> ColorImage {
    ColorImage::new([w, h], px.enumerate().map(|(i, c)| { let c = c.map(|v| (v + dither(i) * 1.4).clamp(0.0, 255.0) as u8); Color32::from_rgb(c[0], c[1], c[2]) }).collect())
}

pub fn init(ctx: &egui::Context) {
    T.get_or_init(|| {
        let o = TextureOptions::LINEAR;
        let back = image(W, H, (0..W * H).map(|i| scene((i % W) as f32, (i / W) as f32)));
        let (sw, sh) = (W / 5, H / 5);
        let small: Vec<_> = (0..sw * sh).map(|i| scene((i % sw) as f32 * 5.0 + 2.5, (i / sw) as f32 * 5.0 + 2.5)).collect();
        // Le verre assombrit un peu pour garder le texte lisible partout.
        let glass = image(sw, sh, blur(&small, sw, sh, 9).into_iter().map(|c| [c[0] * 0.60 + 9.0, c[1] * 0.60 + 11.0, c[2] * 0.60 + 16.0]));
        let ramp = |f: &dyn Fn(f32) -> Color32| ColorImage::new([1, 64], (0..64).map(|i| f(i as f32 / 63.0)).collect());
        let shine = ramp(&|t| Color32::from_white_alpha((34.0 * (1.0 - t).powf(1.6) + 7.0) as u8));
        let amber = ramp(&|t| Color32::from_rgb(255, (212.0 - 44.0 * t) as u8, (112.0 - 62.0 * t) as u8));
        Textures { back: ctx.load_texture("back", back, o), glass: ctx.load_texture("glass", glass, o), shine: ctx.load_texture("shine", shine, o), amber: ctx.load_texture("amber", amber, o) }
    });
    fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.override_text_color = Some(TEXT);
        (v.panel_fill, v.window_fill) = (Color32::TRANSPARENT, Color32::from_rgb(27, 33, 46));
        v.window_stroke = Stroke::new(1.0, white(40));
        v.window_corner_radius = CornerRadius::same(18);
        v.menu_corner_radius = CornerRadius::same(12);
        v.extreme_bg_color = Color32::from_black_alpha(90);
        v.selection.bg_fill = Color32::from_rgba_unmultiplied(255, 194, 77, 60);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        for (w, fill, line) in [(&mut v.widgets.inactive, 22, 30), (&mut v.widgets.hovered, 40, 64), (&mut v.widgets.active, 54, 90), (&mut v.widgets.open, 40, 64)] {
            (w.weak_bg_fill, w.bg_fill) = (white(fill), white(fill));
            w.bg_stroke = Stroke::new(1.0, white(line));
            w.corner_radius = CornerRadius::same(11);
            w.expansion = 0.0;
        }
        s.spacing.button_padding = vec2(14.0, 8.0);
        s.spacing.item_spacing = vec2(10.0, 8.0);
        s.spacing.window_margin = egui::Margin::same(22);
        s.spacing.interact_size.y = 32.0;
        for (k, f) in &mut s.text_styles { f.size = match k { egui::TextStyle::Small => 12.5, egui::TextStyle::Heading => 22.0, _ => 14.5 }; }
    });
}

/// Police du système si elle existe : rien n'est distribué avec l'app.
fn fonts(ctx: &egui::Context) {
    const SETS: [(&str, &str); 4] = [
        ("C:/Windows/Fonts/segoeui.ttf", "C:/Windows/Fonts/seguisb.ttf"),
        ("/usr/share/fonts/inter/Inter-Regular.ttf", "/usr/share/fonts/inter/Inter-SemiBold.ttf"),
        ("/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf"),
        ("/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Bold.ttf"),
    ];
    let mut d = FontDefinitions::default();
    let base = d.families[&FontFamily::Proportional].clone();
    let bold = FontFamily::Name("bold".into());
    d.families.insert(bold.clone(), base);
    if let Some((r, b)) = SETS.iter().find_map(|(r, b)| Some((std::fs::read(r).ok()?, std::fs::read(b).ok()?))) {
        for (name, data, fam) in [("sys", r, FontFamily::Proportional), ("sys-bold", b, bold)] {
            d.font_data.insert(name.into(), FontData::from_owned(data).into());
            d.families.get_mut(&fam).unwrap().insert(0, name.into());
        }
    }
    ctx.set_fonts(d);
}
pub fn bold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("bold".into())) }
pub fn strong(t: impl Into<String>, size: f32) -> RichText { RichText::new(t).font(bold(size)) }

/// Partie du décor visible derrière `r` : l'image couvre la fenêtre sans être déformée.
fn uv(win: Rect, r: Rect) -> Rect {
    let k = (win.width() / W as f32).max(win.height() / H as f32);
    let size = vec2(W as f32 * k, H as f32 * k);
    let o = win.center() - size / 2.0;
    let f = |p: Pos2| pos2((p.x - o.x) / size.x, (p.y - o.y) / size.y);
    Rect::from_min_max(f(r.min), f(r.max))
}

pub fn background(ui: &Ui) {
    let win = ui.ctx().viewport_rect();
    ui.painter().add(RectShape::filled(win, 0, Color32::WHITE).with_texture(T.get().unwrap().back.id(), uv(win, win)));
}

const FULL: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 1.0, y: 1.0 } };

/// Une plaque de verre : ombre, décor flouté, reflet du haut, bord lumineux.
pub fn glass(ctx: &egui::Context, r: Rect, radius: u8, edge: Color32) -> Shape {
    let shadow = Shadow { offset: [0, 8], blur: 26, spread: 0, color: Color32::from_black_alpha(70) };
    Shape::Vec(vec![shadow.as_shape(r, radius).into(), plate(ctx, r, radius, edge)])
}
/// Le verre seul, sans ombre, pour les longues listes.
pub fn plate(ctx: &egui::Context, r: Rect, radius: u8, edge: Color32) -> Shape {
    let t = T.get().unwrap();
    Shape::Vec(vec![
        RectShape::filled(r, radius, Color32::WHITE).with_texture(t.glass.id(), uv(ctx.viewport_rect(), r)).into(),
        RectShape::filled(r, radius, Color32::WHITE).with_texture(t.shine.id(), FULL).into(),
        RectShape::stroke(r, radius, Stroke::new(1.0, edge), StrokeKind::Inside).into(),
    ])
}
pub const EDGE: Color32 = Color32::from_rgba_premultiplied(44, 44, 44, 44);

pub fn card<R>(ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R { card_edge(ui, EDGE, f) }
pub fn card_edge<R>(ui: &mut Ui, edge: Color32, f: impl FnOnce(&mut Ui) -> R) -> R {
    let slot = ui.painter().add(Shape::Noop);
    let r = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(20, 16)).show(ui, |ui| { ui.set_width(ui.available_width()); f(ui) });
    ui.painter().set(slot, glass(ui.ctx(), r.response.rect, 18, edge));
    ui.add_space(6.0);
    r.inner
}

/// Cadre des fenêtres de confirmation : presque opaque, pour rester lisible.
pub fn dialog() -> egui::Frame {
    egui::Frame::NONE.fill(Color32::from_rgba_unmultiplied(34, 41, 57, 246)).stroke(Stroke::new(1.0, white(60))).corner_radius(20).inner_margin(24)
        .shadow(Shadow { offset: [0, 14], blur: 44, spread: 0, color: Color32::from_black_alpha(130) })
}

/// Bouton principal ambré.
pub struct Primary(pub String);
impl Widget for Primary {
    fn ui(self, ui: &mut Ui) -> Response {
        let on = ui.is_enabled();
        let g = ui.painter().layout_no_wrap(self.0.clone(), bold(14.5), if on { INK } else { MUTED });
        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 34.0, 36.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, &self.0));
        let h = ui.ctx().animate_bool(resp.id, resp.hovered() && on);
        let p = ui.painter();
        if on {
            p.add(Shadow { offset: [0, 4], blur: (14.0 + 10.0 * h) as u8, spread: 0, color: Color32::from_rgba_unmultiplied(255, 176, 50, (50.0 + 50.0 * h) as u8) }.as_shape(r, 11));
            p.add(RectShape::filled(r, 11, Color32::WHITE).with_texture(T.get().unwrap().amber.id(), FULL));
            p.rect_stroke(r, 11, Stroke::new(1.0, white(90 + (90.0 * h) as u8)), StrokeKind::Inside);
        } else { p.rect(r, 11, white(14), Stroke::new(1.0, white(24)), StrokeKind::Inside); }
        p.galley(r.center() - g.size() / 2.0, g, INK);
        focus(ui, &resp, r, 11);
        resp
    }
}
pub fn primary(t: &str) -> Primary { Primary(t.into()) }

/// Contour visible au clavier.
fn focus(ui: &Ui, resp: &Response, r: Rect, radius: u8) {
    if resp.has_focus() { ui.painter().rect_stroke(r.expand(3.0), radius + 3, Stroke::new(1.5, white(200)), StrokeKind::Inside); }
}

/// Interrupteur ; l'appelant décide quoi faire du clic.
pub fn switch(ui: &mut Ui, on: bool, name: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, ui.is_enabled(), on, name));
    let (t, h) = (ui.ctx().animate_bool(resp.id, on), ui.ctx().animate_bool(resp.id.with("h"), resp.hovered()));
    let p = ui.painter();
    p.rect(r, 13, white(26 + (16.0 * h) as u8), Stroke::new(1.0, white(48)), StrokeKind::Inside);
    if t > 0.0 { p.rect_filled(r, 13, GOOD.gamma_multiply(0.85 * t)); }
    let c = pos2(egui::lerp(r.left() + 13.0..=r.right() - 13.0, t), r.center().y);
    p.circle_filled(c + vec2(0.0, 1.0), 10.0, Color32::from_black_alpha(60));
    p.circle_filled(c, 9.5, Color32::WHITE);
    focus(ui, &resp, r, 13);
    resp
}
/// Ligne « interrupteur + texte ». Renvoie vrai si la valeur a changé.
pub fn toggle(ui: &mut Ui, v: &mut bool, text: &str) -> bool {
    ui.horizontal(|ui| {
        let a = switch(ui, *v, text).clicked();
        let b = ui.add(egui::Label::new(text).sense(Sense::click())).clicked();
        if a || b { *v = !*v; }
        a || b
    }).inner
}

/// Étiquette colorée.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.5), color);
    let (r, _) = ui.allocate_exact_size(g.size() + vec2(18.0, 7.0), Sense::hover());
    ui.painter().rect(r, 11, color.gamma_multiply(0.14), Stroke::new(1.0, color.gamma_multiply(0.38)), StrokeKind::Inside);
    ui.painter().galley(r.center() - g.size() / 2.0, g, color);
}

/// Anneau de progression avec un grand texte au centre.
pub fn ring(ui: &mut Ui, size: f32, part: f32, big: &str, small: &str, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let part = ui.ctx().animate_value_with_time(ui.scope_id().with(("ring", small)), part.clamp(0.0, 1.0), 0.6);
    let rad = size / 2.0 - 7.0;
    let arc = |f: f32| -> Vec<Pos2> { let n = (72.0 * f).ceil().max(2.0) as usize; (0..=n).map(|i| r.center() + rad * Vec2::angled(-std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * f * i as f32 / n as f32)).collect() };
    let p = ui.painter();
    p.circle_stroke(r.center(), rad, Stroke::new(8.0, white(22)));
    if part > 0.004 {
        let a = arc(part);
        for e in [a[0], a[a.len() - 1]] { p.circle_filled(e, 4.0, color); }
        p.line(a, Stroke::new(8.0, color));
    }
    p.text(r.center() - vec2(0.0, size * 0.06), Align2::CENTER_CENTER, big, bold(size * if big.chars().count() > 5 { 0.17 } else { 0.2 }), TEXT);
    p.text(r.center() + vec2(0.0, size * 0.13), Align2::CENTER_CENTER, small, FontId::proportional(12.5), MUTED);
}

/// Barre horizontale fine.
pub fn bar(ui: &mut Ui, part: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(r, 3, white(22));
    let w = (r.width() * part.clamp(0.0, 1.0)).max(6.0);
    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(w, 6.0)), 3, color);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Icon { Home, Games, Fps, Ram, Disk, Diag, Bench, Myths, Options }

pub fn icon(p: &Painter, c: Pos2, i: Icon, color: Color32) {
    let s = Stroke::new(1.6, color);
    let at = |x: f32, y: f32| c + vec2(x, y);
    let line = |v: &[(f32, f32)]| { p.line(v.iter().map(|q| at(q.0, q.1)).collect(), s); };
    let rect = |x: f32, y: f32, w: f32, h: f32, r: u8| { p.rect_stroke(Rect::from_min_size(at(x, y), vec2(w, h)), r, s, StrokeKind::Middle); };
    match i {
        Icon::Home => { line(&[(-8.0, -0.5), (0.0, -7.5), (8.0, -0.5)]); line(&[(-5.5, -2.0), (-5.5, 7.0), (5.5, 7.0), (5.5, -2.0)]); }
        Icon::Games => { rect(-8.5, -5.0, 17.0, 10.5, 5); line(&[(-5.5, 0.2), (-1.5, 0.2)]); line(&[(-3.5, -1.8), (-3.5, 2.2)]); p.circle_filled(at(3.0, 1.6), 1.3, color); p.circle_filled(at(5.4, -1.2), 1.3, color); }
        Icon::Fps => { line(&(0..=16).map(|k| { let a = std::f32::consts::PI * (0.85 + 1.3 * k as f32 / 16.0); (8.0 * a.cos(), 1.5 + 8.0 * a.sin()) }).collect::<Vec<_>>()); line(&[(0.0, 2.0), (4.0, -3.0)]); p.circle_filled(at(0.0, 2.0), 1.8, color); }
        Icon::Ram => { rect(-5.0, -5.0, 10.0, 10.0, 2); for k in [-2.5, 2.5] { for (a, b) in [((k, -8.0), (k, -5.0)), ((k, 5.0), (k, 8.0)), ((-8.0, k), (-5.0, k)), ((5.0, k), (8.0, k))] { line(&[a, b]); } } }
        Icon::Disk => { rect(-8.0, -6.0, 16.0, 12.0, 3); line(&[(-8.0, 1.5), (8.0, 1.5)]); p.circle_filled(at(4.5, 3.8), 1.1, color); }
        Icon::Diag => line(&[(-8.5, 0.5), (-4.5, 0.5), (-2.0, -6.0), (1.5, 6.0), (4.0, 0.5), (8.5, 0.5)]),
        Icon::Bench => for (x, h) in [(-6.0, 5.0), (0.0, 13.0), (6.0, 9.0)] { line(&[(x, 6.5), (x, 6.5 - h)]); },
        Icon::Myths => { p.circle_stroke(c, 7.8, s); p.text(at(0.0, 0.0), Align2::CENTER_CENTER, "?", bold(12.0), color); }
        Icon::Options => for (y, x) in [(-5.0, 3.0), (0.0, -3.0), (5.0, 2.0)] { line(&[(-8.0, y), (8.0, y)]); p.circle_filled(at(x, y), 2.5, color); },
    }
}

/// Entrée du menu.
pub fn nav(ui: &mut Ui, on: bool, i: Icon, text: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    let (t, h) = (ui.ctx().animate_bool(resp.id, on), ui.ctx().animate_bool(resp.id.with("h"), resp.hovered()));
    let p = ui.painter();
    let a = (26.0 * t + 14.0 * h) as u8;
    if a > 0 { p.rect(r, 12, white(a), Stroke::new(1.0, white((44.0 * t) as u8)), StrokeKind::Inside); }
    let c = if on { ACCENT } else { TEXT.gamma_multiply(0.86) };
    icon(p, pos2(r.left() + 24.0, r.center().y), i, c);
    p.text(pos2(r.left() + 46.0, r.center().y), Align2::LEFT_CENTER, text, if on { bold(14.5) } else { FontId::proportional(14.5) }, if on { TEXT } else { c });
    focus(ui, &resp, r, 12);
    resp.clicked()
}
