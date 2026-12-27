//! Poser des assets dans la scène (phase 145) : la surface sous la souris, l'aimantation, et les
//! composants de l'objet créé. Le glisser-déposer et l'outil MCP `place_assets` passent par ici.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use client::view3d_texture::ModelBox;
use glam::{DVec3, Mat4, Vec2, Vec3};
use se_command::{Command, EntityId, IdAllocator, assign_ids};
use se_ecs::entity::Entity;
use se_ecs::{MachinePart, Model3d, SerializedComponents, Transform3d, local_origin};
use se_render::{BUILTIN_MODELS, FURNITURE, WILDLIFE};
use serde_json::{Value, json};

use crate::selection::Names;
use crate::state::EditorState;

/// Hauteur de départ, au-dessus du sol, d'un objet posé sans altitude : sous un plafond,
/// au-dessus d'une table.
const HAND_HEIGHT: f32 = 1.5;

/// Aimantation des déplacements, des rotations et des objets posés.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snap {
    /// Active (Ctrl l'inverse le temps d'un geste).
    pub on: bool,
    /// Pas de la grille, en mètres.
    pub grid: f32,
    /// Pas des rotations, en degrés.
    pub angle: f32,
    /// Un objet 3D déplacé se pose sur ce qui est sous la souris.
    pub surfaces: bool,
}

impl Default for Snap {
    fn default() -> Self {
        Self {
            on: true,
            grid: 0.25,
            angle: 15.0,
            surfaces: false,
        }
    }
}

impl Snap {
    /// Pas proposés dans la barre d'outils, en mètres.
    pub const GRIDS: [f32; 6] = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0];
    /// Pas de rotation proposés, en degrés.
    pub const ANGLES: [f32; 5] = [5.0, 15.0, 30.0, 45.0, 90.0];

    /// Aimantation effective quand Ctrl est tenu (`inverted`).
    #[must_use]
    pub fn held(self, inverted: bool) -> Self {
        Self {
            on: self.on != inverted,
            ..self
        }
    }

    /// Longueur ramenée à la grille.
    #[must_use]
    pub fn length(self, v: f32) -> f32 {
        step(v, if self.on { self.grid } else { 0.0 })
    }

    /// Coordonnée du monde ramenée à la grille, exacte même loin du centre.
    #[must_use]
    pub fn coordinate(self, v: f64) -> f64 {
        if self.on && self.grid > 0.0 {
            let grid = self.exact_grid();
            (v / grid).round() * grid
        } else {
            v
        }
    }

    /// Pas de la grille sans l'erreur d'arrondi du `f32` : elle compterait à 100 km du centre.
    #[must_use]
    pub fn exact_grid(self) -> f64 {
        (f64::from(self.grid) * 1e6).round() / 1e6
    }

    /// Angle ramené au pas, en degrés.
    #[must_use]
    pub fn degrees(self, v: f32) -> f32 {
        step(v, if self.on { self.angle } else { 0.0 })
    }
}

fn step(v: f32, step: f32) -> f32 {
    if step > 0.0 {
        (v / step).round() * step
    } else {
        v
    }
}

/// Encombrement et triangles d'un modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    /// Coin minimal, dans le repère du modèle.
    pub min: Vec3,
    /// Coin maximal.
    pub max: Vec3,
    triangles: Vec<[Vec3; 3]>,
}

impl Shape {
    /// Un simple point : objet sans modèle.
    #[must_use]
    pub fn point() -> Self {
        Self {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
            triangles: Vec::new(),
        }
    }

    /// S'accroche au mur : l'origine est au milieu du dos (tableau, horloge).
    #[must_use]
    pub fn hangs(&self) -> bool {
        self.max.y > 0.05 && self.min.z.abs() < 2e-3 && (self.min.y + self.max.y).abs() < 1e-2
    }

    /// Point touché par le rayon et sa normale, dans le repère du modèle. Les faces vues de
    /// dos ne comptent pas : on ne les voit pas non plus.
    fn hit(&self, origin: Vec3, direction: Vec3) -> Option<(f32, Vec3)> {
        let mut best: Option<(f32, Vec3)> = None;
        for [a, b, c] in &self.triangles {
            let (u, v) = (*b - *a, *c - *a);
            let p = direction.cross(v);
            let det = u.dot(p);
            if det <= 1e-12 {
                continue;
            }
            let s = origin - *a;
            let x = s.dot(p);
            let q = s.cross(u);
            let y = direction.dot(q);
            if x < 0.0 || y < 0.0 || x + y > det {
                continue;
            }
            let t = v.dot(q) / det;
            if t > 0.0 && best.is_none_or(|(near, _)| t < near) {
                best = Some((t, u.cross(v)));
            }
        }
        best
    }
}

