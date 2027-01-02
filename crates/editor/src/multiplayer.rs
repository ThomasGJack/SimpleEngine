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
    /// Copie de la partie, pour l'ami qui la reprendrait (phase 215).
    pub kept: PathBuf,
}

impl Drop for LocalMatch {
    fn drop(&mut self) {
        for child in self.clients.iter_mut().chain([&mut self.server]) {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_file(&self.kept);
    }
}

/// Programme livré à côté de l'éditeur (`bin/server`, `target/debug/client`…).
pub(crate) fn sibling(name: &str) -> Result<PathBuf, String> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Un programme de test est rangé plus bas que les autres (`build/<paquet>/<clé>/out/`).
    let above = if cfg!(debug_assertions) { 5 } else { 2 };
    exe.ancestors()
        .skip(1)
        .take(above)
        .map(|dir| dir.join(&file))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            format!(
                "programme « {file} » introuvable à côté de l'éditeur ; réparer l'installation \
                 depuis le hub, ou compiler avec « cargo build -p server -p client »"
            )
        })
}

pub(crate) fn command(program: PathBuf, project: &std::path::Path) -> Command {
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

/// Mesure régulière du serveur ou d'une fenêtre de jeu, ou plainte répétée d'une bibliothèque
/// du système (ALSA, sur un Linux sans carte son) : elle cacherait les messages du jeu.
fn is_measure(line: &str) -> bool {
    line.starts_with("tick ")
        || line.starts_with("ALSA lib ")
        || line
            .split_once(" FPS — tick ")
            .is_some_and(|(fps, _)| fps.trim().parse::<f64>().is_ok())
}

/// Envoie les lignes de `child` à la console de l'éditeur, préfixées par `who`.
pub(crate) fn forward(child: &mut Child, who: &str, tx: &Sender<(Severity, String)>) {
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
                if is_measure(&line) {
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

/// La scène en ligne est gardée au build, avec ses images.
fn settings_keep(state: &EditorState, scene: &str) -> bool {
    state
        .project
        .as_ref()
        .is_some_and(|p| p.settings.pipeline.keep.iter().any(|k| k == scene))
}

impl EditorState {
    /// Vrai pendant une partie locale à plusieurs.
    #[must_use]
    pub fn multiplayer_running(&self) -> bool {
        self.local_match.is_some()
    }

    /// Prépare la partie en ligne du jeu solo ouvert, à partir de la scène affichée : scène du
    /// serveur, réglages, règles et section `[multiplayer]`. Un seul Ctrl+Z annule tout ; la
    /// scène et les scripts du jeu en solo ne changent pas.
    ///
    /// # Errors
    /// Aucun projet, scène hors du projet, personnage introuvable, fichiers déjà présents.
    pub fn make_multiplayer(
        &mut self,
        hero: Option<&str>,
        keep_solo: bool,
    ) -> Result<String, String> {
        let project = self.project.clone().ok_or("aucun projet ouvert")?;
        if self.mode() != PlayMode::Edit {
            self.stop();
        }
        if self.has_unsaved_changes() {
            self.save_scene();
        }
        let assets = self.assets_root.clone();
        let scene_file = self
            .scene_path
            .clone()
            .ok_or("enregistrer la scène dans le projet d'abord")?;
        let scene_path = scene_file
            .strip_prefix(&assets)
            .map_err(|_| "la scène ouverte n'est pas dans ce projet")?
            .display()
            .to_string()
            .replace('\\', "/");
        let read = |path: &std::path::Path| {
            std::fs::read_to_string(path).map_err(|e| format!("« {} » : {e}", path.display()))
        };
        let scene = serde_json::from_str(&read(&scene_file)?)
            .map_err(|e| format!("« {scene_path} » illisible : {e}"))?;
        let project_text = read(&project.file)?;
        let online = se_starter::make_online(&se_starter::SoloGame {
            name: &project.settings.name,
            project_text: &project_text,
            scene_path: &scene_path,
            scene: &scene,
            hero,
            keep_solo,
            script: &|name| std::fs::read_to_string(assets.join("scripts").join(name)).ok(),
        })
        .map_err(|e| e.to_string())?;
        let taken: Vec<&str> = online
            .files
            .iter()
            .map(|(path, _)| path.as_str())
            .filter(|path| assets.join(path).exists())
            .collect();
        if !taken.is_empty() {
            return Err(format!(
                "rien n'a été changé : {} existe déjà ; le renommer ou le supprimer, puis \
                 recommencer",
                taken.join(", ")
            ));
        }
        let shown = project.file.display().to_string();
        let settings = se_build::ProjectFile::from_toml(&online.project_text, &shown)
            .map_err(|e| e.to_string())?;
        let mut commands: Vec<se_command::Command> = online
            .files
            .into_iter()
            .map(|(path, text)| se_command::Command::WriteFile {
                path: assets.join(path).display().to_string(),
                contents: Some(text.into_bytes()),
            })
            .collect();
        commands.push(se_command::Command::WriteFile {
            path: shown.clone(),
            contents: Some(online.project_text.into_bytes()),
        });
        self.execute(se_command::Command::Batch {
            label: "Rendre jouable à plusieurs".to_owned(),
            commands,
        })
        .ok_or_else(|| format!("« {shown} » : écriture impossible"))?;
        if let Some(open) = &mut self.project {
            open.settings = settings;
        }

        let mut out = format!(
            "« {} » se joue maintenant à plusieurs ({}). Chaque joueur a l'apparence de « {} ». \
             Essai sur cet ordinateur : play_multiplayer, ou le bouton « Jouer à plusieurs ».\n\
             Scène en ligne : {} (décor copié ; la scène en solo n'a pas changé).\n\
             Règles, à modifier même pendant la partie : {}.",
            project.settings.name,
            online.view.label(),
            online.hero,
            online.scene,
            se_starter::ONLINE_RULES,
        );
        if !online.pickup.is_empty() {
            out.push_str(&format!(
                "\nLes objets « {}… » rapportent un point et reviennent après 5 s.",
                online.pickup
            ));
        }
        if !online.idle_scripts.is_empty() {
            out.push_str(&format!(
                "\nCes scripts ne tournent pas en ligne, car le serveur décide de tout : {}. Ce \
                 qu'ils faisaient se réécrit dans les règles ; les déplacements sont déjà faits.",
                online.idle_scripts.join(", ")
            ));
        }
        out.push_str(if keep_solo {
            "\nLe jeu compilé s'ouvre en solo : ajouter à un écran un bouton d'action « online » \
             pour rejoindre le serveur."
        } else {
            "\nLe jeu compilé s'ouvre sur « Jouer entre amis » : un joueur invite, les autres tapent \
             son code. Avec l'adresse d'un vrai serveur (address de la section [multiplayer] du \
             .seproj, ou connect de multijoueur.toml à côté du jeu compilé), cet écran propose \
             aussi de le rejoindre."
        });
        if !settings_keep(self, &online.scene) {
            out.push_str(&format!(
                "\nAjouter « {} » à la liste keep de la section [pipeline] du .seproj, pour que \
                 ses images restent dans le jeu compilé.",
                online.scene
            ));
        }
        Ok(out)
    }

    /// Enregistre la scène, lance le serveur du projet et ouvre `players` fenêtres de jeu.
    ///
    /// # Errors
    /// Projet sans section `[multiplayer]`, programmes absents, lancement refusé.
    pub fn play_multiplayer(&mut self, players: u32) -> Result<String, String> {
        let project = self.project.clone().ok_or("aucun projet ouvert")?;
        let settings = project.settings.multiplayer.as_ref().ok_or_else(|| {
            format!(
                "« {} » se joue seul (pas de section [multiplayer]) : l'outil make_multiplayer, ou \
                 le bouton « Rendre jouable à plusieurs », prépare le jeu en ligne à partir de la \
                 scène ouverte",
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
        let kept = std::env::temp_dir().join(format!(
            "simpleengine-essai-{}-{port}.copie",
            std::process::id()
        ));
        server.arg("--keep").arg(&kept);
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
            kept,
        };
        let players = players.clamp(1, MAX_PLAYERS);
        let quality = self.quality().play;
        for i in 0..players {
            let name = format!("Joueur {}", i + 1);
            let (x, y) = (40 + (i % 2) * 820, 60 + (i / 2) * 480);
            let mut client = command(client_exe.clone(), &dir);
            if let Some(quality) = quality {
                client.args(["--quality", crate::quality::name(Some(quality))]);
            }
            let mut client = client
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

    /// Ouvre une fenêtre du jeu dans la partie d'un ami (phase 215).
    pub(crate) fn join_game(
        &mut self,
        invitation: &se_invite::Invitation,
        name: &str,
    ) -> Result<(), String> {
        let project = self.project.clone().ok_or(
            "ouvrir d'abord le projet du jeu : la partie d'un ami se joue avec le même jeu",
        )?;
        let absolute = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
        let dir = absolute(project.dir.clone());
        // La fenêtre vit seule : elle dit elle-même si le code est faux.
        command(sibling("client")?, &dir)
            .arg("--project")
            .arg(&dir)
            .args(["--invite", &invitation.link(None), "--name", name])
            .args(["--size", "1280x720"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ouverture de la fenêtre de jeu impossible : {e}"))?;
        Ok(())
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

#[cfg(test)]
mod tests {
    use super::is_measure;

    #[test]
    fn measures_do_not_hide_the_messages_of_the_game() {
        assert!(is_measure("tick 400 : 1.2 ms"));
        assert!(is_measure("247.8 FPS — tick 0 — Joueur 1 | 3 entités"));
        assert!(is_measure(
            "ALSA lib pcm.c:2721:(snd_pcm_open_noupdate) Unknown PCM"
        ));
        assert!(!is_measure("connecté : entité 3"));
        assert!(!is_measure("règles : 30 FPS — tick 2"));
    }
}
