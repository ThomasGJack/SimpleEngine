//! Minimap et carte reliées au monde (phase 144).
//!
//! Les widgets `minimap` et `map` d'un écran `.seui` montrent la scène vue de dessus : terrain,
//! bâtiments, tuiles, joueur, autres joueurs et entités portant un [`MapMarker`]. Rien à
//! régler : le fond est dessiné à partir des objets immobiles de la scène, dans un fil à part,
//! et refait quand ils changent. Un jeu qui connaît mieux son monde (ville vivante) donne son
//! propre plan avec [`set_ground`]. Une course montre sa route et les voitures.
//!
//! Repère : X vers l'est, Y vers le nord ; en 3D le nord est −Z.

use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, With, Without};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{DVec3, Mat4, Vec2, Vec3};
use se_ecs::{
    Camera3d, MapMarker, MarkerShape, Model3d, Name, Sprite, Tilemap, Transform, Transform3d,
};
use se_physics::{BodyKind, CharacterController, RigidBody3d};
use se_ui::{
    FlowEvent, Layer, MapGround, MapPoint, MapRequest, MapShape, MapView, Picture, UiFlow, UiValue,
    hex,
};

/// Côté maximal de l'image du fond, en pixels.
const MAX_SIDE: u32 = 2048;
/// Finesse visée (pixels par mètre) quand le monde est assez petit.
const PIXELS_PER_METER: f32 = 4.0;
/// Attente minimale entre deux recherches de changement du décor.
const CHECK_EVERY: Duration = Duration::from_millis(1000);
/// Objets dessinés au plus : au-delà, les plus petits sont ignorés.
const MAX_OBJECTS: usize = 60_000;
/// Un objet plus petit (m) ne se verrait pas sur la carte.
const MIN_OBJECT: f32 = 0.4;
/// Au-dessous de cette épaisseur (m), un objet est un sol ou une route.
const FLAT: f32 = 0.3;
/// Un clic à moins de cette part de la portée du repère du joueur l'enlève.
const WAYPOINT_HIT: f32 = 0.06;
/// Action de `.seui` qui retire le repère du joueur.
pub const CLEAR_WAYPOINT: &str = "map_clear";

const VOID: [u8; 3] = [0x20, 0x25, 0x2b];
const GROUND: [u8; 3] = [0x3a, 0x41, 0x4b];
const ROAD: [u8; 3] = [0x5d, 0x66, 0x73];
const PARK: [u8; 3] = [0x35, 0x62, 0x42];
const PLAZA: [u8; 3] = [0x6b, 0x62, 0x52];
const BUILDING: [u8; 3] = [0x93, 0x9b, 0xa8];
const WATER: [u8; 3] = [0x2f, 0x62, 0x8c];

/// Joueur suivi, donné par le jeu quand il le connaît mieux que la scène (jeu en ligne).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapFocus {
    /// Position sur la carte (m).
    pub position: Vec2,
    /// Cap du joueur (rad, 0 = nord, sens horaire).
    pub heading: f32,
    /// Cap de la caméra, placé en haut d'une carte qui tourne.
    pub view: f32,
    /// Entité du joueur : son propre repère n'est pas dessiné en double.
    pub entity: Option<Entity>,
}

/// Carte du monde (ressource).
#[derive(Resource, Default)]
pub struct WorldMap {
    ground: Option<MapGround>,
    /// Fond donné par le jeu : pas de dessin automatique.
    given: bool,
    /// Empreinte du décor dessiné.
    fingerprint: Option<u64>,
    next_check: Option<Instant>,
    job: Option<Mutex<mpsc::Receiver<Option<MapGround>>>>,
    /// Joueur donné par le jeu.
    pub focus: Option<MapFocus>,
    /// Repère posé par le joueur sur la carte.
    pub waypoint: Option<Vec2>,
}

impl WorldMap {
    /// Fond actuel.
    #[must_use]
    pub fn ground(&self) -> Option<&MapGround> {
        self.ground.as_ref()
    }
}

/// Position d'un point 3D sur la carte.
#[must_use]
pub fn on_map(p: Vec3) -> Vec2 {
    Vec2::new(p.x, -p.z)
}

/// Donne le fond de la carte (`None` : dessiné d'après la scène).
pub fn set_ground(world: &mut World, ground: Option<MapGround>) {
    let mut map = world.get_resource_or_insert_with(WorldMap::default);
    map.given = ground.is_some();
    map.ground = ground;
    map.fingerprint = None;
    map.job = None;
}

