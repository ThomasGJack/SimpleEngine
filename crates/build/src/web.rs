//! Phase 38 (Toile) : build navigateur d'un jeu, en un clic.
//!
//! Compile le client navigateur `se_web` en WebAssembly (`wasm32-unknown-unknown`), le passe
//! dans `wasm-bindgen` et écrit une page `index.html` prête à être servie :
//!
//! ```text
//! <sortie>/index.html       page (canvas WebGPU, WebGL2 en secours), sans script en ligne
//! <sortie>/main.js          démarrage (serveur par défaut lu dans <meta name="se-server">)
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

use crate::{BuildError, PrivatePaths, ProjectFile};

/// Paquet Cargo du client navigateur.
pub const WEB_PACKAGE: &str = "se_web";
/// Cible Rust du navigateur.
pub const WEB_TARGET: &str = "wasm32-unknown-unknown";
/// Profil Cargo de la page : le plus petit fichier à télécharger.
pub const WEB_PROFILE: &str = "web";
/// Version de `wasm-bindgen` attendue (celle du `Cargo.lock`).
pub const WASM_BINDGEN_VERSION: &str = "0.2.130";

const INDEX_HTML: &str = include_str!("web_index.html");
/// Script de démarrage de la page (`main.js`), à part pour les CSP strictes.
pub const MAIN_JS: &str = include_str!("web_main.js");

/// Parties entre amis par un code, dans la page (phase 215).
#[derive(Debug, Clone, Default)]
pub struct PageFriends {
    /// Nom du programme du jeu : un code n'ouvre que le même jeu.
    pub app: String,
    /// Relais, vide sans parties entre amis dans le navigateur.
    pub relay: String,
}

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
    /// Fichiers du projet copiés dans `assets/` (0 sans projet).
    pub assets: usize,
    /// Paramètres de connexion mis dans la page.
    pub server: Option<String>,
    /// Ce qui manque pour jouer dans la page, et comment y remédier.
    pub advice: Option<String>,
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
        if self.assets > 0 {
            let _ = writeln!(s, "assets : {} fichier(s) copiés dans assets/", self.assets);
        }
        if let Some(advice) = &self.advice {
            let _ = writeln!(s, "à faire : {advice}");
        }
        if self.server.is_some() {
            let _ = writeln!(
                s,
                "lancer le serveur du jeu, servir ce dossier en HTTP (ex. « python3 -m \
                 http.server » dedans), puis ouvrir la page"
            );
            return s;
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
    let project = options
        .project
        .as_ref()
        .map(|p| ProjectFile::load(p).map(|file| (p, file)))
        .transpose()?;
    let title = project
        .as_ref()
        .map_or_else(|| "SimpleEngine".to_owned(), |(_, f)| f.name.clone());
    let wasm = match &options.wasm {
        Some(path) => path.clone(),
        None => compile_wasm(&options.workspace)?,
    };
    if !wasm.is_file() {
        return Err(BuildError::Missing {
            what: "client WebAssembly".to_owned(),
            path: wasm.display().to_string(),
            hint: format!(
                "compiler d'abord « cargo build --profile {WEB_PROFILE} -p {WEB_PACKAGE} --target {WEB_TARGET} »"
            ),
        });
    }
    std::fs::create_dir_all(&options.out).map_err(|e| BuildError::io(&options.out, &e))?;
    run_wasm_bindgen(&wasm, &options.out)?;
    let index = options.out.join("index.html");
    let (server, advice) = match (&options.default_server, &project) {
        (Some(server), _) => (Some(server.clone()), None),
        (None, Some((path, file))) => {
            match project_server(&file.assets_dir(path.parent().unwrap_or(Path::new(".")))) {
                Ok(server) => (Some(server), None),
                Err(advice) => (None, Some(advice)),
            }
        }
        (None, None) => (None, None),
    };
    let friends = project
        .as_ref()
        .map_or_else(PageFriends::default, |(_, file)| {
            let multiplayer = file.multiplayer.as_ref();
            PageFriends {
                app: file.executable_name(),
                relay: multiplayer
                    .and_then(|m| m.relay.clone())
                    .unwrap_or_default(),
            }
        });
    // La page sait rejoindre un ami : elle n'attend pas de serveur.
    let advice = advice.filter(|_| friends.relay.is_empty());
    std::fs::write(&index, index_html(&title, server.as_deref(), &friends))
        .map_err(|e| BuildError::io(&index, &e))?;
    let licences = match &project {
        Some((path, _)) => path.parent().unwrap_or(Path::new(".")),
        None => Path::new("."),
    };
    let licences =
        crate::licences::write_licences(licences, &options.out, crate::licences::Program::Web)?;
    let main_js = options.out.join("main.js");
    std::fs::write(&main_js, MAIN_JS).map_err(|e| BuildError::io(&main_js, &e))?;
    let assets = match &project {
        Some((path, file)) => {
            let dir = path.parent().unwrap_or_else(|| Path::new("."));
            let (src, dst) = (file.assets_dir(dir), options.out.join("assets"));
            let count = copy_web_assets(&src, &dst)?;
            write_ui_files(&src, &dst)?;
            count
        }
        // Client seul (serveur d'équipe, qui le sert avec les fichiers de chaque démo) : les
        // polices du moteur, qu'un projet n'a pas forcément.
        None => {
            let dst = options.out.join("assets");
            for (file, content) in se_ui::engine_fonts() {
                write_file(&dst.join(file), content)?;
            }
            0
        }
    };
    let wasm_out = options.out.join("se_web_bg.wasm");
    let wasm_bytes = std::fs::metadata(&wasm_out)
        .map_err(|e| BuildError::io(&wasm_out, &e))?
        .len();
    let report = WebBuildReport {
        out: options.out.clone(),
        files: vec![
            index,
            main_js,
            options.out.join("se_web.js"),
            wasm_out,
            licences,
        ],
        wasm_bytes,
        assets,
        server,
        advice,
    };
    let report_path = options.out.join("build_report.txt");
    std::fs::write(&report_path, report.summary()).map_err(|e| BuildError::io(&report_path, &e))?;
    Ok(report)
}

