//! Disques, carte de l'espace occupé et taille des jeux. Lecture seule, sauf la compression demandée.
use std::{collections::HashMap, fs, path::{Path, PathBuf}, sync::{Mutex, atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed}}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Media { Nvme, Ssd, Hdd, Usb, Unknown }
impl Media {
    pub fn label(self) -> &'static str { match self { Media::Nvme => "SSD NVMe", Media::Ssd => "SSD", Media::Hdd => "Disque dur", Media::Usb => "USB", Media::Unknown => "Disque" } }
}

#[derive(Clone, Debug)]
pub struct Drive { pub root: PathBuf, pub label: String, pub model: String, pub media: Media, pub free: u64, pub total: u64, pub system: bool, /** compression par fichier possible */ pub ntfs: bool }
impl Drive {
    /// « C: » sous Windows, le point de montage sous Linux.
    pub fn letter(&self) -> String { let s = self.root.to_string_lossy(); if cfg!(windows) { s.trim_end_matches('\\').into() } else { s.into() } }
    pub fn removable(&self) -> bool { self.media == Media::Usb }
    pub fn used(&self) -> f32 { if self.total == 0 { 0.0 } else { (self.total - self.free) as f32 / self.total as f32 } }
}
pub fn drive_of<'a>(drives: &'a [Drive], p: &Path) -> Option<&'a Drive> {
    let low = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let t = low(p);
    drives.iter().filter(|d| t.starts_with(&low(&d.root))).max_by_key(|d| d.root.as_os_str().len())
}

// ------------------------------------------------------- carte de l'espace

pub struct Node { pub name: Box<str>, pub size: u64, pub files: u32, pub dir: bool, pub kids: Vec<Node> }
pub struct Map { pub root: PathBuf, pub tree: Node, pub big: Vec<(u64, PathBuf)>, pub denied: usize }
#[derive(Default)]
pub struct Progress { pub files: AtomicU64, pub bytes: AtomicU64, pub stop: AtomicBool, denied: AtomicUsize }

const BIG: u64 = 256 << 20;

struct Walk<'a> { p: &'a Progress, big: &'a Mutex<Vec<(u64, PathBuf)>>, #[cfg(unix)] dev: u64 }
impl Walk<'_> {
    /// Vrai si l'entrée est à compter : ni lien, ni autre disque monté.
    fn follow(&self, m: &fs::Metadata) -> bool {
        #[cfg(unix)]
        { use std::os::unix::fs::MetadataExt; !m.file_type().is_symlink() && m.dev() == self.dev }
        #[cfg(not(unix))]
        { !m.file_type().is_symlink() }
    }
    fn dir(&self, d: &Path, name: &str, done: &mut HashMap<PathBuf, Node>) -> Node {
        let mut n = Node { name: name.into(), size: 0, files: 0, dir: true, kids: vec![] };
        let Ok(list) = fs::read_dir(d) else { self.p.denied.fetch_add(1, Relaxed); return n };
        let (mut loose, mut count, mut read) = (0, 0, 0);
        for e in list.flatten() {
            if self.p.stop.load(Relaxed) { return n; }
            let Ok(m) = e.metadata() else { continue };
            if !self.follow(&m) { continue; }
            if m.is_dir() {
                let path = e.path();
                let k = match done.remove(&path) { Some(k) => k, None => self.dir(&path, &e.file_name().to_string_lossy(), done) };
                (n.size, n.files) = (n.size + k.size, n.files + k.files);
                n.kids.push(k);
            } else {
                let len = real_len(&m, || e.path());
                (n.size, n.files, count) = (n.size + len, n.files + 1, count + 1);
                loose += len;
                read += len;
                if len >= 32 << 20 { loose -= len; n.kids.push(Node { name: e.file_name().to_string_lossy().into(), size: len, files: 1, dir: false, kids: vec![] }); }
                if len >= BIG { self.big.lock().unwrap().push((len, e.path())); }
            }
        }
        self.p.files.fetch_add(count, Relaxed);
        self.p.bytes.fetch_add(read, Relaxed);
        // Les petits éléments sont fondus ensemble : la carte reste lisible et légère.
        let floor = (n.size / 300).max(1 << 20);
        let (keep, small): (Vec<_>, Vec<_>) = std::mem::take(&mut n.kids).into_iter().partition(|k| k.size >= floor);
        n.kids = keep;
        let rest = loose + small.iter().map(|k| k.size).sum::<u64>();
        if rest > 0 { n.kids.push(Node { name: "Petits éléments".into(), size: rest, files: 0, dir: false, kids: vec![] }); }
        n.kids.sort_by_key(|k| std::cmp::Reverse(k.size));
        n
    }
}

