//! Partie Windows : registre, alimentation, minuterie, processus, diagnostic matériel.
use crate::{disks::{Drive, Media}, store::{Backup, Power, Saved}, tweaks::{Evidence::*, Status, Tweak}};
use serde::{Deserialize, Serialize};
use std::{ffi::c_void, io, mem::{size_of, zeroed}, path::{Path, PathBuf}, ptr::{null, null_mut}};
use windows_sys::{
    Wdk::Graphics::Direct3D::*,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Diagnostics::ToolHelp::*, LibraryLoader::*, Power::*, SystemInformation::*, Threading::*},
        UI::{Accessibility::STICKYKEYS, Shell::*, WindowsAndMessaging::*},
    },
    core::GUID,
};
use winreg::{RegKey, RegValue, enums::*};

// ---------------------------------------------------------------- réglages

pub const TWEAKS: &[Tweak] = &[
    Tweak { id: "game_mode", name: "Mode Jeu de Windows", recommended: true, admin: false, reboot: false, evidence: Proven,
        desc: "Empêche Windows Update d'installer des pilotes et de redémarrer pendant une partie. Déjà actif par défaut sur Windows 11." },
    Tweak { id: "game_dvr_off", name: "Couper l'enregistrement en arrière-plan (Game DVR)", recommended: true, admin: false, reboot: false, evidence: Proven,
        desc: "La Xbox Game Bar n'encode plus la vidéo en continu. Coupe aussi la fonction « enregistrer ce qui vient de se passer »." },
    Tweak { id: "windowed_opt", name: "Optimisations des jeux fenêtrés", recommended: true, admin: false, reboot: false, evidence: Proven,
        desc: "Fait passer les jeux DX10/DX11 fenêtrés ou sans bordure au mode d'affichage moderne : moins de latence. Windows 11." },
    Tweak { id: "vrr_opt", name: "Fréquence variable (VRR) en fenêtré", recommended: true, admin: false, reboot: false, evidence: Situational,
        desc: "Étend FreeSync / G-Sync aux jeux DX11 qui ne le gèrent pas eux-mêmes. Sans effet sans écran compatible." },
    Tweak { id: "mouse_accel_off", name: "Couper l'accélération de la souris", recommended: false, admin: false, reboot: false, evidence: Situational,
        desc: "Mouvement 1:1 sur le bureau et dans les vieux jeux. Les jeux récents lisent déjà la souris directement." },
    Tweak { id: "hags", name: "Planification GPU matérielle (HAGS)", recommended: false, admin: true, reboot: true, evidence: Situational,
        desc: "Nécessaire à la génération d'images DLSS. Ailleurs, l'effet va d'un petit gain à une petite perte : comparez avant/après." },
    Tweak { id: "timer_global", name: "Minuterie précise pour tout le système", recommended: false, admin: true, reboot: true, evidence: Situational,
        desc: "Permet à RizBoost de donner une minuterie de 0,5 ms aux jeux pendant une session. Régularise certains limiteurs d'images, contre un peu plus de travail processeur. Windows 11." },
    Tweak { id: "delivery_opt", name: "Pas de partage de mises à jour (P2P)", recommended: false, admin: true, reboot: false, evidence: Situational,
        desc: "Windows Update n'envoie plus de données à d'autres PC. Utile si votre débit montant est faible. Windows affichera « géré par votre organisation » sur cette option." },
    Tweak { id: "sticky_keys", name: "Pas de fenêtre « touches rémanentes » en jeu", recommended: true, admin: false, reboot: false, evidence: Proven,
        desc: "Appuyer cinq fois sur Maj n'ouvre plus de fenêtre qui vous sort de la partie." },
    Tweak { id: "silent_apps", name: "Pas d'applications installées en douce", recommended: true, admin: false, reboot: false, evidence: Situational,
        desc: "Windows n'installe plus d'applications suggérées et n'affiche plus de publicités dans le menu Démarrer." },
    Tweak { id: "browser_background", name: "Navigateurs vraiment fermés", recommended: false, admin: true, reboot: false, evidence: Situational,
        desc: "Brave, Chrome et Edge ne restent plus en mémoire après leur fermeture. Leurs notifications s'arrêtent avec eux. Ils afficheront « géré par votre organisation »." },
    Tweak { id: "widgets_off", name: "Couper les widgets de Windows 11", recommended: false, admin: true, reboot: true, evidence: Situational,
        desc: "Libère la mémoire prise par le panneau météo et actualités, même quand il est fermé." },
    Tweak { id: "background_apps", name: "Pas d'applications du Store en arrière-plan", recommended: false, admin: true, reboot: true, evidence: Situational,
        desc: "Elles ne tournent plus que lorsqu'elles sont ouvertes. Les notifications de WhatsApp, Courrier ou de l'horloge peuvent ne plus arriver." },
    Tweak { id: "telemetry_min", name: "Télémétrie au minimum", recommended: false, admin: true, reboot: true, evidence: Situational,
        desc: "Seules les données obligatoires partent chez Microsoft et le service qui les collecte ne démarre plus. Moins d'activité disque, utile surtout avec un disque dur." },
    Tweak { id: "last_access", name: "Ne pas noter la date de lecture des fichiers", recommended: false, admin: true, reboot: true, evidence: Situational,
        desc: "Évite une petite écriture à chaque fichier lu. Conseillé par Microsoft pour la vitesse des dossiers, surtout utile sur un disque dur." },
    Tweak { id: "hibernation_off", name: "Couper l'hibernation et le démarrage rapide", recommended: false, admin: true, reboot: false, evidence: Proven,
        desc: "Supprime un fichier caché de plusieurs gigaoctets sur C: et chaque démarrage repart de zéro. L'allumage prend quelques secondes de plus. À éviter sur un PC portable." },
    Tweak { id: "mpo_off", name: "Couper les plans d'affichage superposés (MPO)", recommended: false, admin: true, reboot: true, evidence: Weak,
        desc: "Seulement si vous voyez des scintillements ou des saccades avec deux écrans de fréquences différentes. Sinon, laissez Windows faire." },
    Tweak { id: "mmcss", name: "Réserve multimédia et limite réseau", recommended: false, admin: true, reboot: true, evidence: Weak,
        desc: "SystemResponsiveness à 10 et limite réseau multimédia levée. Très répandu, mais aucun gain d'images par seconde solide n'a été publié." },
];

/// Bits de l'interface d'accessibilité : le raccourci « cinq fois Maj ».
const STICKY: &str = r"HKCU\Control Panel\Accessibility\StickyKeys";
const STICKY_HOTKEY: u32 = 4;

