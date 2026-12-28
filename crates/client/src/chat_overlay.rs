//! Phase 36 : chat et voix côté client.
//!
//! - Messages reçus (`se_chat::ChatMessage` en JSON) → journal des dernières lignes en bas à
//!   gauche + bulles au-dessus des entités qui parlent (proximité, `/me`, `/do`), dessinés
//!   avec l'UI en jeu `se_ui` par-dessus la scène.
//! - Trames de voix reçues → `se_voice::VoiceMixer` (gain du serveur, effet radio /
//!   téléphone) → blocs PCM 16 kHz joués sur le bus `voice` de `se_audio`.
//! - Saisie : `Entrée` ouvre la ligne de chat, `Entrée` l'envoie, `Échap` l'annule.

use std::collections::VecDeque;
use std::path::PathBuf;

use anyhow::Result;
use glam::Vec2;
use se_chat::{Bubble, BubbleBoard, ChatMessage};
use se_net::NetClient;
use se_render::{Camera2d, Sprite};
use se_ui::taffy::style_helpers::{auto, length};
use se_ui::{
    AccessibilitySettings, LineEditor, PanelStyle, TextEdit, TextStyle, TextureLoader, Ui,
    UiRenderer, hex,
};
use se_voice::{HeardVoice, SAMPLE_RATE, VoiceMixer};

/// Secondes pendant lesquelles une ligne reste affichée (toutes reviennent pendant la saisie).
const LINE_SECONDS: f64 = 15.0;
/// Lignes de chat gardées à l'écran.
pub const CHAT_LOG_LINES: usize = 8;
/// Longueur maximale d'une bulle affichée (caractères).
pub const BUBBLE_MAX_CHARS: usize = 48;

/// Largeur du champ de saisie (unités virtuelles).
const INPUT_WIDTH: f32 = 460.0;

/// Chat + voix du client.
pub struct ChatOverlay {
    asset_root: PathBuf,
    ui: Option<Ui>,
    access: AccessibilitySettings,
    renderer: UiRenderer,
    bubbles: BubbleBoard,
    log: VecDeque<String>,
    /// Arrivée de chaque ligne de `log`.
    heard_at: VecDeque<f64>,
    mixer: VoiceMixer,
    typing: Option<LineEditor>,
    clock: f64,
    owed_samples: f64,
    received: u64,
}

