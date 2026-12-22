//! Description commune des réglages ; l'application réelle est dans `sys`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Evidence { Proven, Situational, Weak }

impl Evidence {
    pub fn label(self) -> &'static str {
        match self { Evidence::Proven => "Effet établi", Evidence::Situational => "Selon la config", Evidence::Weak => "Gain non prouvé" }
    }
}

#[derive(Clone, Copy)]
pub struct Tweak {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub evidence: Evidence,
    pub admin: bool,
    pub reboot: bool,
    /// Fait partie du préréglage « Recommandé ».
    pub recommended: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Status {
    /// `managed` : activé par RizBoost, donc annulable.
    Active { managed: bool },
    Inactive,
    Unsupported(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action { Apply, Revert }

/// Rayon où ranger un réglage dans l'onglet FPS.
pub fn section(id: &str) -> &'static str {
    match id {
        "background_apps" | "browser_background" | "widgets_off" | "silent_apps" | "telemetry_min" | "delivery_opt" => "Arrière-plan",
        "last_access" | "hibernation_off" | "timer_global" | "mmcss" => "Système et disques",
        i if cfg!(windows) || i.is_empty() => "Jeu et affichage",
        _ => "Noyau",
    }
}

pub fn find(id: &str) -> Option<Tweak> { crate::sys::TWEAKS.iter().copied().find(|t| t.id == id) }

/// Applique une liste de réglages. Ceux qui touchent la machine passent
/// ensemble par un seul processus élevé (une seule demande de droits).
pub fn run(action: Action, ids: &[&str]) -> Result<(), String> {
    let (admin, user): (Vec<_>, Vec<_>) = ids.iter().filter_map(|i| find(i)).partition(|t| t.admin);
    let mut errors = Vec::new();
    for t in user {
        if let Err(e) = run_one(action, t.id) { errors.push(format!("{} : {e}", t.name)); }
    }
    if !admin.is_empty() {
        let list = admin.iter().map(|t| t.id).collect::<Vec<_>>().join(",");
        let verb = if action == Action::Apply { "apply" } else { "revert" };
        if let Err(e) = crate::sys::run_elevated(&["--helper", verb, &list], 5) { errors.push(e); }
        else {
            // Le code de sortie ne suffit pas : on relit l'état réel.
            for t in admin {
                let active = matches!(crate::sys::status(t.id), Status::Active { .. });
                if action == Action::Apply && !active { errors.push(format!("{} : non appliqué", t.name)); }
            }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

pub fn run_one(action: Action, id: &str) -> Result<(), String> {
    match action { Action::Apply => crate::sys::apply(id), Action::Revert => crate::sys::revert(id) }
}

/// Point d'entrée du processus élevé : n'accepte que des identifiants connus.
pub fn helper(verb: &str, ids: &str) -> i32 {
    let action = match verb { "apply" => Action::Apply, "revert" => Action::Revert, _ => return 2 };
    let mut code = 0;
    for id in ids.split(',') {
        let Some(t) = find(id).filter(|t| t.admin) else { code = 2; continue };
        if let Err(e) = run_one(action, t.id) { eprintln!("{id}: {e}"); code = 1; }
    }
    code
}