/// Dessine la route d'une course, à la place du fond de la scène.
#[must_use]
pub fn race_ground(track: &se_race::track::Track) -> Option<MapGround> {
    const AROUND: f32 = 120.0;
    let origin = Vec2::new(track.origin.x as f32, track.origin.z as f32);
    let (lo, hi) = track.bounds();
    let corner = |p: Vec2| Vec2::new(p.x + origin.x, -(p.y + origin.y));
    let (a, b) = (corner(lo), corner(hi));
    let (min, max) = (
        a.min(b) - Vec2::splat(AROUND),
        a.max(b) + Vec2::splat(AROUND),
    );
    let mut canvas = MapCanvas::new(min, max);
    canvas.rect(min, max, [0x5f, 0x76, 0x4c]);
    let place = |s: &se_race::track::Sample, lateral: f32| {
        let p = s.at(lateral);
        corner(Vec2::new(p.x, p.z))
    };
    // Des morceaux courts, qui se recouvrent un peu : pas de trait clair entre eux.
    let count = (track.length / 4.0).ceil().max(1.0) as usize;
    let step = track.length / count as f32;
    for (more, color) in [(1.5, [0xf2, 0xf4, 0xf7]), (0.0, [0x2b, 0x2f, 0x36])] {
        for i in 0..count {
            let from = track.sample(i as f32 * step);
            let to = track.sample(((i + 1) as f32 * step + 0.5).min(if track.closed {
                f32::MAX
            } else {
                track.length
            }));
            let (h, k) = (from.half + more, to.half + more);
            let sides = [
                place(&from, -h),
                place(&from, h),
                place(&to, k),
                place(&to, -k),
            ];
            canvas.polygon(&sides, color, 1.0);
        }
    }
    let line = track.sample(0.0);
    let ahead = corner(Vec2::ZERO + line.dir) - corner(Vec2::ZERO);
    let (left, right) = (place(&line, -line.half), place(&line, line.half));
    canvas.polygon(
        &[left, right, right + ahead * 3.0, left + ahead * 3.0],
        [0xf2, 0xf4, 0xf7],
        1.0,
    );
    canvas.finish()
}

/// Route dont le dessin est affiché.
#[derive(Resource)]
struct DrawnRace(Arc<se_race::ground::RaceGround>);

/// Fond d'une course : redessiné quand la route change, rendu à la scène quand la course part.
fn follow_race(world: &mut World) {
    let ground = world
        .get_resource::<se_race::systems::RaceWorld>()
        .map(|race| race.ground.clone());
    let drawn = world.get_resource::<DrawnRace>().map(|d| d.0.clone());
    match (ground, drawn) {
        (Some(new), Some(old)) if Arc::ptr_eq(&new, &old) => {}
        (Some(new), _) => {
            let ground = race_ground(&new.track);
            set_ground(world, ground);
            world.insert_resource(DrawnRace(new));
        }
        (None, Some(_)) => {
            world.remove_resource::<DrawnRace>();
            set_ground(world, None);
        }
        (None, None) => {}
    }
}

/// Voiture de course du joueur : celle qu'il conduit ou que suit la caméra.
fn own_car(world: &mut World, near: Vec2) -> Option<Entity> {
    if !world.contains_resource::<DrawnRace>() {
        return None;
    }
    world
        .query_filtered::<(Entity, &Transform3d), With<se_vehicle::Vehicle>>()
        .iter(world)
        .map(|(e, t)| (e, on_map(t.translation).distance(near)))
        .filter(|(_, d)| *d < 15.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(e, _)| e)
}

/// Donne le joueur suivi par les cartes.
pub fn set_focus(world: &mut World, focus: Option<MapFocus>) {
    if focus.is_none() && !world.contains_resource::<WorldMap>() {
        return;
    }
    world.get_resource_or_insert_with(WorldMap::default).focus = focus;
}

// ───────────── Dessin du fond ─────────────

/// Dessin vu de dessus, en mètres.
#[derive(Debug, Clone)]
pub struct MapCanvas {
    side: u32,
    min: Vec2,
    scale: f32,
    pixels: Vec<u8>,
}

impl MapCanvas {
    /// Carré qui couvre le rectangle `min`–`max`, rempli de la couleur du vide.
    #[must_use]
    pub fn new(min: Vec2, max: Vec2) -> Self {
        let center = (min + max) * 0.5;
        let span = (max - min).max_element().clamp(1.0, 1.0e6) * 1.04;
        let side = ((span * PIXELS_PER_METER).ceil() as u32).clamp(256, MAX_SIDE);
        let mut pixels = Vec::with_capacity(side as usize * side as usize * 4);
        for _ in 0..side * side {
            pixels.extend_from_slice(&[VOID[0], VOID[1], VOID[2], 255]);
        }
        Self {
            side,
            min: center - Vec2::splat(span * 0.5),
            scale: side as f32 / span,
            pixels,
        }
    }

    /// Point de la carte en pixels (ligne du haut = nord).
    fn px(&self, p: Vec2) -> Vec2 {
        let q = (p - self.min) * self.scale;
        Vec2::new(q.x, self.side as f32 - q.y)
    }

    fn blend(&mut self, x: u32, y: u32, color: [u8; 3], alpha: f32) {
        // Le tour de l'image garde la couleur du vide : il se prolonge hors du monde.
        if x == 0 || y == 0 || x + 1 >= self.side || y + 1 >= self.side || alpha <= 0.0 {
            return;
        }
        let i = (y as usize * self.side as usize + x as usize) * 4;
        for (k, c) in color.iter().enumerate() {
            let old = f32::from(self.pixels[i + k]);
            let new = old + (f32::from(*c) - old) * alpha.min(1.0);
            self.pixels[i + k] = new.round() as u8;
        }
    }