#[derive(Clone, Copy, PartialEq)]
enum Val {
    Dw(u32), Sz(&'static str),
    /// Écrit la valeur, mais une valeur plus basse convient déjà.
    AtMost(u32),
    /// Écrit la valeur, mais tout nombre impair convient déjà.
    Odd(u32),
    /// Texte contenant un nombre : seul ce bit est retiré.
    NoBit(u32, u32),
}
fn parse_u32(raw: &(u32, Vec<u8>)) -> Option<u32> { as_string(raw).trim().parse().ok() }

enum Op {
    /// `absent_ok` : l'absence de la valeur équivaut déjà au réglage voulu.
    Reg { path: &'static str, name: &'static str, val: Val, absent_ok: bool },
    /// Une clé dans la chaîne « A=1;B=0; » des préférences DirectX.
    Dx { key: &'static str, val: &'static str },
}

const DX_PATH: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";
const DX_NAME: &str = "DirectXUserGlobalSettings";
const LAYERS: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
const MM: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile";
const FSO_FLAG: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";

fn ops(id: &str) -> Vec<Op> {
    let dw = |path, name, v| Op::Reg { path, name, val: Val::Dw(v), absent_ok: false };
    let sz = |path, name, v| Op::Reg { path, name, val: Val::Sz(v), absent_ok: false };
    match id {
        "game_mode" => vec![Op::Reg { path: r"HKCU\Software\Microsoft\GameBar", name: "AutoGameModeEnabled", val: Val::Dw(1), absent_ok: true }],
        "game_dvr_off" => vec![
            dw(r"HKCU\System\GameConfigStore", "GameDVR_Enabled", 0),
            dw(r"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0)],
        "windowed_opt" => vec![Op::Dx { key: "SwapEffectUpgradeEnable", val: "1" }],
        "vrr_opt" => vec![Op::Dx { key: "VRROptimizeEnable", val: "1" }],
        "mouse_accel_off" => ["MouseSpeed", "MouseThreshold1", "MouseThreshold2"].map(|n| sz(r"HKCU\Control Panel\Mouse", n, "0")).into(),
        "hags" => vec![dw(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", 2)],
        "timer_global" => vec![dw(r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\kernel", "GlobalTimerResolutionRequests", 1)],
        "delivery_opt" => vec![dw(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0)],
        "sticky_keys" => vec![Op::Reg { path: STICKY, name: "Flags", val: Val::NoBit(510, STICKY_HOTKEY), absent_ok: false }],
        "silent_apps" => ["SilentInstalledAppsEnabled", "SubscribedContent-338388Enabled", "SubscribedContent-338389Enabled"].map(|n| dw(r"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager", n, 0)).into(),
        "browser_background" => vec![
            dw(r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "StartupBoostEnabled", 0), dw(r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "BackgroundModeEnabled", 0),
            dw(r"HKLM\SOFTWARE\Policies\Google\Chrome", "BackgroundModeEnabled", 0), dw(r"HKLM\SOFTWARE\Policies\BraveSoftware\Brave", "BackgroundModeEnabled", 0)],
        "widgets_off" => vec![dw(r"HKLM\SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0)],
        "background_apps" => vec![dw(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", 2)],
        "telemetry_min" => vec![
            Op::Reg { path: r"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", name: "AllowTelemetry", val: Val::AtMost(1), absent_ok: false },
            // Absent : le service a été retiré de ce Windows.
            Op::Reg { path: r"HKLM\SYSTEM\CurrentControlSet\Services\DiagTrack", name: "Start", val: Val::Dw(4), absent_ok: true }],
        "last_access" => vec![Op::Reg { path: r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem", name: "NtfsDisableLastAccessUpdate", val: Val::Odd(0x8000_0001), absent_ok: false }],
        "hibernation_off" => vec![dw(r"HKLM\SYSTEM\CurrentControlSet\Control\Power", "HibernateEnabled", 0)],
        "mpo_off" => vec![dw(r"HKLM\SOFTWARE\Microsoft\Windows\Dwm", "OverlayTestMode", 5), dw(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "DisableOverlays", 1)],
        "mmcss" => vec![dw(MM, "SystemResponsiveness", 10), dw(MM, "NetworkThrottlingIndex", u32::MAX)],
        _ => vec![],
    }
}

fn split_root(path: &str) -> (RegKey, &str) {
    let (root, rest) = path.split_once('\\').unwrap_or((path, ""));
    (RegKey::predef(if root == "HKLM" { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }), rest)
}

fn read_raw(path: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    let (root, sub) = split_root(path);
    let v = root.open_subkey_with_flags(sub, KEY_READ).ok()?.get_raw_value(name).ok()?;
    Some((v.vtype as u32, v.bytes.into_owned()))
}

fn write_raw(path: &str, name: &str, value: &Option<(u32, Vec<u8>)>) -> io::Result<()> {
    let (root, sub) = split_root(path);
    match value {
        Some((t, bytes)) => {
            let vtype = match t { 1 => REG_SZ, 2 => REG_EXPAND_SZ, 3 => REG_BINARY, 4 => REG_DWORD, 7 => REG_MULTI_SZ, 11 => REG_QWORD,
                _ => return Err(io::Error::other("type de registre non géré")) };
            root.create_subkey_with_flags(sub, KEY_READ | KEY_WRITE)?.0.set_raw_value(name, &RegValue { bytes: bytes.as_slice().into(), vtype })
        }
        None => match root.open_subkey_with_flags(sub, KEY_READ | KEY_WRITE).and_then(|k| k.delete_value(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        },
    }
}

fn dword(v: u32) -> (u32, Vec<u8>) { (4, v.to_le_bytes().to_vec()) }
fn string(s: &str) -> (u32, Vec<u8>) { (1, s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()) }
fn as_string(raw: &(u32, Vec<u8>)) -> String {
    let w: Vec<u16> = raw.1.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&w).trim_end_matches('\0').to_string()
}
fn read_dword(path: &str, name: &str) -> Option<u32> {
    read_raw(path, name).filter(|r| r.0 == 4).and_then(|r| as_dword(&r))
}
fn as_dword(r: &(u32, Vec<u8>)) -> Option<u32> { Some(u32::from_le_bytes(r.1.get(..4)?.try_into().ok()?)) }
fn read_string(path: &str, name: &str) -> Option<String> { read_raw(path, name).map(|r| as_string(&r)) }

pub(crate) fn dx_get(list: &str, key: &str) -> Option<String> {
    list.split(';').filter_map(|p| p.split_once('=')).find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string())
}
/// Change une seule clé en gardant toutes les autres.
pub(crate) fn dx_set(list: &str, key: &str, val: Option<&str>) -> String {
    let mut out: String = list.split(';').map(str::trim).filter(|p| !p.is_empty() && p.split('=').next().map(str::trim) != Some(key))
        .map(|p| format!("{p};")).collect();
    if let Some(v) = val { out += &format!("{key}={v};"); }
    out
}

impl Op {
    fn target(&self) -> (&'static str, &'static str) {
        match self { Op::Reg { path, name, .. } => (path, name), Op::Dx { .. } => (DX_PATH, DX_NAME) }
    }
    fn is_set(&self) -> bool {
        let (p, n) = self.target();
        match self {
            Op::Reg { val, absent_ok, .. } => match (read_raw(p, n), val) {
                (None, _) => *absent_ok,
                (Some(r), Val::Dw(v)) => r == dword(*v),
                (Some(r), Val::Sz(s)) => as_string(&r) == *s,
                (Some(r), Val::AtMost(v)) => r.0 == 4 && as_dword(&r).is_some_and(|x| x <= *v),
                (Some(r), Val::Odd(_)) => as_dword(&r).is_some_and(|x| x & 1 == 1),
                (Some(r), Val::NoBit(_, bit)) => parse_u32(&r).is_some_and(|x| x & bit == 0),
            },
            Op::Dx { key, val } => read_string(p, n).and_then(|s| dx_get(&s, key)).as_deref() == Some(val),
        }
    }
    fn set(&self) -> io::Result<()> {
        let (p, n) = self.target();
        let raw = match self {
            Op::Reg { val: Val::Dw(v) | Val::AtMost(v) | Val::Odd(v), .. } => dword(*v),
            Op::Reg { val: Val::NoBit(usual, bit), .. } => string(&(read_raw(p, n).and_then(|r| parse_u32(&r)).unwrap_or(*usual) & !bit).to_string()),
            Op::Reg { val: Val::Sz(s), .. } => string(s),
            Op::Dx { key, val } => string(&dx_set(&read_string(p, n).unwrap_or_default(), key, Some(val))),
        };
        write_raw(p, n, &Some(raw))
    }
    fn restore(&self, saved: &Saved) -> io::Result<()> {
        let (p, n) = self.target();
        match self {
            Op::Reg { .. } => write_raw(p, n, &saved.original),
            // Ne remet que notre clé : les autres ont pu changer entre-temps.
            Op::Dx { key, .. } => {
                let before = saved.original.as_ref().map(as_string).and_then(|s| dx_get(&s, key));
                let now = dx_set(&read_string(p, n).unwrap_or_default(), key, before.as_deref());
                write_raw(p, n, &if now.is_empty() && saved.original.is_none() { None } else { Some(string(&now)) })
            }
        }
    }
}

pub fn status(id: &str) -> Status {
    let Some(t) = crate::tweaks::find(id) else { return Status::Unsupported("inconnu") };
    let build = windows_build();
    if matches!(id, "windowed_opt" | "timer_global" | "widgets_off") && build < 22000 { return Status::Unsupported("Windows 11 requis"); }
    if id == "hags" && !hags().supported { return Status::Unsupported("Non proposé par le pilote graphique"); }
    let on = if id == "hags" && read_dword(r"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode").is_none() { hags().enabled }
        else { ops(id).iter().all(Op::is_set) };
    if on { Status::Active { managed: Backup::load(t.admin).0.contains_key(id) } } else { Status::Inactive }
}

pub fn apply(id: &str) -> Result<(), String> {
    let t = crate::tweaks::find(id).ok_or("réglage inconnu")?;
    match status(id) { Status::Unsupported(why) => return Err(why.into()), Status::Active { .. } => return Ok(()), _ => {} }
    let ops = ops(id);
    let mut b = Backup::load(t.admin);
    // La toute première valeur d'origine est conservée, même après plusieurs applications.
    b.0.entry(id.into()).or_insert_with(|| ops.iter().map(|o| {
        let (p, n) = o.target();
        Saved { path: p.into(), name: n.into(), original: read_raw(p, n) }
    }).collect());
    b.save(t.admin).map_err(|e| format!("sauvegarde impossible, rien n'a été changé : {e}"))?;
    // Ce qui est déjà bon n'est pas réécrit : on ne crée pas la clé d'un service absent.
    for o in ops.iter().filter(|o| !o.is_set()) {
        if let Err(e) = o.set() { let _ = revert(id); return Err(e.to_string()); }
    }
    after(id);
    Ok(())
}

pub fn revert(id: &str) -> Result<(), String> {
    let t = crate::tweaks::find(id).ok_or("réglage inconnu")?;
    let mut b = Backup::load(t.admin);
    let Some(saved) = b.0.get(id) else { return Ok(()) };
    // Les emplacements viennent du code, jamais du fichier de sauvegarde.
    for o in ops(id) {
        let (p, n) = o.target();
        if let Some(s) = saved.iter().find(|s| s.path == p && s.name == n) { o.restore(s).map_err(|e| e.to_string())?; }
    }
    b.0.remove(id);
    b.save(t.admin).map_err(|e| e.to_string())?;
    after(id);
    Ok(())
}

/// Lance un outil de System32 sans fenêtre et attend sa fin.
fn system_tool(name: &str, args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    let dir = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into()).join("System32");
    std::process::Command::new(dir.join(name)).args(args).creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

fn after(id: &str) {
    match id {
        // Seul l'outil de Windows crée ou supprime vraiment hiberfil.sys.
        "hibernation_off" => { let on = !ops(id).iter().all(Op::is_set); system_tool("powercfg.exe", &["/hibernate", if on { "on" } else { "off" }]); return }
        "sticky_keys" => {
            let mut k = STICKYKEYS { cbSize: size_of::<STICKYKEYS>() as u32, dwFlags: read_string(STICKY, "Flags").and_then(|s| s.parse().ok()).unwrap_or(510) };
            unsafe { SystemParametersInfoW(SPI_SETSTICKYKEYS, k.cbSize, (&raw mut k).cast(), 0); }
            return
        }
        "mouse_accel_off" => {}
        _ => return,
    }
    let get = |n| read_string(r"HKCU\Control Panel\Mouse", n).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
    let mut v = [get("MouseThreshold1"), get("MouseThreshold2"), get("MouseSpeed")];
    unsafe { SystemParametersInfoW(SPI_SETMOUSE, 0, v.as_mut_ptr().cast(), SPIF_SENDCHANGE); }
}

// ------------------------------------------------ préférences par exécutable

/// Carte graphique dédiée et plein écran classique pour un jeu. Pris en compte au lancement suivant.
pub fn set_exe_prefs(exe: &Path, high_gpu: bool, fso_off: bool) -> Vec<String> {
    let mut log = Vec::new();
    let name = exe.to_string_lossy().to_string();
    let mut b = Backup::load(false);
    let mut write = |path: &str, new: String, msg: &str| {
        b.0.entry(format!("exe|{path}|{name}")).or_insert_with(|| vec![Saved { path: path.into(), name: name.clone(), original: read_raw(path, &name) }]);
        if b.save(false).is_ok() && write_raw(path, &name, &Some(string(&new))).is_ok() { log.push(msg.to_string()); }
    };
    if high_gpu && gpus().len() > 1 {
        let cur = read_string(DX_PATH, &name).unwrap_or_default();
        if dx_get(&cur, "GpuPreference").is_none() {
            write(DX_PATH, dx_set(&cur, "GpuPreference", Some("2")), "Carte graphique dédiée imposée (au prochain lancement du jeu)");
        }
    }
    if fso_off {
        let cur = read_string(LAYERS, &name).unwrap_or_default();
        if !cur.contains(FSO_FLAG) {
            let new = if cur.is_empty() { format!("~ {FSO_FLAG}") } else { format!("{cur} {FSO_FLAG}") };
            write(LAYERS, new, "Optimisations plein écran coupées (au prochain lancement du jeu)");
        }
    }
    log
}

pub fn exe_prefs_count() -> usize { Backup::load(false).0.keys().filter(|k| k.starts_with("exe|")).count() }

pub fn revert_exe_prefs() -> Result<(), String> {
    let mut b = Backup::load(false);
    let keys: Vec<String> = b.0.keys().filter(|k| k.starts_with("exe|")).cloned().collect();
    for k in keys {
        for s in &b.0[&k] {
            if s.path == DX_PATH || s.path == LAYERS { write_raw(&s.path, &s.name, &s.original).map_err(|e| e.to_string())?; }
        }
        b.0.remove(&k);
    }
    b.save(false).map_err(|e| e.to_string())
}

// ------------------------------------------------------------- démarrage auto

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
pub fn autostart() -> bool { read_raw(RUN, "RizBoost").is_some() }
pub fn set_autostart(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let v = on.then(|| string(&format!("\"{}\" --minimized", exe.display())));
    write_raw(RUN, "RizBoost", &v).map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ élévation

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// `minutes` : attente maximale.
pub fn run_elevated(args: &[&str], minutes: u32) -> Result<(), String> {
    let exe = wide(&std::env::current_exe().map_err(|e| e.to_string())?.to_string_lossy());
    // Les arguments sont des identifiants internes sans espace ni guillemet.
    let (params, verb) = (wide(&args.join(" ")), wide("runas"));
    unsafe {
        let mut i: SHELLEXECUTEINFOW = zeroed();
        i.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        i.fMask = SEE_MASK_NOCLOSEPROCESS;
        i.lpVerb = verb.as_ptr();
        i.lpFile = exe.as_ptr();
        i.lpParameters = params.as_ptr();
        i.nShow = SW_HIDE;
        if ShellExecuteExW(&mut i) == 0 {
            return Err(if GetLastError() == ERROR_CANCELLED { "Droits administrateur refusés : rien n'a été changé.".into() }
                else { format!("Élévation impossible : {}", io::Error::last_os_error()) });
        }
        let h = Handle(i.hProcess);
        if WaitForSingleObject(h.0, minutes * 60_000) != WAIT_OBJECT_0 { return Err("Le processus administrateur est trop long : il continue en arrière-plan.".into()); }
        let mut code = 1;
        GetExitCodeProcess(h.0, &mut code);
        if code == 0 { Ok(()) } else { Err(format!("L'opération a échoué en partie (code {code}).")) }
    }
}

/// Exécuté par le processus élevé : retire les composants Windows remplacés par des plus récents.
pub fn clean_components() -> i32 { if system_tool("Dism.exe", &["/Online", "/Cleanup-Image", "/StartComponentCleanup", "/Quiet"]) { 0 } else { 1 } }
/// Exécuté par le processus élevé : TRIM d'un SSD. Refuse tout ce qui n'est pas la lettre d'un SSD présent.
pub fn trim(letter: &str) -> i32 {
    let ok = drives().iter().any(|d| d.letter() == letter && matches!(d.media, Media::Nvme | Media::Ssd));
    if ok && system_tool("defrag.exe", &[letter, "/L"]) { 0 } else { 1 }
}
pub fn trim_enabled() -> bool { read_dword(r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem", "DisableDeleteNotification").unwrap_or(0) == 0 }

/// Compression transparente de Windows (celle de CompactOS), ou retour à la normale.
pub fn compress(dir: &Path, on: bool) -> bool {
    let s = format!("/s:{}", dir.display());
    let (verb, exe) = if on { ("/c", "/exe:xpress8k") } else { ("/u", "/exe") };
    system_tool("compact.exe", &[verb, &s, "/a", "/i", "/q", exe])
}
/// Place réellement occupée par un fichier.
pub fn disk_size(p: &Path, len: u64) -> u64 {
    let mut hi = 0;
    unsafe { let lo = windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW(wide(&p.to_string_lossy()).as_ptr(), &mut hi); if lo == u32::MAX && GetLastError() != 0 { len } else { (hi as u64) << 32 | lo as u64 } }
}

/// Montre un fichier ou un dossier dans l'Explorateur, sans rien ouvrir.
pub fn reveal(p: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
}

pub fn open(target: &str) {
    let (t, v) = (wide(target), wide("open"));
    unsafe { ShellExecuteW(null_mut(), v.as_ptr(), t.as_ptr(), null(), null(), SW_SHOWNORMAL); }
}

// ------------------------------------------------------------------ processus

struct Handle(HANDLE);
impl Drop for Handle { fn drop(&mut self) { if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE { unsafe { CloseHandle(self.0); } } } }

fn open_process(pid: u32, access: u32) -> Option<Handle> {
    let h = unsafe { OpenProcess(access, 0, pid) };
    (!h.is_null()).then_some(Handle(h))
}

/// Liste (pid, nom) via un instantané système : n'ouvre aucun processus.
pub fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let snap = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0));
        if snap.0 == INVALID_HANDLE_VALUE { return out; }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap.0, &mut e);
        while ok != 0 {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            ok = Process32NextW(snap.0, &mut e);
        }
    }
    out
}

pub fn process_path(pid: u32) -> Option<PathBuf> {
    let h = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut buf = [0u16; 2048];
    let mut len = buf.len() as u32;
    (unsafe { QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) } != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]).into())
}

fn started_at(h: &Handle) -> u64 {
    unsafe {
        let (mut c, mut a, mut b, mut d): (FILETIME, FILETIME, FILETIME, FILETIME) = zeroed();
        GetProcessTimes(h.0, &mut c, &mut a, &mut b, &mut d);
        (c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64
    }
}

fn throttling(h: &Handle) -> Option<PROCESS_POWER_THROTTLING_STATE> {
    unsafe {
        let mut s: PROCESS_POWER_THROTTLING_STATE = zeroed();
        s.Version = PROCESS_POWER_THROTTLING_CURRENT_VERSION;
        (GetProcessInformation(h.0, ProcessPowerThrottling, (&raw mut s).cast(), size_of_val(&s) as u32) != 0).then_some(s)
    }
}
fn set_throttling(h: HANDLE, control: u32, state: u32) -> bool {
    let s = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: control, StateMask: state };
    unsafe { SetProcessInformation(h, ProcessPowerThrottling, (&raw const s).cast(), size_of_val(&s) as u32) != 0 }
}

/// Processus d'arrière-plan mis en mode efficacité, avec de quoi le remettre comme avant.
#[derive(Clone, Serialize, Deserialize)]
pub struct Eco { pid: u32, started: u64, control: u32, state: u32, class: Option<u32>, memory: Option<u32> }

fn memory_priority(h: &Handle) -> Option<u32> {
    unsafe {
        let mut m = MEMORY_PRIORITY_INFORMATION { MemoryPriority: 0 };
        (GetProcessInformation(h.0, ProcessMemoryPriority, (&raw mut m).cast(), size_of_val(&m) as u32) != 0).then_some(m.MemoryPriority)
    }
}
fn set_memory_priority(h: &Handle, v: MEMORY_PRIORITY) -> bool {
    let m = MEMORY_PRIORITY_INFORMATION { MemoryPriority: v };
    unsafe { SetProcessInformation(h.0, ProcessMemoryPriority, (&raw const m).cast(), size_of_val(&m) as u32) != 0 }
}

fn session_of(pid: u32) -> Option<u32> { let mut s = 0; (unsafe { windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut s) } != 0).then_some(s) }

/// Même recette que le « mode d'efficacité » du Gestionnaire des tâches, en un peu moins sévère :
/// EcoQoS, priorité réduite, et mémoire rendue en premier si elle vient à manquer.
/// `names` : liste de l'utilisateur. `all` : tous ses autres programmes, sauf ceux que `keep` protège.
pub fn eco_on(names: &[String], all: bool, keep: impl Fn(&str) -> bool, game: u32) -> Vec<Eco> {
    let me = std::process::id();
    let mine = session_of(me);
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase() + "\\";
    // Les processus voisins du jeu (son lanceur interne, son moteur web) restent à pleine vitesse.
    let home = process_path(game).and_then(|p| p.parent().map(|p| p.to_string_lossy().to_lowercase() + "\\")).filter(|_| game != 0);
    processes().into_iter().filter(|(pid, n)| {
        if *pid < 8 || *pid == game || *pid == me || keep(n) { return false; }
        if names.iter().any(|x| x.eq_ignore_ascii_case(n)) { return true; }
        if !all || session_of(*pid) != mine { return false; }
        let Some(path) = process_path(*pid).map(|p| p.to_string_lossy().to_lowercase()) else { return false };
        !path.starts_with(&windows) && home.as_ref().is_none_or(|h| !path.starts_with(h))
    }).filter_map(|(pid, _)| {
        let h = open_process(pid, PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION)?;
        let old = throttling(&h)?;
        // Déjà en éco (les navigateurs le font sur leurs onglets cachés) : on n'y touche pas.
        if old.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0 { return None; }
        if !set_throttling(h.0, old.ControlMask | PROCESS_POWER_THROTTLING_EXECUTION_SPEED, old.StateMask | PROCESS_POWER_THROTTLING_EXECUTION_SPEED) { return None; }
        let mut e = Eco { pid, started: started_at(&h), control: old.ControlMask, state: old.StateMask, class: None, memory: None };
        // Une priorité choisie par le programme lui-même est respectée.
        let class = unsafe { GetPriorityClass(h.0) };
        if class == NORMAL_PRIORITY_CLASS && unsafe { SetPriorityClass(h.0, BELOW_NORMAL_PRIORITY_CLASS) } != 0 { e.class = Some(class); }
        if let Some(m) = memory_priority(&h).filter(|m| *m > MEMORY_PRIORITY_LOW) && set_memory_priority(&h, MEMORY_PRIORITY_LOW) { e.memory = Some(m); }
        Some(e)
    }).collect()
}

pub fn eco_off(list: Vec<Eco>) {
    for e in list {
        // Un pid peut avoir été réutilisé : on vérifie que c'est bien le même processus.
        if let Some(h) = open_process(e.pid, PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION).filter(|h| started_at(h) == e.started) {
            set_throttling(h.0, e.control, e.state);
            if let Some(c) = e.class && unsafe { GetPriorityClass(h.0) } == BELOW_NORMAL_PRIORITY_CLASS { unsafe { SetPriorityClass(h.0, c); } }
            if let Some(m) = e.memory { set_memory_priority(&h, m); }
        }
    }
}

/// De quoi rendre au jeu sa priorité et ses cœurs d'origine.
pub struct Tuned { pid: u32, started: u64, class: Option<(u32, u32)>, cores: bool }

/// Priorité et cœurs du jeu. Jamais appelé pour un jeu protégé par un anti-cheat.
pub fn tune_game(pid: u32, prio: crate::games::Priority, cores: crate::games::Cores) -> (Vec<String>, Option<Tuned>) {
    use crate::games::{Cores, Priority};
    let Some(h) = open_process(pid, TUNE_ACCESS) else { return (vec!["Le jeu refuse l'accès : priorité inchangée".into()], None) };
    let (mut log, mut t) = (Vec::new(), Tuned { pid, started: started_at(&h), class: None, cores: false });
    let old = unsafe { GetPriorityClass(h.0) };
    let class = match prio { Priority::Normal => None, Priority::AboveNormal => Some(ABOVE_NORMAL_PRIORITY_CLASS), Priority::High => Some(HIGH_PRIORITY_CLASS) };
    // Un jeu qui s'est déjà donné une priorité plus haute garde son choix.
    if let Some(c) = class && old != c && old != HIGH_PRIORITY_CLASS && old != 0 && unsafe { SetPriorityClass(h.0, c) } != 0 {
        t.class = Some((old, c));
        log.push(format!("Priorité du jeu : {}", prio.label()));
    }
    if cores != Cores::All {
        let ids = cpu_set_ids(cores);
        if ids.is_empty() { log.push(format!("{} : sans objet sur ce processeur", cores.label())); }
        else if unsafe { SetProcessDefaultCpuSets(h.0, ids.as_ptr(), ids.len() as u32) } != 0 {
            t.cores = true;
            log.push(format!("{} : {} processeurs logiques", cores.label(), ids.len()));
        }
    }
    (log, Some(t))
}

const TUNE_ACCESS: u32 = PROCESS_SET_INFORMATION | PROCESS_SET_LIMITED_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION;

pub fn untune_game(t: Tuned) {
    let Some(h) = open_process(t.pid, TUNE_ACCESS).filter(|h| started_at(h) == t.started) else { return };
    unsafe {
        if let Some((old, set)) = t.class && GetPriorityClass(h.0) == set { SetPriorityClass(h.0, old); }
        if t.cores { SetProcessDefaultCpuSets(h.0, null(), 0); }
    }
}

/// Une fenêtre visible du processus contient ce texte dans son titre.
pub fn has_hint(pid: u32, hint: &str) -> bool {
    struct Find { pid: u32, hint: String, found: bool }
    unsafe extern "system" fn each(w: HWND, p: LPARAM) -> i32 {
        unsafe {
            let f = &mut *(p as *mut Find);
            let (mut pid, mut buf) = (0, [0u16; 256]);
            GetWindowThreadProcessId(w, &mut pid);
            if pid == f.pid && IsWindowVisible(w) != 0 {
                let n = GetWindowTextW(w, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                f.found |= crate::games::hinted(&String::from_utf16_lossy(&buf[..n]), &f.hint);
            }
            !f.found as i32
        }
    }
    let mut f = Find { pid, hint: hint.into(), found: false };
    unsafe { EnumWindows(Some(each), &raw mut f as LPARAM); }
    f.found
}

// ------------------------------------------------------------------ minuterie

fn nt_set_timer(units_100ns: u32, on: bool) -> bool {
    type F = unsafe extern "system" fn(u32, u8, *mut u32) -> i32;
    unsafe {
        let m = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        let Some(f) = GetProcAddress(m, c"NtSetTimerResolution".as_ptr().cast()) else { return false };
        let f: F = std::mem::transmute(f);
        let mut cur = 0;
        f(units_100ns, on as u8, &mut cur) == 0
    }
}
pub fn timer_on() -> bool {
    // Sans ceci, Windows 11 ignore la demande quand notre fenêtre est réduite.
    set_throttling(unsafe { GetCurrentProcess() }, PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, 0);
    nt_set_timer(5000, true)
}
pub fn timer_off() { nt_set_timer(5000, false); }
/// Vrai si notre demande de minuterie profite aussi aux autres processus.
pub fn timer_is_global() -> bool {
    windows_build() < 19041 || (windows_build() >= 22000 && ops("timer_global").iter().all(Op::is_set))
}

// --------------------------------------------------------------- alimentation

const BALANCED: u128 = 0x381b4222_f694_41f0_9685_ff5bb260df2e;
const HIGH: u128 = 0x8c5e7fda_e8bf_4a96_9a85_a6e23a8c635c;
const SAVER: u128 = 0xa1841308_3541_4fab_bc81_f71556f20b4a;

fn guid_num(g: &GUID) -> u128 {
    (g.data1 as u128) << 96 | (g.data2 as u128) << 80 | (g.data3 as u128) << 64 | u64::from_be_bytes(g.data4) as u128
}
pub fn active_plan() -> Option<u128> {
    unsafe {
        let mut p: *mut GUID = null_mut();
        if PowerGetActiveScheme(null_mut(), &mut p) != 0 || p.is_null() { return None; }
        let g = guid_num(&*p);
        LocalFree(p.cast());
        Some(g)
    }
}
pub fn set_plan(g: u128) -> bool { unsafe { PowerSetActiveScheme(null_mut(), &GUID::from_u128(g)) == 0 } }
pub fn plan_name(g: u128) -> Option<String> {
    unsafe {
        let (mut buf, mut len) = ([0u8; 1024], 1024u32);
        (PowerReadFriendlyName(null_mut(), &GUID::from_u128(g), null(), null(), buf.as_mut_ptr(), &mut len) == 0)
            .then(|| as_string(&(1, buf[..len as usize].to_vec())))
    }
}
fn on_battery() -> bool { unsafe { let mut s: SYSTEM_POWER_STATUS = zeroed(); GetSystemPowerStatus(&mut s) != 0 && s.ACLineStatus == 0 } }

/// Plan visé pendant une session, ou `None` pour ne rien changer.
pub fn wanted_plan(mode: Power) -> Option<u128> {
    let cur = active_plan()?;
    pick_plan(mode, cur, topology().asymmetric_l3(), on_battery()).filter(|g| *g != cur && plan_name(*g).is_some())
}
pub(crate) fn pick_plan(mode: Power, current: u128, dual_x3d: bool, battery: bool) -> Option<u128> {
    match mode {
        Power::Keep => None,
        Power::High => Some(HIGH),
        Power::Balanced => Some(BALANCED),
        Power::Auto if battery => None,
        // Les X3D à deux puces comptent sur le parcage de cœurs du plan Équilibré.
        Power::Auto if dual_x3d => Some(BALANCED),
        // Un plan personnalisé est un choix de l'utilisateur : on le respecte.
        Power::Auto => matches!(current, BALANCED | SAVER).then_some(HIGH),
    }
}

// ----------------------------------------------------------------- processeur

#[derive(Default, Clone)]
pub struct Topology { pub name: String, pub logical: usize, pub physical: usize, pub hybrid: bool, /** (taille, masque) */ pub l3: Vec<(u32, usize)> }
impl Topology {
    pub fn asymmetric_l3(&self) -> bool { self.l3.iter().map(|x| x.0).max() != self.l3.iter().map(|x| x.0).min() }
}

struct Cpu { id: u32, index: u8, core: u8, class: u8, group: u16 }
fn cpus() -> Vec<Cpu> {
    unsafe {
        let mut len = 0;
        GetSystemCpuSetInformation(null_mut(), 0, &mut len, GetCurrentProcess(), 0);
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        if len == 0 || GetSystemCpuSetInformation(buf.as_mut_ptr().cast(), len, &mut len, GetCurrentProcess(), 0) == 0 { return vec![]; }
        let (base, mut off, mut out) = (buf.as_ptr().cast::<u8>(), 0usize, vec![]);
        while off + size_of::<SYSTEM_CPU_SET_INFORMATION>() <= len as usize {
            let i = &*base.add(off).cast::<SYSTEM_CPU_SET_INFORMATION>();
            let c = &i.Anonymous.CpuSet;
            out.push(Cpu { id: c.Id, index: c.LogicalProcessorIndex, core: c.CoreIndex, class: c.EfficiencyClass, group: c.Group });
            if i.Size == 0 { break; }
            off += i.Size as usize;
        }
        out
    }
}

pub fn topology() -> &'static Topology {
    static T: std::sync::OnceLock<Topology> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let c = cpus();
        let cores: std::collections::BTreeSet<_> = c.iter().map(|x| (x.group, x.core)).collect();
        let mut t = Topology {
            name: read_string(r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default().trim().into(),
            logical: c.len(), physical: cores.len(), hybrid: c.iter().any(|x| x.class != c[0].class), l3: vec![],
        };
        unsafe {
            let mut len = 0;
            GetLogicalProcessorInformationEx(RelationCache, null_mut(), &mut len);
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            if len > 0 && GetLogicalProcessorInformationEx(RelationCache, buf.as_mut_ptr().cast(), &mut len) != 0 {
                let (base, mut off) = (buf.as_ptr().cast::<u8>(), 0usize);
                while off < len as usize {
                    let i = &*base.add(off).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
                    let k = &i.Anonymous.Cache;
                    if k.Level == 3 { t.l3.push((k.CacheSize, k.Anonymous.GroupMask.Mask)); }
                    if i.Size == 0 { break; }
                    off += i.Size as usize;
                }
            }
        }
        t
    })
}

fn cpu_set_ids(mode: crate::games::Cores) -> Vec<u32> {
    use crate::games::Cores;
    let (all, topo) = (cpus(), topology());
    let total = all.len();
    let ids: Vec<u32> = match mode {
        Cores::All => vec![],
        Cores::Physical => { let mut seen = std::collections::BTreeSet::new(); all.iter().filter(|c| seen.insert((c.group, c.core))).map(|c| c.id).collect() }
        Cores::Performance => { let best = all.iter().map(|c| c.class).max().unwrap_or(0); all.iter().filter(|c| c.class == best).map(|c| c.id).collect() }
        Cores::VCache if topo.asymmetric_l3() => {
            let mask = topo.l3.iter().max_by_key(|x| x.0).map_or(0, |x| x.1);
            all.iter().filter(|c| c.group == 0 && mask >> c.index & 1 == 1).map(|c| c.id).collect()
        }
        Cores::VCache => vec![],
    };
    // Tous les cœurs = aucune restriction utile.
    if ids.len() == total { vec![] } else { ids }
}

// -------------------------------------------------------- mémoire et démarrage

/// (utilisée, totale) en octets.
pub fn ram() -> (u64, u64) {
    unsafe {
        let mut m: MEMORYSTATUSEX = zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut m);
        (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys)
    }
}

pub struct AppMem { pub name: String, pub pids: Vec<u32>, pub bytes: u64, pub closable: bool }

fn memory_of(pid: u32) -> Option<(u64, PathBuf)> {
    use windows_sys::Win32::System::ProcessStatus::*;
    let h = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    unsafe {
        // Même chiffre que le Gestionnaire des tâches ; la version courte sert aux Windows plus anciens.
        let mut m: PROCESS_MEMORY_COUNTERS_EX2 = zeroed();
        let ok = GetProcessMemoryInfo(h.0, (&raw mut m).cast(), size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32) != 0;
        let bytes = if ok { m.PrivateWorkingSetSize } else {
            let mut m: PROCESS_MEMORY_COUNTERS = zeroed();
            if GetProcessMemoryInfo(h.0, &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32) == 0 { return None; }
            m.WorkingSetSize
        };
        let (mut buf, mut len) = ([0u16; 1024], 1024u32);
        let n = if QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) != 0 { len as usize } else { 0 };
        Some((bytes as u64, String::from_utf16_lossy(&buf[..n]).into()))
    }
}

unsafe extern "system" fn collect(w: HWND, p: LPARAM) -> i32 {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        if IsWindowVisible(w) != 0 { (*(p as *mut Vec<(HWND, u32)>)).push((w, pid)); }
        1
    }
}
fn windows() -> Vec<(HWND, u32)> { let mut v: Vec<(HWND, u32)> = vec![]; unsafe { EnumWindows(Some(collect), &raw mut v as LPARAM); } v }

/// Programmes regroupés par nom, du plus gourmand au plus léger. `skip` : jeux à ne pas interroger.
pub fn apps(skip: impl Fn(&str) -> bool) -> Vec<AppMem> {
    let win = windows();
    let mut map: std::collections::HashMap<String, AppMem> = Default::default();
    for (pid, name) in processes() {
        if pid < 8 || pid == std::process::id() || skip(&name) { continue; }
        let Some((bytes, path)) = memory_of(pid) else { continue };
        let a = map.entry(name.to_lowercase()).or_insert_with(|| AppMem { name, pids: vec![], bytes: 0, closable: false });
        a.bytes += bytes;
        a.pids.push(pid);
        // Seuls les programmes avec une fenêtre, hors composants de Windows, peuvent être fermés ici.
        let system = path.as_os_str().is_empty() || path.to_string_lossy().to_lowercase().starts_with(r"c:\windows\");
        a.closable |= !system && win.iter().any(|w| w.1 == pid);
    }
    let mut v: Vec<_> = map.into_values().collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    v
}

/// Demande une fermeture normale, comme un clic sur la croix : le programme peut proposer d'enregistrer.
pub fn close_app(pids: &[u32]) -> usize {
    windows().iter().filter(|(w, pid)| pids.contains(pid) && unsafe { PostMessageW(*w, WM_CLOSE, 0, 0) } != 0).count()
}

const APPROVED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
pub struct Startup { pub name: String, pub enabled: bool }
/// Programmes lancés à l'ouverture de session de l'utilisateur.
pub fn startup() -> Vec<Startup> {
    let (root, sub) = split_root(RUN);
    let Ok(k) = root.open_subkey_with_flags(sub, KEY_READ) else { return vec![] };
    let mut v: Vec<_> = k.enum_values().flatten().map(|(n, _)| n).filter(|n| !n.is_empty() && n != "RizBoost")
        .map(|name| Startup { enabled: read_raw(APPROVED, &name).is_none_or(|r| r.1.first().is_none_or(|b| b & 1 == 0)), name }).collect();
    v.sort_by_key(|s| s.name.to_lowercase());
    v
}
/// Même mécanisme que le Gestionnaire des tâches : l'entrée reste, elle est juste désactivée.
pub fn set_startup(name: &str, on: bool) -> Result<(), String> {
    let mut b = vec![if on { 2u8 } else { 3 }, 0, 0, 0];
    b.extend([0u8; 8]);
    write_raw(APPROVED, name, &Some((3, b))).map_err(|e| e.to_string())
}

/// (libre, total) du disque système.
pub fn disk() -> (u64, u64) { space(&std::env::var("SystemDrive").map(|d| d + "\\").unwrap_or_else(|_| "C:\\".into())).unwrap_or((0, 0)) }
fn space(root: &str) -> Option<(u64, u64)> {
    let (mut free, mut total) = (0, 0);
    (unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide(root).as_ptr(), &mut free, &mut total, null_mut()) } != 0 && total > 0).then_some((free, total))
}

/// Tous les disques fixes et clés USB, avec leur type réel. Aucun droit particulier requis.
pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::{Storage::FileSystem::*, System::Diagnostics::Debug::*};
    // Un lecteur de cartes vide ne doit pas ouvrir de fenêtre d'erreur.
    let mut before = 0;
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut before); }
    let mask = unsafe { GetLogicalDrives() };
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
    let v = (0..26u8).filter(|i| mask >> i & 1 == 1).filter_map(|i| {
        let letter = format!("{}:", (b'A' + i) as char);
        let root = format!("{letter}\\");
        let r = wide(&root);
        let kind = unsafe { GetDriveTypeW(r.as_ptr()) };
        // 2 : amovible, 3 : fixe. Ni réseau, ni CD.
        if kind != 2 && kind != 3 { return None; }
        let (free, total) = space(&root).filter(|s| s.1 > 1 << 30)?;
        let (mut name, mut fs) = ([0u16; 261], [0u16; 64]);
        unsafe { GetVolumeInformationW(r.as_ptr(), name.as_mut_ptr(), 261, null_mut(), null_mut(), null_mut(), fs.as_mut_ptr(), 64); }
        let (media, model) = drive_kind(&letter);
        Some(Drive { system: letter == system, label: from_wide(&name), model, media: if kind == 2 { Media::Usb } else { media }, free, total, ntfs: from_wide(&fs) == "NTFS", root: root.into() })
    }).collect();
    unsafe { SetThreadErrorMode(before, null_mut()); }
    v
}
fn drive_kind(letter: &str) -> (Media, String) {
    use windows_sys::Win32::{Storage::FileSystem::*, System::{IO::DeviceIoControl, Ioctl::*}};
    unsafe {
        // Accès 0 : on interroge le disque sans pouvoir le lire ni l'écrire.
        let h = Handle(CreateFileW(wide(&format!(r"\\.\{letter}")).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()));
        if h.0 == INVALID_HANDLE_VALUE { return (Media::Unknown, String::new()); }
        let ask = |id, out: &mut [u64]| {
            let mut q: STORAGE_PROPERTY_QUERY = zeroed();
            (q.PropertyId, q.QueryType) = (id, PropertyStandardQuery);
            let mut n = 0;
            (DeviceIoControl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, (&raw const q).cast(), size_of_val(&q) as u32, out.as_mut_ptr().cast(), size_of_val(out) as u32, &mut n, null_mut()) != 0).then_some(n as usize)
        };
        let (mut seek, mut buf) = ([0u64; 2], [0u64; 128]);
        let spins = ask(StorageDeviceSeekPenaltyProperty, &mut seek).map(|_| (*seek.as_ptr().cast::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()).IncursSeekPenalty);
        let Some(n) = ask(StorageDeviceProperty, &mut buf) else { return (Media::Unknown, String::new()) };
        let d = &*buf.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>();
        let bytes = std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), n.min(1024));
        let text = |o: u32| if o == 0 { String::new() } else { bytes.get(o as usize..).map_or(String::new(), |b| String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).trim().to_string()) };
        let media = match d.BusType { b if b == BusTypeNvme => Media::Nvme, b if b == BusTypeUsb => Media::Usb, _ => match spins { Some(s) if s as u8 != 0 => Media::Hdd, Some(_) => Media::Ssd, None => Media::Unknown } };
        (media, text(d.ProductIdOffset))
    }
}

