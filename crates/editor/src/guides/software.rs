//! Logiciels d'IA à brancher : les trouver sur l'ordinateur, montrer le texte à ajouter à leurs
//! réglages, l'écrire si la personne le demande, le retirer.
//!
//! Le texte lance le lien [`se_mcp::link`] ; il ne contient jamais de jeton. Emplacements et
//! formats relevés dans la documentation de chaque logiciel en décembre 2026
//! (`docs/wiki/Connecter-une-IA.md`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Map, Value, json};

/// Nom du serveur dans les réglages des logiciels.
pub const SERVER: &str = "simpleengine";
/// Argument de l'éditeur qui sert le lien.
pub const LINK_ARG: &str = "--mcp-lien";
/// Argument du lien : montrer tous les outils au lieu de l'essentiel.
pub const ALL_TOOLS_ARG: &str = "--mcp-tous-les-outils";
/// Argument du lien : dossier de liaison.
pub const DIR_ARG: &str = "--mcp-dossier";
/// Argument du lien : essai du branchement, sans annoncer de présence.
pub const DISCREET_ARG: &str = "--mcp-essai";
/// Ajouté au nom d'un fichier de réglages pour garder sa version d'avant.
const BACKUP: &str = "avant-simpleengine";

/// Système dont on suit les dossiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Windows.
    Windows,
    /// macOS.
    Mac,
    /// Linux.
    Linux,
}

/// Dossiers de l'ordinateur où chercher.
#[derive(Debug, Clone)]
pub struct Machine {
    /// Système.
    pub os: Os,
    /// Dossier personnel.
    pub home: PathBuf,
    /// Réglages des applications : `%APPDATA%`, `~/Library/Application Support`, `~/.config`.
    pub settings: PathBuf,
    /// `%LOCALAPPDATA%` (Windows ; ailleurs, comme `settings`).
    pub local: PathBuf,
    /// Dossiers des programmes en ligne de commande.
    pub programs: Vec<PathBuf>,
    /// `CLAUDE_CONFIG_DIR`, s'il est réglé.
    pub claude_dir: Option<PathBuf>,
    /// `CODEX_HOME`, s'il est réglé.
    pub codex_dir: Option<PathBuf>,
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Machine {
    /// Cet ordinateur.
    #[must_use]
    pub fn current() -> Self {
        let os = if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        };
        let home = env_dir(if os == Os::Windows {
            "USERPROFILE"
        } else {
            "HOME"
        })
        .unwrap_or_else(std::env::temp_dir);
        let settings = match os {
            Os::Windows => {
                env_dir("APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming"))
            }
            Os::Mac => home.join("Library").join("Application Support"),
            Os::Linux => env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")),
        };
        let local = if os == Os::Windows {
            env_dir("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local"))
        } else {
            settings.clone()
        };
        let mut programs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        // Un éditeur lancé par une icône ne reçoit pas toujours le PATH du terminal.
        programs.extend([home.join(".local/bin"), home.join(".npm-global/bin")]);
        programs.push(match os {
            Os::Windows => settings.join("npm"),
            Os::Mac => PathBuf::from("/opt/homebrew/bin"),
            Os::Linux => PathBuf::from("/usr/local/bin"),
        });
        Self {
            os,
            home,
            settings,
            local,
            programs,
            claude_dir: env_dir("CLAUDE_CONFIG_DIR"),
            codex_dir: env_dir("CODEX_HOME"),
        }
    }

    /// Ordinateur imaginaire dans `dir`, sans aucun logiciel.
    #[must_use]
    pub fn sandbox(dir: &Path) -> Self {
        let settings = dir.join(".config");
        Self {
            os: Os::Linux,
            home: dir.to_owned(),
            local: settings.clone(),
            settings,
            programs: Vec::new(),
            claude_dir: None,
            codex_dir: None,
        }
    }

    fn program(&self, name: &str) -> Option<PathBuf> {
        let names: &[String] = &match self.os {
            Os::Windows => vec![format!("{name}.exe"), format!("{name}.cmd")],
            _ => vec![name.to_owned()],
        };
        self.programs
            .iter()
            .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
            .find(|p| p.is_file())
    }
}

