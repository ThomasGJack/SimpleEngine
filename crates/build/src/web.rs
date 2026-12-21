//! Phase 38 (Toile) : build navigateur d'un jeu, en un clic.
//!
//! Compile le client navigateur `se_web` en WebAssembly (`wasm32-unknown-unknown`), le passe
//! dans `wasm-bindgen` et écrit une page `index.html` prête à être servie :
//!
//! ```text
//! <sortie>/index.html       page (canvas WebGPU, WebGL2 en secours)
//! <sortie>/se_web.js        chargeur généré par wasm-bindgen
//! <sortie>/se_web_bg.wasm   client
//! <sortie>/build_report.txt
//! ```
//!
//! La page rejoint le serveur donné dans son adresse (`?ws=…` / `?wt=…&cert=…`), que le
//! serveur affiche au démarrage quand sa section `[web]` est ouverte.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{BuildError, ProjectFile};

/// Paquet Cargo du client navigateur.
pub const WEB_PACKAGE: &str = "se_web";
/// Cible Rust du navigateur.
pub const WEB_TARGET: &str = "wasm32-unknown-unknown";
/// Version de `wasm-bindgen` attendue (celle du `Cargo.lock`).
pub const WASM_BINDGEN_VERSION: &str = "0.2.130";

const INDEX_HTML: &str = include_str!("web_index.html");

/// Paramètres d'un build navigateur.
#[derive(Debug, Clone)]
pub struct WebBuildOptions {
    /// Fichier `.seproj` (titre de la page) ; `None` : titre générique.
    pub project: Option<PathBuf>,
    /// Dossier de sortie (créé ; ses fichiers web sont remplacés).
    pub out: PathBuf,
    /// Racine du workspace Cargo.
    pub workspace: PathBuf,
    /// `.wasm` déjà compilé (saute `cargo build`, utile pour les tests).
    pub wasm: Option<PathBuf>,
    /// Paramètres de connexion mis par défaut dans la page (ex. `ws=ws://1.2.3.4:5001`),
    /// utilisés quand l'adresse de la page n'en donne pas.
    pub default_server: Option<String>,
}

/// Bilan d'un build navigateur.
#[derive(Debug, Clone)]
pub struct WebBuildReport {
    /// Dossier écrit.
    pub out: PathBuf,
    /// Fichiers écrits.
    pub files: Vec<PathBuf>,
    /// Taille du `.wasm` (octets).
    pub wasm_bytes: u64,
}

impl WebBuildReport {
    /// Résumé lisible (aussi écrit dans `build_report.txt`).
    #[must_use]
    pub fn summary(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "build navigateur terminé : {}", self.out.display());
        let _ = writeln!(
            s,
            "client WebAssembly : {} Ko",
            self.wasm_bytes.div_ceil(1024)
        );
        for f in &self.files {
            let _ = writeln!(s, "  - {}", f.display());
        }
        let _ = writeln!(
            s,
            "servir ce dossier en HTTP (ex. « python3 -m http.server » dedans), puis ouvrir \
             index.html?ws=ws://IP:PORT (adresse affichée par le serveur, section [web])"
        );
        s
    }
}

/// Construit la page navigateur.
///
/// # Errors
/// Cible `wasm32-unknown-unknown` ou `wasm-bindgen` absents (avec la commande pour les
/// installer), compilation échouée, écriture impossible.
pub fn build_web(options: &WebBuildOptions) -> Result<WebBuildReport, BuildError> {
    let title = match &options.project {
        Some(p) => ProjectFile::load(p)?.name,
        None => "SimpleEngine".to_owned(),
    };
    let wasm = match &options.wasm {
        Some(path) => path.clone(),
        None => compile_wasm(&options.workspace)?,
    };
    if !wasm.is_file() {
        return Err(BuildError::Missing {
            what: "client WebAssembly".to_owned(),
            path: wasm.display().to_string(),
            hint: format!(
                "compiler d'abord « cargo build --release -p {WEB_PACKAGE} --target {WEB_TARGET} »"
            ),
        });
    }
    std::fs::create_dir_all(&options.out).map_err(|e| BuildError::io(&options.out, &e))?;
    run_wasm_bindgen(&wasm, &options.out)?;
    let index = options.out.join("index.html");
    std::fs::write(
        &index,
        index_html(&title, options.default_server.as_deref()),
    )
    .map_err(|e| BuildError::io(&index, &e))?;
    let wasm_out = options.out.join("se_web_bg.wasm");
    let wasm_bytes = std::fs::metadata(&wasm_out)
        .map_err(|e| BuildError::io(&wasm_out, &e))?
        .len();
    let report = WebBuildReport {
        out: options.out.clone(),
        files: vec![index, options.out.join("se_web.js"), wasm_out],
        wasm_bytes,
    };
    let report_path = options.out.join("build_report.txt");
    std::fs::write(&report_path, report.summary()).map_err(|e| BuildError::io(&report_path, &e))?;
    Ok(report)
}