/// Formes déjà lues, relues quand leur fichier change.
#[derive(Default)]
pub(crate) struct Shapes(HashMap<PathBuf, Read>);

struct Read {
    checked: Instant,
    modified: Option<SystemTime>,
    shape: Option<Arc<Shape>>,
}

impl Shapes {
    pub(crate) fn get(&mut self, assets: &Path, model: &str) -> Option<Arc<Shape>> {
        let path = if model.starts_with('@') {
            PathBuf::from(model)
        } else {
            assets.join(model)
        };
        let known = self.0.get_mut(&path);
        if let Some(read) = &known
            && read.checked.elapsed() < Duration::from_secs(1)
        {
            return read.shape.clone();
        }
        let modified = path.metadata().and_then(|m| m.modified()).ok();
        if let Some(read) = known
            && read.modified == modified
        {
            read.checked = Instant::now();
            return read.shape.clone();
        }
        let shape = read_shape(&path).map(Arc::new);
        self.0.insert(
            path,
            Read {
                checked: Instant::now(),
                modified,
                shape: shape.clone(),
            },
        );
        shape
    }
}

fn read_shape(path: &Path) -> Option<Shape> {
    let model = client::view3d::load_model_data(path).ok()?;
    let (min, max) = model.bounds()?;
    let mut triangles = Vec::new();
    // Un personnage animé n'a pas la pose de son fichier : sa boîte suffit.
    if !model.is_skinned() {
        for mesh in &model.meshes {
            let at = |i: u32| {
                let vertex = mesh.vertices.get(i as usize);
                vertex.map(|v| Vec3::from(v.position))
            };
            triangles.extend(mesh.indices.as_chunks::<3>().0.iter().filter_map(|t| {
                let [a, b, c] = t.map(at);
                Some([a?, b?, c?])
            }));
        }
    }
    Some(Shape {
        min,
        max,
        triangles,
    })
}

/// Point de la scène touché par un rayon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    /// Objet touché ; `None` : objet pas encore créé, ou sol vide.
    pub id: Option<EntityId>,
    /// Point touché, mesuré depuis [`Around::origin`].
    pub point: Vec3,
    /// Direction vers l'extérieur de la surface.
    pub normal: Vec3,
}

/// Objets 3D parmi lesquels poser.
#[derive(Clone, Copy, Default)]
pub struct Around<'a> {
    /// Point du monde d'où les boîtes, les rayons et les surfaces sont mesurés (phase 113).
    pub origin: DVec3,
    /// Modèles de la scène, mesurés depuis `origin`.
    pub boxes: &'a [(EntityId, ModelBox)],
    /// Ceux à ignorer (l'objet déplacé).
    pub skip: &'a [EntityId],
    /// Objets en cours de création, pas encore dans la scène ; leur place est dans le monde.
    pub new: &'a [(Transform3d, Arc<Shape>)],
}

/// Ce que devient un asset posé dans la scène.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    /// Modèle 3D (`.glb`, ou intégré : `@chaise`).
    Model,
    /// Image PNG : sprite en 2D, silhouette debout en 3D.
    Image,
    /// Prefab.
    Prefab,
    /// Son placé dans l'espace.
    Sound,
    /// Script, à lâcher sur un objet.
    Script,
}

impl AssetKind {
    /// Genre de `asset`, d'après son nom ; `None` s'il ne se pose pas dans une scène.
    #[must_use]
    pub fn of(asset: &str) -> Option<Self> {
        if asset.starts_with('@') {
            return Some(Self::Model);
        }
        let (_, extension) = asset.rsplit_once('.')?;
        Some(match extension.to_ascii_lowercase().as_str() {
            "glb" | "setree" => Self::Model,
            "png" => Self::Image,
            "seprefab" => Self::Prefab,
            "ogg" | "wav" => Self::Sound,
            "luau" => Self::Script,
            _ => return None,
        })
    }

    /// Nom pour l'affichage et la recherche.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Model => "modèle",
            Self::Image => "image",
            Self::Prefab => "prefab",
            Self::Sound => "son",
            Self::Script => "script",
        }
    }
}

/// Objet à poser.
#[derive(Debug, Clone, PartialEq)]
pub struct Placing {
    /// Chemin relatif aux assets, ou modèle intégré.
    pub asset: String,
    /// Place dans le monde ; en 2D, `x`, `y`, la rotation `z` et l'échelle `x` comptent.
    pub place: Transform3d,
    /// Nom voulu ; absent : celui de l'asset, numéroté.
    pub name: Option<String>,
    /// Teinte RGBA.
    pub tint: Option<[f32; 4]>,
    /// Objet auquel l'attacher.
    pub parent: Option<EntityId>,
    /// Prefab : réglages de cet objet seul, par nom.
    pub settings: serde_json::Map<String, Value>,
}

