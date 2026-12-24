//! Écrans d'interface posés dans la scène 3D (phase 144) : composant [`WorldPanel`].
//!
//! L'état des écrans vit dans le monde ([`WorldPanels`]) : mêmes liaisons ECS, mêmes valeurs et
//! mêmes actions que les écrans plein cadre, avec ou sans fenêtre. Leur image vit dans
//! [`crate::view3d::SceneModels`] et n'est refaite que quand le contenu change.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::{EntityRef, World};
use glam::{DVec3, Mat4, Vec2, Vec3};
use se_core::interpolated_transform3d;
use se_ecs::{ComponentRegistry, Name, Parent, Transform3d, WorldPanel};
use se_physics::{Physics3d, QueryFilter3d, RayQuery3d};
use se_render::{
    Camera2d, Camera3d, GpuContext, ImageData, OffscreenRenderer, Panel3d, PanelFeed, PanelId,
    RenderError, Renderer3d, Sprite, SpriteRenderer, TextureId, WindowRenderer,
};
use se_ui::{DrawCmd, FlowEvent, Layer, TextureLoader, UiFlow, UiInput, UiRenderer};

use crate::game_ui;
use crate::pick::CameraView;

/// Pixels d'image par pixel virtuel : net de près sans remplir la mémoire vidéo.
const SHARPNESS: f32 = 1.5;
/// Part de la portée sur laquelle le panneau s'efface.
const FADE: f32 = 0.25;
/// Un obstacle plus près que cette distance devant le panneau (m) ne le cache pas : son propre
/// support (écran d'ordinateur, mur).
const SUPPORT: f32 = 0.25;

struct Entry {
    /// Écran demandé par le composant.
    wanted: String,
    size: Vec2,
    revision: u64,
    layer: Layer,
}

/// Écrans des [`WorldPanel`] du monde (ressource non-`Send`).
#[derive(Default)]
pub struct WorldPanels {
    entries: HashMap<Entity, Entry>,
    hovered: Option<Entity>,
    /// Erreurs déjà dites (écran inconnu).
    told: HashSet<String>,
    /// Messages pour la console.
    pub messages: Vec<String>,
}

impl WorldPanels {
    /// Ce que dit le panneau visé par le joueur (lecteur d'écran), dans l'ordre.
    #[must_use]
    pub fn spoken(&self) -> Vec<String> {
        self.hovered
            .and_then(|e| self.entries.get(&e))
            .map(|e| {
                let nodes = e.layer.ui.access_nodes();
                nodes.iter().map(se_ui::AccessNode::speech).collect()
            })
            .unwrap_or_default()
    }
}

/// Placement d'un panneau : carré unité → monde. Tourné vers la caméra (`eye`) si demandé.
fn placement(transform: &Transform3d, panel: &WorldPanel, camera: Option<&Camera3d>) -> Mat4 {
    let size = Vec3::new(panel.size[0], panel.size[1], 1.0);
    if let Some(camera) = camera.filter(|_| panel.billboard) {
        let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(camera.up).normalize_or(Vec3::X);
        let up = right.cross(forward);
        let s = size * transform.scale;
        return Mat4::from_cols(
            (right * s.x).extend(0.0),
            (up * s.y).extend(0.0),
            (-forward).extend(0.0),
            transform.translation.extend(1.0),
        );
    }
    transform.matrix() * Mat4::from_scale(size)
}

