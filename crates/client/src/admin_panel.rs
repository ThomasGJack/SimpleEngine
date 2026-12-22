//! Panneau d'admin en jeu (phase 39) et bandeau des messages du serveur.
//!
//! - Tout joueur voit les **messages du serveur** (annonces, mute, rollback…) en haut de
//!   l'écran pendant 8 s.
//! - Un administrateur lancé avec `--admin-token JETON` (ou la variable `SE_ADMIN_TOKEN`)
//!   ouvre le panneau avec **F10** : liste des joueurs visibles, `↑`/`↓` pour choisir,
//!   `K` expulser, `B` bannir 1 h, `M` muet 10 min, `R` rollback d'1 min, `U` lever le
//!   ban/mute. Chaque touche envoie une commande texte (`/ban nom 1h …`) que le serveur
//!   vérifie (jeton + rôle d'`admin.toml`) puis exécute avec le **même code** que les
//!   outils MCP de l'IA et la console web. La réponse s'affiche dans le panneau.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::Result;
use se_net::{NetClient, NoticeKind};
use se_render::{Camera2d, Sprite};
use se_ui::{AccessibilitySettings, PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex};
use winit::keyboard::KeyCode;

/// Durée d'affichage d'un message du serveur.
pub const NOTICE_DURATION: Duration = Duration::from_secs(8);

/// Panneau d'admin + bandeau des messages.
pub struct AdminPanel {
    asset_root: PathBuf,
    ui: Option<Ui>,
    access: AccessibilitySettings,
    renderer: UiRenderer,
    token: Option<String>,
    /// Panneau ouvert.
    pub open: bool,
    selected: usize,
    players: Vec<(u32, String)>,
    shown: Option<String>,
}

fn kind_label(kind: NoticeKind) -> &'static str {
    match kind {
        NoticeKind::Announce => "Annonce",
        NoticeKind::Kick => "Expulsion",
        NoticeKind::Ban => "Ban",
        NoticeKind::Mute => "Chat",
        NoticeKind::Admin => "Admin",
        NoticeKind::Info => "Info",
    }
}

impl AdminPanel {
    /// Réglages d'accessibilité du joueur (taille des textes, contraste).
    pub fn set_accessibility(&mut self, settings: &AccessibilitySettings) {
        if self.access != *settings {
            self.access = settings.clone();
            self.ui = None;
            self.shown = None;
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Panneau pour les assets de `asset_root` ; `token` = jeton d'administrateur.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>, token: Option<String>) -> Self {
        let asset_root = asset_root.into();
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            ui: None,
            access: AccessibilitySettings::default(),
            token: token.filter(|t| !t.trim().is_empty()),
            open: false,
            selected: 0,
            players: Vec::new(),
            shown: None,
        }
    }

    /// `true` si un jeton d'administrateur est connu.
    #[must_use]
    pub fn is_admin(&self) -> bool {
        self.token.is_some()
    }

    /// Joueurs visibles : entités nommées qui ont le même avatar (image ou modèle 3D) que le
    /// joueur local — les joueurs et les bots partagent l'avatar du `.seserver`.
    fn refresh_players(&mut self, net: &NetClient) {
        let own = net.player();
        let avatar = |c: &se_ecs::SerializedComponents| {
            c.get("Sprite")
                .and_then(|s| s.get("image"))
                .or_else(|| c.get("Model3d").and_then(|m| m.get("model")))
                .cloned()
        };
        let Some(own_avatar) = own
            .and_then(|id| net.entities().get(&id))
            .and_then(|e| avatar(&e.components))
        else {
            self.players.clear();
            return;
        };
        self.players = net
            .entities()
            .iter()
            .filter(|(id, _)| Some(**id) != own)
            .filter(|(_, e)| avatar(&e.components).as_ref() == Some(&own_avatar))
            .filter_map(|(id, e)| {
                let name = e.components.get("Name")?.as_str()?;
                Some((*id, name.to_owned()))
            })
            .collect();
        self.players.sort_by(|a, b| a.1.cmp(&b.1));
        self.selected = self.selected.min(self.players.len().saturating_sub(1));
    }