/// Page `index.html` : titre échappé, serveur par défaut facultatif.
#[must_use]
pub fn index_html(title: &str, default_server: Option<&str>) -> String {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&#39;")
    };
    INDEX_HTML
        .replace("{{TITLE}}", &escape(title))
        .replace("{{DEFAULT_SERVER}}", &escape(default_server.unwrap_or("")))
}

fn compile_wasm(workspace: &Path) -> Result<PathBuf, BuildError> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(workspace)
        .args([
            "build",
            "--release",
            "-p",
            WEB_PACKAGE,
            "--target",
            WEB_TARGET,
        ])
        .output()
        .map_err(|e| BuildError::Compile {
            reason: format!("lancement de cargo impossible : {e}"),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("may not be installed") || stderr.contains("can't find crate for `core`")
        {
            return Err(BuildError::Missing {
                what: format!("cible Rust {WEB_TARGET}"),
                path: WEB_TARGET.to_owned(),
                hint: format!("l'installer avec « rustup target add {WEB_TARGET} »"),
            });
        }
        let lines: Vec<&str> = stderr.lines().collect();
        let tail = lines[lines.len().saturating_sub(30)..].join("\n");
        return Err(BuildError::Compile {
            reason: format!(
                "cargo build ({WEB_TARGET}) a échoué ({}) :\n{tail}",
                output.status
            ),
        });
    }
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| workspace.join("target"), PathBuf::from);
    Ok(target_dir
        .join(WEB_TARGET)
        .join("release")
        .join(format!("{WEB_PACKAGE}.wasm")))
}

fn run_wasm_bindgen(wasm: &Path, out: &Path) -> Result<(), BuildError> {
    let output = Command::new("wasm-bindgen")
        .args(["--target", "web", "--no-typescript", "--out-dir"])
        .arg(out)
        .arg(wasm)
        .output();
    let output = match output {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(BuildError::Missing {
                what: "outil wasm-bindgen".to_owned(),
                path: "wasm-bindgen".to_owned(),
                hint: format!(
                    "l'installer une fois avec « cargo install wasm-bindgen-cli --version {WASM_BINDGEN_VERSION} --locked »"
                ),
            });
        }
        Err(e) => {
            return Err(BuildError::Compile {
                reason: format!("lancement de wasm-bindgen impossible : {e}"),
            });
        }
    };
    if !output.status.success() {
        return Err(BuildError::Compile {
            reason: format!(
                "wasm-bindgen a échoué (version attendue {WASM_BINDGEN_VERSION}) : {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_title_is_escaped() {
        let page = index_html("<Mon jeu>", Some("ws=ws://127.0.0.1:5001&ws_socket=1"));
        assert!(page.contains("&lt;Mon jeu&gt;"));
        assert!(page.contains("ws=ws://127.0.0.1:5001&amp;ws_socket=1"));
        assert!(page.contains("se_web.js"));
    }

    #[test]
    fn missing_wasm_says_how_to_build_it() {
        let out = std::env::temp_dir().join(format!("se_web_build_{}", std::process::id()));
        let err = build_web(&WebBuildOptions {
            project: None,
            out: out.clone(),
            workspace: PathBuf::from("."),
            wasm: Some(out.join("absent.wasm")),
            default_server: None,
        })
        .unwrap_err()
        .to_string();
        assert!(err.contains("cargo build --release -p se_web"), "{err}");
    }
}