/// Logiciel d'IA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Software {
    /// Application Claude pour ordinateur.
    ClaudeDesktop,
    /// Claude Code.
    ClaudeCode,
    /// Codex : application, terminal et extension partagent leurs réglages.
    Codex,
    /// Gemini CLI.
    GeminiCli,
    /// Visual Studio Code avec Copilot.
    VsCode,
    /// Cursor.
    Cursor,
    /// LM Studio (modèles qui tournent sur l'ordinateur).
    LmStudio,
    /// Tout autre logiciel compatible MCP.
    Other,
}

/// Où en est le branchement d'un logiciel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wiring {
    /// Rien dans ses réglages.
    None,
    /// Réglages à refaire : autre version de l'éditeur, ancien branchement.
    Outdated,
    /// Prêt.
    Done,
}

/// L'éditeur à lancer comme lien.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkProgram {
    /// Son programme.
    pub path: PathBuf,
    /// Dossier de liaison, s'il n'est pas celui que le programme trouve seul (installation
    /// portable, tests).
    pub dir: Option<PathBuf>,
}

impl LinkProgram {
    /// L'éditeur en cours, relié à `dir`.
    ///
    /// # Errors
    /// Programme en cours introuvable.
    pub fn current(dir: &Path) -> Result<Self, String> {
        let path = std::env::current_exe().map_err(|e| e.to_string())?;
        // `SIMPLEENGINE_DATA` ne sera pas réglé pour le logiciel d'IA : le dossier est donné.
        let usual =
            std::env::var_os("SIMPLEENGINE_DATA").is_none() && dir == se_starter::data_dir();
        Ok(Self {
            path,
            dir: (!usual).then(|| dir.to_path_buf()),
        })
    }
}

/// Commande qui lance le lien.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCommand {
    /// Programme de l'éditeur.
    pub program: PathBuf,
    /// Ses arguments.
    pub args: Vec<String>,
}

impl Software {
    /// Tous, dans l'ordre d'affichage.
    pub const ALL: [Self; 8] = [
        Self::ClaudeDesktop,
        Self::ClaudeCode,
        Self::Codex,
        Self::GeminiCli,
        Self::Cursor,
        Self::VsCode,
        Self::LmStudio,
        Self::Other,
    ];