pub use se_core::WEB_ASSET_EXTENSIONS;

fn write_file(path: &Path, content: &[u8]) -> Result<(), BuildError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| BuildError::io(parent, &e))?;
    }
    std::fs::write(path, content).map_err(|e| BuildError::io(path, &e))
}

/// Ce que l'interface demande en plus : la liste des écrans (une page ne lit pas un dossier), le
/// thème, l'accessibilité et les polices du moteur que le projet n'a pas. Le navigateur ne
/// télécharge que ce qu'il montre.
///
/// # Errors
/// Écriture impossible.
fn write_ui_files(src: &Path, dst: &Path) -> Result<(), BuildError> {
    let list = se_ui::ScreenList::of(src);
    let write = |file: &str, content: &[u8]| write_file(&dst.join(file), content);
    for file in list.theme.iter().chain(&list.accessibility) {
        let from = src.join(file);
        let content = std::fs::read(&from).map_err(|e| BuildError::io(&from, &e))?;
        write(file, &content)?;
    }
    // Écran de chargement : ses réglages, et les traductions de ses textes.
    let mut texts = vec!["loading.toml".to_owned(), "render.toml".to_owned()];
    let locales = std::fs::read_dir(src.join("i18n")).into_iter().flatten();
    texts.extend(
        (locales
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok()))
        .filter(|name| name.ends_with(".json"))
        .map(|name| format!("i18n/{name}")),
    );
    for file in texts {
        if let Ok(content) = std::fs::read(src.join(&file)) {
            write(&file, &content)?;
        }
    }
    for (file, content) in se_ui::engine_fonts() {
        if !src.join(file).is_file() {
            write(file, content)?;
        }
    }
    write(
        se_ui::SCREEN_LIST_FILE,
        serde_json::json!(list).to_string().as_bytes(),
    )
}