/// Place prise sur le disque : rien pour un fichier OneDrive « en ligne seulement », moins que
/// la taille affichée pour un fichier compressé ou à trous (disque virtuel de Docker ou de WSL).
fn real_len(m: &fs::Metadata, path: impl Fn() -> PathBuf) -> u64 {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let a = m.file_attributes();
        if a & (0x1000 | 0x40_0000) != 0 { return 0; }
        if a & (0x200 | 0x800) != 0 { return crate::sys::disk_size(&path(), m.len()).min(m.len()); }
    }
    #[cfg(unix)]
    { use std::os::unix::fs::MetadataExt; let _ = path; m.len().min(m.blocks() * 512) }
    #[cfg(not(unix))]
    m.len()
}

/// Mesure tout un disque. `None` si l'utilisateur arrête.
pub fn map(root: &Path, threads: usize, p: &Progress) -> Option<Map> {
    let big = Mutex::new(vec![]);
    #[cfg(unix)]
    let dev = { use std::os::unix::fs::MetadataExt; fs::metadata(root).ok()?.dev() };
    let w = Walk { p, big: &big, #[cfg(unix)] dev };
    // On découpe en quelques centaines de dossiers, répartis entre les fils.
    let mut todo = vec![root.to_path_buf()];
    for _ in 0..4 {
        if todo.len() > 300 { break; }
        let next: Vec<_> = todo.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()).filter(|e| e.metadata().is_ok_and(|m| m.is_dir() && w.follow(&m))).map(|e| e.path()).collect();
        if next.is_empty() { break; }
        todo = next;
    }
    let (next, done) = (AtomicUsize::new(0), Mutex::new(HashMap::new()));
    if todo[0] != root { std::thread::scope(|s| for _ in 0..threads { s.spawn(|| while let Some(d) = todo.get(next.fetch_add(1, Relaxed)) {
        if p.stop.load(Relaxed) { break; }
        let n = w.dir(d, &d.file_name().unwrap_or_default().to_string_lossy(), &mut HashMap::new());
        done.lock().unwrap().insert(d.clone(), n);
    }); }); }
    let tree = w.dir(root, &root.to_string_lossy(), &mut done.into_inner().unwrap());
    if p.stop.load(Relaxed) { return None; }
    let mut big = big.into_inner().unwrap();
    big.sort_by_key(|b| std::cmp::Reverse(b.0));
    big.truncate(60);
    Some(Map { root: root.into(), tree, big, denied: p.denied.load(Relaxed) })
}