    fn range(&self, lo: f32, hi: f32) -> std::ops::Range<u32> {
        let end = self.side as f32;
        (lo - 1.0).clamp(0.0, end) as u32..(hi + 2.0).clamp(0.0, end) as u32
    }

    /// Polygone convexe, bords adoucis.
    pub fn polygon(&mut self, points: &[Vec2], color: [u8; 3], alpha: f32) {
        let mut q: Vec<Vec2> = points.iter().map(|p| self.px(*p)).collect();
        if q.len() < 3 || q.iter().any(|p| !p.is_finite()) {
            return;
        }
        let area: f32 = (0..q.len())
            .map(|i| q[i].perp_dot(q[(i + 1) % q.len()]))
            .sum();
        if area < 0.0 {
            q.reverse();
        }
        let lo = q.iter().copied().fold(Vec2::MAX, Vec2::min);
        let hi = q.iter().copied().fold(Vec2::MIN, Vec2::max);
        let edges: Vec<(Vec2, Vec2)> = (0..q.len())
            .filter_map(|i| {
                let d = (q[(i + 1) % q.len()] - q[i]).try_normalize()?;
                Some((q[i], d.perp()))
            })
            .collect();
        for y in self.range(lo.y, hi.y) {
            for x in self.range(lo.x, hi.x) {
                let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let inside = edges
                    .iter()
                    .map(|(a, n)| (c - *a).dot(*n))
                    .fold(f32::MAX, f32::min);
                self.blend(x, y, color, (inside + 0.5).clamp(0.0, 1.0) * alpha);
            }
        }
    }

    /// Rectangle aligné sur les axes.
    pub fn rect(&mut self, min: Vec2, max: Vec2, color: [u8; 3]) {
        let corners = [min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)];
        self.polygon(&corners, color, 1.0);
    }

    /// Image finie.
    #[must_use]
    pub fn finish(self) -> Option<MapGround> {
        let span = self.side as f32 / self.scale;
        Some(MapGround {
            picture: Arc::new(Picture::new(self.side, self.side, self.pixels)?),
            min: self.min,
            max: self.min + Vec2::splat(span),
        })
    }
}

/// Plan d'une ville vivante : rues, îlots, parcs, places et bâtiments.
#[must_use]
pub fn city_ground(plan: &se_living_city::LivingPlan) -> Option<MapGround> {
    use se_populate::BlockKind;
    let flip = |min: Vec2, max: Vec2| (Vec2::new(min.x, -max.y), Vec2::new(max.x, -min.y));
    let (min, max) = flip(plan.city.bounds.min, plan.city.bounds.max);
    let mut canvas = MapCanvas::new(min - 24.0, max + 24.0);
    canvas.rect(min, max, ROAD);
    for block in &plan.city.blocks {
        let (min, max) = flip(block.rect.min, block.rect.max);
        let color = match block.kind {
            BlockKind::Buildings => GROUND,
            BlockKind::Plaza => PLAZA,
            BlockKind::Park => PARK,
        };
        canvas.rect(min, max, color);
    }
    for b in &plan.city.buildings {
        let half = b.half_extents(&plan.kit);
        let (min, max) = flip(b.center - half, b.center + half);
        canvas.rect(min, max, BUILDING.map(|c| c / 2));
        canvas.rect(min + 0.4, max - 0.4, BUILDING);
    }
    canvas.finish()
}

/// Objet immobile à dessiner.
struct Shape {
    model: Option<String>,
    matrix: Mat4,
    tint: [f32; 4],
}

/// Tout ce qu'il faut pour dessiner le fond hors du fil principal.
struct Scenery {
    assets: PathBuf,
    shapes: Vec<Shape>,
    terrains: Vec<PathBuf>,
    tilemaps: Vec<(Vec2, Tilemap)>,
    water: Vec<(Mat4, Vec2)>,
}

type Fixed = (
    Without<CharacterController>,
    Without<se_nav::NavAgent>,
    Without<se_script::Player>,
    Without<se_ecs::Animator>,
    Without<se_net::Player>,
);

fn sealed_hash(h: &mut impl Hasher, values: &[f32]) {
    for v in values {
        v.to_bits().hash(h);
    }
}