/// Corbeille d'un disque : (octets, éléments).
pub fn trash(root: &Path) -> (u64, u64) {
    unsafe { let mut i: SHQUERYRBINFO = zeroed(); i.cbSize = size_of::<SHQUERYRBINFO>() as u32; if SHQueryRecycleBinW(wide(&root.to_string_lossy()).as_ptr(), &mut i) == 0 { (i.i64Size as u64, i.i64NumItems as u64) } else { (0, 0) } }
}
pub fn empty_trash(root: &Path) -> bool { unsafe { SHEmptyRecycleBinW(null_mut(), wide(&root.to_string_lossy()).as_ptr(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) == 0 } }

/// Barre de titre assortie au décor (Windows 11).
pub fn dark_title() {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let (dark, color) = (1u32, 0x0024_160Fu32);
    for (w, _) in windows_all_mine() { unsafe { DwmSetWindowAttribute(w, 20, (&raw const dark).cast(), 4); DwmSetWindowAttribute(w, 35, (&raw const color).cast(), 4); } }
}
fn windows_all_mine() -> Vec<(HWND, u32)> {
    unsafe extern "system" fn mine(w: HWND, p: LPARAM) -> i32 {
        unsafe { let mut pid = 0; GetWindowThreadProcessId(w, &mut pid); if pid == std::process::id() { (*(p as *mut Vec<(HWND, u32)>)).push((w, pid)); } 1 }
    }
    let mut v: Vec<(HWND, u32)> = vec![];
    unsafe { EnumWindows(Some(mine), &raw mut v as LPARAM); }
    v
}

/// Quatre lignes de résumé pour l'accueil : (titre, valeur, détail).
pub fn summary() -> Vec<(&'static str, String, String)> {
    let t = topology();
    let cpu = t.name.trim_end_matches(" Processor").split("-Core").next().unwrap_or("").trim_end_matches(|c: char| c.is_ascii_digit()).trim().replace("AMD ", "").replace("Intel(R) Core(TM) ", "");
    // La carte dédiée d'abord : l'intégrée AMD s'appelle seulement « Radeon(TM) Graphics ».
    let mut g = gpus();
    g.sort_by_key(|g| g.name.contains("(TM) Graphics") || g.name.contains("UHD"));
    let gpu = g.first().map_or(("Inconnue".into(), String::new()), |g| (g.name.replace("AMD ", "").replace("NVIDIA GeForce ", ""), format!("pilote du {}", g.date)));
    let d = memory();
    // Total des barrettes : Windows en réserve une partie et annonce donc un peu moins.
    let mb: u32 = d.iter().map(|d| d.mb).sum();
    let (s, r) = (screens(), if mb > 0 { mb as f64 / 1024.0 } else { ram().1 as f64 / 1073741824.0 });
    vec![
        ("Processeur", cpu, format!("{} cœurs, {} threads", t.physical, t.logical)),
        ("Carte graphique", gpu.0, gpu.1),
        ("Mémoire", format!("{:.0} Go", r.round()), d.first().map_or(String::new(), |d| format!("{} à {} MT/s", d.kind, d.configured))),
        ("Écran", s.iter().map(|s| s.hz).max().map_or("Inconnu".into(), |h| format!("{h} Hz")), s.iter().max_by_key(|s| s.hz).map_or(String::new(), |s| format!("{} × {}", s.width, s.height))),
    ]
}

// ---------------------------------------------------------- matériel et système

pub fn windows_build() -> u32 {
    static B: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *B.get_or_init(|| read_string(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber").and_then(|s| s.parse().ok()).unwrap_or(0))
}

#[derive(Clone, Copy, Default)]
pub struct Hags { pub supported: bool, pub enabled: bool }
pub fn hags() -> Hags {
    static H: std::sync::OnceLock<Hags> = std::sync::OnceLock::new();
    *H.get_or_init(|| unsafe {
        let mut infos: [D3DKMT_ADAPTERINFO; 16] = zeroed();
        let mut e = D3DKMT_ENUMADAPTERS2 { NumAdapters: 16, pAdapters: infos.as_mut_ptr() };
        let mut out = Hags::default();
        if D3DKMTEnumAdapters2(&mut e) != 0 { return out; }
        for a in &infos[..e.NumAdapters as usize] {
            let mut caps = 0u32;
            let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: a.hAdapter, Type: KMTQAITYPE_WDDM_2_7_CAPS, pPrivateDriverData: (&raw mut caps).cast::<c_void>(), PrivateDriverDataSize: 4 };
            if D3DKMTQueryAdapterInfo(&mut q) == 0 { out.supported |= caps & 1 != 0; out.enabled |= caps & 2 != 0; }
            D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
        }
        out
    })
}

/// Le registre note les dates à l'américaine : mois-jour-année.
pub(crate) fn french_date(s: &str) -> String {
    match s.split('-').collect::<Vec<_>>()[..] { [m, d, y] => format!("{d:0>2}/{m:0>2}/{y}"), _ => s.into() }
}

pub struct Gpu { pub name: String, pub version: String, pub date: String }
pub fn gpus() -> Vec<Gpu> {
    const CLASS: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    // Seules les cartes réellement présentes : la classe garde aussi les anciennes.
    let present: Vec<String> = displays_adapters();
    (0..16).filter_map(|i| {
        let k = format!(r"{CLASS}\{i:04}");
        let name = read_string(&k, "DriverDesc")?;
        present.contains(&name).then(|| Gpu { name, version: read_string(&k, "DriverVersion").unwrap_or_default(), date: french_date(&read_string(&k, "DriverDate").unwrap_or_default()) })
    }).collect()
}

fn each_display(mut f: impl FnMut(&DISPLAY_DEVICEW)) {
    unsafe {
        let mut i = 0;
        loop {
            let mut d: DISPLAY_DEVICEW = zeroed();
            d.cb = size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(null(), i, &mut d, 0) == 0 { break; }
            f(&d);
            i += 1;
        }
    }
}
fn from_wide(w: &[u16]) -> String { String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())]) }
fn displays_adapters() -> Vec<String> {
    let mut v = vec![];
    each_display(|d| { let n = from_wide(&d.DeviceString); if !v.contains(&n) { v.push(n); } });
    v
}

