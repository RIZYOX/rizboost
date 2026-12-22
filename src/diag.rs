//! Diagnostic : ce qui coûte vraiment des images par seconde et que l'app ne peut pas régler seule.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level { Warn, Info, Ok }

pub struct Item { pub level: Level, pub title: String, pub detail: String, /** (texte du bouton, cible) */ pub link: Option<(&'static str, &'static str)> }

/// Disques : place restante, jeux sur un disque lent.
fn disks() -> Vec<Item> {
    use crate::{clean::human, disks::{Media, drive_of}};
    let d = crate::sys::drives();
    let games = crate::games::installed();
    let mut v = vec![];
    for x in d.iter().filter(|x| !x.removable()) {
        let here: Vec<_> = games.iter().filter(|g| drive_of(&d, &g.dir).is_some_and(|y| y.root == x.root)).map(|g| g.name.clone()).collect();
        let t = format!("{} ({}) : {} libres sur {}", x.letter(), x.media.label(), human(x.free), human(x.total));
        // Sous 10 %, un SSD ralentit et Windows manque de place pour travailler.
        if x.used() > 0.9 { v.push(item(Level::Warn, t, "Presque plein. Libérez de la place dans l'onglet Stockage : sous 10 % libres, un disque ralentit.")); }
        else if x.media == Media::Hdd && !here.is_empty() { v.push(item(Level::Warn, t, format!("Jeu{} sur un disque dur : {}. Chargements longs et saccades dans les mondes ouverts. Dans Steam, clic droit sur le jeu, Propriétés, Fichiers installés, Déplacer vers un SSD.", if here.len() > 1 { "x" } else { "" }, here.join(", ")))); }
        else { v.push(item(Level::Ok, t, if x.media == Media::Hdd { "Bien pour les vidéos, les sauvegardes et les archives. Gardez les jeux sur un SSD." } else { "Assez de place, et assez rapide pour les jeux." })); }
    }
    v
}

fn item(level: Level, title: impl Into<String>, detail: impl Into<String>) -> Item { Item { level, title: title.into(), detail: detail.into(), link: None } }

#[cfg(windows)]
pub fn run() -> Vec<Item> {
    use crate::win::*;
    use Level::*;
    let mut v = vec![];

    for s in screens() {
        let t = format!("{} : {} × {} à {} Hz", s.name, s.width, s.height, s.hz);
        if s.max_hz > s.hz + 1 {
            let mut i = item(Warn, t, format!("L'écran accepte {} Hz dans cette définition. C'est le réglage le plus visible à corriger.", s.max_hz));
            i.link = Some(("Réglages d'affichage", "ms-settings:display-advanced"));
            v.push(i);
        } else { v.push(item(Ok, t, "Fréquence maximale pour cette définition.")); }
    }

    let ram = memory();
    if let Some(d) = ram.first() {
        let total: u32 = ram.iter().map(|d| d.mb).sum::<u32>() / 1024;
        let t = format!("{total} Go de {} à {} MT/s ({} barrette{})", d.kind, d.configured, ram.len(), if ram.len() > 1 { "s" } else { "" });
        let base = match d.kind { "DDR5" => 5600, "DDR4" => 3200, _ => 0 };
        if ram.len() == 1 && !d.kind.starts_with("LP") { v.push(item(Warn, t, "Une seule barrette : la mémoire tourne en simple canal, ce qui coûte cher en jeu. Ajoutez une barrette identique.")); }
        else if d.configured != 0 && d.configured < d.rated { v.push(item(Warn, t, format!("Les barrettes annoncent {} MT/s. Activez EXPO ou XMP dans le BIOS.", d.rated))); }
        else if d.configured != 0 && d.configured < base { v.push(item(Info, t, "Vitesse de base. Si votre kit est vendu plus rapide, activez EXPO ou XMP dans le BIOS.")); }
        else { v.push(item(Ok, t, "Vitesse correcte.")); }
    }

    let c = topology();
    let t = format!("{} : {} cœurs, {} threads", c.name, c.physical, c.logical);
    if c.asymmetric_l3() { v.push(item(Info, t, "Deux groupes de cœurs, dont un avec 3D V-Cache. Gardez le plan Équilibré, le Mode Jeu et le pilote de chipset AMD à jour : ils envoient les jeux sur les bons cœurs.")); }
    else if c.name.contains("X3D") && c.logical == c.physical { v.push(item(Info, t, "Le SMT est coupé. Le gain dépend du jeu et certains y perdent, comme la compilation ou le streaming. Si ce n'est pas voulu, réactivez-le dans le BIOS et comparez dans l'onglet Mesurer.")); }
    else { v.push(item(Ok, t, if c.hybrid { "Processeur hybride : Windows 11 répartit les jeux sur les cœurs performants." } else { "Rien à signaler." })); }

    let g = gpus();
    for x in &g { v.push(item(Info, x.name.clone(), format!("Pilote {} du {}.", x.version, x.date))); }
    if g.len() > 1 { v.push(item(Info, "Plusieurs cartes graphiques", "RizBoost impose la carte dédiée aux jeux détectés. Branchez l'écran sur la carte dédiée, pas sur la carte mère.")); }

    let mut i = if memory_integrity() {
        item(Info, "Intégrité de la mémoire : active", "Elle coûte quelques pour cent en jeu, jusqu'à 10 % dans les pires tests publiés, mais protège des pilotes malveillants. Vanguard et FACEIT peuvent l'exiger. RizBoost ne la coupe pas à votre place.")
    } else { item(Info, "Intégrité de la mémoire : inactive", "Pas de coût en jeu, mais une protection de moins contre les pilotes malveillants. À réactiver si Vanguard ou FACEIT la demande.") };
    i.link = Some(("Sécurité Windows", "windowsdefender://coreisolation"));
    v.push(i);

    v.extend(disks());
    if !trim_enabled() { v.push(item(Warn, "TRIM désactivé", "Vos SSD ralentiront avec le temps. Dans un terminal administrateur : fsutil behavior set DisableDeleteNotify 0")); }

    let h = hags();
    v.push(item(Info, "Planification GPU matérielle", match (h.supported, h.enabled) { (false, _) => "Non proposée par ce pilote ou cette carte.", (_, true) => "Active.", _ => "Disponible mais inactive." }));
    if let Some(p) = active_plan() { v.push(item(Info, format!("Alimentation : {}", plan_name(p).unwrap_or_default()), "Plan actif en ce moment.")); }
    v.sort_by_key(|i| i.level);
    v
}