    /// Touche pressée. Renvoie `true` si le panneau l'a prise (le joueur ne bouge pas).
    pub fn key(&mut self, code: KeyCode, net: &mut NetClient) -> bool {
        let Some(token) = self.token.clone() else {
            return false;
        };
        if code == KeyCode::F10 {
            self.open = !self.open;
            self.shown = None;
            return true;
        }
        if !self.open {
            return false;
        }
        let target = self.players.get(self.selected).map(|(_, n)| n.clone());
        let command = match (code, target) {
            (KeyCode::ArrowUp, _) => {
                self.selected = self.selected.saturating_sub(1);
                None
            }
            (KeyCode::ArrowDown, _) => {
                self.selected = (self.selected + 1).min(self.players.len().saturating_sub(1));
                None
            }
            (KeyCode::KeyK, Some(n)) => Some(format!("/kick {n} expulsé depuis le panneau")),
            (KeyCode::KeyB, Some(n)) => Some(format!("/ban {n} 1h ban depuis le panneau")),
            (KeyCode::KeyM, Some(n)) => Some(format!("/mute {n} 10m depuis le panneau")),
            (KeyCode::KeyR, Some(n)) => Some(format!("/rollback {n} 1m")),
            (KeyCode::KeyU, Some(n)) => Some(format!("/unmute {n}")),
            _ => None,
        };
        if let Some(command) = command {
            net.send_admin(&token, &command);
        }
        self.shown = None;
        true
    }

    fn rebuild(&mut self, net: &NetClient) -> Result<()> {
        if self.ui.is_none() {
            let font = crate::hud::project_font(&self.asset_root)?;
            let mut ui = Ui::new(font);
            self.access.apply_to_ui(&mut ui);
            self.ui = Some(ui);
        }
        let Some(ui) = self.ui.as_mut() else {
            return Ok(());
        };
        ui.clear();
        let root = ui.root();
        let column = ui.panel(root, PanelStyle::column(12.0));
        let now = Instant::now();
        let recent: Vec<_> = net
            .notices()
            .iter()
            .filter(|n| now - n.received < NOTICE_DURATION)
            .filter(|n| self.open || n.kind != NoticeKind::Admin)
            .collect();
        if let Some(last) = recent.iter().rev().find(|n| n.kind != NoticeKind::Admin) {
            let banner = ui.panel(
                column,
                PanelStyle::column(4.0).with_background(hex(0x14_14_18, 0.88), 16.0),
            );
            ui.text(
                banner,
                kind_label(last.kind),
                TextStyle::new(20.0).color(hex(0xf0_8a_3c, 1.0)),
            );
            ui.text(banner, last.message.clone(), TextStyle::new(28.0));
        }
        if self.open {
            let panel = ui.panel(
                column,
                PanelStyle::column(6.0).with_background(hex(0x1f_21_25, 0.94), 18.0),
            );
            ui.text(
                panel,
                "Administration",
                TextStyle::new(28.0).color(hex(0xf0_8a_3c, 1.0)),
            );
            ui.text(
                panel,
                "↑↓ choisir · K expulser · B bannir 1 h · M muet 10 min · R rollback 1 min · U lever le mute · F10 fermer",
                TextStyle::new(16.0).color(hex(0x9a_9c_a1, 1.0)),
            );
            if self.players.is_empty() {
                ui.text(panel, "Aucun autre joueur visible.", TextStyle::new(20.0));
            }
            for (i, (id, name)) in self.players.iter().enumerate().take(14) {
                let selected = i == self.selected;
                let style = TextStyle::new(20.0).color(if selected {
                    hex(0xf0_8a_3c, 1.0)
                } else {
                    hex(0xe8_e6_e3, 1.0)
                });
                let marker = if selected { ">" } else { " " };
                ui.text(panel, format!("{marker} {name}  (ID {id})"), style);
            }
            for reply in recent
                .iter()
                .filter(|n| n.kind == NoticeKind::Admin)
                .rev()
                .take(3)
            {
                ui.text(
                    panel,
                    format!("→ {}", reply.message),
                    TextStyle::new(18.0).color(hex(0x5f_bf_7f, 1.0)),
                );
            }
        }
        Ok(())
    }

    /// Sprites à dessiner par-dessus la scène (vide s'il n'y a rien à montrer).
    ///
    /// # Errors
    /// Police introuvable, texte impossible à rastériser.
    pub fn sprites(
        &mut self,
        net: &NetClient,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        if self.open {
            self.refresh_players(net);
        }
        let now = Instant::now();
        let visible = net
            .notices()
            .iter()
            .any(|n| now - n.received < NOTICE_DURATION);
        if !self.open && !visible {
            self.shown = None;
            return Ok(Vec::new());
        }
        let key = format!(
            "{}|{}|{:?}|{}",
            self.open,
            self.selected,
            self.players,
            net.notices()
                .iter()
                .filter(|n| now - n.received < NOTICE_DURATION)
                .count()
        );
        if self.shown.as_ref() != Some(&key) {
            self.rebuild(net)?;
            self.shown = Some(key);
        }
        let Some(ui) = self.ui.as_mut() else {
            return Ok(Vec::new());
        };
        let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let height = se_ui::DEFAULT_VIRTUAL_HEIGHT;
        ui.layout(height * aspect, height)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}
