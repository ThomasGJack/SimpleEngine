//! Releases GitHub : liste des versions, mises à jour, téléchargements vérifiés.
//!
//! Chaque release publiée par `.github/workflows/release.yml` contient :
//! - `SimpleEngine-Setup-<v>-<cible>.exe` : l'installeur ;
//! - `SimpleEngine-<v>-<cible>.zip` : la version portable (= charge utile, utilisée ici) ;
//! - `SimpleEngine-<v>-sources.zip` : le code source de la version ;
//! - `SHA256SUMS.txt` : les empreintes de tous les fichiers.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::error::{Result, SetupError};
use crate::install::hex;
use crate::state::Channel;
use crate::version::Version;

/// Un fichier attaché à une release.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// Une release GitHub (champs utiles de l'API REST).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    pub html_url: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

/// Première ligne de texte des notes, sans mise en forme Markdown. Saute les titres, les
/// images et la ligne de choix de langue ; à défaut de texte, rend le premier titre.
fn first_sentence(notes: &str) -> String {
    let mut heading = String::new();
    for line in notes.lines().map(str::trim) {
        // Un lien vers une ancre de la page (`[English below](#english)`) est de la navigation.
        if line.contains("](#") || line.starts_with(['<', '|']) || line.starts_with("```") {
            continue;
        }
        let is_heading = line.starts_with('#');
        let plain = plain_text(line.trim_start_matches(['#', '>', '-', '*', '+', ' ']));
        if !plain.chars().any(char::is_alphanumeric) {
            continue;
        }
        if !is_heading {
            return plain;
        }
        if heading.is_empty() {
            heading = plain;
        }
    }
    heading
}

/// Retire le Markdown d'une ligne : gras, italique, code, liens (le texte reste) et images.
fn plain_text(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let image = rest.starts_with("![");
        if image || c == '[' {
            let start = if image { 2 } else { 1 };
            if let Some((label, after)) = rest[start..].split_once("](")
                && let Some((_, tail)) = after.split_once(')')
            {
                if !image {
                    out.push_str(&plain_text(label));
                }
                rest = tail;
                continue;
            }
        }
        rest = &rest[c.len_utf8()..];
        let word_before = out.ends_with(char::is_alphanumeric);
        let word_after = rest.starts_with(char::is_alphanumeric);
        // `_` au milieu d'un mot (`tech_guide`) n'est pas de l'italique.
        if matches!(c, '*' | '`') || (c == '_' && !(word_before && word_after)) {
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

impl Release {
    /// Version sans le `v` du tag.
    pub fn version(&self) -> String {
        self.tag_name.trim_start_matches('v').to_string()
    }

    /// Titre court (nom de la release sans le numéro, ou première phrase des notes).
    pub fn summary(&self) -> String {
        let name = self.name.clone().unwrap_or_default();
        let name = name
            .trim_start_matches("SimpleEngine")
            .trim()
            .trim_start_matches(&self.tag_name)
            .trim_start_matches(&self.version())
            .trim_start_matches([' ', '-', '—', ':', '·'])
            .trim()
            .to_string();
        if !name.is_empty() {
            return name;
        }
        self.body.as_deref().map(first_sentence).unwrap_or_default()
    }

    /// Date `AAAA-MM-JJ` en français court (`20 déc. 2026`).
    pub fn date_fr(&self) -> String {
        let Some(d) = self.published_at.as_deref() else {
            return String::new();
        };
        let mut it = d.get(..10).unwrap_or("").split('-');
        let (Some(y), Some(m), Some(day)) = (it.next(), it.next(), it.next()) else {
            return String::new();
        };
        const MONTHS: [&str; 12] = [
            "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.",
            "nov.", "déc.",
        ];
        let m: usize = m.parse().unwrap_or(1);
        let day: u32 = day.parse().unwrap_or(1);
        format!("{day} {} {y}", MONTHS[m.clamp(1, 12) - 1])
    }

    /// Cherche un fichier par nom exact.
    pub fn asset(&self, name: &str) -> Result<&Asset> {
        self.assets
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| SetupError::MissingAsset {
                tag: self.tag_name.clone(),
                wanted: name.into(),
                available: self
                    .assets
                    .iter()
                    .map(|a| a.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            })
    }

    /// Nom de l'archive portable pour une cible.
    pub fn portable_name(&self, target: &str) -> String {
        format!("{}-{}-{target}.zip", crate::PRODUCT, self.version())
    }

    /// Nom de l'archive des sources.
    pub fn sources_name(&self) -> String {
        format!("{}-{}-sources.zip", crate::PRODUCT, self.version())
    }

    /// Adresse du zip des sources (fichier attaché, sinon l'archive automatique de GitHub).
    pub fn sources_url(&self) -> String {
        self.asset(&self.sources_name())
            .map(|a| a.browser_download_url.clone())
            .unwrap_or_else(|_| {
                format!(
                    "https://github.com/{}/archive/refs/tags/{}.zip",
                    crate::GITHUB_REPO,
                    self.tag_name
                )
            })
    }
}

/// Lit la réponse JSON de `GET /repos/{dépôt}/releases`, sans les brouillons,
/// de la plus récente à la plus ancienne.
pub fn parse_releases(json: &str) -> Result<Vec<Release>> {
    let mut list: Vec<Release> = serde_json::from_str(json).map_err(|e| SetupError::Json {
        context: "réponse de l'API GitHub releases".into(),
        source: e,
    })?;
    list.retain(|r| !r.draft && Version::parse(&r.tag_name).is_some());
    list.sort_by(|a, b| Version::parse(&b.tag_name).cmp(&Version::parse(&a.tag_name)));
    Ok(list)
}

/// Releases visibles sur un canal (Stable : sans les préversions).
pub fn for_channel(list: &[Release], channel: Channel) -> Vec<Release> {
    list.iter()
        .filter(|r| channel == Channel::Preview || !r.prerelease)
        .cloned()
        .collect()
}

/// La release la plus récente du canal, si elle est plus récente que `current`.
pub fn update_for<'a>(list: &'a [Release], channel: Channel, current: &str) -> Option<&'a Release> {
    list.iter()
        .filter(|r| channel == Channel::Preview || !r.prerelease)
        .find(|r| crate::version::is_newer(&r.version(), current))
}