/// Décor immobile et son empreinte.
fn scenery(world: &mut World, assets: &Path) -> (u64, Scenery) {
    let mut out = Scenery {
        assets: assets.to_path_buf(),
        shapes: Vec::new(),
        terrains: Vec::new(),
        tilemaps: Vec::new(),
        water: Vec::new(),
    };
    let mut h = std::hash::DefaultHasher::new();
    // Morceaux cuits d'un terrain : le terrain lui-même est dessiné, avec son relief.
    let terrains: Vec<String> = world
        .query_filtered::<&Name, With<se_terrain::TerrainComponent>>()
        .iter(world)
        .map(|n| format!("{} / ", n.0))
        .collect();
    let mut models = world
        .query_filtered::<(&Transform3d, &Model3d, Option<&RigidBody3d>, Option<&Name>), Fixed>();
    for (t, m, body, name) in models.iter(world) {
        if name.is_some_and(|n| terrains.iter().any(|t| n.0.starts_with(t))) {
            continue;
        }
        if body.is_some_and(|b| b.kind != BodyKind::Fixed) || m.tint[3] < 0.05 {
            continue;
        }
        let matrix = t.matrix();
        sealed_hash(&mut h, &matrix.to_cols_array());
        sealed_hash(&mut h, &m.tint);
        m.model.hash(&mut h);
        out.shapes.push(Shape {
            model: Some(m.model.clone()),
            matrix,
            tint: m.tint,
        });
    }
    let mut sprites = world.query_filtered::<
        (&Transform, &Sprite, Option<&se_physics::RigidBody>),
        (Fixed, With<se_physics::Collider>, Without<Transform3d>),
    >();
    for (t, s, body) in sprites.iter(world) {
        if body.is_some_and(|b| b.kind != BodyKind::Fixed) {
            continue;
        }
        let size = s.size * t.scale;
        let matrix = Mat4::from_scale_rotation_translation(
            Vec3::new(size.x, 1.0, size.y),
            glam::Quat::from_rotation_y(t.rotation),
            Vec3::new(t.translation.x, 0.0, -t.translation.y),
        );
        sealed_hash(&mut h, &matrix.to_cols_array());
        sealed_hash(&mut h, &s.color);
        out.shapes.push(Shape {
            model: None,
            matrix,
            tint: s.color,
        });
    }
    for (t, map) in world.query::<(&Transform, &Tilemap)>().iter(world) {
        sealed_hash(&mut h, &t.translation.to_array());
        map.tiles.hash(&mut h);
        out.tilemaps.push((t.translation, map.clone()));
    }
    for terrain in world.query::<&se_terrain::TerrainComponent>().iter(world) {
        let path = se_core::asset_path(assets, &terrain.path);
        terrain.path.hash(&mut h);
        std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .hash(&mut h);
        out.terrains.push(path);
    }
    for (t, w) in world.query::<(&Transform3d, &se_ecs::Water)>().iter(world) {
        let matrix = t.matrix();
        sealed_hash(&mut h, &matrix.to_cols_array());
        out.water.push((matrix, Vec2::from(w.size)));
    }
    (h.finish(), out)
}

/// Contour au sol, hauteur du dessus, épaisseur et couleur d'une pièce du décor.
struct Footprint {
    corners: [Vec2; 4],
    top: f32,
    thickness: f32,
    tint: [f32; 4],
}

fn footprint(shape: &Shape, bounds: (Vec3, Vec3)) -> Option<Footprint> {
    let (lo, hi) = bounds;
    let mut y = (f32::MAX, f32::MIN);
    for i in 0..8 {
        let pick = |bit: u32, a: f32, b: f32| if i >> bit & 1 == 0 { a } else { b };
        let p = Vec3::new(
            pick(0, lo.x, hi.x),
            pick(1, lo.y, hi.y),
            pick(2, lo.z, hi.z),
        );
        let p = shape.matrix.transform_point3(p);
        y = (y.0.min(p.y), y.1.max(p.y));
    }
    let mid = (lo.y + hi.y) * 0.5;
    let corner = |x: f32, z: f32| on_map(shape.matrix.transform_point3(Vec3::new(x, mid, z)));
    let corners = [
        corner(lo.x, lo.z),
        corner(hi.x, lo.z),
        corner(hi.x, hi.z),
        corner(lo.x, hi.z),
    ];
    let big = corners[0]
        .distance(corners[2])
        .max(corners[1].distance(corners[3]));
    (big >= MIN_OBJECT && corners.iter().all(|c| c.is_finite())).then_some(Footprint {
        corners,
        top: y.1,
        thickness: y.1 - y.0,
        tint: shape.tint,
    })
}

/// Couleur sur la carte : la teinte de l'objet, ramenée vers les tons de la carte.
fn paint(tint: [f32; 4], base: [u8; 3]) -> [u8; 3] {
    let plain = tint[..3].iter().all(|c| (c - 1.0).abs() < 0.02);
    if plain {
        return base;
    }
    std::array::from_fn(|i| {
        let c = tint[i].clamp(0.0, 1.0) * 255.0;
        (c * 0.6 + f32::from(base[i]) * 0.4).round() as u8
    })
}