/// Panneaux visibles, placés par rapport au point `origin` du monde, à l'instant `alpha` entre
/// l'état précédent (0) et l'état actuel (1) : celui des objets qui les portent.
fn panels_of(
    world: &mut World,
    origin: DVec3,
    alpha: f32,
) -> Vec<(Entity, Transform3d, WorldPanel)> {
    // Une scène sans panneau ne coûte rien.
    if world.component_id::<WorldPanel>().is_none() {
        return Vec::new();
    }
    world
        .query::<(EntityRef<'_>, &Transform3d, &WorldPanel)>()
        .iter(world)
        .filter(|(_, _, p)| p.visible && !p.screen.is_empty())
        .map(|(e, t, p)| {
            let place = interpolated_transform3d(&e, alpha).unwrap_or(*t);
            (e.id(), place.seen_from(origin), p.clone())
        })
        .collect()
}

/// Caméra montrée par un panneau, mesurée depuis `origin`. `None` : pas de caméra, ou aucune
/// entité de ce nom.
fn feed_of(
    world: &mut World,
    entity: Entity,
    panel: &WorldPanel,
    (origin, alpha): (DVec3, f32),
) -> Option<PanelFeed> {
    if panel.camera.is_empty() {
        return None;
    }
    let holder = world.get::<Parent>(entity).map(|p| p.id);
    let mut found = None;
    for (at, name, parent) in world
        .query::<(EntityRef<'_>, &Name, Option<&Parent>)>()
        .iter(world)
    {
        if name.0 != panel.camera || !at.contains::<Transform3d>() {
            continue;
        }
        let near = holder.is_some() && parent.map(|p| p.id) == holder;
        if near || found.is_none() {
            found = interpolated_transform3d(&at, alpha);
        }
        if near {
            break;
        }
    }
    let lens = se_ecs::Camera3d {
        fov: panel.camera_fov.clamp(5.0, 150.0),
        near: 0.02,
        ..se_ecs::Camera3d::default()
    };
    Some(PanelFeed {
        camera: se_look::to_render_camera(&found?, &lens, origin),
        mirror: panel.mirror,
    })
}

/// Construit les écrans des panneaux visibles et leur donne les valeurs de l'ECS. `assets` :
/// les écrans du projet sont chargés si aucune interface n'est encore ouverte.
pub fn sync(world: &mut World, registry: &ComponentRegistry, assets: &Path) {
    let panels = panels_of(world, DVec3::ZERO, 1.0);
    if panels.is_empty() {
        world.remove_non_send::<WorldPanels>();
        return;
    }
    let mut state = world.remove_non_send::<WorldPanels>().unwrap_or_default();
    if world.get_non_send::<UiFlow>().is_none() {
        let (loaded, messages) = game_ui::load_flow(world, assets, None);
        if !loaded {
            let missing = format!(
                "panneau 3D : écran « {} » introuvable, le projet n'a pas de dossier « {} »",
                panels[0].2.screen,
                game_ui::UI_DIR
            );
            for m in messages.into_iter().chain([missing]) {
                if state.told.insert(m.clone()) {
                    state.messages.push(m);
                }
            }
            world.insert_non_send(state);
            return;
        }
    }
    game_ui::sync_settings(world);
    let alive: HashSet<Entity> = panels.iter().map(|(e, ..)| *e).collect();
    state.entries.retain(|e, _| alive.contains(e));
    let Some(flow) = world.remove_non_send::<UiFlow>() else {
        world.insert_non_send(state);
        return;
    };
    for (entity, _, panel) in &panels {
        let size = Vec2::from(panel.virtual_size());
        // Contenu changé par une action `replace:` : gardé tant que le composant ne change pas.
        let name = match state.entries.get(entity) {
            Some(e) if e.wanted == panel.screen => {
                if e.revision == flow.revision() && e.size == size {
                    continue;
                }
                e.layer.name.clone()
            }
            _ => panel.screen.clone(),
        };
        match flow.build_panel(&name, size) {
            Ok(mut layer) => {
                layer.ui.set_focus(None);
                let entry = Entry {
                    wanted: panel.screen.clone(),
                    size,
                    revision: flow.revision(),
                    layer,
                };
                state.entries.insert(*entity, entry);
            }
            Err(e) => {
                state.entries.remove(entity);
                let text = format!("panneau 3D : {e}");
                if state.told.insert(text.clone()) {
                    state.messages.push(text);
                }
            }
        }
    }
    let paths: HashSet<String> = state
        .entries
        .values()
        .flat_map(|e| e.layer.binding_paths())
        .collect();
    let values: HashMap<String, serde_json::Value> = paths
        .into_iter()
        .filter_map(|p| game_ui::resolve_path(world, registry, &p).map(|v| (p, v)))
        .collect();
    if state.entries.values().any(|e| e.layer.has_map()) {
        crate::world_map::keep_ground(world, assets);
    }
    for entry in state.entries.values_mut() {
        entry.layer.apply_bindings(&|p| values.get(p).cloned());
        crate::world_map::update_layer(world, &flow, &mut entry.layer);
        if let Err(e) = entry.layer.ui.layout(entry.size.x, entry.size.y) {
            state.messages.push(format!("panneau 3D : {e}"));
        }
    }
    world.insert_non_send(flow);
    world.insert_non_send(state);
}

/// Panneau visé par un rayon : entité et point touché, de (0, 0) en haut à gauche à (1, 1).
#[must_use]
pub fn hit(world: &mut World, view: &CameraView) -> Option<(Entity, Vec2)> {
    let CameraView { eye, camera, dir } = view;
    let (origin, dir) = (camera.position, *dir);
    let (entity, at, distance) = panels_of(world, *eye, 1.0)
        .into_iter()
        .filter(|(_, t, p)| p.interactive && t.translation.distance(origin) <= p.range)
        .filter_map(|(entity, t, panel)| {
            let inverse = placement(&t, &panel, Some(camera)).inverse();
            let (o, d) = (
                inverse.transform_point3(origin),
                inverse.transform_vector3(dir),
            );
            // Face avant seulement (+Z).
            if !inverse.is_finite() || o.z <= 0.0 || d.z >= 0.0 {
                return None;
            }
            let distance = -o.z / d.z;
            let p = o + d * distance;
            (p.x.abs() <= 0.5 && p.y.abs() <= 0.5)
                .then(|| (entity, Vec2::new(p.x + 0.5, 0.5 - p.y), distance))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))?;
    // Un mur devant le panneau prend le clic ; pas ce qui le porte : l'œil peut être dedans
    // (écran d'un tableau de bord).
    let holder = world.get::<Parent>(entity).map(|p| p.id);
    let holder = holder.and_then(|id| se_command::entity_by_id(world, id).ok());
    let blocked = world.get_resource::<Physics3d>().is_some_and(|physics| {
        let ray = RayQuery3d {
            origin,
            dir,
            max_distance: (distance - SUPPORT).max(0.0),
        };
        physics
            .cast_rays_filtered(&[ray], &QueryFilter3d::default().measured_from(*eye))
            .into_iter()
            .flatten()
            .any(|h| h.entity != entity && Some(h.entity) != holder)
    });
    (!blocked).then_some((entity, at))
}

/// Souris du joueur sur les panneaux. Renvoie les événements des
/// écrans ; le booléen est vrai si un panneau est visé (le clic n'est pas pour le monde).
pub fn pointer(world: &mut World, view: &CameraView, click: bool) -> (bool, Vec<FlowEvent>) {
    let target = hit(world, view);
    let Some(mut state) = world.remove_non_send::<WorldPanels>() else {
        return (false, Vec::new());
    };
    let now = target.map(|(e, _)| e);
    if state.hovered != now
        && let Some(old) = state.hovered.and_then(|e| state.entries.get_mut(&e))
    {
        old.layer.ui.set_focus(None);
    }
    state.hovered = now;
    let mut events = Vec::new();
    if let Some((entity, at)) = target
        && let Some(mut entry) = state.entries.remove(&entity)
        && let Some(mut flow) = world.remove_non_send::<UiFlow>()
    {
        let input = UiInput {
            pointer: Some(at * entry.size),
            click,
            ..UiInput::default()
        };
        let (layer, result) = flow.panel_frame(entry.layer, &input, entry.size);
        entry.layer = layer;
        match result {
            Ok(e) => events = e,
            Err(e) => state.messages.push(format!("panneau 3D : {e}")),
        }
        state.entries.insert(entity, entry);
        world.insert_non_send(flow);
    }
    world.insert_non_send(state);
    (target.is_some(), events)
}

/// Ce qui sait dessiner le contenu d'un panneau : fenêtre, rendu hors écran, vue de l'éditeur.
pub trait PanelTarget: TextureLoader {
    /// Voir [`Renderer3d::update_panel`].
    ///
    /// # Errors
    /// Erreur GPU.
    fn update_panel(
        &mut self,
        id: Option<PanelId>,
        size: (u32, u32),
        content: (&Camera2d, &[Sprite]),
    ) -> Result<PanelId, RenderError>;
}

impl PanelTarget for WindowRenderer {
    fn update_panel(
        &mut self,
        id: Option<PanelId>,
        size: (u32, u32),
        content: (&Camera2d, &[Sprite]),
    ) -> Result<PanelId, RenderError> {
        WindowRenderer::update_panel(self, id, size, content)
    }
}

impl PanelTarget for OffscreenRenderer {
    fn update_panel(
        &mut self,
        id: Option<PanelId>,
        size: (u32, u32),
        content: (&Camera2d, &[Sprite]),
    ) -> Result<PanelId, RenderError> {
        OffscreenRenderer::update_panel(self, id, size, content)
    }
}

/// Moteurs 3D et de sprites d'une vue dessinée dans une texture (éditeur).
pub(crate) struct TexturePanels<'a> {
    pub gpu: &'a GpuContext,
    pub three: &'a mut Renderer3d,
    pub sprites: &'a mut SpriteRenderer,
}

impl TextureLoader for TexturePanels<'_> {
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError> {
        self.sprites.load_texture(self.gpu, image)
    }

    fn replace_texture(&mut self, id: TextureId, image: &ImageData) -> Result<(), RenderError> {
        self.sprites.replace_texture(self.gpu, id, image)
    }
}