/// La liste des versions répond vite, ou l'accueil dit qu'il n'a pas pu vérifier.
const LIST_LIMIT: Duration = Duration::from_secs(10);
/// Un téléchargement de 300 Mo doit aboutir même sur une ligne lente.
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(2 * 3600);

fn agent(limit: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(limit))
        .user_agent(format!("SimpleEngine-Setup/{}", crate::SETUP_VERSION))
        .build()
        .new_agent()
}

fn net(url: &str, e: impl std::fmt::Display) -> SetupError {
    SetupError::Network {
        url: url.into(),
        message: e.to_string(),
    }
}

/// Récupère la liste des releases du dépôt officiel.
pub fn fetch_releases() -> Result<Vec<Release>> {
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=30",
        crate::GITHUB_REPO
    );
    let mut resp = agent(LIST_LIMIT)
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| net(&url, e))?;
    let text = resp
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| net(&url, e))?;
    parse_releases(&text)
}

/// Lit un fichier `SHA256SUMS.txt` (`<empreinte>  <nom>` par ligne).
pub fn parse_sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let hash = it.next()?.to_ascii_lowercase();
            let name = it.next()?.trim_start_matches('*').to_string();
            (hash.len() == 64).then_some((hash, name))
        })
        .collect()
}

/// Télécharge l'archive portable d'une release dans `dir`, vérifie son SHA-256 avec
/// `SHA256SUMS.txt` et renvoie son chemin. `progress(fait, total)` est appelé en continu.
pub fn download_portable(
    release: &Release,
    target: &str,
    dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    let name = release.portable_name(target);
    let asset = release.asset(&name)?.clone();
    let sums_url = release
        .asset("SHA256SUMS.txt")?
        .browser_download_url
        .clone();
    let mut resp = agent(DOWNLOAD_LIMIT)
        .get(&sums_url)
        .call()
        .map_err(|e| net(&sums_url, e))?;
    let sums = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| net(&sums_url, e))?;
    let expected = parse_sums(&sums)
        .into_iter()
        .find(|(_, n)| n == &name)
        .map(|(h, _)| h)
        .ok_or_else(|| {
            SetupError::BadPayload(format!(
                "{name} absent de SHA256SUMS.txt ({})",
                release.tag_name
            ))
        })?;

    std::fs::create_dir_all(dir).map_err(|e| SetupError::io(dir, e))?;
    let dest = dir.join(&name);
    let url = asset.browser_download_url;
    let mut resp = agent(DOWNLOAD_LIMIT)
        .get(&url)
        .call()
        .map_err(|e| net(&url, e))?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(asset.size);
    let mut reader = resp.body_mut().with_config().limit(u64::MAX).reader();
    let mut out = std::fs::File::create(&dest).map_err(|e| SetupError::io(&dest, e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = std::fs::remove_file(&dest);
            return Err(SetupError::Cancelled);
        }
        let n = reader.read(&mut buf).map_err(|e| net(&url, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| SetupError::io(&dest, e))?;
        done += n as u64;
        progress(done, total);
    }
    let actual = hex(&hasher.finalize());
    if actual != expected {
        let _ = std::fs::remove_file(&dest);
        return Err(SetupError::Integrity {
            path: name,
            expected,
            actual,
        });
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"[
      {"tag_name":"v0.2.0-beta.1","name":"SimpleEngine 0.2.0-beta.1 — Ombres","prerelease":true,
       "published_at":"2026-12-22T10:00:00Z","html_url":"https://x/2b","assets":[]},
      {"tag_name":"v0.1.0","name":"SimpleEngine 0.1.0 — Première version publique","prerelease":false,
       "published_at":"2026-12-20T10:00:00Z","html_url":"https://x/1","assets":[
        {"name":"SimpleEngine-0.1.0-sources.zip","browser_download_url":"https://x/src.zip","size":3}]},
      {"tag_name":"v0.1.1","draft":true,"html_url":"https://x/d","assets":[]},
      {"tag_name":"nightly","html_url":"https://x/n","assets":[]}
    ]"#;

    fn with_notes(body: &str) -> Release {
        Release {
            tag_name: "v0.2.3".into(),
            name: Some("SimpleEngine 0.2.3".into()),
            prerelease: false,
            draft: false,
            published_at: None,
            body: Some(body.into()),
            html_url: String::new(),
            assets: Vec::new(),
        }
    }

    #[test]
    fn the_summary_never_shows_markdown() {
        for (notes, expected) in [
            (
                "**Français** · [English below](#english)\r\n\r\nDes corrections. Tes projets s'ouvrent.\r\n",
                "Des corrections. Tes projets s'ouvrent.",
            ),
            (
                "## Nouveautés\n\n![capture](https://x/a.png)\n- **Des objets** prêts, voir le [guide `tech_guide`](https://x/g).",
                "Des objets prêts, voir le guide tech_guide.",
            ),
            ("# Première version\n", "Première version"),
            ("Prix [barré", "Prix [barré"),
            ("", ""),
        ] {
            assert_eq!(with_notes(notes).summary(), expected, "notes : {notes}");
        }
    }

    /// Les accueils jusqu'à la 0.2.3 affichent telle quelle la première ligne des notes :
    /// à partir de la 0.2.3, elle doit donc être une phrase simple.
    #[test]
    fn published_notes_start_with_a_plain_sentence() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/versions");
        let mut seen = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if ["0.2.0.md", "0.2.1.md", "0.2.2.md"].contains(&name.as_str()) {
                continue;
            }
            let notes = std::fs::read_to_string(&path).unwrap();
            let first = notes.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            assert_eq!(
                first,
                with_notes(&notes).summary(),
                "{name} : la première ligne doit être une phrase simple, sans titre, lien ni gras"
            );
            seen += 1;
        }
        assert!(seen > 0, "aucune note dans {}", dir.display());
    }

    #[test]
    fn parse_and_channels() {
        let list = parse_releases(JSON).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].version(), "0.2.0-beta.1");
        assert_eq!(list[1].summary(), "Première version publique");
        assert_eq!(list[1].date_fr(), "20 déc. 2026");
        assert_eq!(list[1].sources_url(), "https://x/src.zip");
        assert!(
            list[0]
                .sources_url()
                .ends_with("/archive/refs/tags/v0.2.0-beta.1.zip")
        );
        assert_eq!(for_channel(&list, Channel::Stable).len(), 1);
        assert!(update_for(&list, Channel::Stable, "0.1.0").is_none());
        assert_eq!(
            update_for(&list, Channel::Preview, "0.1.0").map(|r| r.version()),
            Some("0.2.0-beta.1".into())
        );
        let err = list[1].asset("nope.zip").unwrap_err().to_string();
        assert!(err.contains("SimpleEngine-0.1.0-sources.zip"), "{err}");
    }

    #[test]
    fn sums() {
        let h = "a".repeat(64);
        let s = format!("{h}  SimpleEngine-0.1.0-windows-x64.zip\n{h} *x.exe\nbad line\n");
        let v = parse_sums(&s);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].1, "x.exe");
    }
}