fn draw_scenery(scenery: &Scenery) -> Option<MapGround> {
    let mut sizes: HashMap<&str, Option<(Vec3, Vec3)>> = HashMap::new();
    let mut prints: Vec<Footprint> = scenery
        .shapes
        .iter()
        .filter_map(|shape| {
            let bounds = match &shape.model {
                None => Some((Vec3::splat(-0.5), Vec3::splat(0.5))),
                Some(model) => *sizes.entry(model).or_insert_with(|| {
                    let path = if model.starts_with('@') {
                        PathBuf::from(model)
                    } else {
                        se_core::asset_path(&scenery.assets, model)
                    };
                    crate::view3d::load_model_data(&path).ok()?.bounds()
                }),
            };
            footprint(shape, bounds?)
        })
        .collect();
    let area = |f: &Footprint| f.corners[0].distance_squared(f.corners[2]);
    if prints.len() > MAX_OBJECTS {
        prints.sort_by(|a, b| area(b).total_cmp(&area(a)));
        prints.truncate(MAX_OBJECTS);
    }
    prints.sort_by(|a, b| a.top.total_cmp(&b.top));
    let terrains: Vec<se_terrain::Terrain> = scenery
        .terrains
        .iter()
        .filter_map(|p| se_terrain::Terrain::load(p).ok())
        .collect();
    let mut lo = Vec2::MAX;
    let mut hi = Vec2::MIN;
    let mut cover = |p: Vec2| {
        lo = lo.min(p);
        hi = hi.max(p);
    };
    prints.iter().flat_map(|f| f.corners).for_each(&mut cover);
    for t in &terrains {
        let (a, size) = (t.heights.origin(), t.heights.size());
        cover(Vec2::new(a.x, -a.y));
        cover(Vec2::new(a.x + size.x, -a.y - size.y));
    }
    let mut cells = Vec::new();
    for (at, map) in &scenery.tilemaps {
        let half = Vec2::from(map.cell_size) * 0.5;
        for (i, tile) in map.tiles.iter().enumerate() {
            if *tile == 0 || map.width == 0 {
                continue;
            }
            let i = i as u32;
            let c = *at + se_tilemap::cell_center(map, i % map.width, i / map.width);
            cover(c - half);
            cover(c + half);
            cells.push((c - half, c + half));
        }
    }
    if lo.x > hi.x {
        return None;
    }
    let mut canvas = MapCanvas::new(lo, hi);
    for terrain in &terrains {
        draw_terrain(&mut canvas, terrain);
    }
    for (matrix, size) in &scenery.water {
        let half = *size * 0.5;
        let at = |x: f32, z: f32| on_map(matrix.transform_point3(Vec3::new(x, 0.0, z)));
        let corners = [
            at(-half.x, -half.y),
            at(half.x, -half.y),
            at(half.x, half.y),
            at(-half.x, half.y),
        ];
        canvas.polygon(&corners, WATER, 0.9);
    }
    for (a, b) in cells {
        canvas.rect(a, b, BUILDING);
    }
    for f in &prints {
        if f.thickness < FLAT {
            canvas.polygon(&f.corners, paint(f.tint, GROUND), f.tint[3].min(1.0));
        } else {
            let color = paint(f.tint, BUILDING);
            canvas.polygon(&f.corners, color.map(|c| c / 2), 1.0);
            // Liseré sombre d'un pixel : deux objets voisins restent distincts.
            let c = f.corners.iter().sum::<Vec2>() / 4.0;
            let px = 1.0 / canvas.scale;
            let inner = f
                .corners
                .map(|p| p + (c - p).normalize_or_zero() * px * 1.4);
            canvas.polygon(&inner, color, 1.0);
        }
    }
    canvas.finish()
}

/// Relief ombré du nord-ouest, couleurs des couches du terrain, eau.
fn draw_terrain(canvas: &mut MapCanvas, terrain: &se_terrain::Terrain) {
    let (min, size) = (terrain.heights.origin(), terrain.heights.size());
    let px = (size * canvas.scale).ceil().max(Vec2::ONE);
    // Une couleur pour deux pixels suffit : le relief donne le détail.
    let (w, h) = ((px.x * 0.5) as u32 + 1, (px.y * 0.5) as u32 + 1);
    let colors = se_terrain::bake_color(terrain, min, min + size, w, h);
    let light = Vec3::new(-0.5, 0.75, -0.45).normalize();
    for y in 0..canvas.side {
        for x in 0..canvas.side {
            let px = Vec2::new(x as f32 + 0.5, canvas.side as f32 - y as f32 - 0.5);
            let p = canvas.min + px / canvas.scale;
            let ground = Vec2::new(p.x, -p.y);
            if !terrain.heights.contains(ground.x, ground.y) {
                continue;
            }
            let color = if terrain.height_at(ground.x, ground.y) < terrain.water_level {
                WATER
            } else {
                let uv = (ground - min) / size * Vec2::new(w as f32 - 1.0, h as f32 - 1.0);
                let c = colors.get_pixel((uv.x as u32).min(w - 1), (uv.y as u32).min(h - 1));
                let normal = terrain.normal_at(ground.x, ground.y);
                let shade = 0.55 + 0.6 * normal.dot(light).max(0.0);
                [0, 1, 2].map(|i| (f32::from(c.0[i]) * shade).min(255.0) as u8)
            };
            canvas.blend(x, y, color, 1.0);
        }
    }
}

