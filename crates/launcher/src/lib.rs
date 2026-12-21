//! Launcher SimpleEngine (phase 62) : écran affiché avant le jeu.
//!
//! - actualités (`news.json`) ;
//! - navigateur de serveurs : le serveur maître de la phase 37 (`se_lobby::MasterClient`) ;
//! - vérification de version (`launcher.json`) : « Mets à jour via Steam » si trop ancien ;
//! - bouton « Jouer » : lance le client sur le serveur choisi (`client --connect ip:port`).
//!
//! [`LauncherState`] ne dépend ni de la fenêtre ni du GPU : les tests et le mode
//! `--headless` l'utilisent directement. [`LauncherView`] construit l'UI `se_ui` (jamais egui).

use std::path::Path;

use glam::Vec2;
use se_community::{LauncherManifest, NewsFeed, NewsItem, VersionStatus, fetch_text};
use se_lobby::{MasterClient, ServerEntry, ServerFilter, ServerList, UreqHttp};
use se_ui::taffy::prelude::{auto, length};
use se_ui::{ButtonStyle, Font, PanelStyle, TextStyle, Ui, UiInput, WidgetId, hex};
use serde::Serialize;

/// D'où viennent les données du launcher. Chaque champ est un fichier local ou une URL
/// `http(s)://` (hébergement statique), sauf `master` (URL du serveur maître `semaster`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataSource {
    /// `news.json`.
    pub news: Option<String>,
    /// `launcher.json`.
    pub manifest: Option<String>,
    /// Serveur maître (phase 37), ex. `http://127.0.0.1:7800`.
    pub master: Option<String>,
    /// Liste de serveurs fixe (même JSON que `GET /v1/servers` du serveur maître), pour un
    /// jeu hors ligne ou les tests.
    pub servers: Option<String>,
    /// Filtre envoyé au serveur maître (jeu, nom, places libres…).
    pub filter: ServerFilter,
}

/// État du launcher (sérialisé par `--headless`).
#[derive(Debug, Clone, Serialize)]
pub struct LauncherState {
    /// Version installée du jeu.
    pub installed: String,
    /// Dernière version connue.
    pub latest: String,
    /// État de la version.
    pub version_status: VersionStatus,
    /// Notes de version.
    pub notes: String,
    /// Actualités (la plus récente en premier).
    pub news: Vec<NewsItem>,
    /// Serveurs vivants.
    pub servers: Vec<ServerEntry>,
    /// Serveur choisi (indice dans `servers`).
    pub selected: Option<usize>,
    /// Erreurs de chargement, lisibles (annuaire injoignable…).
    pub errors: Vec<String>,
}

impl LauncherState {
    /// État vide pour la version `installed`.
    #[must_use]
    pub fn new(installed: &str) -> Self {
        Self {
            installed: installed.into(),
            latest: installed.into(),
            version_status: VersionStatus::UpToDate,
            notes: String::new(),
            news: Vec::new(),
            servers: Vec::new(),
            selected: None,
            errors: Vec::new(),
        }
    }

    /// Recharge tout depuis `source`. Chaque partie peut échouer seule (erreur notée).
    pub fn refresh(&mut self, source: &DataSource) {
        self.errors.clear();
        let news = source.news.as_deref().map(|src| {
            fetch_text(src)
                .map_err(|e| e.to_string())
                .and_then(|t| NewsFeed::from_json(&t, src).map_err(|e| e.to_string()))
        });
        let manifest = source.manifest.as_deref().map(|src| {
            fetch_text(src)
                .map_err(|e| e.to_string())
                .and_then(|t| LauncherManifest::from_json(&t, src).map_err(|e| e.to_string()))
        });
        let servers = match (&source.master, &source.servers) {
            (Some(url), _) => Some(
                MasterClient::new(
                    url.as_str(),
                    std::sync::Arc::new(UreqHttp::new(std::time::Duration::from_secs(5))),
                )
                .list(&source.filter)
                .map(|l| l.servers)
                .map_err(|e| e.to_string()),
            ),
            (None, Some(src)) => Some(load_servers(src)),
            (None, None) => None,
        };
        match news {
            Some(Ok(feed)) => self.news = feed.items,
            Some(Err(e)) => self.errors.push(format!("actualités : {e}")),
            None => {}
        }
        match manifest {
            Some(Ok(m)) => {
                self.version_status = m.check(&self.installed);
                self.latest = m.latest;
                self.notes = m.notes;
            }
            Some(Err(e)) => self.errors.push(format!("version : {e}")),
            None => {}
        }
        match servers {
            Some(Ok(list)) => {
                let previous = self.selected_server().map(|s| s.address.clone());
                self.servers = list;
                self.selected = previous
                    .and_then(|a| self.servers.iter().position(|s| s.address == a))
                    .or(if self.servers.is_empty() {
                        None
                    } else {
                        Some(0)
                    });
            }
            Some(Err(e)) => self.errors.push(format!("serveurs : {e}")),
            None => {}
        }
    }