/// Nom affiché d'un asset : « Chaise » pour `@chaise`, « tonneau » pour `models/tonneau.glb`.
#[must_use]
pub fn asset_label(asset: &str) -> String {
    let mut named = FURNITURE.iter().chain(&WILDLIFE);
    if let Some((_, label, _)) = named.find(|(id, ..)| *id == asset) {
        return (*label).to_owned();
    }
    match asset {
        "@cube" => "Cube 1 m".to_owned(),
        "@plan" => "Plan 1 × 1 m".to_owned(),
        "@sphere" => "Sphère 1 m".to_owned(),
        "@cylindre" => "Cylindre 1 m".to_owned(),
        "@bouteille" => "Bouteille de gaz".to_owned(),
        "@cone" => "Cône 1 m".to_owned(),
        "@planete_bleue" => "Planète bleue".to_owned(),
        "@planete_grise" => "Planète grise".to_owned(),
        "@sapin" => "Sapin".to_owned(),
        "@arbre" => "Arbre".to_owned(),
        "@feuillu" => "Feuillu détaillé".to_owned(),
        _ => {
            let file = asset.rsplit('/').next().unwrap_or(asset);
            file.rsplit_once('.').map_or(file, |f| f.0).to_owned()
        }
    }
}

/// Modèles intégrés, dans l'ordre d'affichage : (nom, libellé, rangement).
#[must_use]
pub fn library() -> Vec<(&'static str, String, &'static str)> {
    let shapes = BUILTIN_MODELS
        .iter()
        .filter(|name| {
            let mut named = FURNITURE.iter().chain(&WILDLIFE);
            !named.any(|(id, ..)| id == *name)
        })
        .map(|name| {
            let group = if [
                "@cube",
                "@plan",
                "@sphere",
                "@cylindre",
                "@cone",
                "@bouteille",
            ]
            .contains(name)
            {
                "forme"
            } else {
                "nature"
            };
            (*name, asset_label(name), group)
        });
    FURNITURE
        .iter()
        .chain(&WILDLIFE)
        .map(|(id, label, group)| (*id, (*label).to_owned(), *group))
        .chain(shapes)
        .collect()
}

/// Texte en minuscules, sans accents : « Étagère » se trouve avec « etagere ».
#[must_use]
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// `text` contient chaque mot de `query`, sans tenir compte des majuscules ni des accents.
#[must_use]
pub fn matches(text: &str, query: &str) -> bool {
    let text = fold(text);
    fold(query)
        .split_whitespace()
        .all(|word| text.contains(word))
}

/// Modèle montré pour un objet : le sien, ou celui d'une pièce de machine d'après ses mesures.
fn drawn_model<'a>(model: Option<&'a Model3d>, part: Option<&MachinePart>) -> Option<Cow<'a, str>> {
    if let Some(model) = model {
        return Some(Cow::Borrowed(&model.model));
    }
    let part = &part?.part;
    let view = if se_render::has_fixed_side(part) {
        se_render::PartView::Fixed
    } else {
        se_render::PartView::Moving
    };
    Some(Cow::Owned(se_render::machine_model(part, view, false)))
}

impl EditorState {
    /// Forme d'un modèle ; `None` s'il est illisible.
    pub fn shape(&mut self, model: &str) -> Option<Arc<Shape>> {
        self.shapes.get(&self.assets_root, model)
    }

    /// Forme de l'objet `id` ; un point s'il n'a pas de modèle.
    pub fn shape_of(&mut self, id: EntityId) -> Arc<Shape> {
        let entity = self.entity(id);
        let model = entity.and_then(|e| self.engine.world.get::<Model3d>(e));
        let model = model.map(|m| m.model.clone());
        let shape = model.and_then(|m| self.shape(&m));
        shape.unwrap_or_else(|| Arc::new(Shape::point()))
    }

    /// Encombrement d'un asset posé : modèle, prefab, ou simple point.
    pub fn asset_shape(&mut self, asset: &str) -> Arc<Shape> {
        let found = match AssetKind::of(asset) {
            Some(AssetKind::Model | AssetKind::Image) => self.shape(asset),
            Some(AssetKind::Prefab) => self.prefab_shape(asset),
            _ => None,
        };
        found.unwrap_or_else(|| Arc::new(Shape::point()))
    }