/// Tient le fond de la carte à jour. `now` : attend le dessin (capture) au lieu de le recevoir
/// à une prochaine image.
fn refresh_ground(world: &mut World, assets: &Path, now: bool) {
    let mut map = world.remove_resource::<WorldMap>().unwrap_or_default();
    if let Some(job) = map.job.take() {
        let received = job.lock().ok().map(|rx| {
            if now {
                rx.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
            } else {
                rx.try_recv()
            }
        });
        match received {
            Some(Ok(ground)) => map.ground = ground,
            Some(Err(mpsc::TryRecvError::Empty)) => map.job = Some(job),
            _ => {}
        }
    }
    let due = now || map.next_check.is_none_or(|t| Instant::now() >= t);
    if !map.given && map.job.is_none() && due {
        let started = Instant::now();
        let (fingerprint, scenery) = scenery(world, assets);
        // Grande scène : l'examen ne prend jamais plus d'un centième du temps.
        map.next_check = Some(Instant::now() + CHECK_EVERY.max(started.elapsed() * 100));
        if map.fingerprint != Some(fingerprint) {
            map.fingerprint = Some(fingerprint);
            if now {
                map.ground = draw_scenery(&scenery);
            } else {
                let (tx, rx) = mpsc::channel();
                let job = std::thread::Builder::new()
                    .name("carte".into())
                    .spawn(move || drop(tx.send(draw_scenery(&scenery))));
                if job.is_ok() {
                    map.job = Some(Mutex::new(rx));
                }
            }
        }
    }
    world.insert_resource(map);
}

// ───────────── Contenu des cartes ─────────────

/// Position, cap de l'entité et est-elle en 3D.
fn pose(world: &World, entity: Entity) -> Option<(Vec2, f32)> {
    let e = world.get_entity(entity).ok()?;
    if let Some(t) = e.get::<Transform3d>() {
        let forward = t.matrix().transform_vector3(Vec3::NEG_Z);
        return Some((on_map(t.translation), heading_of(on_map(forward))));
    }
    let t = e.get::<Transform>()?;
    Some((t.translation, -t.rotation))
}

/// Cap d'une direction de la carte : 0 = nord, sens horaire.
#[must_use]
pub fn heading_of(direction: Vec2) -> f32 {
    if direction.length_squared() < 1.0e-8 {
        0.0
    } else {
        direction.x.atan2(direction.y).rem_euclid(TAU)
    }
}

fn camera_focus(world: &mut World) -> Option<(Vec2, f32)> {
    let (t, c) = world
        .query::<(&Transform3d, &Camera3d)>()
        .iter(world)
        .next()
        .map(|(t, c)| (*t, *c))?;
    let camera = crate::view3d::to_render_camera(&t, &c, DVec3::ZERO);
    let toward = on_map(camera.target - camera.position);
    Some((on_map(camera.position), heading_of(toward)))
}

/// Joueur suivi : `follow` (nom d'entité), sinon le joueur donné par le jeu, sinon celui de la
/// scène (`Player`, personnage), sinon la caméra.
fn focus_of(world: &mut World, follow: Option<&str>) -> MapFocus {
    let camera = camera_focus(world);
    let on = |world: &World, entity: Entity| {
        let (position, heading) = pose(world, entity)?;
        Some(MapFocus {
            position,
            heading,
            view: camera.map_or(0.0, |c| c.1),
            entity: Some(entity),
        })
    };
    if let Some(name) = follow {
        let found = world
            .query::<(Entity, &Name)>()
            .iter(world)
            .find(|(_, n)| n.0 == name)
            .map(|(e, _)| e);
        if let Some(focus) = found.and_then(|e| on(world, e)) {
            return focus;
        }
    }
    if let Some(focus) = world.get_resource::<WorldMap>().and_then(|m| m.focus) {
        return focus;
    }
    let player = world
        .query_filtered::<Entity, With<se_script::Player>>()
        .iter(world)
        .next();
    let player = player.or_else(|| {
        world
            .query_filtered::<Entity, (With<CharacterController>, Without<se_nav::NavAgent>)>()
            .iter(world)
            .next()
    });
    if let Some(focus) = player.and_then(|e| on(world, e)) {
        return focus;
    }
    let (position, view) = camera.unwrap_or_default();
    if let Some(focus) = own_car(world, position).and_then(|e| on(world, e)) {
        return focus;
    }
    MapFocus {
        position,
        heading: view,
        view,
        entity: None,
    }
}