/// Adresse mise dans la page quand aucune n'est donnée : le serveur du projet (`.seserver` dont
/// la section `[web]` est ouverte), sur la machine qui sert la page (`{host}`, rempli par
/// `main.js`). `Err` : pourquoi il n'y en a pas, et quoi faire.
///
/// # Errors
/// Aucun serveur de jeu ouvert aux navigateurs dans `assets`.
pub fn project_server(assets: &Path) -> Result<String, String> {
    let mut configs: Vec<PathBuf> = std::fs::read_dir(assets)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "seserver"))
        .collect();
    configs.sort();
    for path in &configs {
        let port = |web: &toml::Value, key: &str| {
            web.get(key)
                .and_then(toml::Value::as_integer)
                .unwrap_or_default()
        };
        let Some(web) = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str::<toml::Value>(&text).ok())
            .and_then(|config| config.get("web").cloned())
        else {
            continue;
        };
        let websocket = port(&web, "websocket_port");
        if websocket != 0 {
            // Les sockets du serveur sont numérotées dans l'ordre : UDP, WebTransport, WebSocket.
            let socket = 1 + i64::from(port(&web, "webtransport_port") != 0);
            return Ok(format!("ws=ws://{{host}}:{websocket}&ws_socket={socket}"));
        }
    }
    Err(match configs.first() {
        Some(path) => format!(
            "la page ne connaît pas l'adresse du jeu : ajouter dans {} une section [web] avec \
             « websocket_port = 5001 », ou donner « server » à build_game",
            path.display()
        ),
        None => "la page a besoin d'un serveur : elle ne joue pas seule. Créer un fichier \
                 server.seserver avec une section [web] (« websocket_port = 5001 ») dans les \
                 assets, ou donner « server » à build_game"
            .to_owned(),
    })
}

/// Copie les fichiers utiles au navigateur de `src` dans `dst` (mêmes chemins relatifs, que la page
/// télécharge à la demande). Renvoie le nombre de fichiers copiés.
///
/// # Errors
/// Lecture ou écriture impossible.
pub fn copy_web_assets(src: &Path, dst: &Path) -> Result<usize, BuildError> {
    if !src.is_dir() {
        return Ok(0);
    }
    let mut count = 0;
    let mut stack = vec![src.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| BuildError::io(&dir, &e))?;
        for entry in entries {
            let path = entry.map_err(|e| BuildError::io(&dir, &e))?.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let wanted = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| WEB_ASSET_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
            let Ok(relative) = path.strip_prefix(src) else {
                continue;
            };
            if !wanted {
                continue;
            }
            let target = dst.join(relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| BuildError::io(parent, &e))?;
            }
            std::fs::copy(&path, &target).map_err(|e| BuildError::io(&target, &e))?;
            count += 1;
        }
    }
    Ok(count)
}

/// Page `index.html` : titre échappé, serveur par défaut facultatif.
#[must_use]
pub fn index_html(title: &str, default_server: Option<&str>, friends: &PageFriends) -> String {
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&#39;")
    };
    INDEX_HTML
        .replace("{{TITLE}}", &escape(title))
        .replace("{{RELAY}}", &escape(&friends.relay))
        .replace("{{APP}}", &escape(&friends.app))
        .replace("{{DEFAULT_SERVER}}", &escape(default_server.unwrap_or("")))
}

