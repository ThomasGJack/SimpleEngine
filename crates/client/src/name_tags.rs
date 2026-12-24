//! Noms au-dessus des autres joueurs, à pied et en voiture, dans une partie en ligne.
//!
//! En 2D, le nom est posé juste au-dessus de l'image du joueur, toujours à la même taille.
//! En 3D, il rapetisse puis s'efface avec la distance, et disparaît derrière un mur. Le jeu les
//! retire avec `names = false` dans `[multiplayer]` ; le joueur, avec l'option `options.game.names`.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use bevy_ecs::world::World;
use glam::{DVec3, Vec2, Vec3};
use se_net::NetClient;
use se_net::roster::Roster;
use se_physics::{Physics3d, QueryFilter3d, RayQuery3d};
use se_render::{Camera2d, Sprite};
use se_ui::taffy::style_helpers::{auto, length};
use se_ui::{AccessibilitySettings, PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex};

use crate::pick::{CameraView, camera_view};

/// Hauteur du nom au-dessus des pieds (m) : au-dessus de la tête debout, au-dessus du toit pour un
/// joueur assis dans une voiture.
const ABOVE_FEET: f64 = 2.15;
/// Distance où le nom commence à s'effacer, puis où il a disparu (m).
const FADE: (f32, f32) = (45.0, 80.0);
/// Taille du texte de près et de loin (unités virtuelles).
const SIZE: (f32, f32) = (20.0, 13.0);
/// Taille du texte en 2D, et ce qu'il laisse libre au-dessus de l'image (unités virtuelles).
const FLAT: (f32, f32) = (16.0, 4.0);
/// Hauteur d'un joueur 2D sans image (unités du monde).
const NO_SPRITE: f32 = 1.0;
/// Noms affichés au plus : les plus proches.
const MAX_TAGS: usize = 24;
/// Caractères affichés d'un nom.
const MAX_CHARS: usize = 24;

/// Un nom à l'écran.
#[derive(Debug, Clone, PartialEq)]
pub struct NameTag {
    /// Entité du joueur.
    pub id: u32,
    /// Texte.
    pub name: String,
    /// Bas du nom, en part de l'écran (origine en haut à gauche).
    pub at: Vec2,
    /// Taille du texte (unités virtuelles).
    pub size: f32,
    /// Opacité.
    pub alpha: f32,
}

/// Place de `point` (monde) à l'écran, en part de l'image, et sa distance ; `None` derrière la
/// caméra.
fn project(view: &CameraView, aspect: f32, point: DVec3) -> Option<(Vec2, f32)> {
    let camera = &view.camera;
    let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
    let right = forward.cross(camera.up).normalize_or(Vec3::X);
    let up = right.cross(forward);
    let to = (point - view.eye).as_vec3() - camera.position;
    let depth = to.dot(forward);
    if depth <= camera.near.max(0.05) {
        return None;
    }
    let half = depth * (camera.fov_y * 0.5).tan();
    let x = to.dot(right) / (half * aspect);
    let y = to.dot(up) / half;
    Some((Vec2::new(x * 0.5 + 0.5, 0.5 - y * 0.5), to.length()))
}

