//! Mise à jour automatique depuis les releases GitHub.
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{io::Read, time::Duration};

pub const REPO: &str = "RIZYOX/rizboost";
#[cfg(windows)] const ASSET: &str = "rizboost-windows-x86_64.exe";
#[cfg(not(windows))] const ASSET: &str = "rizboost-linux-x86_64";
const MAX: u64 = 100 << 20;

#[derive(Deserialize)]
struct Release { tag_name: String, #[serde(default)] body: Option<String>, assets: Vec<Asset> }
#[derive(Deserialize)]
struct Asset { name: String, browser_download_url: String, digest: Option<String> }

#[derive(Clone, Debug, PartialEq)]
pub struct Update { pub version: String, pub notes: String, url: String, sha256: String }

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().https_only(true).timeout_connect(Some(Duration::from_secs(10))).timeout_global(Some(Duration::from_secs(300)))
        .user_agent("RizBoost-updater").build().into()
}

pub fn check() -> Result<Option<Update>, String> {
    let r = agent().get(format!("https://api.github.com/repos/{REPO}/releases/latest")).header("Accept", "application/vnd.github+json").call();
    let text = match r {
        Err(ureq::Error::StatusCode(404)) => return Err("aucune version publiée".into()),
        r => r.map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?,
    };
    pick(&text, env!("CARGO_PKG_VERSION"))
}

fn pick(json: &str, current: &str) -> Result<Option<Update>, String> {
    let r: Release = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let new = Version::parse(r.tag_name.trim_start_matches('v')).map_err(|e| e.to_string())?;
    if new <= Version::parse(current).map_err(|e| e.to_string())? { return Ok(None); }
    let a = r.assets.into_iter().find(|a| a.name == ASSET).ok_or("cette version n'a pas de fichier pour ce système")?;
    if !a.browser_download_url.starts_with(&format!("https://github.com/{REPO}/releases/download/")) { return Err("adresse de téléchargement inattendue".into()); }
    let sha256 = a.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).filter(|d| d.len() == 64).ok_or("empreinte SHA-256 absente")?.to_lowercase();
    Ok(Some(Update { version: new.to_string(), notes: r.body.unwrap_or_default(), url: a.browser_download_url, sha256 }))
}

/// Télécharge, vérifie l'empreinte, puis remplace l'exécutable en place.
pub fn install(u: &Update) -> Result<(), String> {
    let mut data = Vec::new();
    agent().get(&u.url).call().map_err(|e| e.to_string())?.body_mut().as_reader().take(MAX).read_to_end(&mut data).map_err(|e| e.to_string())?;
    verify(&data, &u.sha256)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // À côté de l'exécutable : même disque, donc remplacement atomique.
    let tmp = exe.with_file_name(format!(".rizboost-{}.tmp", u.version));
    std::fs::write(&tmp, &data).map_err(|e| format!("dossier de l'application non modifiable : {e}"))?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)); }
    let r = self_replace::self_replace(&tmp).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&tmp);
    r
}

fn verify(data: &[u8], sha: &str) -> Result<(), String> {
    let got: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
    if got != sha { return Err("empreinte SHA-256 incorrecte : mise à jour refusée".into()); }
    let magic: &[u8] = if cfg!(windows) { b"MZ" } else { b"\x7fELF" };
    if !data.starts_with(magic) { return Err("le fichier reçu n'est pas un programme".into()); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn json(tag: &str, url: &str, digest: &str) -> String {
        format!(r#"{{"tag_name":"{tag}","body":"n","assets":[{{"name":"{ASSET}","browser_download_url":"{url}","digest":{digest}}}]}}"#)
    }
    const URL: &str = "https://github.com/RIZYOX/rizboost/releases/download/v9.0.0/x";
    #[test] fn choisit_la_version() {
        let d = format!("\"sha256:{}\"", "a".repeat(64));
        assert_eq!(pick(&json("v9.0.0", URL, &d), "1.0.0").unwrap().unwrap().version, "9.0.0");
        assert_eq!(pick(&json("v1.0.0", URL, &d), "1.0.0").unwrap(), None);
        assert_eq!(pick(&json("v1.9.0", URL, &d), "1.10.0").unwrap(), None);
        assert!(pick(&json("v9.0.0", "https://exemple.test/x", &d), "1.0.0").is_err());
        assert!(pick(&json("v9.0.0", URL, "null"), "1.0.0").is_err());
    }
    #[test] fn refuse_un_fichier_modifie() {
        let ok: &[u8] = if cfg!(windows) { b"MZ" } else { b"\x7fELF" };
        let sha: String = Sha256::digest(ok).iter().map(|b| format!("{b:02x}")).collect();
        assert!(verify(ok, &sha).is_ok());
        assert!(verify(b"MZ!", &sha).is_err());
    }
}