    /// Identifiant, aussi nom du client dans `mcp.toml` et dans le journal IA.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => "claude-desktop",
            Self::ClaudeCode => "lien-claude-code",
            Self::Codex => "codex",
            Self::GeminiCli => "gemini-cli",
            Self::VsCode => "vscode",
            Self::Cursor => "cursor",
            Self::LmStudio => "lm-studio",
            Self::Other => "autre-logiciel",
        }
    }

    /// Nom affiché.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => "Claude Desktop",
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::GeminiCli => "Gemini CLI",
            Self::VsCode => "VS Code",
            Self::Cursor => "Cursor",
            Self::LmStudio => "LM Studio",
            Self::Other => "Autre logiciel",
        }
    }

    /// Pour qui.
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => "L'application Claude. Le plus simple pour débuter.",
            Self::ClaudeCode => "Claude dans un terminal ou un éditeur de code.",
            Self::Codex => "L'agent d'OpenAI : application, terminal, extension.",
            Self::GeminiCli => "Gemini, de Google, dans un terminal.",
            Self::VsCode => "L'éditeur de code, avec Copilot en mode agent.",
            Self::Cursor => "L'éditeur de code avec une IA intégrée.",
            Self::LmStudio => "Une IA qui tourne sur ton ordinateur.",
            Self::Other => "Tout logiciel compatible MCP.",
        }
    }

    /// À faire dans le logiciel une fois ses réglages écrits.
    #[must_use]
    pub fn after(self) -> &'static str {
        match self {
            Self::ClaudeDesktop => {
                "Quitte complètement Claude (sous Windows, clic droit sur son icône près de \
                 l'horloge, puis Quitter), et rouvre-le."
            }
            Self::ClaudeCode => {
                "Ouvre une nouvelle conversation dans Claude Code. La commande /mcp doit \
                 afficher simpleengine."
            }
            Self::Codex => {
                "Ferme Codex et rouvre-le. Dans le terminal, « codex mcp list » doit afficher \
                 simpleengine."
            }
            Self::GeminiCli => {
                "Relance Gemini. La commande /mcp doit afficher simpleengine. S'il reste \
                 déconnecté, Gemini demande d'abord de faire confiance au dossier : gemini trust."
            }
            Self::VsCode => {
                "Ouvre le chat, choisis le mode Agent, puis accepte de démarrer simpleengine si \
                 VS Code le demande."
            }
            Self::Cursor => {
                "Ferme Cursor et rouvre-le. Dans ses réglages, simpleengine doit être activé \
                 dans la liste des serveurs MCP."
            }
            Self::LmStudio => {
                "Dans LM Studio, active mcp/simpleengine pour ta conversation. Choisis un modèle \
                 qui sait utiliser des outils."
            }
            Self::Other => {
                "Colle ce texte dans les réglages MCP du logiciel (transport stdio), puis \
                 relance-le."
            }
        }
    }

    /// Le logiciel charge ses outils à la demande et supporte la liste complète.
    fn takes_all_tools(self) -> bool {
        self == Self::ClaudeCode
    }

    /// Commande du lien pour ce logiciel.
    #[must_use]
    pub fn command(self, program: &LinkProgram) -> LinkCommand {
        let mut args = vec![LINK_ARG.to_owned(), self.id().to_owned()];
        if self.takes_all_tools() {
            args.push(ALL_TOOLS_ARG.to_owned());
        }
        if let Some(dir) = &program.dir {
            args.extend([DIR_ARG.to_owned(), dir.display().to_string()]);
        }
        LinkCommand {
            program: program.path.clone(),
            args,
        }
    }

    /// Fichiers de réglages. Plusieurs pour Claude Desktop sous Windows : la version du
    /// Microsoft Store lit une copie du dossier habituel.
    #[must_use]
    pub fn files(self, m: &Machine) -> Vec<PathBuf> {
        match self {
            Self::ClaudeDesktop => {
                const FILE: &str = "claude_desktop_config.json";
                let usual = m.settings.join("Claude");
                let mut dirs = store_packages(&m.local);
                if dirs.is_empty() || usual.is_dir() {
                    dirs.push(usual);
                }
                dirs.into_iter().map(|d| d.join(FILE)).collect()
            }
            Self::ClaudeCode => vec![
                m.claude_dir
                    .as_ref()
                    .unwrap_or(&m.home)
                    .join(".claude.json"),
            ],
            Self::Codex => vec![
                m.codex_dir
                    .clone()
                    .unwrap_or_else(|| m.home.join(".codex"))
                    .join("config.toml"),
            ],
            Self::GeminiCli => vec![m.home.join(".gemini").join("settings.json")],
            Self::VsCode => vec![m.settings.join("Code").join("User").join("mcp.json")],
            Self::Cursor => vec![m.home.join(".cursor").join("mcp.json")],
            Self::LmStudio => vec![m.home.join(".lmstudio").join("mcp.json")],
            Self::Other => Vec::new(),
        }
    }

    /// Le logiciel semble installé.
    #[must_use]
    pub fn installed(self, m: &Machine) -> bool {
        match self {
            Self::ClaudeDesktop => {
                m.settings.join("Claude").is_dir()
                    || !store_packages(&m.local).is_empty()
                    || (m.os == Os::Mac && Path::new("/Applications/Claude.app").is_dir())
            }
            Self::ClaudeCode => {
                m.program("claude").is_some() || self.files(m).iter().any(|f| f.is_file())
            }
            Self::Codex => {
                m.program("codex").is_some() || self.files(m)[0].parent().is_some_and(Path::is_dir)
            }
            Self::GeminiCli => m.program("gemini").is_some() || self.files(m)[0].is_file(),
            Self::VsCode | Self::Cursor | Self::LmStudio => {
                self.files(m)[0].parent().is_some_and(Path::is_dir)
            }
            Self::Other => true,
        }
    }

    /// Clé des serveurs MCP dans les réglages JSON.
    fn key(self) -> &'static str {
        if self == Self::VsCode {
            "servers"
        } else {
            "mcpServers"
        }
    }

    fn entry(self, command: &LinkCommand) -> Value {
        let mut entry = Map::new();
        if matches!(self, Self::VsCode | Self::ClaudeCode) {
            entry.insert("type".into(), json!("stdio"));
        }
        entry.insert(
            "command".into(),
            json!(command.program.display().to_string()),
        );
        entry.insert("args".into(), json!(command.args));
        Value::Object(entry)
    }

    /// Texte exact à ajouter aux réglages, ou commande à taper. Sans aucun secret.
    #[must_use]
    pub fn snippet(self, program: &LinkProgram) -> String {
        let command = self.command(program);
        match self {
            Self::ClaudeCode => {
                let args: Vec<String> = command
                    .args
                    .iter()
                    .map(|a| {
                        if a.contains([' ', '\\', '/']) {
                            format!("\"{a}\"")
                        } else {
                            a.clone()
                        }
                    })
                    .collect();
                format!(
                    "claude mcp add --scope user {SERVER} -- \"{}\" {}",
                    command.program.display(),
                    args.join(" ")
                )
            }
            Self::Codex => codex_table(&command),
            _ => {
                let all = json!({ self.key(): { SERVER: self.entry(&command) } });
                serde_json::to_string_pretty(&all).unwrap_or_default()
            }
        }
    }

    /// SimpleEngine peut écrire les réglages lui-même.
    #[must_use]
    pub fn writable(self, m: &Machine) -> bool {
        match self {
            Self::Other => false,
            // Claude Code réécrit sans cesse son fichier : seul son programme y touche.
            Self::ClaudeCode => m.program("claude").is_some(),
            _ => true,
        }
    }

    /// État du branchement, lu dans les réglages du logiciel.
    #[must_use]
    pub fn wiring(self, m: &Machine, program: &LinkProgram) -> Wiring {
        let command = self.command(program);
        let states: Vec<Wiring> = self
            .files(m)
            .iter()
            .map(|file| {
                let Ok(text) = read(file) else {
                    return Wiring::None;
                };
                let found = if self == Self::Codex {
                    toml::from_str::<toml::Table>(&text)
                        .ok()
                        .and_then(|t| Some(t.get("mcp_servers")?.get(SERVER)?.clone()))
                        .map(|entry| Some(&entry) == codex_entry(&command).as_ref())
                } else {
                    serde_json::from_str::<Value>(&text)
                        .ok()
                        .and_then(|v| v.get(self.key())?.get(SERVER).cloned())
                        .map(|entry| {
                            entry["command"] == self.entry(&command)["command"]
                                && entry["args"] == json!(command.args)
                        })
                };
                match found {
                    None => Wiring::None,
                    Some(true) => Wiring::Done,
                    Some(false) => Wiring::Outdated,
                }
            })
            .collect();
        if states.is_empty() || states.iter().all(|s| *s == Wiring::None) {
            Wiring::None
        } else if states.iter().all(|s| *s == Wiring::Done) {
            Wiring::Done
        } else {
            Wiring::Outdated
        }
    }

    /// Écrit le branchement dans les réglages du logiciel. Le reste du fichier est gardé, et sa
    /// version d'avant copiée à côté. À n'appeler qu'après l'accord de la personne.
    ///
    /// # Errors
    /// Fichier illisible ou d'une forme inattendue : il n'est alors pas modifié.
    pub fn connect(self, m: &Machine, program: &LinkProgram) -> Result<(), String> {
        let command = self.command(program);
        match self {
            Self::Other => Err("texte à coller à la main dans ce logiciel".to_owned()),
            Self::ClaudeCode => {
                let claude = m.program("claude").ok_or(
                    "programme « claude » introuvable : copie la commande dans un terminal",
                )?;
                // Un ancien branchement empêcherait l'ajout ; absent, ce n'est pas une erreur.
                let _ = claude_mcp(&claude, m, &["remove", "--scope", "user", SERVER]);
                let link = command.program.display().to_string();
                let mut args = vec!["add", "--scope", "user", SERVER, "--", &link];
                args.extend(command.args.iter().map(String::as_str));
                claude_mcp(&claude, m, &args)
            }
            Self::Codex => {
                let entry = codex_entry(&command);
                for file in self.files(m) {
                    edit_codex(&file, Some(&codex_table(&command)), entry.as_ref())?;
                }
                Ok(())
            }
            _ => {
                for file in self.files(m) {
                    edit_json(&file, self.key(), Some(self.entry(&command)))?;
                }
                Ok(())
            }
        }
    }

    /// Retire le branchement des réglages du logiciel.
    ///
    /// # Errors
    /// Voir [`Self::connect`].
    pub fn disconnect(self, m: &Machine) -> Result<(), String> {
        match self {
            Self::Other => Ok(()),
            Self::ClaudeCode => {
                let claude = m.program("claude").ok_or_else(|| {
                    format!(
                        "programme « claude » introuvable : tape « claude mcp remove {SERVER} » \
                         dans un terminal"
                    )
                })?;
                claude_mcp(&claude, m, &["remove", "--scope", "user", SERVER])
            }
            _ => {
                for file in self.files(m).iter().filter(|f| f.is_file()) {
                    if self == Self::Codex {
                        edit_codex(file, None, None)?;
                    } else {
                        edit_json(file, self.key(), None)?;
                    }
                }
                Ok(())
            }
        }
    }
}