pub struct Screen { pub name: String, pub width: u32, pub height: u32, pub hz: u32, pub max_hz: u32 }
pub fn screens() -> Vec<Screen> {
    let mut out = vec![];
    each_display(|d| unsafe {
        if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 { return; }
        let mut m: DEVMODEW = zeroed();
        m.dmSize = size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(d.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut m) == 0 { return; }
        let (w, h, hz) = (m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency);
        let (mut max, mut i) = (hz, 0);
        while EnumDisplaySettingsW(d.DeviceName.as_ptr(), i, &mut m) != 0 {
            if (m.dmPelsWidth, m.dmPelsHeight) == (w, h) { max = max.max(m.dmDisplayFrequency); }
            i += 1;
        }
        out.push(Screen { name: from_wide(&d.DeviceName).trim_start_matches(r"\\.\").into(), width: w, height: h, hz, max_hz: max });
    });
    out
}

#[derive(Debug, PartialEq, Clone)]
pub struct Dimm { pub mb: u32, pub kind: &'static str, pub rated: u32, pub configured: u32 }
pub fn memory() -> Vec<Dimm> {
    const RSMB: u32 = u32::from_be_bytes(*b"RSMB");
    unsafe {
        let len = GetSystemFirmwareTable(RSMB, 0, null_mut(), 0);
        let mut buf = vec![0u8; len as usize];
        if len < 8 || GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr(), len) != len { return vec![]; }
        parse_smbios(&buf[8..])
    }
}
/// Barrettes de mémoire (structure SMBIOS de type 17).
pub(crate) fn parse_smbios(mut t: &[u8]) -> Vec<Dimm> {
    let mut out = vec![];
    while t.len() >= 4 && t[1] as usize >= 4 && t.len() >= t[1] as usize {
        let (kind, len) = (t[0], t[1] as usize);
        let s = &t[..len];
        let w = |o: usize| s.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u32);
        if kind == 17 && w(0x0C) != 0 && w(0x0C) != 0xFFFF {
            let mb = match w(0x0C) { 0x7FFF => s.get(0x1C..0x20).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])), v if v & 0x8000 != 0 => (v & 0x7FFF) / 1024, v => v };
            let name = match s.get(0x12) { Some(0x18) => "DDR3", Some(0x1A) => "DDR4", Some(0x22) => "DDR5", Some(0x23) => "LPDDR5", _ => "RAM" };
            out.push(Dimm { mb, kind: name, rated: w(0x15), configured: w(0x20) });
        }
        // Les chaînes suivent la structure et finissent par deux zéros.
        let Some(end) = t[len..].windows(2).position(|x| x == [0, 0]) else { break };
        t = &t[len + end + 2..];
        if kind == 127 { break; }
    }
    out
}