impl PanelTarget for TexturePanels<'_> {
    fn update_panel(
        &mut self,
        id: Option<PanelId>,
        size: (u32, u32),
        content: (&Camera2d, &[Sprite]),
    ) -> Result<PanelId, RenderError> {
        self.three
            .update_panel(self.gpu, self.sprites, id, size, content)
    }
}

struct Shown {
    id: PanelId,
    size: (u32, u32),
    /// Apparence des écrans (thème, filtre des couleurs) à laquelle l'image correspond.
    revision: u64,
    list: Vec<DrawCmd>,
    renderer: UiRenderer,
}

/// Images des panneaux d'un moteur de rendu.
#[derive(Default)]
pub(crate) struct PanelImages {
    shown: HashMap<Entity, Shown>,
    /// Images de panneaux disparus, à réutiliser.
    free: Vec<PanelId>,
}

impl PanelImages {
    /// Panneaux à dessiner vus par `cameras` (une par vue : écran partagé), images à jour.
    /// Caméras et panneaux sont mesurés depuis `origin`.
    pub(crate) fn prepare(
        &mut self,
        world: &mut World,
        assets: &Path,
        target: &mut dyn PanelTarget,
        (cameras, origin, alpha): (&[Camera3d], DVec3, f32),
    ) -> Vec<Vec<Panel3d>> {
        let panels = panels_of(world, origin, alpha);
        if panels.is_empty() && self.shown.is_empty() {
            return vec![Vec::new(); cameras.len()];
        }
        let alive: HashSet<Entity> = panels.iter().map(|(e, ..)| *e).collect();
        let free = &mut self.free;
        self.shown.retain(|e, s| {
            let keep = alive.contains(e);
            if !keep {
                free.push(s.id);
            }
            keep
        });
        let mut out = vec![Vec::new(); cameras.len()];
        let Some(mut state) = world.remove_non_send::<WorldPanels>() else {
            return out;
        };
        for (entity, transform, panel) in &panels {
            let Some(entry) = state.entries.get(entity) else {
                continue;
            };
            let mut near = false;
            let mut placed = Vec::new();
            for (view, camera) in cameras.iter().enumerate() {
                let distance = camera.position.distance(transform.translation);
                let left = (panel.range - distance) / (panel.range * FADE).max(0.01);
                if left > 0.0 {
                    near = true;
                    let at = placement(transform, panel, Some(camera));
                    placed.push((view, at, left.min(1.0)));
                }
            }
            if !near {
                continue;
            }
            match self.image(*entity, entry, assets, target) {
                Ok(id) => {
                    let feed = feed_of(world, *entity, panel, (origin, alpha));
                    if feed.is_none() && !panel.camera.is_empty() {
                        let text = format!(
                            "panneau 3D « {} » : aucune entité nommée « {} » pour sa caméra",
                            panel.screen, panel.camera
                        );
                        if state.told.insert(text.clone()) {
                            state.messages.push(text);
                        }
                    }
                    for (view, transform, opacity) in placed {
                        out[view].push(Panel3d {
                            id,
                            transform,
                            opacity,
                            feed,
                        });
                    }
                }
                Err(e) => {
                    let text = format!("panneau 3D « {} » : {e}", panel.screen);
                    if state.told.insert(text.clone()) {
                        state.messages.push(text);
                    }
                }
            }
        }
        world.insert_non_send(state);
        out
    }