/// Dossiers de réglages de Claude Desktop installé par le Microsoft Store.
fn store_packages(local: &Path) -> Vec<PathBuf> {
    let Ok(packages) = std::fs::read_dir(local.join("Packages")) else {
        return Vec::new();
    };
    packages
        .flatten()
        .filter(|p| p.file_name().to_string_lossy().starts_with("Claude_"))
        .map(|p| p.path().join("LocalCache").join("Roaming").join("Claude"))
        .collect()
}

fn claude_mcp(claude: &Path, m: &Machine, args: &[&str]) -> Result<(), String> {
    let mut command = Command::new(claude);
    command
        .arg("mcp")
        .args(args)
        // Hors de tout projet : les réglages d'un dossier ne doivent pas s'en mêler.
        .current_dir(&m.home)
        .stdin(Stdio::null());
    hide_console(&mut command);
    let output = command
        .output()
        .map_err(|e| format!("Claude Code ne se lance pas : {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(format!("Claude Code a refusé : {}", error.trim()))
}

/// Sous Windows, pas de fenêtre de console à côté de l'éditeur.
pub(super) fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Texte d'un fichier, sans la marque d'ordre des octets que certains éditeurs ajoutent.
fn read(file: &Path) -> std::io::Result<String> {
    let text = std::fs::read_to_string(file)?;
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

/// Lit `file` ; absent : texte vide.
fn read_or_empty(file: &Path) -> Result<String, String> {
    match read(file) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("« {} » illisible : {e}", file.display())),
    }
}

/// Remplace `file` par `text`, en gardant une copie de la version d'avant et ses droits.
fn replace(file: &Path, text: &str, first_time: bool) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("« {} » impossible à écrire : {e}", file.display());
    // Un lien symbolique (réglages gardés ailleurs) doit rester un lien.
    let real = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    if let Some(dir) = real.parent() {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let rights = std::fs::metadata(&real).ok().map(|m| m.permissions());
    if first_time && rights.is_some() {
        let mut backup = file.as_os_str().to_owned();
        backup.push(format!(".{BACKUP}"));
        std::fs::copy(&real, PathBuf::from(backup)).map_err(fail)?;
    }
    se_core::write_atomic(&real, text).map_err(fail)?;
    if let Some(rights) = rights {
        std::fs::set_permissions(&real, rights).map_err(fail)?;
    }
    Ok(())
}

/// Pose (ou retire, avec `None`) l'entrée de SimpleEngine sous `key`.
fn edit_json(file: &Path, key: &str, entry: Option<Value>) -> Result<(), String> {
    let text = read_or_empty(file)?;
    let unexpected = |why: String| {
        format!(
            "« {} » n'a pas été modifié : {why}. Copie le texte et ajoute-le à la main.",
            file.display()
        )
    };
    let mut root = if text.trim().is_empty() {
        Map::new()
    } else {
        match serde_json::from_str(&text) {
            Ok(Value::Object(root)) => root,
            Ok(_) => return Err(unexpected("ce n'est pas un objet JSON".into())),
            Err(e) => {
                return Err(unexpected(format!(
                    "il contient des commentaires ou une erreur ({e})"
                )));
            }
        }
    };
    let servers = root.entry(key).or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Err(unexpected(format!("« {key} » n'est pas un objet")));
    };
    let first_time = !servers.contains_key(SERVER);
    match entry {
        Some(entry) => {
            servers.insert(SERVER.into(), entry);
        }
        None if first_time => return Ok(()),
        None => {
            servers.shift_remove(SERVER);
        }
    }
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    replace(file, &text, first_time)
}