/// Découpe un rectangle (x, y, largeur, hauteur) selon les poids, en gardant des cases presque carrées.
pub fn treemap(weights: &[f32], area: [f32; 4]) -> Vec<[f32; 4]> {
    let total: f32 = weights.iter().sum();
    let ([mut x, mut y, mut w, mut h], mut out, mut i) = (area, Vec::with_capacity(weights.len()), 0);
    if total <= 0.0 { return vec![[x, y, 0.0, 0.0]; weights.len()]; }
    let k = w * h / total;
    while i < weights.len() {
        let side = w.min(h).max(0.001);
        let worst = |s: f32, lo: f32, hi: f32| { let t = s / side; (hi / t / t).max(t * t / lo.max(1e-6)) };
        let (mut sum, mut best, mut n) = (0.0, f32::MAX, 0);
        for v in &weights[i..] {
            let a = v * k;
            // Les poids sont triés : le premier est le plus grand, le dernier le plus petit.
            let r = worst(sum + a, a, weights[i] * k);
            if n > 0 && r > best { break; }
            (sum, best, n) = (sum + a, r, n + 1);
        }
        let t = sum / side;
        let mut o = 0.0;
        for v in &weights[i..i + n] {
            let l = if sum > 0.0 { v * k / t.max(1e-6) } else { 0.0 };
            out.push(if w >= h { [x, y + o, t, l] } else { [x + o, y, l, t] });
            o += l;
        }
        if w >= h { x += t; w = (w - t).max(0.0) } else { y += t; h = (h - t).max(0.0) }
        i += n;
    }
    out
}

// -------------------------------------------------------------------- jeux

pub struct GameSize { pub name: String, pub dir: PathBuf, pub size: u64, /** place réellement prise */ pub disk: u64, pub direct_storage: bool, pub anticheat: Option<&'static str> }

/// Taille d'un jeu, et ce qui déconseille de le compresser.
pub fn game_size(name: &str, dir: &Path, anticheat: Option<&'static str>) -> GameSize {
    let mut g = GameSize { name: name.into(), dir: dir.into(), size: 0, disk: 0, direct_storage: false, anticheat };
    crate::clean::visit(dir, &mut |p, len, _| {
        g.size += len;
        g.disk += crate::sys::disk_size(p, len);
        g.direct_storage |= p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("dstorage"));
    });
    g
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn carte_exacte() {
        let d = std::env::temp_dir().join(format!("rizboost-carte-{}", std::process::id()));
        fs::create_dir_all(d.join("a/b/c/d/e/f")).unwrap();
        for (p, n) in [("a/un", 3 << 20), ("a/b/c/d/e/f/deux", 40 << 20), ("petit", 1000)] { fs::write(d.join(p), vec![1u8; n]).unwrap(); }
        let m = map(&d, 4, &Progress::default()).unwrap();
        assert_eq!((m.tree.files, m.denied), (3, 0));
        if cfg!(windows) { assert_eq!(m.tree.size, (43 << 20) + 1000); }
        assert_eq!(&*m.tree.kids[0].name, "a");
        assert_eq!(m.tree.kids.iter().map(|k| k.size).sum::<u64>(), m.tree.size, "rien ne se perd");
        let p = Progress::default(); p.stop.store(true, Relaxed);
        assert!(map(&d, 4, &p).is_none());
        fs::remove_dir_all(d).unwrap();
    }
    #[test] fn cases_sans_trou() {
        let w = [50.0, 30.0, 12.0, 5.0, 2.0, 1.0];
        let r = treemap(&w, [10.0, 20.0, 400.0, 200.0]);
        assert_eq!(r.len(), 6);
        for (r, w) in r.iter().zip(w) { assert!((r[2] * r[3] - w * 800.0).abs() < 1.0, "aire proportionnelle"); assert!(r[0] >= 9.9 && r[1] >= 19.9 && r[0] + r[2] <= 410.1 && r[1] + r[3] <= 220.1); }
        assert_eq!(treemap(&[0.0], [0.0, 0.0, 1.0, 1.0]).len(), 1);
    }
    #[test] fn bon_disque() {
        let d = |r: &str| Drive { root: r.into(), label: String::new(), model: String::new(), media: Media::Ssd, free: 1, total: 4, system: false, ntfs: true };
        let v = if cfg!(windows) { [d("C:\\"), d("D:\\")] } else { [d("/"), d("/mnt/jeux")] };
        let p = if cfg!(windows) { "d:/SteamLibrary/x" } else { "/mnt/jeux/x" };
        assert_eq!(drive_of(&v, Path::new(p)).unwrap().root, v[1].root);
        assert_eq!(v[0].used(), 0.75);
    }
}