    /// Serveur choisi.
    #[must_use]
    pub fn selected_server(&self) -> Option<&ServerEntry> {
        self.selected.and_then(|i| self.servers.get(i))
    }

    /// Jouer est-il possible ? Sinon, la raison.
    ///
    /// # Errors
    /// Version trop ancienne, aucun serveur choisi, serveur plein.
    pub fn can_play(&self) -> Result<&ServerEntry, String> {
        if self.version_status == VersionStatus::UpdateRequired {
            return Err(format!(
                "Ton jeu ({}) est trop ancien (dernière version {}). Mets à jour via Steam.",
                self.installed, self.latest
            ));
        }
        let server = self
            .selected_server()
            .ok_or("Aucun serveur choisi : actualise la liste des serveurs.")?;
        let info = &server.info;
        if info.max_players > 0 && info.players >= info.max_players {
            return Err(format!(
                "« {} » est plein ({}/{}).",
                info.name, info.players, info.max_players
            ));
        }
        Ok(server)
    }
}

fn load_servers(source: &str) -> Result<Vec<ServerEntry>, String> {
    let text = fetch_text(source).map_err(|e| e.to_string())?;
    serde_json::from_str::<ServerList>(&text)
        .map(|l| l.servers)
        .map_err(|e| format!("« {source} » invalide : {e}"))
}

/// Commande qui lance le client sur `server`.
#[must_use]
pub fn play_command(
    client_exe: &Path,
    server: &ServerEntry,
    player: &str,
) -> std::process::Command {
    let mut cmd = std::process::Command::new(client_exe);
    cmd.args(["--connect", &server.address, "--name", player]);
    cmd
}

/// Ce que l'utilisateur a demandé pendant une image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LauncherAction {
    /// Rien.
    None,
    /// Lancer le jeu sur le serveur choisi.
    Play,
    /// Recharger les données.
    Refresh,
    /// Quitter.
    Quit,
}

const BG_PANEL: u32 = 0x1a1a1f;
const ACCENT: u32 = 0xf2782a;
const MUTED: u32 = 0x9a9aa6;

/// UI du launcher (reconstruite à chaque image depuis l'état).
pub struct LauncherView {
    /// Arbre d'UI.
    pub ui: Ui,
    server_buttons: Vec<WidgetId>,
    play: Option<WidgetId>,
    refresh: Option<WidgetId>,
    quit: Option<WidgetId>,
    /// Message de la dernière action (« Lancement… », raison du refus).
    pub status: String,
    focus_index: usize,
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let cut: String = text.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

fn panel(width: f32, height: f32) -> PanelStyle {
    let mut p = PanelStyle::column(10.0).with_background(hex(BG_PANEL, 0.96), 24.0);
    p.layout.size.width = length(width);
    p.layout.size.height = length(height);
    p.layout.justify_content = se_ui::taffy::JustifyContent::FLEX_START;
    p.layout.align_items = se_ui::taffy::AlignItems::FLEX_START;
    p
}

impl LauncherView {
    /// Vue vide avec la police donnée.
    #[must_use]
    pub fn new(font: Font) -> Self {
        Self {
            ui: Ui::new(font),
            server_buttons: Vec::new(),
            play: None,
            refresh: None,
            quit: None,
            status: String::new(),
            focus_index: 0,
        }
    }

