#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Le type du plan d'alimentation est `Copy` sous Windows et pas sous Linux.
#![allow(clippy::clone_on_copy, clippy::type_complexity)]
mod bench;
mod clean;
mod diag;
mod disks;
mod games;
#[cfg(not(windows))] mod linux;
mod session;
mod store;
mod theme;
mod tweaks;
mod ui;
mod update;
#[cfg(windows)] mod win;

#[cfg(not(windows))] use linux as sys;
#[cfg(windows)] use win as sys;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["--helper", verb, ids] => std::process::exit(tweaks::helper(verb, ids)),
        ["--clean-machine"] => std::process::exit(clean::clean_machine()),
        ["--clean-components"] => std::process::exit(sys::clean_components()),
        ["--trim", letter] => std::process::exit(sys::trim(letter)),
        ["--version"] => return println!("RizBoost {}", env!("CARGO_PKG_VERSION")),
        ["--diag"] => return print_diag(),
        _ => {}
    }

    // Une seule fenêtre à la fois : deux surveillances se marcheraient dessus.
    let dir = store::user_dir();
    let _ = std::fs::create_dir_all(&dir);
    let lock = std::fs::File::create(dir.join("app.lock"));
    if let Ok(f) = &lock {
        // Après une mise à jour, l'ancienne instance met un instant à se fermer.
        let tries = if a.contains(&"--restarted") { 50 } else { 1 };
        let free = (0..tries).any(|i| { if i > 0 { std::thread::sleep(std::time::Duration::from_millis(200)); } f.try_lock().is_ok() });
        if !free { return; }
    }

    let icon = eframe::egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 };
    let minimized = a.contains(&"--minimized");
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_title("RizBoost").with_app_id("rizboost").with_icon(icon)
            .with_inner_size([1080.0, 720.0]).with_min_inner_size([860.0, 560.0]),
        persist_window: false,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("RizBoost", options, Box::new(|cc| Ok(Box::new(ui::App::new(cc, minimized))))) {
        let _ = std::fs::write(dir.join("erreur.txt"), format!("{e}"));
    }
}

/// Diagnostic en texte, utile dans un terminal ou pour un rapport de bug.
fn print_diag() {
    for i in diag::run() { println!("[{:?}] {} - {}", i.level, i.title, i.detail); }
    for t in sys::TWEAKS { println!("[{}] {:?}", t.id, sys::status(t.id)); }
    for d in sys::drives() { println!("[disque] {} {:?} {} {} : {} libres sur {}{}", d.letter(), d.media, d.model, d.label, clean::human(d.free), clean::human(d.total), if d.system { " (système)" } else { "" }); }
    for g in games::installed() {
        let exe = games::main_exe(&g.dir);
        println!("[jeu] {} ({:?}) anti-cheat: {:?}", g.name, exe.as_ref().and_then(|e| e.file_name()), exe.as_deref().and_then(games::anticheat_near));
    }
}
