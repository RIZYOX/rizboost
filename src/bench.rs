//! Comparaison avant / après à partir de captures d'images, et précision de la minuterie.
use std::{fs, path::Path, time::Instant};
#[cfg(not(windows))] use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Stats { pub name: String, pub frames: usize, pub avg: f64, pub low1: f64, pub low01: f64, pub worst_ms: f64 }

/// Colonnes de temps d'image connues : PresentMon 1 et 2, CapFrameX, MangoHud.
const COLUMNS: [&str; 4] = ["msbetweenpresents", "frametime", "cpuframetime", "msbetweenappstart"];

pub fn read(path: &Path) -> Result<Stats, String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > 300 << 20 { return Err("fichier trop gros (plus de 300 Mo)".into()); }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    parse(&String::from_utf8_lossy(&bytes)).map(|mut s| { s.name = path.file_name().unwrap_or_default().to_string_lossy().into(); s })
}

pub fn parse(text: &str) -> Result<Stats, String> {
    let mut col = None;
    let mut ms: Vec<f64> = vec![];
    for line in text.trim_start_matches('\u{feff}').lines() {
        // Le point-virgule sert de séparateur dans les exports français, avec la virgule décimale.
        let sep = if line.contains(';') { ';' } else { ',' };
        let mut cells = line.split(sep).map(|c| c.trim().trim_matches('"'));
        match col {
            None => col = {
                let c: Vec<String> = cells.map(str::to_lowercase).collect();
                COLUMNS.iter().find_map(|n| c.iter().position(|x| x == n))
            },
            Some(i) => if let Some(v) = cells.nth(i).and_then(|c| c.replace(',', ".").parse::<f64>().ok()).filter(|v| *v > 0.0 && v.is_finite()) { ms.push(v); },
        }
    }
    if col.is_none() { return Err("aucune colonne de temps d'image reconnue (PresentMon, CapFrameX ou MangoHud attendu)".into()); }
    if ms.len() < 100 { return Err(format!("capture trop courte : {} images, il en faut au moins 100", ms.len())); }
    let avg = 1000.0 * ms.len() as f64 / ms.iter().sum::<f64>();
    ms.sort_by(|a, b| b.total_cmp(a));
    // Moyenne des images les plus lentes, convertie en images par seconde.
    let low = |part: f64| { let n = ((ms.len() as f64 * part).ceil() as usize).max(1); 1000.0 * n as f64 / ms[..n].iter().sum::<f64>() };
    Ok(Stats { name: String::new(), frames: ms.len(), avg, low1: low(0.01), low01: low(0.001), worst_ms: ms[0] })
}

/// Sous Windows, `std::thread::sleep` contourne la minuterie système : on appelle donc `Sleep` comme les jeux.
fn sleep_1ms() {
    #[cfg(windows)] unsafe { windows_sys::Win32::System::Threading::Sleep(1) }
    #[cfg(not(windows))] std::thread::sleep(Duration::from_millis(1));
}

/// Durée réelle d'une attente demandée de 1 ms : (médiane, pire cas) en ms.
pub fn sleep_test() -> (f64, f64) {
    let mut v: Vec<f64> = (0..300).map(|_| { let t = Instant::now(); sleep_1ms(); t.elapsed().as_secs_f64() * 1000.0 }).collect();
    v.sort_by(f64::total_cmp);
    (v[v.len() / 2], v[v.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn presentmon() {
        let mut t = String::from("Application,ProcessID,MsBetweenPresents\n");
        for i in 0..1000 { t += &format!("jeu.exe,1,{}\n", if i % 100 == 0 { 20.0 } else { 10.0 }); }
        let s = parse(&t).unwrap();
        assert_eq!(s.frames, 1000);
        assert!((s.avg - 1000.0 / 10.1).abs() < 0.01);
        assert!((s.low1 - 50.0).abs() < 0.01 && s.worst_ms == 20.0);
    }
    #[test] fn mangohud_avec_entete() {
        let t = format!("os,cpu,gpu\nArch,Ryzen,RX\nfps,frametime,cpu_load\n{}", "100,10.0,5\n".repeat(200));
        assert!((parse(&t).unwrap().avg - 100.0).abs() < 0.01);
    }
    #[test] fn export_francais() { assert!((parse(&format!("A;FrameTime\n{}", "x;12,5\n".repeat(100))).unwrap().avg - 80.0).abs() < 0.01); }
    #[test] fn erreurs() { assert!(parse("a,b\n1,2\n").is_err()); assert!(parse("frametime\n1\n").is_err()); }
}