    fn prefab_shape(&mut self, path: &str) -> Option<Arc<Shape>> {
        let entities = se_core::resolve_prefab(&self.assets_root, path, "").ok()?;
        let mut bounds: Option<(Vec3, Vec3)> = None;
        for e in &entities {
            let model = e.components.get("Model3d").and_then(|m| m.get("model"));
            let Some(model) = model.and_then(Value::as_str) else {
                continue;
            };
            let place: Transform3d = e
                .components
                .get("Transform3d")
                .and_then(|t| serde_json::from_value(t.clone()).ok())
                .unwrap_or_default();
            if let Some(shape) = self.shape(model) {
                for corner in corners(shape.min, shape.max) {
                    let p = place.matrix().transform_point3(corner);
                    let (min, max) = bounds.unwrap_or((p, p));
                    bounds = Some((min.min(p), max.max(p)));
                }
            }
        }
        let (min, max) = bounds?;
        Some(Arc::new(Shape {
            min,
            max,
            triangles: Vec::new(),
        }))
    }

    /// Boîtes de tous les modèles de la scène, mesurées depuis `origin`, sans avoir à les
    /// dessiner.
    pub fn scene_boxes(&mut self, origin: DVec3) -> Vec<(EntityId, ModelBox)> {
        let world = &mut self.engine.world;
        let mut query = world.query::<(
            Entity,
            &EntityId,
            Option<&Model3d>,
            Option<&MachinePart>,
            Option<&Transform3d>,
        )>();
        let mut boxes = Vec::new();
        for (entity, id, model, part, place) in query.iter(world) {
            let Some(model) = drawn_model(model, part) else {
                continue;
            };
            if let Some(shape) = self.shapes.get(&self.assets_root, &model) {
                let transform = place.copied().unwrap_or_default();
                let transform = transform.seen_from(origin).matrix();
                let (min, max) = (shape.min, shape.max);
                let found = ModelBox {
                    entity,
                    transform,
                    min,
                    max,
                };
                boxes.push((*id, found));
            }
        }
        boxes
    }

    /// Première surface sur le rayon. Les triangles comptent, pas les boîtes : on vise entre
    /// les pieds d'une table, dans une étagère ou par une porte.
    pub fn cast(&mut self, around: Around, (origin, direction): (Vec3, Vec3)) -> Option<Surface> {
        let mut best: Option<(f32, Surface)> = None;
        let mut keep = |id, transform: Mat4, shape: &Shape| {
            let inverse = transform.inverse();
            if !inverse.is_finite() {
                return;
            }
            let hit = shape.hit(
                inverse.transform_point3(origin),
                inverse.transform_vector3(direction),
            );
            if let Some((t, normal)) = hit
                && best.is_none_or(|(near, _)| t < near)
            {
                let normal = inverse.transpose().transform_vector3(normal);
                let surface = Surface {
                    id,
                    point: origin + direction * t,
                    normal: normal.normalize_or(Vec3::Y),
                };
                best = Some((t, surface));
            }
        };
        for (id, found) in around.boxes {
            if around.skip.contains(id) || found.hit(origin, direction).is_none() {
                continue;
            }
            let world = &self.engine.world;
            let part = world.get::<MachinePart>(found.entity);
            if let Some(model) = drawn_model(world.get::<Model3d>(found.entity), part)
                && let Some(shape) = self.shapes.get(&self.assets_root, &model)
            {
                keep(Some(*id), found.transform, &shape);
            }
        }
        for (transform, shape) in around.new {
            keep(None, transform.seen_from(around.origin).matrix(), shape);
        }
        best.map(|(_, surface)| surface)
    }

    /// Objet sous la souris : le premier dont un triangle est touché, sinon la boîte la plus
    /// proche (objets fins, personnages animés).
    pub fn pick_solid(
        &mut self,
        boxes: &[(EntityId, ModelBox)],
        ray: (Vec3, Vec3),
    ) -> Option<(EntityId, Vec3)> {
        let around = Around {
            boxes,
            ..Around::default()
        };
        if let Some(Surface {
            id: Some(id),
            point,
            ..
        }) = self.cast(around, ray)
        {
            return Some((id, point));
        }
        boxes
            .iter()
            .filter_map(|(id, b)| b.hit(ray.0, ray.1).map(|t| (*id, t)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, t)| (id, ray.0 + ray.1 * t))
    }

    /// Hauteur sur laquelle repose un objet placé en `place` (dans le monde), en partant de `from`
    /// vers le bas ; 0 (le sol) si rien n'est dessous.
    fn rest_height(
        &mut self,
        around: Around,
        shape: &Shape,
        place: &Transform3d,
        from: f32,
    ) -> f32 {
        let matrix = place.seen_from(around.origin).matrix();
        let middle = (shape.min + shape.max) * 0.5;
        let reach = (shape.max - shape.min) * 0.4;
        let mut height: Option<f32> = None;
        for (x, z) in [
            (0.0, 0.0),
            (-1.0, -1.0),
            (1.0, -1.0),
            (1.0, 1.0),
            (-1.0, 1.0),
        ] {
            let mut p = matrix.transform_point3(middle + reach * Vec3::new(x, 0.0, z));
            p.y = from;
            if let Some(surface) = self.cast(around, (p, Vec3::NEG_Y)) {
                height = Some(height.map_or(surface.point.y, |h| h.max(surface.point.y)));
            }
        }
        height.unwrap_or(0.0)
    }