#[cfg(not(windows))]
pub fn run() -> Vec<Item> {
    use crate::linux::*;
    use Level::*;
    let read = |p: &str| std::fs::read_to_string(p).ok().map(|s| s.trim().to_string());
    let mut v = vec![];
    if let Some(k) = read("/proc/sys/kernel/osrelease") { v.push(item(Info, format!("Noyau {k}"), "Un noyau récent apporte de meilleurs pilotes graphiques et ntsync (6.14 et plus).")); }
    match (read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_driver"), read("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")) {
        (Some(d), Some(g)) => {
            let epp = read("/sys/devices/system/cpu/cpu0/cpufreq/energy_performance_preference").map(|e| format!(", préférence {e}")).unwrap_or_default();
            v.push(if d == "acpi-cpufreq" { item(Info, format!("Fréquence processeur : {d}, {g}"), "Sur un Ryzen récent, amd-pstate est préférable : activez CPPC dans le BIOS.") }
                else { item(Ok, format!("Fréquence processeur : {d}, {g}{epp}"), "Avec un pilote moderne, « powersave » est normal : la préférence d'énergie décide.") });
        }
        _ => v.push(item(Info, "Fréquence processeur non exposée", "Normal dans une machine virtuelle ou sous WSL.")),
    }
    v.push(if std::path::Path::new("/dev/ntsync").exists() { item(Ok, "ntsync disponible", "Utilisé par Wine et Proton récents.") } else { item(Info, "ntsync inactif", "À activer dans l'onglet FPS si votre noyau le fournit.") });
    for (cmd, why) in [("gamemoderun", "GameMode règle le processeur et les split locks pendant une partie."), ("mangohud", "MangoHud affiche et enregistre les temps d'image, lisibles dans l'onglet Mesurer."), ("powerprofilesctl", "Sans power-profiles-daemon, RizBoost ne peut pas changer le profil d'énergie pendant une partie.")] {
        v.push(if has(cmd) { item(Ok, format!("{cmd} installé"), why) } else { item(Warn, format!("{cmd} absent"), why) });
    }
    v.extend(disks());
    if let Some(m) = sysctl("vm.max_map_count").filter(|m| *m < 1_048_576) { v.push(item(Warn, format!("vm.max_map_count = {m}"), "Trop bas pour certains jeux sous Proton. À corriger dans l'onglet FPS.")); }
    v.sort_by_key(|i| i.level);
    v
}

/// (titre, explication) : les réglages volontairement absents.
pub const MYTHS: &[(&str, &str)] = &[
    ("Win32PrioritySeparation", "La valeur 0x26 vendue par les guides correspond déjà au comportement par défaut de Windows pour les programmes."),
    ("SystemResponsiveness à 0", "Microsoft documente que toute valeur sous 10 est ramenée à 20, la valeur par défaut. Le réglage n'a donc aucun effet."),
    ("Désactiver le fichier d'échange", "Des jeux plantent ou saccadent sans lui, même avec beaucoup de RAM."),
    ("Nettoyeurs de RAM", "Windows garde des données en mémoire pour ne pas relire le disque. Vider ce cache provoque des saccades."),
    ("bcdedit : useplatformclock, disabledynamictick", "Forcer l'horloge HPET peut faire perdre des images par seconde. Windows choisit déjà la meilleure horloge."),
    ("Options -high et -threads dans Steam", "Sans effet mesurable sur les jeux récents, et parfois source de blocages."),
    ("TcpAckFrequency, TCPNoDelay", "Ils ne concernent que TCP. Les jeux d'action en ligne utilisent surtout UDP."),
    ("Forcer tous les cœurs à rester éveillés", "Peut réduire la fréquence maximale, et dérègle les Ryzen X3D à deux puces."),
    ("Couper Windows Defender, Windows Update ou les protections du processeur", "Le risque dépasse de loin le gain. RizBoost ne le proposera jamais."),
    ("Timer à 0,5 ms sur Windows 11, sans plus", "Depuis Windows 10 2004, la demande ne vaut que pour le programme qui la fait. Il faut la clé « Minuterie précise » de l'onglet FPS."),
];
