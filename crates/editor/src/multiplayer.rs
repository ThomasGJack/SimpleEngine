//! Essai d'un jeu en ligne sur un seul ordinateur (phase 108) : un serveur local et plusieurs
//! fenêtres de jeu, lancés et arrêtés depuis l'éditeur.
//!
//! Le serveur n'écoute que sur 127.0.0.1 : rien n'est ouvert sur le réseau, et le pare-feu de
//! Windows ne demande rien.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::state::{EditorState, PlayMode, Severity};

/// Nombre de fenêtres de jeu par défaut.
pub const DEFAULT_PLAYERS: u32 = 2;
/// Nombre maximal de fenêtres de jeu ouvertes par l'éditeur.
pub const MAX_PLAYERS: u32 = 4;

/// Partie locale en cours. Arrêtée quand l'éditeur se ferme.
pub struct LocalMatch {
    server: Child,
    clients: Vec<Child>,
    lines: Receiver<(Severity, String)>,
    /// Port du serveur.
    pub port: u16,
}

impl Drop for LocalMatch {
    fn drop(&mut self) {
        for child in self.clients.iter_mut().chain([&mut self.server]) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Programme livré à côté de l'éditeur (`bin/server`, `target/debug/client`…).
fn sibling(name: &str) -> Result<PathBuf, String> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // `deps/` : l'éditeur lancé par les tests.
    exe.ancestors()
        .skip(1)
        .take(2)
        .map(|dir| dir.join(&file))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            format!(
                "programme « {file} » introuvable à côté de l'éditeur ; réparer l'installation \
                 depuis le hub, ou compiler avec « cargo build -p server -p client »"
            )
        })
}

fn command(program: PathBuf, project: &std::path::Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(project)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Pas de fenêtre de console à côté du jeu.
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Envoie les lignes de `child` à la console de l'éditeur, préfixées par `who`.
fn forward(child: &mut Child, who: &str, tx: &Sender<(Severity, String)>) {
    let streams: [(Option<Box<dyn std::io::Read + Send>>, Severity); 2] = [
        (
            child.stdout.take().map(|s| Box::new(s) as _),
            Severity::Info,
        ),
        (
            child.stderr.take().map(|s| Box::new(s) as _),
            Severity::Warn,
        ),
    ];
    for (stream, severity) in streams {
        let Some(stream) = stream else { continue };
        let (tx, who) = (tx.clone(), who.to_owned());
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                // Mesures régulières du serveur : elles cacheraient les messages du jeu.
                if line.starts_with("tick ") {
                    continue;
                }
                if tx.send((severity, format!("[{who}] {line}"))).is_err() {
                    break;
                }
            }
        });
    }
}

/// Port UDP libre sur cette machine.
fn free_port() -> Result<u16, String> {
    std::net::UdpSocket::bind("127.0.0.1:0")
        .and_then(|s| s.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("aucun port réseau libre : {e}"))
}

impl EditorState {
    /// Vrai pendant une partie locale à plusieurs.
    #[must_use]
    pub fn multiplayer_running(&self) -> bool {
        self.local_match.is_some()
    }

    /// Enregistre la scène, lance le serveur du projet et ouvre `players` fenêtres de jeu.
    ///
    /// # Errors
    /// Projet sans section `[multiplayer]`, programmes absents, lancement refusé.
    pub fn play_multiplayer(&mut self, players: u32) -> Result<String, String> {
        let project = self.project.clone().ok_or("aucun projet ouvert")?;
        let settings = project.settings.multiplayer.as_ref().ok_or_else(|| {
            format!(
                "« {} » n'est pas un jeu en ligne : ajouter « [multiplayer] » et \
                 « server = \"serveur.seserver\" » à son .seproj, ou partir du modèle \
                 « arene-multijoueur »",
                project.settings.name
            )
        })?;
        let assets = project.assets();
        let config = assets.join(&settings.server);
        if !config.is_file() {
            return Err(format!(
                "configuration du serveur « {} » introuvable",
                config.display()
            ));
        }
        let (server_exe, client_exe) = (sibling("server")?, sibling("client")?);
        self.stop_multiplayer();
        if self.mode() != PlayMode::Edit {
            self.stop();
        }
        // Le serveur lit la scène sur le disque.
        if self.has_unsaved_changes() {
            self.save_scene();
        }

        // Chemins absolus : les programmes tournent dans le dossier du projet.
        let absolute = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
        let dir = absolute(project.dir.clone());
        let assets = absolute(assets);
        let port = free_port()?;
        let (tx, lines) = channel();
        let mut server = command(server_exe, &dir);
        server.arg("--config").arg(absolute(config)).args([
            "--bind",
            "127.0.0.1",
            "--port",
            &port.to_string(),
        ]);
        let resources = assets.join("resources");
        if resources.is_dir() {
            server.arg("--resources").arg(resources);
        }
        let mut server = server
            .spawn()
            .map_err(|e| format!("lancement du serveur impossible : {e}"))?;
        forward(&mut server, "serveur", &tx);
        let mut local = LocalMatch {
            server,
            clients: Vec::new(),
            lines,
            port,
        };
        let players = players.clamp(1, MAX_PLAYERS);
        for i in 0..players {
            let name = format!("Joueur {}", i + 1);
            let (x, y) = (40 + (i % 2) * 820, 60 + (i / 2) * 480);
            let mut client = command(client_exe.clone(), &dir)
                .arg("--connect")
                .arg(format!("127.0.0.1:{port}"))
                .args(["--name", &name, "--size", "800x450"])
                .arg("--title")
                .arg(format!("{} — {name}", project.settings.name))
                .args(["--position", &format!("{x},{y}")])
                .args(["--filter", &project.settings.filter])
                .arg("--assets")
                .arg(&assets)
                .spawn()
                .map_err(|e| format!("ouverture de la fenêtre de {name} impossible : {e}"))?;
            forward(&mut client, &name, &tx);
            local.clients.push(client);
        }
        self.local_match = Some(local);
        Ok(format!(
            "partie lancée : {players} fenêtre(s) de jeu, serveur sur 127.0.0.1:{port} ; \
             fermer les fenêtres ou « Arrêter la partie » pour finir"
        ))
    }

    /// Arrête la partie locale. Vrai s'il y en avait une.
    pub fn stop_multiplayer(&mut self) -> bool {
        let Some(mut local) = self.local_match.take() else {
            return false;
        };
        for (severity, line) in local.lines.try_iter().collect::<Vec<_>>() {
            self.say(severity, line);
        }
        local.clients.clear();
        self.say(Severity::Info, "partie à plusieurs arrêtée");
        true
    }

    /// Reprend les messages des programmes ; termine la partie quand toutes les fenêtres sont
    /// fermées ou que le serveur s'est arrêté.
    pub(crate) fn multiplayer_frame(&mut self) {
        let Some(local) = &mut self.local_match else {
            return;
        };
        let lines: Vec<_> = local.lines.try_iter().collect();
        local
            .clients
            .retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_))));
        let server_gone = matches!(local.server.try_wait(), Ok(Some(_)));
        let over = server_gone || local.clients.is_empty();
        for (severity, line) in lines {
            self.say(severity, line);
        }
        if over {
            if server_gone {
                self.say(
                    Severity::Error,
                    "le serveur s'est arrêté : voir les messages « [serveur] » ci-dessus",
                );
            }
            self.stop_multiplayer();
        }
    }
}