    /// Pose un objet sur `surface` : debout sur un sol ou un meuble, contre un mur (accroché si
    /// l'objet s'accroche), sous un plafond. `keep` donne sa rotation et son échelle. La place
    /// rendue est dans le monde.
    pub fn set_down(
        &mut self,
        around: Around,
        shape: &Shape,
        surface: Surface,
        keep: &Transform3d,
        snap: Snap,
    ) -> Transform3d {
        let (point, normal) = (surface.point, surface.normal);
        let mut t = *keep;
        // L'aimant s'aligne sur la grille du monde, pas sur celle de la vue.
        let at = around.origin + point.as_dvec3();
        let flat = DVec3::new(snap.coordinate(at.x), at.y, snap.coordinate(at.z));
        if normal.y > 0.5 {
            t.set_position(flat);
            // Une arête arrondie sous la souris : la surface à côté est un peu plus haute.
            let above = self.rest_height(around, shape, &t, point.y + 0.03);
            let base = point.y.max(above) - shape.min.y * t.scale.y;
            t.set_position(flat.with_y(f64::from(base)));
            return tidy(t);
        }
        if normal.y < -0.5 {
            let base = point.y - shape.max.y * t.scale.y;
            t.set_position(flat.with_y(f64::from(base)));
            return tidy(t);
        }
        // Un mur : l'objet lui tourne le dos et glisse le long.
        let normal = normal.as_dvec3();
        let out = DVec3::new(normal.x, 0.0, normal.z).normalize_or(DVec3::Z);
        let along = DVec3::Y.cross(out);
        t.rotation = Vec3::new(0.0, out.x.atan2(out.z).to_degrees() as f32, 0.0);
        let back = f64::from(-shape.min.z * t.scale.z);
        let slid = snap.coordinate(at.dot(along));
        let place = out * (at.dot(out) + back) + along * slid;
        t.set_position(place);
        let base = if shape.hangs() {
            snap.length(point.y)
        } else {
            self.rest_height(around, shape, &t, point.y) - shape.min.y * t.scale.y
        };
        t.set_position(place.with_y(f64::from(base)));
        tidy(t)
    }

    /// Fait descendre les objets `ids` jusqu'à ce qui se trouve dessous (touche Fin). Une seule
    /// annulation ; renvoie combien ont bougé.
    pub fn drop_down(&mut self, ids: &[EntityId]) -> usize {
        let mut origin = DVec3::ZERO;
        let mut boxes = self.scene_boxes(origin);
        let mut commands = Vec::new();
        for id in self.roots_of(ids) {
            let Some(entity) = self.entity(id) else {
                continue;
            };
            let world = &self.engine.world;
            let Some(mut place) = world.get::<Transform3d>(entity).copied() else {
                continue;
            };
            let near = local_origin(place.position());
            if near != origin {
                origin = near;
                boxes = self.scene_boxes(origin);
            }
            let world = &self.engine.world;
            let mut family = vec![id];
            for child in se_ecs::descendants_of(world, entity) {
                family.extend(world.get::<EntityId>(child));
            }
            // Point le plus bas de l'objet et de ce qui y est attaché.
            let mut low = f32::MAX;
            let mut high = f32::MIN;
            for (_, b) in boxes.iter().filter(|(id, _)| family.contains(id)) {
                for corner in b.corners() {
                    low = low.min(corner.y);
                    high = high.max(corner.y);
                }
            }
            if low > high {
                (low, high) = (place.translation.y, place.translation.y);
            }
            let shape = self.shape_of(id);
            let around = Around {
                origin,
                boxes: &boxes,
                skip: &family,
                new: &[],
            };
            // Un peu enfoncé dans le sol, il remonte ; à mi-hauteur, c'est un autre étage.
            let from = low + ((high - low) * 0.5).clamp(0.05, 0.5);
            let rest = self.rest_height(around, &shape, &place, from);
            if (rest - low).abs() > 1e-4 {
                place.translate(Vec3::Y * (rest - low));
                if let Ok(value) = serde_json::to_value(tidy(place)) {
                    commands.push(Command::SetComponent {
                        id,
                        name: "Transform3d".to_owned(),
                        value,
                    });
                }
            }
        }
        let count = commands.len();
        if self.execute_all("poser", commands) {
            count
        } else {
            0
        }
    }