    /// Où seront à l'instant `alpha` les panneaux déjà dessinés, sans refaire leur contenu.
    pub(crate) fn aim(
        &self,
        world: &mut World,
        (camera, origin, alpha): (Option<&Camera3d>, DVec3, f32),
    ) -> HashMap<PanelId, (Mat4, Option<PanelFeed>)> {
        if self.shown.is_empty() {
            return HashMap::new();
        }
        panels_of(world, origin, alpha)
            .into_iter()
            .filter_map(|(entity, transform, panel)| {
                let id = self.shown.get(&entity)?.id;
                let feed = feed_of(world, entity, &panel, (origin, alpha));
                Some((id, (placement(&transform, &panel, camera), feed)))
            })
            .collect()
    }

    fn image(
        &mut self,
        entity: Entity,
        entry: &Entry,
        assets: &Path,
        target: &mut dyn PanelTarget,
    ) -> Result<PanelId, se_ui::UiError> {
        let px = entry.size * SHARPNESS;
        let size = (px.x.round() as u32, px.y.round() as u32);
        let list = entry.layer.ui.draw_list();
        if let Some(shown) = self.shown.get(&entity)
            && shown.size == size
            && shown.revision == entry.revision
            && shown.list == list
        {
            return Ok(shown.id);
        }
        let (id, mut renderer) = match self.shown.remove(&entity) {
            Some(s) => (Some(s.id), s.renderer),
            None => (self.free.pop(), UiRenderer::new(assets)),
        };
        let camera = Camera2d::new(Vec2::ZERO, entry.size.y);
        let sprites = renderer.sprites(target, &entry.layer.ui, &camera, size)?;
        let id = target.update_panel(id, size, (&camera, &sprites))?;
        self.shown.insert(
            entity,
            Shown {
                id,
                size,
                revision: entry.revision,
                list,
                renderer,
            },
        );
        Ok(id)
    }
}