/// Noms à montrer : `players` donne l'entité, le nom et les pieds de chacun ; `hidden` dit si le
/// décor cache un point.
#[must_use]
pub fn place(
    view: &CameraView,
    aspect: f32,
    players: impl IntoIterator<Item = (u32, String, DVec3)>,
    hidden: &dyn Fn(DVec3) -> bool,
) -> Vec<NameTag> {
    let mut near: Vec<(f32, Vec2, DVec3, u32, String)> = players
        .into_iter()
        .filter_map(|(id, name, feet)| {
            let top = feet + DVec3::Y * ABOVE_FEET;
            let (at, distance) = project(view, aspect, top)?;
            let on_screen = (-0.05..1.05).contains(&at.x) && (0.0..1.1).contains(&at.y);
            (on_screen && distance < FADE.1).then_some((distance, at, top, id, name))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(MAX_TAGS);
    let mut tags: Vec<NameTag> = near
        .into_iter()
        .filter(|(_, _, top, ..)| !hidden(*top))
        .map(|(distance, at, _, id, name)| {
            let far = (distance / FADE.0).clamp(0.0, 1.0);
            NameTag {
                id,
                name: name.chars().take(MAX_CHARS).collect(),
                at,
                size: SIZE.0 + (SIZE.1 - SIZE.0) * far,
                alpha: ((FADE.1 - distance) / (FADE.1 - FADE.0)).clamp(0.0, 1.0),
            }
        })
        .collect();
    // Le plus proche est dessiné en dernier, par-dessus les autres.
    tags.reverse();
    tags
}

/// Noms à montrer dans une scène 2D : `players` donne l'entité, le nom, le centre et la hauteur de
/// chacun. Les plus proches du centre de l'écran d'abord s'il y en a trop.
#[must_use]
pub fn place_2d(
    camera: &Camera2d,
    aspect: f32,
    players: impl IntoIterator<Item = (u32, String, Vec2, f32)>,
) -> Vec<NameTag> {
    let visible = Vec2::new(camera.view_height * aspect, camera.view_height).max(Vec2::splat(1e-3));
    let mut near: Vec<(f32, NameTag)> = players
        .into_iter()
        .filter_map(|(id, name, center, height)| {
            let from = (center + Vec2::Y * height * 0.5 - camera.position) / visible;
            let gap = FLAT.1 / se_ui::DEFAULT_VIRTUAL_HEIGHT;
            let at = Vec2::new(0.5 + from.x, 0.5 - from.y - gap);
            let on_screen = (-0.05..1.05).contains(&at.x) && (0.0..1.1).contains(&at.y);
            on_screen.then(|| {
                let tag = NameTag {
                    id,
                    name: name.chars().take(MAX_CHARS).collect(),
                    at,
                    size: FLAT.0,
                    alpha: 1.0,
                };
                (from.length_squared(), tag)
            })
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(MAX_TAGS);
    near.into_iter().rev().map(|(_, tag)| tag).collect()
}

/// Hauteur affichée de l'entité `id` d'une scène 2D (unités du monde).
fn flat_height(world: &World, net: &NetClient, id: u32) -> f32 {
    let Some(entity) = net.mirror_entity(id) else {
        return NO_SPRITE;
    };
    let scale = world
        .get::<se_ecs::Transform>(entity)
        .map_or(1.0, |t| t.scale.y);
    world
        .get::<se_ecs::Sprite>(entity)
        .map_or(NO_SPRITE, |s| (s.size.y * scale).abs())
}

/// Le décor immobile cache-t-il `point` vu de `eye` ?
fn behind_wall(world: &World, eye: DVec3, point: DVec3) -> bool {
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return false;
    };
    let to = (point - eye).as_vec3();
    let ray = RayQuery3d {
        origin: Vec3::ZERO,
        dir: to.normalize_or(Vec3::NEG_Z),
        max_distance: (to.length() - 0.3).max(0.0),
    };
    physics
        .cast_ray(&ray, &QueryFilter3d::fixed().measured_from(eye))
        .is_some()
}

/// Noms des joueurs dessinés par-dessus la scène.
pub struct NameTags {
    assets: PathBuf,
    ui: Option<Ui>,
    access: AccessibilitySettings,
    renderer: UiRenderer,
    /// Noms de la dernière image.
    tags: Vec<NameTag>,
    /// Bas du nom de chaque joueur affiché, pour poser les bulles du chat au-dessus.
    above: HashMap<u32, Vec2>,
}

impl NameTags {
    /// Noms dessinés avec la police du projet de `assets`.
    #[must_use]
    pub fn new(assets: impl Into<PathBuf>) -> Self {
        let assets = assets.into();
        Self {
            renderer: UiRenderer::new(&assets),
            assets,
            ui: None,
            access: AccessibilitySettings::default(),
            tags: Vec::new(),
            above: HashMap::new(),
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

    /// Noms de la dernière image.
    #[must_use]
    pub fn tags(&self) -> &[NameTag] {
        &self.tags
    }

    /// Cherche les joueurs à l'écran. `shown` : faux si le jeu ou le joueur n'en veut pas ; les
    /// bulles du chat gardent leur place. `flat` : caméra d'une scène 2D.
    pub fn update(
        &mut self,
        world: &mut World,
        net: &NetClient,
        roster: &Roster,
        screen: (u32, u32),
        flat: &Camera2d,
        shown: bool,
    ) {
        self.tags.clear();
        self.above.clear();
        let size = Vec2::new(screen.0.max(1) as f32, screen.1.max(1) as f32);
        let me = net.player();
        let players = roster.players().iter().filter(|p| Some(p.id) != me);
        if !crate::view3d::has_3d(world) {
            let placed = players.filter_map(|p| {
                net.entities().get(&p.id)?;
                let center = net.display_transform(p.id)?.translation;
                Some((p.id, p.name.clone(), center, flat_height(world, net, p.id)))
            });
            let tags = place_2d(flat, size.x / size.y, placed);
            self.keep(tags, shown);
            return;
        }
        let Some(view) = camera_view(world, size * 0.5, size) else {
            return;
        };
        let placed = players.filter_map(|p| {
            // Loin de lui, le serveur n'envoie plus sa position.
            net.entities().get(&p.id)?;
            Some((p.id, p.name.clone(), net.display_pose(p.id)?.feet()))
        });
        let tags = place(&view, size.x / size.y, placed, &|point| {
            behind_wall(world, view.eye, point)
        });
        self.keep(tags, shown);
    }

    fn keep(&mut self, tags: Vec<NameTag>, shown: bool) {
        self.above = tags.iter().map(|t| (t.id, t.at)).collect();
        if shown {
            self.tags = tags;
        }
    }

    /// Point du plan de `camera` (interface) d'où part la bulle de `id` : juste au-dessus de son
    /// nom.
    #[must_use]
    pub fn bubble_at(&self, id: u32, camera: &Camera2d, aspect: f32) -> Option<Vec2> {
        let at = *self.above.get(&id)?;
        let unit = camera.view_height / se_ui::DEFAULT_VIRTUAL_HEIGHT;
        let up = if self.tags.is_empty() {
            0.0
        } else {
            26.0 * unit
        };
        // Le chat pose sa bulle un mètre au-dessus du point donné.
        Some(
            camera.position
                + Vec2::new((at.x - 0.5) * aspect, 0.5 - at.y) * camera.view_height
                + Vec2::Y * (up - 1.0),
        )
    }

    /// Sprites des noms, à dessiner sous l'interface.
    ///
    /// # Errors
    /// Police introuvable, texte impossible à rastériser.
    pub fn sprites(
        &mut self,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        if self.tags.is_empty() {
            return Ok(Vec::new());
        }
        if self.ui.is_none() {
            let mut ui = Ui::new(crate::hud::project_font(&self.assets)?);
            self.access.apply_to_ui(&mut ui);
            self.ui = Some(ui);
        }
        let Some(ui) = self.ui.as_mut() else {
            return Ok(Vec::new());
        };
        let size = crate::game_ui::ui_size(screen);
        ui.clear();
        let root = ui.root();
        for tag in &self.tags {
            // Jamais traduit ni lu comme du texte mis en forme : le joueur écrit ce qu'il veut.
            let (w, h) = ui.font().measure(&tag.name, tag.size * ui.text_scale());
            let mut style = PanelStyle::column(0.0)
                .with_background(hex(0x14_14_18, 0.94 * tag.alpha), 0.0)
                .rounded(6.0);
            style.layout.padding = se_ui::taffy::Rect {
                left: length(8.0),
                right: length(8.0),
                top: length(2.0),
                bottom: length(2.0),
            };
            style.layout.position = se_ui::taffy::Position::Absolute;
            style.layout.inset = se_ui::taffy::Rect {
                left: length(tag.at.x * size.x - w * 0.5 - 8.0),
                top: length(tag.at.y * size.y - h - 4.0),
                right: auto(),
                bottom: auto(),
            };
            let panel = ui.panel(root, style);
            ui.text(
                panel,
                tag.name.clone(),
                TextStyle::new(tag.size).color(hex(0xff_ff_ff, tag.alpha)),
            );
        }
        ui.layout(size.x, size.y)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> CameraView {
        CameraView {
            eye: DVec3::new(100_000.0, 2.0, 0.0),
            camera: se_render::Camera3d {
                position: Vec3::ZERO,
                target: Vec3::NEG_Z,
                up: Vec3::Y,
                fov_y: 60_f32.to_radians(),
                near: 0.1,
                far: 1000.0,
                off_axis: None,
            },
            dir: Vec3::NEG_Z,
        }
    }

    fn player(id: u32, x: f64, z: f64) -> (u32, String, DVec3) {
        (id, format!("J{id}"), DVec3::new(100_000.0 + x, 0.0, z))
    }

    #[test]
    fn names_shrink_fade_and_hide() {
        let view = view();
        let players = [
            player(1, 0.0, -5.0),
            player(2, 0.0, -60.0),
            player(3, 0.0, -200.0),
            player(4, 0.0, 5.0),
            player(5, 3.0, -8.0),
        ];
        let tags = place(&view, 16.0 / 9.0, players, &|p| p.x > 100_001.0);
        // Trop loin, derrière la caméra et derrière un mur : rien. Le plus proche en dernier.
        assert_eq!(tags.iter().map(|t| t.id).collect::<Vec<_>>(), [2, 1]);
        let (far, near) = (&tags[0], &tags[1]);
        assert!(near.size > far.size && near.alpha == 1.0);
        assert!(far.alpha > 0.0 && far.alpha < 1.0 && far.size >= 13.0);
        assert!((near.at.x - 0.5).abs() < 1e-3 && near.at.y < 0.5);
    }

    #[test]
    fn a_crowd_keeps_the_nearest_names() {
        let players = (0..200).map(|i| player(i, 0.0, -4.0 - f64::from(i) * 0.1));
        let tags = place(&view(), 1.6, players, &|_| false);
        assert_eq!(tags.len(), MAX_TAGS);
        assert!(tags.iter().all(|t| t.id < MAX_TAGS as u32));
    }

    /// En 2D, le nom est au-dessus de l'image, quelle que soit l'unité du jeu (mètres ou pixels).
    #[test]
    fn flat_names_sit_on_top_of_the_sprite() {
        let place = |unit: f32| {
            let camera = Camera2d::new(Vec2::new(3.0, 1.0) * unit, 10.0 * unit);
            let players = [
                (1, "Ana".to_owned(), Vec2::new(3.0, 1.0) * unit, 2.0 * unit),
                (2, "Bob".to_owned(), Vec2::new(50.0, 1.0) * unit, 2.0 * unit),
            ];
            place_2d(&camera, 1.6, players)
        };
        let (meters, pixels) = (place(1.0), place(72.0));
        assert_eq!(meters.len(), 1, "Bob est hors de l'écran : {meters:?}");
        assert!((meters[0].at - pixels[0].at).length() < 1e-4);
        let at = meters[0].at;
        assert!(
            (at.x - 0.5).abs() < 1e-5 && at.y < 0.4 && at.y > 0.38,
            "{at}"
        );
    }
}