    /// Crée les objets, en une seule annulation, et les sélectionne.
    ///
    /// # Errors
    /// Asset introuvable, ou qui ne se pose pas dans cette scène : rien n'est créé.
    pub fn place(&mut self, items: &[Placing], three: bool) -> Result<Vec<EntityId>, String> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut alloc = self
            .engine
            .world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        let mut names = self.name_set();
        let mut commands = Vec::new();
        let mut created = Vec::new();
        for item in items {
            created.push(self.placing_commands(
                item,
                three,
                &mut alloc,
                &mut names,
                &mut commands,
            )?);
        }
        if !self.execute_all("poser", commands) {
            return Err("objets refusés par la scène : voir la console".to_owned());
        }
        self.select(created.iter().copied());
        Ok(created)
    }

    fn placing_commands(
        &mut self,
        item: &Placing,
        three: bool,
        alloc: &mut IdAllocator,
        names: &mut Names,
        commands: &mut Vec<Command>,
    ) -> Result<EntityId, String> {
        let asset = item.asset.as_str();
        let kind = self.check_asset(asset)?;
        let place = tidy(item.place);
        let (transform, value) = if three {
            ("Transform3d", serde_json::to_value(place))
        } else {
            let flat = se_ecs::Transform {
                translation: place.translation.truncate(),
                rotation: place.rotation.z.to_radians(),
                scale: place.scale.truncate(),
            };
            ("Transform", serde_json::to_value(flat))
        };
        let value = value.map_err(|e| e.to_string())?;
        let base = match &item.name {
            Some(name) => name.clone(),
            None if asset.starts_with('@') => asset[1..].replace('_', " "),
            None => asset_label(asset),
        };
        let name = names.free(&base);
        if kind == AssetKind::Prefab {
            let start = commands.len();
            se_command::prefab::prefab_commands(
                (&self.assets_root, &self.engine.registry),
                asset,
                &name,
                Some(&value),
                &item.settings,
                &mut || alloc.allocate(),
                commands,
            )?;
            // Le premier objet créé porte le prefab ; les autres le suivent ou sont à côté.
            return match commands.get(start) {
                Some(Command::CreateEntity { id: Some(id), .. }) => Ok(*id),
                _ => Err(format!("prefab « {asset} » vide")),
            };
        }
        let id = alloc.allocate();
        let mut components = SerializedComponents::new();
        components.insert("Name".to_owned(), json!(name));
        components.insert(transform.to_owned(), value);
        if let Some(parent) = item.parent {
            components.insert(se_ecs::PARENT.to_owned(), json!({ "id": parent.0 }));
        }
        match kind {
            AssetKind::Model if !three => {
                return Err(format!(
                    "« {asset} » est un modèle 3D et la scène est en 2D : créer une scène 3D"
                ));
            }
            AssetKind::Image if !three => {
                let mut sprite = json!({ "image": asset, "size": self.image_size(asset)? });
                if let Some(tint) = item.tint {
                    sprite["color"] = json!(tint);
                }
                components.insert("Sprite".to_owned(), sprite);
            }
            AssetKind::Model | AssetKind::Image => {
                if self.shape(asset).is_none() {
                    return Err(format!("« {asset} » : modèle illisible ou vide"));
                }
                let mut model = json!({ "model": asset });
                if let Some(tint) = item.tint {
                    model["tint"] = json!(tint);
                }
                components.insert("Model3d".to_owned(), model);
            }
            AssetKind::Sound => {
                components.insert("AudioEmitter".to_owned(), json!({ "sound": asset }));
            }
            AssetKind::Script | AssetKind::Prefab => {
                return Err(format!(
                    "« {asset} » s'attache à un objet : lâchez-le dessus"
                ));
            }
        }
        commands.push(Command::CreateEntity {
            id: Some(id),
            components,
            scene_order: None,
        });
        if let Some(height) = bulb(asset) {
            // Une lampe éclaire.
            let origin = local_origin(place.position());
            let light = place.seen_from(origin).matrix();
            let light = light.transform_point3(Vec3::Y * height).as_dvec3();
            let place = tidy(Transform3d::at(origin + light));
            let mut components = SerializedComponents::new();
            components.insert("Name".to_owned(), json!(names.free("ampoule")));
            components.insert("Transform3d".to_owned(), json!(place));
            components.insert(
                "PointLight".to_owned(),
                self.new_bulb(json!({ "intensity": 3, "range": 6 })),
            );
            components.insert(se_ecs::PARENT.to_owned(), json!({ "id": id.0 }));
            commands.push(Command::CreateEntity {
                id: Some(alloc.allocate()),
                components,
                scene_order: None,
            });
        }
        Ok(id)
    }

    /// Genre d'un asset qui existe.
    ///
    /// # Errors
    /// Fichier absent, chemin qui sort des assets, genre qui ne se pose pas.
    pub fn check_asset(&self, asset: &str) -> Result<AssetKind, String> {
        let kind = AssetKind::of(asset).ok_or_else(|| {
            format!("« {asset} » ne se pose pas dans une scène : .glb, .png, .seprefab, .ogg, .luau ou modèle intégré (@chaise…)")
        })?;
        let known = if asset.starts_with('@') {
            BUILTIN_MODELS.contains(&asset)
        } else {
            let inside = Path::new(asset)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
            inside && self.assets_root.join(asset).is_file()
        };
        if known {
            Ok(kind)
        } else {
            Err(format!(
                "asset « {asset} » introuvable : search_assets liste ceux du projet et les modèles intégrés ({})",
                BUILTIN_MODELS.join(", ")
            ))
        }
    }

    /// Taille d'une image posée en 2D : 1 m pour son plus grand côté.
    fn image_size(&self, asset: &str) -> Result<Vec2, String> {
        let (w, h) = image::image_dimensions(self.assets_root.join(asset))
            .map_err(|e| format!("« {asset} » : {e}"))?;
        let size = Vec2::new(w as f32, h as f32) / w.max(h).max(1) as f32;
        Ok((size * 1000.0).round() / 1000.0)
    }

    /// Attache un script du projet à `id` (script lâché sur un objet).
    pub fn put_script(&mut self, id: EntityId, asset: &str) -> bool {
        let path = asset
            .strip_prefix("scripts/")
            .map_or_else(|| format!("../{asset}"), str::to_owned);
        let command = Command::SetComponent {
            id,
            name: "Script".to_owned(),
            value: json!({ "path": path }),
        };
        self.execute(command).is_some()
    }

    /// Point près duquel mesurer un objet posé par une IA ([`Self::asked_place`]) : celui de
    /// l'objet qui le porte, sinon l'endroit demandé.
    pub(crate) fn asked_origin(
        &mut self,
        args: &serde_json::Map<String, Value>,
        new: &[(Transform3d, Arc<Shape>)],
    ) -> DVec3 {
        let target = ["against", "on"].iter().find_map(|key| args.get(*key));
        if let Some(target) = target.filter(|v| !v.is_null()) {
            let place = match (target.as_u64(), rank_of(target)) {
                (Some(id), _) => {
                    let entity = self.entity(EntityId(id));
                    entity.and_then(|e| self.engine.world.get::<Transform3d>(e).copied())
                }
                (_, Some(rank)) => new.get(rank).map(|(place, _)| *place),
                _ => None,
            };
            return local_origin(place.unwrap_or_default().position());
        }
        match numbers(args, "at").ok().flatten().as_deref() {
            Some([x, z] | [x, _, z]) => local_origin(DVec3::new(*x, 0.0, *z)),
            _ => DVec3::ZERO,
        }
    }

    /// Place d'un objet posé par une IA, décrite par `at`, `on`, `against`, `rest`, `rotation`
    /// et `scale` (voir l'outil `place_assets`).
    pub(crate) fn asked_place(
        &mut self,
        args: &serde_json::Map<String, Value>,
        around: Around,
        shape: &Shape,
    ) -> Result<Transform3d, String> {
        let at = numbers(args, "at")?;
        let mut keep = Transform3d::IDENTITY;
        match numbers(args, "rotation")?.as_deref() {
            None => {}
            Some([yaw]) => keep.rotation.y = *yaw as f32,
            Some([x, y, z]) => keep.rotation = DVec3::new(*x, *y, *z).as_vec3(),
            Some(_) => return Err("« rotation » : un angle en degrés, ou [x, y, z]".to_owned()),
        }
        match numbers(args, "scale")?.as_deref() {
            None => {}
            Some([s]) => keep.scale = Vec3::splat(*s as f32),
            Some([x, y, z]) => keep.scale = DVec3::new(*x, *y, *z).as_vec3(),
            Some(_) => return Err("« scale » : un nombre, ou [x, y, z]".to_owned()),
        }
        let exact = Snap {
            on: false,
            ..self.snap
        };
        if let Some(found) = named_box(args, "against", around)? {
            let center = found
                .transform
                .transform_point3((found.min + found.max) * 0.5);
            let from = match at.as_deref() {
                Some([x, z]) => DVec3::new(*x, f64::from(center.y.max(HAND_HEIGHT)), *z),
                Some([x, y, z]) => DVec3::new(*x, *y, *z),
                _ => {
                    return Err(
                        "« against » demande `at` : [x, z] ou [x, y, z], du côté voulu du mur"
                            .to_owned(),
                    );
                }
            };
            // Vers la face du mur la plus proche du point donné.
            let from = (from - around.origin).as_vec3();
            let local = found.transform.inverse().transform_point3(from);
            let nearest = local.clamp(found.min, found.max);
            let target = found.transform.transform_point3(nearest);
            let direction = (target - from).with_y(0.0).normalize_or_zero();
            if direction == Vec3::ZERO {
                return Err("« at » est dans le mur : donner un point devant".to_owned());
            }
            let surface = Surface {
                id: None,
                point: target.with_y(from.y),
                normal: -direction,
            };
            return Ok(self.set_down(around, shape, surface, &keep, exact));
        }
        let (x, z, from) = if let Some(found) = named_box(args, "on", around)? {
            let corners =
                corners(found.min, found.max).map(|c| found.transform.transform_point3(c));
            let center = (corners[0] + corners[7]) * 0.5;
            let top = f64::from(corners.iter().fold(f32::MIN, |y, c| y.max(c.y)) + 0.01);
            let center = around.origin + center.as_dvec3();
            match at.as_deref() {
                None => (center.x, center.z, top),
                Some([x, z]) => (center.x + x, center.z + z, top),
                Some([x, y, z]) => (center.x + x, center.z + z, *y),
                _ => return Err(BAD_AT.to_owned()),
            }
        } else {
            match at.as_deref() {
                Some([x, z]) => (*x, *z, f64::from(HAND_HEIGHT)),
                Some([x, y, z]) => (*x, *z, *y),
                _ => return Err(BAD_AT.to_owned()),
            }
        };
        keep.set_position(DVec3::new(x, from, z));
        if args.get("rest").and_then(Value::as_bool) != Some(false) {
            // Une base donnée au ras d'un sol n'est pas dessous.
            let base = self.rest_height(around, shape, &keep, from as f32 + 0.02);
            let base = base - shape.min.y * keep.scale.y;
            keep.set_position(DVec3::new(x, f64::from(base), z));
        }
        Ok(tidy(keep))
    }
}

