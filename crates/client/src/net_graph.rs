//! Graphique réseau à l'écran (phase 140), ouvert et fermé avec **F8** ou `--net-graph`.
//!
//! Une barre par dixième de seconde, sur 12 s : sa hauteur est le retard d'affichage des
//! autres joueurs, elle devient rouge quand un instantané du serveur manque et jaune quand un
//! mouvement est prolongé en attendant des nouvelles. Au-dessous, les mesures en chiffres.

use std::path::PathBuf;

use anyhow::Result;
use se_net::{ConnectionMonitor, NetQuality, NetSample};
use se_render::{Camera2d, Sprite};
use se_ui::taffy::style_helpers::{auto, length};
use se_ui::{PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex, taffy};

/// Largeur d'une barre (unités virtuelles).
const BAR_WIDTH: f32 = 3.0;
/// Hauteur du graphique.
const HEIGHT: f32 = 72.0;
/// Retard qui remplit toute la hauteur (ms).
const FULL_DELAY_MS: f32 = 250.0;
/// Mesures entre deux mises à jour des chiffres (0,5 s) : lisibles, au lieu de clignoter.
const TEXT_EVERY: u32 = 5;

/// Graphique réseau.
pub struct NetGraph {
    asset_root: PathBuf,
    ui: Option<Ui>,
    renderer: UiRenderer,
    /// Affiché.
    pub open: bool,
    last: Option<NetSample>,
    age: u32,
    lines: Vec<String>,
}

fn decimal(value: f32) -> String {
    format!("{value:.1}").replace('.', ",")
}

/// Mesures en clair.
fn describe(monitor: &ConnectionMonitor) -> Vec<String> {
    let Some(h) = monitor.health() else {
        return vec!["Connexion : mesure en cours".to_owned()];
    };
    vec![
        format!("Connexion {}", h.quality.label()),
        format!(
            "Aller-retour {:.0} ms, variation ± {:.0} ms",
            h.rtt_ms, h.jitter_ms
        ),
        format!(
            "Pertes {} %, en retard {} %",
            decimal(h.loss_percent),
            decimal(h.late_percent)
        ),
        format!("Retard d'affichage {:.0} ms", h.delay_ms),
        format!(
            "Reçu {} Ko/s, envoyé {} Ko/s",
            decimal(h.received_kb),
            decimal(h.sent_kb)
        ),
    ]
}

impl NetGraph {
    /// Graphique pour les assets de `asset_root` (police `fonts/Manrope.ttf`).
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>, open: bool) -> Self {
        let asset_root = asset_root.into();
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            ui: None,
            open,
            last: None,
            age: 0,
            lines: Vec::new(),
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Ouvre ou ferme le graphique.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.last = None;
    }

    fn rebuild(&mut self, monitor: &ConnectionMonitor) -> Result<()> {
        if self.ui.is_none() {
            self.ui = Some(Ui::new(crate::hud::project_font(&self.asset_root)?));
        }
        let Some(ui) = self.ui.as_mut() else {
            return Ok(());
        };
        ui.clear();
        let mut frame = PanelStyle::column(4.0).with_background(hex(0x14_14_18, 0.82), 12.0);
        frame.layout.position = taffy::Position::Absolute;
        frame.layout.align_items = taffy::AlignItems::START;
        frame.layout.inset = taffy::Rect {
            left: auto(),
            right: length(16.0),
            top: length(16.0),
            bottom: auto(),
        };
        let root = ui.root();
        let panel = ui.panel(root, frame);
        let mut graph = PanelStyle::row(0.0).with_fill(hex(0xff_ff_ff, 0.06));
        graph.layout.align_items = taffy::AlignItems::END;
        graph.layout.justify_content = taffy::JustifyContent::END;
        graph.layout.size = taffy::Size {
            width: length(BAR_WIDTH * se_net::monitor::HISTORY as f32),
            height: length(HEIGHT),
        };
        let graph = ui.panel(panel, graph);
        for sample in monitor.samples() {
            let color = if sample.missing > 0 {
                hex(0xe5_48_4d, 1.0)
            } else if sample.extended > 0 {
                hex(0xf5_c5_42, 1.0)
            } else {
                hex(0x5f_bf_7f, 1.0)
            };
            let height = (sample.delay_ms / FULL_DELAY_MS).clamp(0.02, 1.0) * HEIGHT;
            let bar = PanelStyle::plain(taffy::Style {
                size: taffy::Size {
                    width: length(BAR_WIDTH),
                    height: length(height),
                },
                flex_shrink: 0.0,
                ..taffy::Style::default()
            });
            ui.panel(graph, bar.with_fill(color));
        }
        let quality = match monitor.health().map(|h| h.quality) {
            Some(NetQuality::Poor) => hex(0xff_7b_7f, 1.0),
            Some(NetQuality::Fair) => hex(0xf5_c5_42, 1.0),
            _ => hex(0x7f_d8_9b, 1.0),
        };
        for (i, line) in self.lines.iter().enumerate() {
            let style = if i == 0 {
                TextStyle::new(20.0).color(quality)
            } else {
                TextStyle::new(16.0).color(hex(0xe8_e6_e3, 1.0))
            };
            ui.text(panel, line.clone(), style);
        }
        Ok(())
    }

    /// Sprites à dessiner par-dessus la scène (vide si le graphique est fermé).
    ///
    /// # Errors
    /// Police introuvable, texte impossible à rastériser.
    pub fn sprites(
        &mut self,
        monitor: &ConnectionMonitor,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        if !self.open {
            return Ok(Vec::new());
        }
        let last = monitor.samples().back().copied();
        if self.ui.is_none() || last != self.last {
            if self.lines.is_empty() || self.last.is_none() || self.age >= TEXT_EVERY {
                self.lines = describe(monitor);
                self.age = 0;
            }
            self.age += 1;
            self.last = last;
            self.rebuild(monitor)?;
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