/// Repères communs à toutes les cartes d'une image, avec leur famille.
fn points(world: &mut World, focus: &MapFocus) -> Vec<(String, MapPoint)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (entity, marker, t3, t2) in world
        .query_filtered::<
            (Entity, &MapMarker, Option<&Transform3d>, Option<&Transform>),
            Or<(With<Transform3d>, With<Transform>)>,
        >()
        .iter(world)
    {
        seen.insert(entity);
        if !marker.visible || focus.entity == Some(entity) {
            continue;
        }
        let (position, heading) = match (t3, t2) {
            (Some(t), _) => (
                on_map(t.translation),
                heading_of(on_map(t.matrix().transform_vector3(Vec3::NEG_Z))),
            ),
            (None, Some(t)) => (t.translation, -t.rotation),
            (None, None) => continue,
        };
        let [r, g, b, a] = marker.color;
        out.push((
            marker.category.clone(),
            MapPoint {
                position,
                heading,
                color: se_ui::srgb(r, g, b, a),
                shape: match marker.shape {
                    MarkerShape::Dot => MapShape::Dot,
                    MarkerShape::Square => MapShape::Square,
                    MarkerShape::Diamond => MapShape::Diamond,
                    MarkerShape::Arrow => MapShape::Arrow,
                },
                size: marker.size.clamp(2.0, 64.0),
                label: marker.label.clone(),
                edge: marker.edge,
            },
        ));
    }
    let players: Vec<(Entity, String)> = world
        .query::<(Entity, &se_script::Player)>()
        .iter(world)
        .filter(|(e, _)| focus.entity != Some(*e) && !seen.contains(e))
        .map(|(e, p)| (e, p.name.clone()))
        .collect();
    for (entity, label) in players {
        if let Some((position, heading)) = pose(world, entity) {
            out.push((
                "players".to_owned(),
                MapPoint {
                    position,
                    heading,
                    color: hex(0x4d_a3_ff, 1.0),
                    shape: MapShape::Dot,
                    size: 9.0,
                    label,
                    edge: false,
                },
            ));
        }
    }
    let mine = own_car(world, focus.position);
    // En ligne, une voiture arrive sans son composant de course.
    let racing = world.contains_resource::<DrawnRace>();
    let cars: Vec<(Entity, String)> = world
        .query_filtered::<(Entity, Option<&se_race::state::RaceCar>), With<se_vehicle::Vehicle>>()
        .iter(world)
        .filter(|(e, c)| {
            racing && !c.is_some_and(|c| c.traffic) && Some(*e) != mine && !seen.contains(e)
        })
        .map(|(e, c)| (e, c.map_or_else(String::new, |c| c.name.clone())))
        .collect();
    for (entity, label) in cars {
        if let Some((position, heading)) = pose(world, entity) {
            out.push((
                "race".to_owned(),
                MapPoint {
                    position,
                    heading,
                    color: hex(0xff_5a_4d, 1.0),
                    shape: MapShape::Dot,
                    size: 9.0,
                    label,
                    edge: false,
                },
            ));
        }
    }
    if let Some(position) = world.get_resource::<WorldMap>().and_then(|m| m.waypoint) {
        out.push((
            String::new(),
            MapPoint {
                position,
                heading: 0.0,
                color: hex(0xff_c8_3d, 1.0),
                shape: MapShape::Diamond,
                size: 13.0,
                label: String::new(),
                edge: true,
            },
        ));
    }
    out
}

fn view_of(world: &mut World, flow: &UiFlow, request: &MapRequest<'_>) -> MapView {
    let focus = focus_of(world, request.source.follow.as_deref());
    let setting = |name: &str| flow.setting(&format!("{}.{name}", request.screen));
    let zoom = match setting("zoom") {
        Some(UiValue::Number(z)) if z >= 1.0 => z as f32 / 100.0,
        _ => 1.0,
    };
    let ground = world
        .get_resource::<WorldMap>()
        .and_then(|m| m.ground.clone());
    let (mut center, mut range) = (focus.position, request.range / zoom);
    if request.range <= 0.0 {
        // Monde entier ; agrandi, la carte suit le joueur sans sortir du monde.
        let (lo, hi) = ground
            .as_ref()
            .map_or((focus.position - 100.0, focus.position + 100.0), |g| {
                (g.min, g.max)
            });
        let half = (hi - lo) * 0.5;
        range = half.max_element().max(1.0) / zoom;
        let slack = (half - range).max(Vec2::ZERO);
        let middle = (lo + hi) * 0.5;
        center = middle + (focus.position - middle).clamp(-slack, slack);
    }
    let mut points: Vec<MapPoint> = points(world, &focus)
        .into_iter()
        .filter(|(category, _)| {
            category.is_empty()
                || !matches!(
                    setting(&format!("layer.{category}")),
                    Some(UiValue::Bool(false))
                )
        })
        .map(|(_, p)| p)
        .collect();
    // Le joueur par-dessus tout le reste.
    points.push(MapPoint {
        position: focus.position,
        heading: focus.heading,
        color: flow.theme().accent,
        shape: MapShape::Arrow,
        size: 15.0,
        label: String::new(),
        edge: true,
    });
    MapView {
        ground,
        center,
        // Sans consigne, la minimap tourne avec la caméra et la carte du monde garde le nord.
        heading: if request.source.rotate.unwrap_or(request.range > 0.0) {
            focus.view
        } else {
            0.0
        },
        range,
        points,
    }
}

/// Remplit les cartes d'un écran posé dans la scène.
pub(crate) fn update_layer(world: &mut World, flow: &UiFlow, layer: &mut Layer) {
    layer.update_maps(&mut |request| view_of(world, flow, request));
}