    /// Reconstruit l'UI pour `state` dans un écran virtuel `size`.
    ///
    /// # Errors
    /// Mise en page impossible.
    pub fn build(&mut self, state: &LauncherState, size: Vec2) -> anyhow::Result<()> {
        let focus_before = self
            .ui
            .focus()
            .and_then(|f| self.ui.focusables().iter().position(|x| *x == f));
        if let Some(i) = focus_before {
            self.focus_index = i;
        }
        self.ui.clear();
        let root = self.ui.root();
        let header = self.ui.panel(root, PanelStyle::row(24.0));
        self.ui.text(
            header,
            "SimpleEngine",
            TextStyle::new(52.0).color(hex(ACCENT, 1.0)),
        );
        self.ui.text(header, "Launcher", TextStyle::new(52.0));
        let badge_color = match state.version_status {
            VersionStatus::UpToDate => hex(0x5fd38d, 1.0),
            VersionStatus::UpdateAvailable => hex(0xf2c14e, 1.0),
            VersionStatus::UpdateRequired => hex(0xef5350, 1.0),
        };
        self.ui.text(
            header,
            format!("v{} · {}", state.installed, state.version_status.label()),
            TextStyle::new(24.0).color(badge_color),
        );

        let body = self.ui.panel(root, PanelStyle::row(24.0));
        let news = self.ui.panel(body, panel(560.0, 430.0));
        self.ui.text(
            news,
            "Actualités",
            TextStyle::new(34.0).color(hex(ACCENT, 1.0)),
        );
        if state.news.is_empty() {
            self.ui.text(
                news,
                "Aucune actualité pour le moment.",
                TextStyle::new(22.0).color(hex(MUTED, 1.0)),
            );
        }
        for item in state.news.iter().take(4) {
            self.ui
                .text(news, truncate(&item.title, 36), TextStyle::new(26.0));
            self.ui.text(
                news,
                truncate(&item.body, 52),
                TextStyle::new(20.0).color(hex(MUTED, 1.0)),
            );
        }

        let servers = self.ui.panel(body, panel(600.0, 430.0));
        self.ui.text(
            servers,
            format!("Serveurs ({})", state.servers.len()),
            TextStyle::new(34.0).color(hex(ACCENT, 1.0)),
        );
        self.server_buttons.clear();
        if state.servers.is_empty() {
            self.ui.text(
                servers,
                "Aucun serveur en ligne.",
                TextStyle::new(22.0).color(hex(MUTED, 1.0)),
            );
        }
        let mut row_style = ButtonStyle {
            text_size: 22.0,
            min_width: 552.0,
            padding: (16.0, 8.0),
            ..ButtonStyle::default()
        };
        for (i, s) in state.servers.iter().take(6).enumerate() {
            row_style.border_color = if Some(i) == state.selected {
                hex(ACCENT, 1.0)
            } else {
                ButtonStyle::default().border_color
            };
            let label = format!(
                "{}{}  ·  {}/{}  ·  {}",
                if Some(i) == state.selected { "» " } else { "" },
                truncate(&s.info.name, 24),
                s.info.players,
                s.info.max_players,
                s.address
            );
            self.server_buttons
                .push(self.ui.button(servers, label, row_style));
        }

        let footer = self.ui.panel(root, PanelStyle::row(20.0));
        let big = ButtonStyle {
            min_width: 260.0,
            ..ButtonStyle::default()
        };
        let small = ButtonStyle {
            min_width: 200.0,
            text_size: 24.0,
            ..ButtonStyle::default()
        };
        self.play = Some(self.ui.button(footer, "Jouer", big));
        self.refresh = Some(self.ui.button(footer, "Actualiser", small));
        self.quit = Some(self.ui.button(footer, "Quitter", small));
        let status = if !self.status.is_empty() {
            self.status.clone()
        } else if let Some(e) = state.errors.first() {
            truncate(e, 90)
        } else if !state.notes.is_empty() {
            format!(
                "Nouveautés {} : {}",
                state.latest,
                truncate(&state.notes, 70)
            )
        } else {
            String::new()
        };
        let mut status_box = PanelStyle::column(0.0);
        status_box.layout.min_size.height = length(28.0);
        status_box.layout.size.width = auto();
        let status_panel = self.ui.panel(root, status_box);
        self.ui.text(
            status_panel,
            status,
            TextStyle::new(22.0).color(hex(MUTED, 1.0)),
        );
        self.ui.layout(size.x, size.y)?;
        let focusables = self.ui.focusables();
        let default_focus = self
            .play
            .and_then(|p| focusables.iter().position(|f| *f == p));
        let index = focus_before
            .or(default_focus)
            .unwrap_or(0)
            .min(focusables.len().saturating_sub(1));
        self.ui.set_focus(focusables.get(index).copied());
        Ok(())
    }

    /// Applique les entrées : choix de serveur, Jouer, Actualiser, Quitter.
    pub fn handle(&mut self, state: &mut LauncherState, input: &UiInput) -> LauncherAction {
        let response = self.ui.handle_input(input);
        if response.back {
            return LauncherAction::Quit;
        }
        let Some(id) = response.activated else {
            return LauncherAction::None;
        };
        if let Some(i) = self.server_buttons.iter().position(|b| *b == id) {
            state.selected = Some(i);
            self.status = format!("Serveur choisi : {}", state.servers[i].info.name);
            return LauncherAction::None;
        }
        if Some(id) == self.play {
            return match state.can_play() {
                Ok(server) => {
                    self.status =
                        format!("Connexion à « {} » ({})…", server.info.name, server.address);
                    LauncherAction::Play
                }
                Err(reason) => {
                    self.status = reason;
                    LauncherAction::None
                }
            };
        }
        if Some(id) == self.refresh {
            self.status.clear();
            return LauncherAction::Refresh;
        }
        if Some(id) == self.quit {
            return LauncherAction::Quit;
        }
        LauncherAction::None
    }

    /// Taille virtuelle de l'UI pour un écran (hauteur 720).
    #[must_use]
    pub fn ui_size(screen: (u32, u32)) -> Vec2 {
        let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
        Vec2::new(
            se_ui::DEFAULT_VIRTUAL_HEIGHT * aspect,
            se_ui::DEFAULT_VIRTUAL_HEIGHT,
        )
    }
}