/// Section de `config.toml` : `tool_timeout_sec` suit les outils longs (compilation, vidéo).
fn codex_table(command: &LinkCommand) -> String {
    let text = |s: &str| toml::Value::String(s.to_owned()).to_string();
    let args: Vec<String> = command.args.iter().map(|a| text(a)).collect();
    format!(
        "[mcp_servers.{SERVER}]\ncommand = {}\nargs = [{}]\nstartup_timeout_sec = 30\ntool_timeout_sec = 930\n",
        text(&command.program.display().to_string()),
        args.join(", ")
    )
}

fn codex_entry(command: &LinkCommand) -> Option<toml::Value> {
    let table: toml::Table = toml::from_str(&codex_table(command)).ok()?;
    table.get("mcp_servers")?.get(SERVER).cloned()
}

/// Remplace la section de SimpleEngine par `section`, sans toucher au reste (commentaires
/// compris). Le résultat est relu avant d'écrire.
fn edit_codex(
    file: &Path,
    section: Option<&str>,
    entry: Option<&toml::Value>,
) -> Result<(), String> {
    let text = read_or_empty(file)?;
    let unexpected = |why: &str| {
        format!(
            "« {} » n'a pas été modifié : {why}. Copie le texte et ajoute-le à la main.",
            file.display()
        )
    };
    let before: toml::Table =
        toml::from_str(&text).map_err(|_| unexpected("il contient une erreur"))?;
    let own = format!("[mcp_servers.{SERVER}");
    let mut kept = String::new();
    let mut inside = false;
    for line in text.lines() {
        let start = line.trim_start();
        if start.starts_with('[') {
            inside = start
                .strip_prefix(&own)
                .is_some_and(|rest| rest.starts_with([']', '.']));
        }
        if !inside {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    if let Some(section) = section {
        let gap = if kept.trim().is_empty() { "" } else { "\n" };
        kept = format!("{}{gap}{section}", kept.trim_end().to_owned() + gap);
    }
    // Attendu : les mêmes réglages, plus ou moins la section.
    let mut wanted = before.clone();
    let had = match wanted
        .get_mut("mcp_servers")
        .and_then(toml::Value::as_table_mut)
    {
        Some(servers) => servers.remove(SERVER).is_some(),
        None => false,
    };
    if let Some(entry) = entry {
        wanted
            .entry("mcp_servers")
            .or_insert_with(|| toml::Value::Table(toml::Table::new()))
            .as_table_mut()
            .ok_or_else(|| unexpected("« mcp_servers » n'est pas une section"))?
            .insert(SERVER.into(), entry.clone());
    }
    let mut after: toml::Table =
        toml::from_str(&kept).map_err(|_| unexpected("sa forme n'est pas prévue"))?;
    // Une liste de serveurs vide équivaut à une liste absente.
    for table in [&mut wanted, &mut after] {
        if table
            .get("mcp_servers")
            .and_then(toml::Value::as_table)
            .is_some_and(toml::Table::is_empty)
        {
            table.remove("mcp_servers");
        }
    }
    if after != wanted {
        return Err(unexpected("sa forme n'est pas prévue"));
    }
    if section.is_none() && !had {
        return Ok(());
    }
    replace(file, &kept, !had)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn machine(name: &str, os: Os) -> Machine {
        let home = std::env::temp_dir().join(format!("se_ia_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        Machine {
            os,
            settings: home.join("reglages"),
            local: home.join("local"),
            programs: vec![home.join("bin")],
            claude_dir: None,
            codex_dir: None,
            home,
        }
    }

    fn write(file: &Path, text: &str) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn program(path: &str) -> LinkProgram {
        LinkProgram {
            path: path.into(),
            dir: None,
        }
    }

    const PROGRAM: &str = r"C:\Program Files\SimpleEngine\editor.exe";

    /// Chaque logiciel à fichier : le reste des réglages est gardé, l'aller-retour est propre.
    #[test]
    fn settings_are_kept_and_the_link_is_removed_cleanly() {
        let m = machine("json", Os::Linux);
        let program = &program(PROGRAM);
        for s in [
            Software::ClaudeDesktop,
            Software::GeminiCli,
            Software::VsCode,
            Software::Cursor,
            Software::LmStudio,
        ] {
            let file = s.files(&m).remove(0);
            let before =
                json!({ "theme": "sombre", "n": 1.50, s.key(): { "autre": { "command": "x" } } });
            // Avec la marque d'ordre des octets du Bloc-notes.
            write(&file, &format!("\u{feff}{before}"));
            assert_eq!(s.wiring(&m, program), Wiring::None);
            s.connect(&m, program).unwrap();
            assert_eq!(s.wiring(&m, program), Wiring::Done, "{s:?}");
            assert_eq!(
                s.wiring(
                    &m,
                    &LinkProgram {
                        path: "ailleurs".into(),
                        dir: None
                    }
                ),
                Wiring::Outdated
            );
            let backup = PathBuf::from(format!("{}.{BACKUP}", file.display()));
            assert!(std::fs::read_to_string(backup).unwrap().contains("sombre"));
            s.disconnect(&m).unwrap();
            let after: Value = serde_json::from_str(&read(&file).unwrap()).unwrap();
            assert_eq!(after, before, "{s:?}");
        }
        std::fs::remove_dir_all(m.home).unwrap();
    }

    #[test]
    fn a_missing_file_is_created_and_a_damaged_one_is_left_alone() {
        let m = machine("abime", Os::Linux);
        let program = &program(PROGRAM);
        Software::Cursor.connect(&m, program).unwrap();
        assert_eq!(Software::Cursor.wiring(&m, program), Wiring::Done);
        let file = Software::VsCode.files(&m).remove(0);
        for text in [
            "{ // commentaire\n \"servers\": {} }",
            "[1]",
            "{\"servers\": 3}",
        ] {
            write(&file, text);
            let e = Software::VsCode.connect(&m, program).unwrap_err();
            assert!(e.contains("n'a pas été modifié"), "{e}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }
        std::fs::remove_dir_all(m.home).unwrap();
    }

    #[test]
    fn codex_keeps_comments_and_other_servers() {
        let m = machine("codex", Os::Windows);
        let program = &program(PROGRAM);
        let file = Software::Codex.files(&m).remove(0);
        let before = "# mes réglages\nmodel = \"x\"\n\n[mcp_servers.autre]\ncommand = \"npx\"\n\n[mcp_servers.simpleengine]\nurl = \"http://127.0.0.1:7878/mcp\"\n\n[mcp_servers.simpleengine.env]\nA = \"1\"\n\n[projects.a]\ntrust_level = \"trusted\"\n";
        write(&file, before);
        assert_eq!(Software::Codex.wiring(&m, program), Wiring::Outdated);
        Software::Codex.connect(&m, program).unwrap();
        assert_eq!(Software::Codex.wiring(&m, program), Wiring::Done);
        let text = std::fs::read_to_string(&file).unwrap();
        for kept in ["# mes réglages", "[mcp_servers.autre]", "[projects.a]"] {
            assert!(text.contains(kept), "{text}");
        }
        assert!(!text.contains("7878"), "{text}");
        Software::Codex.disconnect(&m).unwrap();
        assert_eq!(Software::Codex.wiring(&m, program), Wiring::None);

        // Écriture sur une ligne : pas prévue, donc intacte.
        let inline = "mcp_servers = { simpleengine = { command = \"x\" } }\n";
        write(&file, inline);
        assert!(Software::Codex.connect(&m, program).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), inline);
        std::fs::remove_dir_all(m.home).unwrap();
    }

    /// Version du Microsoft Store : ses deux emplacements sont écrits.
    #[test]
    fn the_store_version_of_claude_is_found() {
        let m = machine("store", Os::Windows);
        assert!(!Software::ClaudeDesktop.installed(&m));
        std::fs::create_dir_all(m.local.join("Packages/Claude_pzs8sxrjxfjjc")).unwrap();
        assert!(Software::ClaudeDesktop.installed(&m));
        let files = Software::ClaudeDesktop.files(&m);
        assert_eq!(files.len(), 1);
        assert!(files[0].starts_with(m.local.join("Packages")));
        std::fs::create_dir_all(m.settings.join("Claude")).unwrap();
        assert_eq!(Software::ClaudeDesktop.files(&m).len(), 2);
        Software::ClaudeDesktop
            .connect(&m, &program(PROGRAM))
            .unwrap();
        assert!(
            Software::ClaudeDesktop
                .files(&m)
                .iter()
                .all(|f| f.is_file())
        );
        std::fs::remove_dir_all(m.home).unwrap();
    }

    /// Un programme `claude` factice note ses arguments.
    #[cfg(unix)]
    #[test]
    fn claude_code_is_set_up_by_its_own_program() {
        use std::os::unix::fs::PermissionsExt as _;
        let m = machine("claude", Os::Linux);
        assert!(!Software::ClaudeCode.writable(&m));
        let claude = m.home.join("bin/claude");
        write(&claude, "#!/bin/sh\necho \"$@\" >> appels\n");
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        Software::ClaudeCode
            .connect(&m, &program("/opt/mon jeu/editor"))
            .unwrap();
        let calls = std::fs::read_to_string(m.home.join("appels")).unwrap();
        assert_eq!(
            calls.lines().last().unwrap(),
            "mcp add --scope user simpleengine -- /opt/mon jeu/editor --mcp-lien \
             lien-claude-code --mcp-tous-les-outils"
        );
        std::fs::remove_dir_all(m.home).unwrap();
    }

    #[test]
    fn no_text_to_copy_mentions_a_token() {
        for s in Software::ALL {
            let text = s.snippet(&program(PROGRAM)).to_lowercase();
            for word in ["token", "jeton", "bearer", "authorization"] {
                assert!(!text.contains(word), "{s:?} : {text}");
            }
        }
    }
}