fn compile_wasm(workspace: &Path) -> Result<PathBuf, BuildError> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let private = PrivatePaths::of_this_machine(workspace);
    let mut command = Command::new(cargo);
    private.apply(&mut command, &[]);
    let output = command
        .current_dir(workspace)
        .args([
            "build",
            "--profile",
            WEB_PROFILE,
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
    let wasm = target_dir
        .join(WEB_TARGET)
        .join(WEB_PROFILE)
        .join(format!("{WEB_PACKAGE}.wasm"));
    private.check(&wasm)?;
    Ok(wasm)
}

fn run_wasm_bindgen(wasm: &Path, out: &Path) -> Result<(), BuildError> {
    let output = Command::new("wasm-bindgen")
        .args([
            "--target",
            "web",
            "--no-typescript",
            "--remove-name-section",
            "--remove-producers-section",
            "--out-dir",
        ])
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
    fn the_page_finds_the_server_of_the_project() {
        let dir = std::env::temp_dir().join(format!("se_web_serveur_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(project_server(&dir).unwrap_err().contains("[web]"));
        let config = dir.join("server.seserver");
        std::fs::write(&config, "version = 1\nport = 5000\n").unwrap();
        let advice = project_server(&dir).unwrap_err();
        assert!(advice.contains("server.seserver") && advice.contains("websocket_port"));
        std::fs::write(&config, "version = 1\n[web]\nwebsocket_port = 5001\n").unwrap();
        assert_eq!(
            project_server(&dir).unwrap(),
            "ws=ws://{host}:5001&ws_socket=1"
        );
        let both = "version = 1\n[web]\nwebsocket_port = 5001\nwebtransport_port = 5002\n";
        std::fs::write(&config, both).unwrap();
        assert!(project_server(&dir).unwrap().ends_with("ws_socket=2"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_page_gets_its_screens_and_their_fonts() {
        let root = std::env::temp_dir().join(format!("se_web_ecrans_{}", std::process::id()));
        let (src, dst) = (root.join("src"), root.join("dst"));
        std::fs::create_dir_all(src.join("ui")).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(src.join("ui/hud.seui"), "{}").unwrap();
        write_ui_files(&src, &dst).unwrap();
        let list = std::fs::read_to_string(dst.join(se_ui::SCREEN_LIST_FILE)).unwrap();
        assert!(list.contains("hud.seui"), "{list}");
        for (file, _) in se_ui::engine_fonts() {
            assert!(dst.join(file).is_file(), "{file}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn page_title_is_escaped() {
        let page = index_html(
            "<Mon jeu>",
            Some("ws=ws://127.0.0.1:5001&ws_socket=1"),
            &PageFriends {
                relay: "serelais://relais:4700/AB?web=wss://relais/&x=1".into(),
                app: "MonJeu".into(),
            },
        );
        assert!(page.contains("web=wss://relais/&amp;x=1") && page.contains("MonJeu"));
        assert!(page.contains("&lt;Mon jeu&gt;"));
        assert!(page.contains("ws=ws://127.0.0.1:5001&amp;ws_socket=1"));
        assert!(page.contains("main.js"));
        // Aucun script en ligne (CSP stricte des sites qui servent la page).
        assert!(!page.contains("<script>") && !page.contains("<script type=\"module\">"));
        assert!(MAIN_JS.contains("se_web.js") && MAIN_JS.contains("se-server"));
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
        assert!(err.contains("cargo build --profile web -p se_web"), "{err}");
    }

    #[test]
    fn only_images_and_models_are_copied() {
        let root = std::env::temp_dir().join(format!("se_web_assets_{}", std::process::id()));
        let src = root.join("src");
        std::fs::create_dir_all(src.join("models")).unwrap();
        std::fs::write(src.join("joueur.png"), b"png").unwrap();
        std::fs::write(src.join("models/arbre.glb"), b"glb").unwrap();
        std::fs::write(src.join("script.luau"), b"--").unwrap();
        let copied = copy_web_assets(&src, &root.join("out")).unwrap();
        assert_eq!(copied, 2);
        assert!(root.join("out/models/arbre.glb").is_file());
        assert!(!root.join("out/script.luau").exists());
        assert_eq!(
            copy_web_assets(&root.join("absent"), &root.join("x")).unwrap(),
            0
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
