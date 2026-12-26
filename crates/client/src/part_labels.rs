//! Noms des pièces de mécanique écrits sur l'image (phase 183), dans la langue du joueur.
//!
//! Chaque nom est un petit panneau tourné vers la caméra, posé devant sa pièce, toujours à la même
//! taille à l'écran. Son image n'est faite qu'une fois.

use std::collections::HashMap;
use std::path::Path;

use glam::{Mat4, Vec2, Vec3};
use se_ecs::world::World;
use se_render::{Camera2d, Camera3d, Panel3d, PanelId, Sprite};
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
/// Épaisseur du trait qui relie un nom à sa pièce, et écart entre les pièces et les noms.
const LINE: f32 = 0.0022;
const GAP: f32 = 0.05;
/// Une pièce plus loin du milieu que cette part de la hauteur est hors de l'image.
const WIDEST: f32 = 0.86;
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
    /// Images unies des traits et des points : un panneau ne sert qu'une fois par image.
    ink: Vec<PanelId>,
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
        if self.ink.len() < labels.len() * 2 {
            let camera = Camera2d::new(Vec2::ZERO, 1.0);
            let dark = se_render::ImageData::from_rgba(1, 1, vec![0x10, 0x12, 0x16, 0xff]);
            let dark = dark.ok().and_then(|i| target.load_texture(&i).ok());
            let dark = dark.map(|t| Sprite::new(t, Vec2::ZERO, Vec2::splat(4.0)));
            while self.ink.len() < labels.len() * 2 {
                let Ok(id) = target.update_panel(None, (4, 4), (&camera, dark.as_slice())) else {
                    break;
                };
                self.ink.push(id);
            }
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
            .with_background(hex(0x0010_1216, 0.86), 0.0)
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

    /// Noms rangés en deux colonnes, à gauche et à droite des pièces, chacun relié à la sienne.
    fn place(&self, labels: &[PartLabel], camera: &Camera3d, out: &mut Vec<Panel3d>) {
        let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(camera.up).normalize_or(Vec3::X);
        let up = right.cross(forward);
        // Hauteur d'image à un mètre ; les places sont en part de cette hauteur.
        let tall = 2.0 * (camera.fov_y * 0.5).tan();
        let mut list: Vec<Placed> = labels
            .iter()
            .filter_map(|l| {
                let to = l.at - camera.position;
                let depth = to.dot(forward);
                let at = Vec2::new(to.dot(right), to.dot(up)) / (depth * tall);
                let image = self.known.get(&(l.key, l.number))?;
                (depth > 0.1 && at.y.abs() < 0.5 && at.x.abs() < WIDEST).then_some(Placed {
                    part: at,
                    at,
                    depth,
                    reach: l.reach / (depth * tall),
                    size: image.size / image.size.y * HEIGHT,
                    id: Some(image.id),
                })
            })
            .collect();
        spread(&mut list);
        let nearest = list.iter().map(|p| p.depth).fold(f32::MAX, f32::min);
        let depth = (nearest * AHEAD).max(camera.near * 1.5);
        let mut push = |id, middle: Vec2, along: Vec2, size: Vec2, depth: f32| {
            let across = right * along.x + up * along.y;
            let over = up * along.x - right * along.y;
            let unit = depth * tall;
            let center =
                camera.position + forward * depth + (right * middle.x + up * middle.y) * unit;
            out.push(Panel3d {
                id,
                transform: Mat4::from_cols(
                    (across * size.x * unit).extend(0.0),
                    (over * size.y * unit).extend(0.0),
                    (-forward).extend(0.0),
                    center.extend(1.0),
                ),
                opacity: 1.0,
                feed: None,
            });
        };
        for (i, p) in list.iter().enumerate() {
            if let Some([line_ink, dot_ink]) = self.ink.get(i * 2..i * 2 + 2) {
                let edge = Vec2::new(
                    p.at.x - (p.at.x - p.part.x).signum() * p.size.x * 0.5,
                    p.at.y,
                );
                let line = p.part - edge;
                let along = line.normalize_or(Vec2::X);
                let thin = Vec2::new(line.length(), LINE);
                push(*line_ink, (edge + p.part) * 0.5, along, thin, depth * 1.02);
                push(
                    *dot_ink,
                    p.part,
                    Vec2::X,
                    Vec2::splat(LINE * 3.0),
                    depth * 1.01,
                );
            }
            if let Some(id) = p.id {
                push(id, p.at, Vec2::X, p.size, depth);
            }
        }
    }
}

/// Un nom et sa pièce sur l'image.
struct Placed {
    part: Vec2,
    at: Vec2,
    depth: f32,
    /// Demi-largeur de la pièce.
    reach: f32,
    size: Vec2,
    id: Option<PanelId>,
}

/// Écarte les noms de part et d'autre des pièces, sans que deux se touchent ni que deux traits se
/// croisent dans une colonne.
fn spread(list: &mut [Placed]) {
    let Some(low) = list.iter().map(|p| p.part.x - p.reach).reduce(f32::min) else {
        return;
    };
    let high = (list.iter())
        .map(|p| p.part.x + p.reach)
        .fold(low, f32::max);
    list.sort_by(|a, b| a.part.x.total_cmp(&b.part.x));
    let (left, right) = list.split_at_mut(list.len().div_ceil(2));
    for (side, column) in [(-1.0, left), (1.0, right)] {
        column.sort_by(|a, b| b.part.y.total_cmp(&a.part.y));
        let step = HEIGHT * 1.12;
        // Chaque nom à la hauteur de sa pièce, poussé vers le bas par celui du dessus, puis la
        // colonne remontée si elle dépasse l'image.
        let mut top = 0.47_f32;
        for p in column.iter_mut() {
            p.at.y = p.part.y.min(top);
            top = p.at.y - step;
        }
        let mut floor = -0.47_f32;
        for p in column.iter_mut().rev() {
            p.at.y = p.at.y.max(floor);
            floor = p.at.y + step;
        }
        for p in column.iter_mut() {
            let edge = if side < 0.0 { low } else { high };
            let widest = 0.86 - p.size.x * 0.5;
            p.at.x = (edge + side * (GAP + p.size.x * 0.5)).clamp(-widest, widest);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn forty_names_never_overlap_and_stay_on_screen() {
        let mut list: Vec<Placed> = (0..40)
            .map(|i| {
                let part = Vec2::new((i as f32 * 0.37).sin() * 0.3, (i as f32 * 0.91).cos() * 0.2);
                let size = Vec2::new(0.1 + (i % 5) as f32 * 0.03, HEIGHT);
                Placed {
                    part,
                    at: part,
                    depth: 3.0,
                    reach: 0.02,
                    size,
                    id: None,
                }
            })
            .collect();
        spread(&mut list);
        for (i, a) in list.iter().enumerate() {
            assert!(a.at.y.abs() <= 0.49 && a.at.x.abs() + a.size.x * 0.5 <= 0.861);
            for b in &list[..i] {
                let apart = (a.at - b.at).abs() - (a.size + b.size) * 0.5;
                assert!(apart.x > 0.0 || apart.y > 0.0, "{} sur {}", a.at, b.at);
            }
        }
    }
}