const BAD_AT: &str = "« at » attend [x, z] (posé sur ce qui est là) ou [x, y, z], en mètres";

/// Nombre ou liste de nombres d'un argument.
fn numbers(args: &serde_json::Map<String, Value>, key: &str) -> Result<Option<Vec<f64>>, String> {
    let Some(value) = args.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let one = std::slice::from_ref(value);
    let list = value.as_array().map_or(one, Vec::as_slice);
    list.iter()
        .map(|v| v.as_f64().filter(|v| (*v as f32).is_finite()))
        .collect::<Option<Vec<f64>>>()
        .map(Some)
        .ok_or_else(|| format!("« {key} » attend des nombres"))
}

/// Rang de « #0 », « #1 »… : un objet précédent du même appel.
fn rank_of(value: &Value) -> Option<usize> {
    value.as_str()?.strip_prefix('#')?.parse().ok()
}

/// Boîte de l'objet désigné par son ID, ou par son rang dans l'appel en cours (« #0 »).
fn named_box(
    args: &serde_json::Map<String, Value>,
    key: &str,
    around: Around,
) -> Result<Option<Solid>, String> {
    let Some(value) = args.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    if let Some(id) = value.as_u64().map(EntityId) {
        let found = around.boxes.iter().find(|(i, _)| *i == id);
        let (_, b) =
            found.ok_or_else(|| format!("l'objet {id} n'a pas de modèle 3D (ou n'existe pas)"))?;
        return Ok(Some(Solid {
            transform: b.transform,
            min: b.min,
            max: b.max,
        }));
    }
    let found = rank_of(value).and_then(|rank| around.new.get(rank));
    match found {
        Some((transform, shape)) => Ok(Some(Solid {
            transform: transform.seen_from(around.origin).matrix(),
            min: shape.min,
            max: shape.max,
        })),
        None => Err(format!(
            "« {key} » attend l'ID d'un objet, ou « #rang » d'un objet précédent de `items`"
        )),
    }
}

/// Boîte orientée.
struct Solid {
    transform: Mat4,
    min: Vec3,
    max: Vec3,
}

/// Hauteur de l'ampoule d'une lampe intégrée.
fn bulb(asset: &str) -> Option<f32> {
    match asset {
        "@lampadaire" => Some(1.75),
        "@lampe" => Some(0.5),
        _ => None,
    }
}

/// Les huit coins d'une boîte.
#[must_use]
pub fn corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|i| {
        let pick = |bit: usize, a: f32, b: f32| if i & bit == 0 { a } else { b };
        Vec3::new(
            pick(1, min.x, max.x),
            pick(2, min.y, max.y),
            pick(4, min.z, max.z),
        )
    })
}

/// Arrondi au dixième de millimètre : des nombres lisibles dans la scène.
#[must_use]
pub fn tidy(mut t: Transform3d) -> Transform3d {
    let round = |v: Vec3| (v * 1e4).round() / 1e4 + Vec3::ZERO;
    let position = (t.position() * 1e4).round() / 1e4;
    t.set_position(position + DVec3::ZERO);
    t.rotation = round(t.rotation);
    t.scale = round(t.scale);
    t
}