pub fn memory_integrity() -> bool { read_dword(r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity", "Enabled") == Some(1) }
pub fn steam_dir() -> Option<PathBuf> { read_string(r"HKCU\Software\Valve\Steam", "SteamPath").map(PathBuf::from) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn preferences_directx() {
        assert_eq!(dx_set("SwapEffectUpgradeEnable=0;VRROptimizeEnable=1;", "SwapEffectUpgradeEnable", Some("1")), "VRROptimizeEnable=1;SwapEffectUpgradeEnable=1;");
        assert_eq!(dx_set("A=1;B=2;", "A", None), "B=2;");
        assert_eq!(dx_set("", "A", Some("1")), "A=1;");
        assert_eq!(dx_get("A=1; B=2;", "B").as_deref(), Some("2"));
    }
    #[test] fn choix_du_plan() {
        assert_eq!(pick_plan(Power::Auto, BALANCED, false, false), Some(HIGH));
        assert_eq!(pick_plan(Power::Auto, HIGH, true, false), Some(BALANCED), "X3D à deux puces");
        assert_eq!(pick_plan(Power::Auto, 42, false, false), None, "plan personnalisé respecté");
        assert_eq!(pick_plan(Power::Auto, BALANCED, false, true), None, "sur batterie");
        assert_eq!(pick_plan(Power::Keep, BALANCED, false, false), None);
    }
    #[test] fn date_du_pilote() { assert_eq!(french_date("12-9-2026"), "09/12/2026"); assert_eq!(french_date(""), ""); }
    #[test] fn guid_aller_retour() { assert_eq!(guid_num(&GUID::from_u128(HIGH)), HIGH); }
    #[test] fn smbios() {
        let mut s = vec![0u8; 0x22];
        (s[0], s[1], s[0x12]) = (17, 0x22, 0x22);
        s[0x0C..0x0E].copy_from_slice(&16384u16.to_le_bytes());
        s[0x15..0x17].copy_from_slice(&6000u16.to_le_bytes());
        s[0x20..0x22].copy_from_slice(&4800u16.to_le_bytes());
        s.extend(b"DIMM\0\0");
        s.extend([127, 4, 0, 0, 0, 0]);
        assert_eq!(parse_smbios(&s), [Dimm { mb: 16384, kind: "DDR5", rated: 6000, configured: 4800 }]);
        assert!(parse_smbios(&[17, 200, 0, 0]).is_empty(), "table tronquée");
    }

    fn snapshot(id: &str) -> Vec<Option<(u32, Vec<u8>)>> { ops(id).iter().map(|o| { let (p, n) = o.target(); read_raw(p, n) }).collect() }
    /// Applique puis annule : le registre doit être identique à l'octet près.
    fn round_trip(id: &str) {
        let before = snapshot(id);
        if status(id) != Status::Inactive { return eprintln!("{id} : passé ({:?})", status(id)); }
        apply(id).unwrap();
        assert_eq!(status(id), Status::Active { managed: true }, "{id}");
        apply(id).unwrap();
        revert(id).unwrap();
        assert_eq!(snapshot(id), before, "{id} mal restauré");
        assert_eq!(status(id), Status::Inactive, "{id}");
        eprintln!("{id} : aller-retour exact");
    }
    #[test] #[ignore = "modifie puis restaure le registre utilisateur"]
    fn reel_utilisateur() { for t in TWEAKS.iter().filter(|t| !t.admin) { round_trip(t.id); } }
    #[test] #[ignore = "ajoute puis retire une entrée de démarrage factice"]
    fn reel_demarrage() {
        let n = "RizBoostEssai";
        write_raw(RUN, n, &Some(string("rien.exe"))).unwrap();
        let on = || startup().into_iter().find(|s| s.name == n).map(|s| s.enabled);
        let mut seen = vec![on()];
        for v in [false, true] { set_startup(n, v).unwrap(); seen.push(on()); }
        write_raw(RUN, n, &None).unwrap();
        write_raw(APPROVED, n, &None).unwrap();
        assert_eq!(seen, [Some(true), Some(false), Some(true)]);
        assert_eq!(on(), None);
    }
    #[test] #[ignore = "ouvre puis ferme une fenêtre"]
    fn reel_fermeture() {
        let mut c = std::process::Command::new("charmap.exe").spawn().unwrap();
        let t = std::time::Instant::now();
        let mut done = false;
        while !done && t.elapsed().as_secs() < 15 {
            close_app(&[c.id()]);
            std::thread::sleep(std::time::Duration::from_millis(200));
            done = c.try_wait().unwrap().is_some();
        }
        if !done { let _ = c.kill(); }
        let _ = c.wait();
        assert!(done, "la fenêtre ne s'est pas fermée");
    }
    #[test] fn liste_memoire() {
        let v = apps(|_| false);
        assert!(v.len() > 3 && v.windows(2).all(|w| w[0].bytes >= w[1].bytes));
        assert!(v.iter().all(|a| !a.pids.contains(&std::process::id())));
        let (used, total) = ram();
        assert!(used > 0 && used < total && disk().0 < disk().1);
    }
    #[test] #[ignore = "demande les droits administrateur"]
    fn reel_machine() { for t in TWEAKS.iter().filter(|t| t.admin) { round_trip(t.id); } }

    /// Session complète avec un faux jeu. RIZBOOST_TEST_PLAN=1 teste aussi le plan d'alimentation.
    #[test] #[ignore = "lance un faux jeu et règle de vrais processus"]
    fn reel_session() {
        use crate::{games::{Priority, Profile}, session::Engine, store::Config};
        use std::{process::{Command, Stdio}, sync::{Arc, Mutex}, thread::sleep, time::{Duration, Instant}};
        let plan = std::env::var_os("RIZBOOST_TEST_PLAN").is_some();
        let dir = std::env::temp_dir().join(format!("rizboost-jeu-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spawn = |name: &str| {
            let exe = dir.join(name);
            std::fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
            Command::new(exe).args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap()
        };
        let (mut game, mut bg, mut safe) = (spawn("rizjeu.exe"), spawn("rizfond.exe"), spawn("rizprotege.exe"));
        let class = |pid| unsafe { GetPriorityClass(open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).unwrap().0) };
        let eco = |pid| throttling(&open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).unwrap()).unwrap().StateMask & 1 == 1;
        let memory = |pid| memory_priority(&open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).unwrap()).unwrap();
        let wait = |what: &str, f: &dyn Fn() -> bool| { let t = Instant::now(); while !f() { assert!(t.elapsed() < Duration::from_secs(15), "délai dépassé : {what}"); sleep(Duration::from_millis(100)); } };
        let origin = active_plan();
        // La priorité de départ est héritée du lanceur : pas toujours « normale ».
        let start = class(game.id());
        // Valeur choisie, différente de celle de Windows : on vérifie que c'est bien elle qui revient.
        assert!(set_memory_priority(&open_process(bg.id(), PROCESS_SET_INFORMATION).unwrap(), MEMORY_PRIORITY_BELOW_NORMAL));
        assert_eq!(memory(bg.id()), MEMORY_PRIORITY_BELOW_NORMAL);
        let mut c = Config { eco_all: false, eco_list: vec!["rizfond.exe".into()], power: if plan { Power::High } else { Power::Keep }, ..Default::default() };
        let p = |id: &str, protected| Profile { id: id.into(), name: id.into(), exes: vec![format!("{id}.exe")], protected, anticheat: if protected { "Test".into() } else { String::new() }, priority: Priority::High, high_gpu: false, ..Default::default() };
        // Le test ne doit réagir qu'à ses faux jeux, pas à un vrai jeu déjà ouvert.
        for b in crate::games::builtin() { c.profiles.insert(b.id.clone(), Profile { exes: vec![], ..b.clone() }); }
        c.profiles.insert("rizjeu".into(), p("rizjeu", false));
        let cfg = Arc::new(Mutex::new(c));
        let mut e = Engine::start(cfg.clone(), || {});
        let active = |e: &Engine| e.shared.lock().unwrap().active.is_some();
        wait("début de session", &|| active(&e));
        let notes = e.shared.lock().unwrap().active.as_ref().map(|a| (a.game.clone(), a.notes.clone()));
        assert_eq!(class(game.id()), HIGH_PRIORITY_CLASS, "{notes:?}");
        assert!(eco(bg.id()), "arrière-plan en éco");
        assert_eq!((class(bg.id()), memory(bg.id())), (start.max(BELOW_NORMAL_PRIORITY_CLASS), MEMORY_PRIORITY_LOW), "priorité et mémoire réduites");
        // Fermer l'app en pleine partie rend sa priorité au jeu.
        e.shutdown();
        assert_eq!(class(game.id()), start, "priorité rendue");
        assert_eq!(active_plan(), origin);
        e = Engine::start(cfg.clone(), || {});
        wait("reprise de session", &|| active(&e));
        if plan && origin != Some(HIGH) { assert_eq!(active_plan(), Some(HIGH)); }
        game.kill().unwrap(); game.wait().unwrap();
        wait("fin de session", &|| !active(&e));
        assert!(!eco(bg.id()), "arrière-plan restauré");
        assert_eq!((class(bg.id()), memory(bg.id())), (start, MEMORY_PRIORITY_BELOW_NORMAL), "tout est rendu");
        assert_eq!(active_plan(), origin, "plan d'origine");
        // Jeu protégé : le reste s'applique, mais le processus n'est pas touché.
        let before = class(safe.id());
        cfg.lock().unwrap().profiles.insert("rizprotege".into(), p("rizprotege", true));
        wait("session protégée", &|| active(&e));
        assert_eq!(class(safe.id()), before);
        assert!(eco(bg.id()));
        // Fermer l'app en pleine partie remet aussi tout en place.
        e.shutdown();
        assert!(!eco(bg.id()));
        assert_eq!((class(bg.id()), memory(bg.id())), (start, MEMORY_PRIORITY_BELOW_NORMAL));
        assert_eq!(active_plan(), origin);
        for p in [&mut bg, &mut safe] { let _ = p.kill(); let _ = p.wait(); }
        sleep(Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test] fn disques_du_pc() {
        let d = drives();
        let c = d.iter().find(|d| d.system).expect("disque système");
        assert!(c.total > 0 && c.free < c.total && c.ntfs);
        assert_eq!((c.free / 1_000_000_000, c.total), (disk().0 / 1_000_000_000, disk().1));
        assert_eq!(trim("C: /X"), 1, "lettre inconnue refusée");
        assert_eq!(trim("ZZ:"), 1);
    }
    #[test] fn valeurs_souples() {
        assert_eq!(parse_u32(&string("510")), Some(510));
        assert_eq!(as_dword(&dword(0x8000_0001)), Some(0x8000_0001));
        assert_eq!(as_dword(&(4, vec![1])), None, "valeur tronquée");
    }
    /// Mode maximum : prend un programme inconnu, laisse ceux qu'on protège et les voisins du jeu, puis rend tout.
    #[test] #[ignore = "règle de vrais processus de test"]
    fn reel_mode_maximum() {
        let base = std::env::temp_dir().join(format!("rizboost-max-{}", std::process::id()));
        let spawn = |dir: &str, name: &str| {
            let d = base.join(dir);
            std::fs::create_dir_all(&d).unwrap();
            let exe = d.join(name);
            std::fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
            std::process::Command::new(exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        let mut p = [spawn("a", "rizmax-fond.exe"), spawn("a", "rizmax-voix.exe"), spawn("jeu", "rizmax-jeu.exe"), spawn("jeu", "rizmax-voisin.exe")];
        let id = p.each_ref().map(|c| c.id());
        // Tout ce qui n'est pas à ce test est protégé : aucun vrai programme n'est touché.
        let list = eco_on(&[], true, |n| !n.starts_with("rizmax-") || n == "rizmax-voix.exe", id[2]);
        let touched: Vec<u32> = list.iter().map(|e| e.pid).collect();
        // Le journal passe par le disque en cas d'arrêt brutal.
        let list: Vec<Eco> = serde_json::from_str(&serde_json::to_string(&list).unwrap()).unwrap();
        let state = |pid| throttling(&open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION).unwrap()).unwrap().StateMask & 1;
        let during = id.map(state);
        eco_off(list);
        let after = id.map(state);
        for c in &mut p { let _ = c.kill(); let _ = c.wait(); }
        std::thread::sleep(std::time::Duration::from_millis(300));
        let _ = std::fs::remove_dir_all(base);
        assert_eq!(touched, [id[0]]);
        assert_eq!((during, after), ([1, 0, 0, 0], [0; 4]));
    }
    /// Compression : contenu intact, place gagnée, retour exact.
    #[test] #[ignore = "compresse un dossier de test"]
    fn reel_compression() {
        let d = std::env::temp_dir().join(format!("rizboost compression {}", std::process::id()));
        std::fs::create_dir_all(d.join("sous dossier")).unwrap();
        let data: Vec<u8> = (0..8 << 20).map(|i| (i / 512 % 251) as u8).collect();
        let f = d.join("sous dossier/monde.pak");
        std::fs::write(&f, &data).unwrap();
        let size = || crate::disks::game_size("", &d, None);
        let start = size();
        assert!(compress(&d, true));
        let packed = size();
        assert_eq!(std::fs::read(&f).unwrap(), data, "contenu intact");
        assert!(compress(&d, false));
        let end = size();
        let same = std::fs::read(&f).unwrap() == data;
        std::fs::remove_dir_all(&d).unwrap();
        eprintln!("compression : {} -> {} -> {}", start.disk, packed.disk, end.disk);
        assert!(packed.size == start.size && packed.disk < start.disk / 2 && end.disk == start.disk && same);
    }
}