impl ChatOverlay {
    /// Overlay pour les assets de `asset_root` (police `fonts/Manrope.ttf`).
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        let asset_root = asset_root.into();
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            ui: None,
            access: AccessibilitySettings::default(),
            bubbles: BubbleBoard::new(),
            log: VecDeque::new(),
            heard_at: VecDeque::new(),
            mixer: VoiceMixer::new(),
            typing: None,
            clock: 0.0,
            owed_samples: 0.0,
            received: 0,
        }
    }

    /// Réglages d'accessibilité du joueur (taille des textes, contraste).
    pub fn set_accessibility(&mut self, settings: &AccessibilitySettings) {
        if self.access != *settings {
            self.access = settings.clone();
            self.ui = None;
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Lit le chat et la voix reçus par `net` ; `dt` = secondes écoulées.
    pub fn receive(&mut self, net: &mut NetClient, dt: f64) {
        self.clock += dt;
        for value in net.drain_chat() {
            if let Some(message) = ChatMessage::from_json(&value) {
                self.push_message(&message);
            }
        }
        for frame in net.drain_voice() {
            // Trame abîmée : ignorée (canal non fiable, la suivante arrive dans 20 ms).
            let _ = self.mixer.push_bytes(&frame);
        }
    }

    /// Ajoute un message (journal + bulle).
    pub fn push_message(&mut self, message: &ChatMessage) {
        self.received += 1;
        self.bubbles.push(message, self.clock);
        println!("[chat] {}", message.display());
        self.log.push_back(message.display());
        self.heard_at.push_back(self.clock);
        while self.log.len() > CHAT_LOG_LINES {
            self.log.pop_front();
            self.heard_at.pop_front();
        }
    }

    /// Lignes affichées maintenant : les récentes, ou toutes pendant la saisie.
    fn shown_lines(&self) -> impl Iterator<Item = &String> {
        self.log
            .iter()
            .zip(&self.heard_at)
            .filter(|(_, at)| self.typing.is_some() || self.clock - **at < LINE_SECONDS)
            .map(|(line, _)| line)
    }

    /// Dernières lignes reçues (plus ancienne d'abord).
    #[must_use]
    pub fn log(&self) -> &VecDeque<String> {
        &self.log
    }

    /// Messages reçus depuis le début.
    #[must_use]
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Bulles visibles maintenant.
    pub fn bubbles(&mut self) -> Vec<Bubble> {
        self.bubbles.active(self.clock)
    }

    /// Voix entendues en ce moment (gain, mode, niveau).
    #[must_use]
    pub fn heard(&self) -> Vec<HeardVoice> {
        self.mixer.heard()
    }

    /// Échantillons mixés (16 kHz mono) correspondant à `dt` secondes de lecture.
    pub fn voice_samples(&mut self, dt: f64) -> Vec<f32> {
        self.owed_samples += dt * f64::from(SAMPLE_RATE);
        let count = self.owed_samples.floor() as usize;
        self.owed_samples -= count as f64;
        let silent = self.mixer.buffered() == 0;
        // Mixé même en silence : une voix partie finit par être oubliée.
        let mixed = self.mixer.mix(count);
        if silent { Vec::new() } else { mixed }
    }

    /// `true` pendant la saisie d'une ligne (les touches ne déplacent plus le joueur).
    #[must_use]
    pub fn typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Ouvre la ligne de saisie.
    pub fn start_typing(&mut self) {
        self.typing.get_or_insert_with(LineEditor::default);
    }

    /// Annule la saisie.
    pub fn cancel_typing(&mut self) {
        self.typing = None;
    }

    /// Ajoute du texte tapé (les caractères de contrôle sont ignorés).
    pub fn type_text(&mut self, text: &str) {
        if let Some(line) = &mut self.typing {
            line.apply(&TextEdit::Insert(text.to_owned()));
        }
    }

    /// Applique une modification venue du clavier ou de l'IME (japonais, chinois…).
    pub fn edit(&mut self, edit: &TextEdit) {
        if let Some(line) = &mut self.typing {
            line.apply(edit);
        }
    }

    /// Vrai pendant que l'IME compose un mot.
    #[must_use]
    pub fn composing(&self) -> bool {
        self.typing.as_ref().is_some_and(LineEditor::composing)
    }

    /// Ligne en cours de saisie, pour l'IME et le clavier d'un téléphone.
    #[must_use]
    pub fn typed_line(&self) -> Option<crate::text_entry::TypedLine> {
        Some(crate::text_entry::TypedLine {
            editor: self.typing.clone()?,
            caret: self.ui.as_ref()?.caret_rect()?,
            sentence: true,
        })
    }

    /// Ferme la saisie et rend la ligne à envoyer (`None` si vide).
    pub fn submit(&mut self) -> Option<String> {
        let line = self.typing.take()?;
        let line = line.text().trim().to_owned();
        (!line.is_empty()).then_some(line)
    }

    fn rebuild(
        &mut self,
        camera: &Camera2d,
        virtual_size: Vec2,
        position_of: &dyn Fn(u32) -> Option<Vec2>,
    ) -> Result<()> {
        if self.ui.is_none() {
            let font = crate::hud::project_font(&self.asset_root)?;
            let mut ui = Ui::new(font);
            self.access.apply_to_ui(&mut ui);
            self.ui = Some(ui);
        }
        let bubbles = self.bubbles.active(self.clock);
        let lines: Vec<String> = self.shown_lines().cloned().collect();
        let Some(ui) = self.ui.as_mut() else {
            return Ok(());
        };
        ui.clear();
        let root = ui.root();
        // Bulles : panneau en position absolue au-dessus de l'entité (≈ 1 m au-dessus).
        let scale = virtual_size.y / camera.view_height.max(0.001);
        for bubble in &bubbles {
            let Some(world) = position_of(bubble.entity) else {
                continue;
            };
            let offset = (world + Vec2::new(0.0, 1.0) - camera.position) * scale;
            let screen = Vec2::new(
                virtual_size.x * 0.5 + offset.x,
                virtual_size.y * 0.5 - offset.y,
            );
            let text: String = bubble.text.chars().take(BUBBLE_MAX_CHARS).collect();
            let width = ui.font().measure(&text, 20.0).0 + 16.0;
            let mut style =
                PanelStyle::column(0.0).with_background(hex(0xf8_f4_ea, 0.9 * bubble.alpha), 8.0);
            style.layout.position = se_ui::taffy::Position::Absolute;
            style.layout.inset = se_ui::taffy::Rect {
                left: length(screen.x - width * 0.5),
                top: length(screen.y - 44.0),
                right: auto(),
                bottom: auto(),
            };
            let panel = ui.panel(root, style);
            ui.text(
                panel,
                text,
                TextStyle::new(20.0).color(hex(0x1a_1a_1e, bubble.alpha)),
            );
        }
        // Journal en bas à gauche.
        if !lines.is_empty() || self.typing.is_some() {
            let mut style = PanelStyle::column(4.0).with_background(hex(0x14_14_18, 0.94), 12.0);
            style.layout.align_items = se_ui::taffy::AlignItems::FLEX_START;
            style.layout.position = se_ui::taffy::Position::Absolute;
            style.layout.inset = se_ui::taffy::Rect {
                left: length(16.0),
                top: auto(),
                right: auto(),
                bottom: length(16.0),
            };
            let panel = ui.panel(root, style);
            for line in lines {
                ui.text(panel, line, TextStyle::new(18.0));
            }
            if let Some(line) = &self.typing {
                let input = ui.input(panel, line.clone(), "", 18.0);
                let mut layout = ui.layout_of(input);
                layout.size.width = length(INPUT_WIDTH);
                ui.set_layout(input, layout);
                ui.set_focus(Some(input));
            }
        }
        Ok(())
    }

    /// Sprites du chat (journal, saisie, bulles) à dessiner par-dessus la scène.
    /// `position_of` donne la position affichée d'une entité.
    ///
    /// # Errors
    /// Police introuvable, texte impossible à rastériser.
    pub fn sprites(
        &mut self,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
        position_of: &dyn Fn(u32) -> Option<Vec2>,
    ) -> Result<Vec<Sprite>> {
        let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let height = se_ui::DEFAULT_VIRTUAL_HEIGHT;
        let size = Vec2::new(height * aspect, height);
        self.rebuild(camera, size, position_of)?;
        let Some(ui) = self.ui.as_mut() else {
            return Ok(Vec::new());
        };
        ui.layout(size.x, size.y)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_lines_leave_the_screen() {
        let mut overlay = ChatOverlay::new("assets");
        let message = ChatMessage::from_json(&serde_json::json!({
            "id": 1, "tick": 1, "channel": "global", "kind": "say",
            "from": 3, "from_name": "Ana", "text": "bonjour",
        }))
        .unwrap();
        overlay.push_message(&message);
        assert_eq!(overlay.shown_lines().count(), 1);
        overlay.clock += LINE_SECONDS + 1.0;
        assert_eq!(overlay.shown_lines().count(), 0);
        overlay.start_typing();
        assert_eq!(
            overlay.shown_lines().count(),
            1,
            "revient pendant la saisie"
        );
    }

    #[test]
    fn typing_and_log() {
        let mut overlay = ChatOverlay::new("assets");
        assert!(overlay.submit().is_none());
        overlay.start_typing();
        overlay.type_text("/me salue\r");
        overlay.edit(&TextEdit::Key(se_ui::EditKey::Backspace));
        overlay.type_text("e");
        assert_eq!(overlay.submit().as_deref(), Some("/me salue"));
        assert!(!overlay.typing());
        for i in 0..12 {
            let message = ChatMessage::from_json(&serde_json::json!({
                "id": i, "tick": 1, "channel": "global", "kind": "say",
                "from": 3, "from_name": "Ana", "text": format!("ligne {i}"),
            }));
            if let Some(m) = message {
                overlay.push_message(&m);
            }
        }
        assert_eq!(overlay.log().len(), CHAT_LOG_LINES);
        assert!(overlay.voice_samples(0.02).is_empty());
    }
}
