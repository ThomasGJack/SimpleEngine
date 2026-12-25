//! Noms des pièces de mécanique écrits sur l'image (phase 183), dans la langue du joueur.
//!
//! Chaque nom est un petit panneau tourné vers la caméra, posé devant sa pièce, toujours à la même
//! taille à l'écran. Son image n'est faite qu'une fois.

use std::collections::HashMap;
use std::path::Path;

use glam::{Mat4, Vec2, Vec3};
use se_ecs::world::World;
use se_render::{Camera2d, Camera3d, Panel3d, PanelId};
use se_ui::taffy::style_helpers::length;
use se_ui::{PanelStyle, TextStyle, Ui, UiRenderer, hex};

use crate::damage_view::PartLabel;
use crate::world_panels::PanelTarget;

/// Taille du texte (unités virtuelles) et marges autour.
const SIZE: f32 = 18.0;
const EDGE: Vec2 = Vec2::new(9.0, 4.0);
/// Hauteur d'un nom, en part de celle de l'image.
const HEIGHT: f32 = 0.028;
/// Un nom se pose à cette part du chemin entre l'œil et sa pièce : rien ne passe devant.
const AHEAD: f32 = 0.3;
/// Pixels de l'image par unité virtuelle.
const SHARPNESS: f32 = 2.0;

struct Image {
    id: PanelId,
    size: Vec2,
}

/// Images des noms déjà écrits.
#[derive(Default)]
pub(crate) struct LabelImages {
    ui: Option<(Ui, UiRenderer)>,
    known: HashMap<(&'static str, Option<u8>), Image>,
    language: String,
    /// Images d'une autre langue, à réécrire.
    free: Vec<PanelId>,
    texts: Option<se_i18n::Translator>,
}

/// Langue du jeu, sinon celle de la machine.
fn language(world: &World) -> String {
    if let Some(i18n) = world.get_resource::<se_script::ScriptI18n>() {
        return i18n.0.language().to_owned();
    }
    let codes: Vec<String> = se_i18n::SUPPORTED_LANGUAGES
        .iter()
        .map(|l| l.code.to_owned())
        .collect();
    se_i18n::detect_language(&codes, "fr")
}

impl LabelImages {
    /// Ajoute aux panneaux `out` de chaque vue les noms `labels`, sans qu'ils se recouvrent.
    pub(crate) fn add(
        &mut self,
        labels: &[PartLabel],
        world: &World,
        assets: &Path,
        target: &mut dyn PanelTarget,
        (cameras, out): (&[Camera3d], &mut [Vec<Panel3d>]),
    ) {
        if labels.is_empty() {
            return;
        }
        let now = language(world);
        if self.texts.is_none() || now != self.language {
            self.free.extend(self.known.drain().map(|(_, i)| i.id));
            self.texts = se_i18n::engine_translator(&now).ok();
            self.language = now;
        }
        for label in labels {
            let key = (label.key, label.number);
            if !self.known.contains_key(&key)
                && let Some(image) = self.write(label, assets, target)
            {
                self.known.insert(key, image);
            }
        }
        for (camera, out) in cameras.iter().zip(out) {
            self.place(labels, camera, out);
        }
    }

    fn write(
        &mut self,
        label: &PartLabel,
        assets: &Path,
        target: &mut dyn PanelTarget,
    ) -> Option<Image> {
        let texts = self.texts.as_ref()?;
        let mut text = texts.t(&format!("engine.mechanics.{}", label.key));
        if let Some(n) = label.number {
            text = format!("{text} {n}");
        }
        if self.ui.is_none() {
            let font = crate::hud::project_font(assets).ok()?;
            self.ui = Some((Ui::new(font), UiRenderer::new(assets)));
        }
        let (ui, renderer) = self.ui.as_mut()?;
        ui.clear();
        let (w, h) = ui.font().measure(&text, SIZE * ui.text_scale());
        let size = Vec2::new(w, h) + EDGE * 2.0;
        let mut style = PanelStyle::column(0.0)
            .with_background(hex(0x10_12_16, 0.86), 0.0)
            .rounded(5.0);
        style.layout.padding = se_ui::taffy::Rect {
            left: length(EDGE.x),
            right: length(EDGE.x),
            top: length(EDGE.y),
            bottom: length(EDGE.y),
        };
        let root = ui.root();
        let panel = ui.panel(root, style);
        ui.text(
            panel,
            text,
            TextStyle::new(SIZE).color(hex(0xF4_F5_F7, 1.0)),
        );
        ui.layout(size.x, size.y).ok()?;
        let px = (size * SHARPNESS).round().max(Vec2::ONE);
        let px = (px.x as u32, px.y as u32);
        let camera = Camera2d::new(Vec2::ZERO, size.y);
        let sprites = renderer.sprites(target, ui, &camera, px).ok()?;
        let id = target
            .update_panel(self.free.pop(), px, (&camera, &sprites))
            .ok()?;
        Some(Image { id, size })
    }

    fn place(&self, labels: &[PartLabel], camera: &Camera3d, out: &mut Vec<Panel3d>) {
        let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(camera.up).normalize_or(Vec3::X);
        let up = right.cross(forward);
        // Hauteur d'image à un mètre.
        let tall = 2.0 * (camera.fov_y * 0.5).tan();
        // Place en part de la hauteur de l'image, du haut vers le bas.
        let mut list: Vec<(Vec2, f32, &Image)> = labels
            .iter()
            .filter_map(|l| {
                let to = l.at - camera.position;
                let depth = to.dot(forward);
                let at = Vec2::new(to.dot(right), to.dot(up)) / (depth * tall);
                let image = self.known.get(&(l.key, l.number))?;
                (depth > 0.1 && at.y.abs() < 0.5 && at.x.abs() < 1.2).then_some((at, depth, image))
            })
            .collect();
        list.sort_by(|a, b| b.0.y.total_cmp(&a.0.y));
        let mut taken: Vec<(Vec2, Vec2)> = Vec::new();
        for (mut at, depth, image) in list {
            let size = image.size / image.size.y * HEIGHT;
            for _ in 0..40 {
                let hit = taken.iter().find(|(c, s)| {
                    let apart = (*c - at).abs() - (*s + size) * 0.5;
                    apart.x < 0.004 && apart.y < 0.002
                });
                let Some((c, s)) = hit else { break };
                at.y = c.y - (s.y + size.y) * 0.5 - 0.0025;
            }
            taken.push((at, size));
            let depth = (depth * AHEAD).max(camera.near * 1.5);
            let scale = size * depth * tall;
            let center =
                camera.position + forward * depth + (right * at.x + up * at.y) * depth * tall;
            out.push(Panel3d {
                id: image.id,
                transform: Mat4::from_cols(
                    (right * scale.x).extend(0.0),
                    (up * scale.y).extend(0.0),
                    (-forward).extend(0.0),
                    center.extend(1.0),
                ),
                opacity: 1.0,
                feed: None,
            });
        }
    }
}