/// Remplit les cartes des écrans ouverts. `now` : fond dessiné tout de suite (capture, serveur
/// sans fenêtre). Ne coûte rien sans carte à l'écran.
pub fn update(world: &mut World, assets: &Path, now: bool) {
    if !world.get_non_send::<UiFlow>().is_some_and(UiFlow::has_map) {
        return;
    }
    follow_race(world);
    refresh_ground(world, assets, now);
    let Some(mut flow) = world.remove_non_send::<UiFlow>() else {
        return;
    };
    let views: Vec<MapView> = flow
        .map_requests()
        .iter()
        .map(|request| view_of(world, &flow, request))
        .collect();
    let mut views = views.into_iter();
    flow.update_maps(&mut |_| views.next().unwrap_or_default());
    world.insert_non_send(flow);
}

/// Clics sur une carte : pose le repère du joueur, ou l'enlève s'il est déjà là ; l'action
/// [`CLEAR_WAYPOINT`] l'enlève aussi.
pub fn on_events(world: &mut World, events: &[FlowEvent]) {
    for event in events {
        match event {
            FlowEvent::MapClicked { key, position } => {
                let at = Vec2::from(*position);
                let range = world
                    .get_non_send::<UiFlow>()
                    .and_then(|f| f.top())
                    .and_then(|ui| ui.map_view(ui.find(key)?).map(|v| v.range))
                    .unwrap_or(100.0);
                let mut map = world.get_resource_or_insert_with(WorldMap::default);
                let near = map
                    .waypoint
                    .is_some_and(|w| w.distance(at) <= range * WAYPOINT_HIT);
                map.waypoint = (!near).then_some(at);
            }
            FlowEvent::Action { action, .. } if action == CLEAR_WAYPOINT => {
                if let Some(mut map) = world.get_resource_mut::<WorldMap>() {
                    map.waypoint = None;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn north_is_up_and_headings_turn_clockwise() {
        assert_eq!(on_map(Vec3::new(3.0, 9.0, -5.0)), Vec2::new(3.0, 5.0));
        assert!(heading_of(Vec2::Y).abs() < 1e-6);
        assert!((heading_of(Vec2::X) - TAU / 4.0).abs() < 1e-6);
        let mut canvas = MapCanvas::new(Vec2::splat(-10.0), Vec2::splat(10.0));
        canvas.rect(Vec2::new(-10.0, 5.0), Vec2::new(10.0, 10.0), [255, 0, 0]);
        let ground = canvas.finish().unwrap();
        let (w, h) = ground.picture.size();
        let at = |x: u32, y: u32| ground.picture.rgba()[((y * w + x) * 4) as usize];
        assert_eq!(at(w / 2, h / 8), 255);
        assert_eq!(at(w / 2, h * 7 / 8), VOID[0]);
        assert_eq!(at(w / 2, 0), VOID[0]);
    }

    #[test]
    fn a_race_shows_its_road() {
        let node = |x: f64, z: f64| se_race::track::Node {
            position: DVec3::new(x, 0.0, z),
            width: 10.0,
            bank: None,
        };
        let nodes = [
            node(-100.0, -100.0),
            node(100.0, -100.0),
            node(100.0, 100.0),
            node(-100.0, 100.0),
        ];
        let track = se_race::track::Track::build(&nodes, true, 0.0).unwrap();
        let ground = race_ground(&track).unwrap();
        let (w, h) = ground.picture.size();
        let at = |p: Vec2| {
            let q = (p - ground.min) / (ground.max - ground.min);
            let (x, y) = ((q.x * w as f32) as u32, ((1.0 - q.y) * h as f32) as u32);
            ground.picture.rgba()[((y * w + x) * 4) as usize]
        };
        let road = track.sample(track.length * 0.3).at(0.0);
        let here = on_map(road + track.origin.as_vec3());
        assert_eq!(at(here), 0x2b);
        assert_eq!(at(on_map(track.origin.as_vec3())), 0x5f);
    }

    #[test]
    fn still_objects_are_drawn_and_moving_ones_are_not() {
        let mut world = World::new();
        let cube = |x: f32| {
            (
                Model3d::new("@cube"),
                Transform3d {
                    scale: Vec3::new(4.0, 3.0, 4.0),
                    ..Transform3d::from_xyz(x, 1.5, 0.0)
                },
            )
        };
        world.spawn(cube(-20.0));
        let walker = world
            .spawn((cube(20.0), CharacterController::default()))
            .id();
        let (first, s) = scenery(&mut world, Path::new("."));
        assert_eq!(s.shapes.len(), 1);
        let ground = draw_scenery(&s).unwrap();
        assert!(ground.max.x < -10.0, "{ground:?}");
        // Un personnage qui marche ne fait pas redessiner la carte.
        world.get_mut::<Transform3d>(walker).unwrap().translation.x = 5.0;
        assert_eq!(scenery(&mut world, Path::new(".")).0, first);
        world.spawn(cube(40.0));
        assert_ne!(scenery(&mut world, Path::new(".")).0, first);
    }
}
