//! Véhicules dans le monde physique commun (phase 114) : sol et murs lus par rayons et
//! balayages, corps cinématiques qui poussent les objets, choc reçu en retour.

use std::collections::BTreeMap;
use std::time::SystemTime;

use glam::{DVec3, Quat, Vec2, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Has, QueryData, QueryFilter, QueryState, With, Without};
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{
    Environment, LivingSky, Model3d, RealMaterial, Season, SoilKind, Transform3d, Weather,
    local_origin,
};
use se_grains::GroundBed;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, CollisionMask, Column, KinematicMass,
    Physics3d, QueryFilter3d, RayHit3d, Reaction, RigidBody3d, SolidShape,
};
use se_sky::SkyNow;

use crate::components::Vehicle;
use crate::damage::{CrashLog, crushed};
use crate::ground::{Ground, GroundResource, Wall, read_between};
use crate::hull::{Placed, VehicleHull};
use crate::land::dig::{Earth, earth, loose};
use crate::land::rail::{Rail, Rails};
use crate::params::{VehicleKind, VehicleParams};
use crate::puddles::Puddles;
use crate::state::VehicleState;
use crate::surface::Surface;

/// Composant porté par une seule entité (la météo) ; en cas de doute, la première. Seuls les
/// archétypes qui l'ont sont lus.
pub(crate) fn only<T: Component>(world: &World) -> Option<&T> {
    if !any::<T>(world) {
        return None;
    }
    let id = world.component_id::<T>()?;
    world
        .archetypes()
        .iter()
        .filter(|a| a.contains(id))
        .flat_map(|a| a.entities())
        .find_map(|e| world.get::<T>(e.id()))
}

/// Ce composant sur toutes les entités qui le portent.
pub(crate) fn all<T: Component>(world: &World) -> Vec<(Entity, &T)> {
    if !any::<T>(world) {
        return Vec::new();
    }
    let Some(id) = world.component_id::<T>() else {
        return Vec::new();
    };
    world
        .archetypes()
        .iter()
        .filter(|a| a.contains(id))
        .flat_map(|a| a.entities())
        .filter_map(|e| Some((e.id(), world.get::<T>(e.id())?)))
        .collect()
}

/// Vrai si au moins une entité porte ce composant. Bien moins cher qu'une requête, pour ne rien
/// faire quand il n'y a rien à faire.
pub(crate) fn any<T: Component>(world: &World) -> bool {
    let archetypes = world.archetypes();
    let Some(id) = world.component_id::<T>() else {
        return false;
    };
    archetypes.component_index().get(&id).is_some_and(|with| {
        with.keys()
            .filter_map(|a| archetypes.get(*a))
            .any(|a| !a.is_empty())
    })
}

/// Requête gardée d'un tick à l'autre : la préparer coûte plus que parcourir cent véhicules.
#[derive(Resource)]
struct Kept<D: QueryData + 'static, F: QueryFilter + 'static>(Option<QueryState<D, F>>);

/// Lit `world` avec la requête `D`, `F`, préparée une seule fois par monde.
pub(crate) fn kept<D, F, R>(
    world: &mut World,
    read: impl FnOnce(&mut QueryState<D, F>, &World) -> R,
) -> R
where
    D: QueryData + 'static,
    F: QueryFilter + 'static,
{
    let known = world
        .get_resource_mut::<Kept<D, F>>()
        .and_then(|mut k| k.0.take());
    let mut query = known.unwrap_or_else(|| world.query_filtered::<D, F>());
    let out = read(&mut query, world);
    match world.get_resource_mut::<Kept<D, F>>() {
        Some(mut k) => k.0 = Some(query),
        None => world.insert_resource(Kept(Some(query))),
    }
    out
}

/// Une surface dont la normale monte plus que cela se roule, les autres arrêtent.
const WALKABLE_Y: f32 = 0.6;
/// Hauteur (m) au-dessus de la position du véhicule d'où partent les rayons vers le sol.
const STEP_UP: f32 = 0.5;
/// Seconde chance quand le premier rayon part sous une pente raide (m).
const STEEP_UP: f32 = 4.0;
/// Profondeur des rayons (m).
const DEPTH: f32 = 4000.0;
/// Portée (m) au-delà de laquelle chercher le décor d'un pas en une fois ne vaut plus la peine.
const WIDEST: f32 = 60.0;
/// Altitude d'où l'on cherche l'eau en dessous (m) : au-dessus de toute étendue, hors des cuves.
const SKY: f32 = 10_000.0;
/// Bas de la carrosserie au-dessus de la position du véhicule (m).
const CLEARANCE: f32 = 0.1;

/// Sol et murs du monde physique commun, vus par un véhicule. Là où il n'y a rien, le sol de
/// repli ([`GroundResource`]) prend le relais, eau comprise.
pub struct WorldGround<'a> {
    world: &'a World,
    physics: Option<&'a Physics3d>,
    /// Décor tout autour du véhicule, si [`WorldGround::for_step`] l'a cherché.
    column: Option<Column<'a>>,
    terrains: Option<&'a se_terrain::TerrainSolids>,
    wind: Option<&'a se_wind::WindField>,
    basins: Option<&'a se_liquid::Basins>,
    puddles: Option<&'a Puddles>,
    /// Sables, neiges et boues de la scène.
    beds: Vec<(Entity, &'a GroundBed)>,
    base: GroundResource,
    exclude: Option<Entity>,
    origin: DVec3,
    crashes: Option<&'a CrashLog>,
}

impl<'a> WorldGround<'a> {
    /// Sol de `world`, vu par `vehicle` (qui ne se heurte pas lui-même).
    #[must_use]
    pub fn new(world: &'a World, vehicle: Option<Entity>) -> Self {
        Self {
            world,
            physics: world.get_resource::<Physics3d>(),
            column: None,
            terrains: world.get_resource::<se_terrain::TerrainSolids>(),
            wind: world.get_resource::<se_wind::WindField>(),
            basins: world.get_resource::<se_liquid::Basins>(),
            puddles: world.get_resource::<Puddles>(),
            beds: all::<GroundBed>(world),
            base: GroundResource::of(world),
            exclude: vehicle,
            origin: DVec3::ZERO,
            crashes: None,
        }
    }

    /// Eau de la scène à la verticale de (x, z).
    fn water(&self, x: f32, z: f32) -> Option<se_liquid::FlowSample> {
        let (x, z) = self.place(x, z);
        self.basins?
            .surface_exactly(DVec3::new(x, f64::from(SKY), z))
    }

    /// Point du monde d'où ce sol est mesuré.
    pub(crate) fn start(&self) -> DVec3 {
        self.origin
    }

    /// Hauteur et revêtement de ce que la pluie touche en premier en (x, z).
    pub(crate) fn top(&self, x: f32, z: f32) -> (f32, Surface) {
        let height = (self.hit(x, z, DEPTH, 2.0 * DEPTH, solid_layers()))
            .map_or_else(|| self.floor(x, z), |h| h.point.y);
        (height, self.surface_from(x, z, height))
    }

    /// Fond de l'eau de la scène en (x, z), sauf si le sol de repli connaît lui-même cette eau :
    /// une île de course sait où elle sort de la mer.
    fn bed(&self, x: f32, z: f32) -> Option<f32> {
        let sample = self.water(x, z)?;
        let (x, z) = self.in_base(x, z);
        self.base
            .ground
            .water_level(x as f32, z as f32)
            .is_none()
            .then_some(sample.bed)
    }

    /// Sans terrain : le fond de l'eau, sinon le sol de repli.
    fn floor(&self, x: f32, z: f32) -> f32 {
        self.bed(x, z).unwrap_or_else(|| {
            let (x, z) = self.in_base(x, z);
            read_between(x, z, |x, z| self.base.ground.height(x, z))
        })
    }

    /// Le même sol, mesuré depuis un point proche de `position` : exact même à 100 km du
    /// centre (phase 113).
    #[must_use]
    pub fn around(world: &'a World, vehicle: Option<Entity>, position: DVec3) -> Self {
        Self {
            origin: near_origin(position),
            ..Self::new(world, vehicle)
        }
    }

    /// Le même sol, pour le pas entier d'un véhicule d'envergure `size` (m) : les solides à sa
    /// portée sont cherchés une fois, puis chacun de ses rayons ne lit que ceux-là. Le résultat
    /// est le même, il coûte moins cher.
    #[must_use]
    pub fn for_step(self, state: &VehicleState, size: f32, dt: f32) -> Self {
        let at = state.seen_from(self.origin).position;
        // Deux fois le trajet prévu : la vitesse change pendant le pas.
        let reach = size + 2.0 * state.velocity.length() * dt + 2.0;
        let filter = self.filter(solid_layers());
        let column = (at.is_finite() && reach < WIDEST)
            .then(|| self.physics.map(|p| p.column(at, reach, &filter)))
            .flatten();
        Self { column, ..self }
    }

    /// Vrai si la caisse `body` ne peut rien toucher du monde physique pendant ce trajet.
    fn is_clear(&self, body: &Placed<'_>, delta: Vec3) -> bool {
        let (Some(column), Some(shape)) = (&self.column, body.hull.around()) else {
            return false;
        };
        let filter = self.walls();
        column.is_clear(shape, (body.position, body.rotation), delta, &filter)
    }

    /// Le même sol, qui note les chocs contre les murs dans `log`.
    #[must_use]
    pub fn noting(self, log: &'a CrashLog) -> Self {
        Self {
            crashes: Some(log),
            ..self
        }
    }

    /// Coordonnées (x, z) dans le monde.
    fn place(&self, x: f32, z: f32) -> (f64, f64) {
        (self.origin.x + f64::from(x), self.origin.z + f64::from(z))
    }

    /// Coordonnées (x, z) vues par le sol de repli, qui a sa propre origine.
    fn in_base(&self, x: f32, z: f32) -> (f64, f64) {
        let (x, z) = self.place(x, z);
        let origin = self.base.ground.origin();
        (x - origin.x, z - origin.z)
    }

    /// Les coordonnées du monde, arrondies : assez pour un revêtement ou un lac.
    fn round(&self, x: f32, z: f32) -> (f32, f32) {
        let (x, z) = self.place(x, z);
        (x as f32, z as f32)
    }

    /// Notre origine, vue par le sol de repli.
    fn shift(&self) -> Vec2 {
        let (x, z) = self.in_base(0.0, 0.0);
        Vec2::new(x as f32, z as f32)
    }

    fn in_world<'b>(&self, body: &Placed<'b>) -> Placed<'b> {
        let shift = self.shift();
        body.moved(Vec3::new(shift.x, 0.0, shift.y))
    }

    fn filter(&self, layers: CollisionMask) -> QueryFilter3d {
        QueryFilter3d {
            layers,
            fixed_only: true,
            exclude: self.exclude,
            origin: self.origin,
            hard_only: false,
        }
    }

    /// Ce qui arrête une caisse : tout sauf le sable, la neige et la boue, dont
    /// [`crate::soft`] calcule la résistance.
    fn walls(&self) -> QueryFilter3d {
        self.filter(solid_layers()).hard()
    }

    fn hit(
        &self,
        x: f32,
        z: f32,
        from: f32,
        depth: f32,
        layers: CollisionMask,
    ) -> Option<RayHit3d> {
        let (at, filter) = (Vec3::new(x, from, z), self.filter(layers));
        let mut hit = match &self.column {
            Some(column) if column.holds(at, 0.0, &filter) => {
                column.ground_below(at, depth, &filter)
            }
            _ => self.physics?.ground_below(at, depth, &filter),
        }?;
        // Le maillage d'un sol meuble a un tick de retard : l'ornière du tick d'avant n'y est pas
        // encore, et une voiture rapide roulerait sur la neige qu'elle vient d'écraser.
        if let Some((_, bed)) = self.beds.iter().find(|(e, _)| *e == hit.entity)
            && let Some(top) = bed.height(self.origin + hit.point.as_dvec3())
        {
            hit.point.y = (top - self.origin.y) as f32;
        }
        Some(hit)
    }
}

/// Pas (m) du repère d'un véhicule loin du centre. Une voiture réaliste avance de moins d'un
/// millimètre par sous-pas : à 500 m de l'origine, l'arrondi de chacun s'accumulerait (2 mm par
/// seconde de virage).
const NEAR_STEP: f64 = 16.0;

/// Origine tout près de `position`, zéro près du centre du monde comme [`local_origin`].
fn near_origin(position: DVec3) -> DVec3 {
    if local_origin(position) == DVec3::ZERO {
        return DVec3::ZERO;
    }
    (position.with_y(0.0) / NEAR_STEP).round() * NEAR_STEP
}

/// Couches sur lesquelles un véhicule roule et contre lesquelles il bute.
fn solid_layers() -> CollisionMask {
    CollisionMask::of(&[
        CollisionLayer::Object,
        CollisionLayer::Terrain,
        CollisionLayer::Building,
    ])
}

impl Ground for WorldGround<'_> {
    fn origin(&self) -> DVec3 {
        self.origin
    }

    fn crash_log(&self) -> Option<&CrashLog> {
        self.crashes
    }

    /// Sans altitude de référence, seul le terrain compte (pas le toit des bâtiments).
    fn height(&self, x: f32, z: f32) -> f32 {
        let terrain = CollisionMask::of(&[CollisionLayer::Terrain]);
        self.hit(x, z, DEPTH, 2.0 * DEPTH, terrain)
            .map_or_else(|| self.floor(x, z), |h| h.point.y)
    }

    fn height_from(&self, x: f32, z: f32, level: f32) -> f32 {
        let fallback = || {
            self.bed(x, z).unwrap_or_else(|| {
                let (x, z) = self.in_base(x, z);
                read_between(x, z, |x, z| self.base.ground.height_from(x, z, level))
            })
        };
        let Some(hit) = self
            .hit(x, z, level + STEP_UP, DEPTH, solid_layers())
            .or_else(|| self.hit(x, z, level + STEEP_UP, STEEP_UP, solid_layers()))
        else {
            return fallback();
        };
        if hit.layer == CollisionLayer::Terrain {
            return hit.point.y;
        }
        // Posé sur un objet ou un plancher : le sol de repli ne compte que s'il n'y a pas de
        // vrai terrain dessous.
        let terrain = CollisionMask::of(&[CollisionLayer::Terrain]);
        if self.hit(x, z, hit.point.y, DEPTH, terrain).is_some() {
            hit.point.y
        } else {
            hit.point.y.max(fallback())
        }
    }

    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        // Étendues d'eau et eau qui coule de la scène, vagues comprises (phase 161).
        if let Some(sample) = self.water(x, z) {
            return Some(sample.surface);
        }
        let (wx, wz) = self.round(x, z);
        self.terrains.and_then(|t| t.water_at(wx, wz)).or_else(|| {
            let (x, z) = self.in_base(x, z);
            self.base.ground.water_level(x as f32, z as f32)
        })
    }

    fn water_levels(&self, centre: Vec2, points: &[Vec2], out: &mut [Option<f32>]) {
        let (x, z) = self.place(centre.x, centre.y);
        let mut from = [Vec2::ZERO; 16];
        if let Some(basins) = self.basins
            && let Some(from) = from.get_mut(..points.len())
        {
            for (f, p) in from.iter_mut().zip(points) {
                *f = *p - centre;
            }
            basins.levels(DVec3::new(x, f64::from(SKY), z), from, out);
        } else {
            out.fill(None);
        }
        for (p, out) in points.iter().zip(out) {
            if out.is_none() {
                *out = self.water_level(p.x, p.y);
            }
        }
    }

    fn wind(&self, p: Vec3) -> Vec3 {
        self.wind
            .map_or(Vec3::ZERO, |field| field.mean_at(p + self.origin.as_vec3()))
    }

    fn current(&self, p: Vec3) -> Vec3 {
        self.water(p.x, p.z)
            .map_or(Vec3::ZERO, |s| Vec3::new(s.velocity.x, 0.0, s.velocity.y))
    }

    /// Température moyenne de la saison en climat tempéré ; il gèle quand il neige.
    fn warmth(&self, _: Vec3) -> f32 {
        if let Some(sky) = only::<LivingSky>(self.world) {
            return sky.temperature - 15.0;
        }
        only::<Environment>(self.world).map_or(0.0, |e| {
            let season: f32 = match e.season {
                Season::Spring | Season::Autumn => -3.0,
                Season::Summer => 6.0,
                Season::Winter => -13.0,
            };
            if e.weather == Weather::Snow {
                season.min(-18.0)
            } else {
                season
            }
        })
    }

    fn icing(&self, at: Vec3) -> f32 {
        // Ciel vivant : la pluie et les nuages sont en un lieu, pas partout.
        if let (Some(sky), Some(env)) = (
            only::<LivingSky>(self.world),
            only::<Environment>(self.world),
        ) {
            let (x, z) = (
                self.origin.x + f64::from(at.x),
                self.origin.z + f64::from(at.z),
            );
            let here = SkyNow::new(sky, env).sample(x, z);
            return match (here.rain > 0.1, here.snowing) {
                (true, false) => 1.0,
                (true, true) => 0.6,
                _ if env.weather == Weather::Fog => 0.4,
                _ => 0.0,
            };
        }
        only::<Environment>(self.world).map_or(0.0, |e| match e.weather {
            Weather::Cloudless | Weather::Clear | Weather::Cloudy => 0.0,
            Weather::Fog => 0.4,
            Weather::Snow => 0.6,
            Weather::Rain | Weather::Storm => 1.0,
        })
    }

    fn puddle(&self, at: Vec3) -> Option<se_sky::Puddle> {
        self.puddles?.at(self.origin + at.as_dvec3())
    }

    fn soft(&self, at: Vec3) -> Option<se_grains::Footing> {
        let at = self.origin + at.as_dvec3();
        self.beds.iter().find_map(|(_, b)| b.footing(at))
    }

    fn earth(&self, at: Vec3) -> Option<(&'static Earth, f32)> {
        let place = self.origin + at.as_dvec3();
        for (_, bed) in &self.beds {
            let top = bed.height(place);
            let found = bed.bed.footing(bed.local(place)).zip(top);
            if let Some((soft, top)) = found.filter(|(f, _)| f.deep > 0.01) {
                let top = (top - self.origin.y) as f32;
                // Les dents peuvent être loin dedans ou juste au-dessus.
                if top - at.y < soft.deep + 1.0 && at.y - top < 0.5 {
                    return Some((loose(soft.kind), top));
                }
            }
        }
        let terrains = self.terrains?;
        let (x, z) = self.round(at.x, at.z);
        let at = Vec3::new(x, at.y, z);
        let land = terrains.terrain_at(at.x, at.z)?;
        let above = at + Vec3::Y;
        let top = terrains.ground_below(above.x, above.y, above.z)?;
        // Un pont ou une dalle posés dessus ne se creusent pas.
        if (top - at.y).abs() > 0.5 {
            return None;
        }
        let soil = earth(terrains.layer_of(land, at.x, at.z).unwrap_or("dirt"))?;
        let wear = self.world.get::<se_terrain::TerrainWear>(land);
        Some((soil, terrains.ground_now(land, wear, above)?))
    }

    fn surface(&self, x: f32, z: f32) -> Surface {
        self.surface_from(x, z, DEPTH)
    }

    fn surface_from(&self, x: f32, z: f32, level: f32) -> Surface {
        let hit = self.hit(x, z, level + STEP_UP, DEPTH, solid_layers());
        if !self.beds.is_empty()
            && let Some(soft) = hit
                .as_ref()
                .and_then(|h| self.soft(Vec3::new(x, h.point.y, z)))
        {
            return match soft.kind {
                SoilKind::Sand => Surface::Sand,
                SoilKind::Snow => Surface::Snow,
                SoilKind::Mud => Surface::Dirt,
            };
        }
        let on_terrain = hit.is_none_or(|h| h.layer == CollisionLayer::Terrain);
        if on_terrain {
            let (x, z) = self.round(x, z);
            if let Some(layer) = self.terrains.and_then(|t| t.layer_at(x, z)) {
                return Surface::of_material(&layer).unwrap_or_default();
            }
        }
        // Un sol fait de modèles posés sur la couche « terrain » donne son matériau.
        if let Some(material) = hit.and_then(|h| self.world.get::<RealMaterial>(h.entity)) {
            return Surface::of_material(&material.material).unwrap_or_default();
        }
        let (x, z) = self.in_base(x, z);
        self.base.ground.surface_from(x as f32, z as f32, level)
    }

    fn push_out_from(&self, center: Vec2, radius: f32, level: f32) -> Vec2 {
        let (x, z) = self.in_base(center.x, center.y);
        let there = Vec2::new(x as f32, z as f32);
        let center = center + (self.base.ground.push_out_from(there, radius, level) - there);
        let Some(physics) = self.physics else {
            return center;
        };
        let at = Vec3::new(center.x, level + CLEARANCE + radius, center.y);
        let shape = ColliderShape3d::Sphere { radius };
        let filter = self.walls();
        let out = physics.push_out(&shape, at, Quat::IDENTITY, WALKABLE_Y, &filter);
        Vec2::new(out.x, out.z)
    }

    fn touch(&self, body: &Placed<'_>) -> Option<Wall> {
        let base = self.base.ground.touch(&self.in_world(body)).map(|w| Wall {
            at: w.at - self.shift(),
            ..w
        });
        let physics = self.physics.filter(|_| !self.is_clear(body, Vec3::ZERO));
        let here = physics.and_then(|physics| {
            let wall = physics.wall_contact(
                body.hull.around()?,
                &|| body.hull.solids(body.lost),
                (body.position, body.rotation),
                WALKABLE_Y,
                &self.walls(),
            )?;
            Some(Wall {
                push: Vec2::new(wall.push.x, wall.push.z),
                at: Vec2::new(wall.point.x, wall.point.z),
            })
        });
        match (base, here) {
            (Some(a), Some(b)) => Some(if a.push.length_squared() > b.push.length_squared() {
                a
            } else {
                b
            }),
            (a, b) => a.or(b),
        }
    }

    fn sweep_body(&self, body: &Placed<'_>, delta: Vec3) -> Option<(f32, Wall)> {
        let base = self
            .base
            .ground
            .sweep_body(&self.in_world(body), delta)
            .map(|(t, w)| {
                let at = w.at - self.shift();
                (t, Wall { at, ..w })
            });
        let physics = self.physics.filter(|_| !self.is_clear(body, delta));
        let here = physics.and_then(|physics| {
            let filter = self.walls();
            let sweep = |shape: &SolidShape, delta: Vec3| {
                let from = (body.position, body.rotation);
                physics.sweep_to_wall(shape, from, delta, WALKABLE_Y, &filter)
            };
            // Toute la caisse d'abord : presque toujours, la route est libre.
            sweep(body.hull.around()?, delta)?;
            let parts = body.hull.solids(body.lost);
            let hit = parts
                .iter()
                .filter_map(|part| sweep(part, delta))
                .min_by(|a, b| a.fraction.total_cmp(&b.fraction))?;
            let push = Vec2::new(hit.normal.x, hit.normal.z).normalize_or_zero();
            let at = Vec2::new(hit.point.x, hit.point.z);
            Some((hit.fraction, Wall { push, at }))
        });
        match (base, here) {
            (Some(a), Some(b)) => Some(if a.0 < b.0 { a } else { b }),
            (a, b) => a.or(b),
        }
    }

    fn rails(&self) -> &[std::sync::Arc<Rail>] {
        self.world.get_resource::<Rails>().map_or(&[], |r| &r.0)
    }

    fn sweep(&self, from: Vec3, delta: Vec3, radius: f32) -> Option<(f32, Vec3)> {
        let shape = ColliderShape3d::Sphere { radius };
        let at = from + Vec3::Y * (CLEARANCE + radius);
        let filter = self.walls();
        let hit = self
            .physics?
            .sweep(&shape, at, Quat::IDENTITY, delta, &filter)?;
        (hit.normal.y.abs() <= WALKABLE_Y && hit.normal.dot(delta) < 0.0)
            .then_some((hit.fraction, hit.normal))
    }
}

/// Masse (kg) d'un véhicule de cette sorte, conducteur compris : sert aux chocs.
#[must_use]
pub fn mass(kind: VehicleKind) -> f32 {
    match kind {
        VehicleKind::Car => 1400.0,
        VehicleKind::Moto => 220.0,
        VehicleKind::Boat => 1200.0,
        VehicleKind::Plane => 900.0,
        VehicleKind::Horse => 500.0,
        VehicleKind::Helicopter => 1000.0,
        VehicleKind::Submarine => 24_000.0,
        VehicleKind::Spaceship => 5000.0,
        VehicleKind::Train => 80_000.0,
        VehicleKind::Aerostat => 600.0,
    }
}

/// Bas et haut de la carrosserie autour de la position du véhicule (m).
fn body_span(params: &VehicleParams) -> (f32, f32) {
    match params {
        VehicleParams::Car(p) => (0.25 - p.ride_height, 1.5 - p.ride_height),
        VehicleParams::RealCar(p) => (0.25 - p.ride_height, p.height - p.ride_height),
        VehicleParams::Moto(p) => (0.2 - p.ride_height, 1.2 - p.ride_height),
        VehicleParams::Boat(p) => (-p.draft, 1.0),
        VehicleParams::Plane(p) => (0.3 - p.gear_height, 1.2),
        VehicleParams::Horse(_) => (0.3, 1.7),
        VehicleParams::Built(b) => b.body_height(),
    }
}

/// Forme de collision par défaut : une boîte de la longueur et de la largeur du véhicule,
/// dont le bas laisse passer un trottoir.
#[must_use]
pub fn default_collider(params: &VehicleParams) -> Collider3d {
    let (bottom, top) = body_span(params);
    // Le fuselage seul : les ailes d'un avion passent au-dessus des petits objets.
    let width = match params {
        VehicleParams::Plane(_) => 1.4,
        VehicleParams::Built(b) => b.body_width().max(0.2),
        _ => params.width().max(0.4),
    };
    Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(width, (top - bottom).max(0.2), params.length().max(0.5)) * 0.5,
    })
    .in_layer(CollisionLayer::Vehicle)
    .at_offset(Vec3::Y * (top + bottom) * 0.5)
}

/// D'où vient l'enveloppe d'un véhicule : recalculée dès que cela change.
#[derive(Component, Debug, Clone, PartialEq)]
struct HullSource {
    model: String,
    scale: Vec3,
    kind: VehicleKind,
    /// Bas de la caisse, d'après la garde au sol déclarée.
    lowest: f32,
    /// Avant et arrière écrasés, au pas de [`CRUSH_STEP`].
    lost: (f32, f32),
    date: Option<SystemTime>,
}

/// Une tôle écrasée de moins que cela (m) ne change pas la forme que les objets heurtent.
const CRUSH_STEP: f32 = 0.04;

/// Ticks avant de regarder si un modèle a été réexporté.
#[derive(Resource, Default)]
struct HullClock {
    ticks: u32,
    dates: BTreeMap<String, Option<SystemTime>>,
}

/// Ticks entre deux lectures de la date des modèles.
const LOOK_AGAIN: u32 = 40;

/// Enveloppe de `entity`, ou la boîte de ses dimensions déclarées s'il n'en a pas.
#[must_use]
pub fn hull_of(world: &World, entity: Entity, params: &VehicleParams) -> VehicleHull {
    world
        .get::<VehicleHull>(entity)
        .cloned()
        .unwrap_or_else(|| VehicleHull::of_params(params))
}

/// Forme de collision tirée du modèle, pour les véhicules nouveaux ou dont le modèle change.
/// Vrai si un véhicule n'a pas encore de corps ou de forme.
fn refresh_hulls(world: &mut World) -> bool {
    let mut clock = std::mem::take(&mut *world.get_resource_or_insert_with(HullClock::default));
    clock.ticks += 1;
    if clock.ticks >= LOOK_AGAIN {
        clock = HullClock::default();
    }
    let mut todo = Vec::new();
    let mut bare = false;
    kept::<
        (
            Entity,
            &Vehicle,
            Option<&Model3d>,
            Option<&Transform3d>,
            Option<&VehicleHull>,
            Option<&HullSource>,
            Option<&VehicleState>,
            (Has<Collider3d>, Has<RigidBody3d>),
        ),
        (),
        _,
    >(world, |query, world| {
        for (entity, vehicle, model, place, hull, source, state, solid) in query.iter(world) {
            bare |= solid != (true, true);
            // Écrite à la main : on n'y touche pas.
            if source.is_none() && hull.is_some_and(|h| h.model.is_empty()) {
                continue;
            }
            let path = model.map_or("", |m| m.model.as_str());
            let date = match clock.dates.get(path) {
                Some(date) => *date,
                None => *clock
                    .dates
                    .entry(path.to_owned())
                    .or_insert(crate::hull::model_date(path)),
            };
            let (scale, kind) = (place.map_or(Vec3::ONE, |t| t.scale), vehicle.kind());
            let lowest = body_span(&vehicle.params).0;
            let lost = state.map_or((0.0, 0.0), |s| {
                let (front, rear) = crushed(&vehicle.params, s);
                let step = |v: f32| (v / CRUSH_STEP).floor() * CRUSH_STEP;
                (step(front), step(rear))
            });
            if let Some(s) = source
                && (s.date, s.scale, s.kind, s.lowest, s.lost) == (date, scale, kind, lowest, lost)
                && s.model == path
            {
                continue;
            }
            let now = HullSource {
                model: path.to_owned(),
                scale,
                kind,
                lowest,
                lost,
                date,
            };
            todo.push((entity, vehicle.params.clone(), now));
        }
    });
    *world.get_resource_or_insert_with(HullClock::default) = clock;
    for (entity, params, source) in todo {
        let hull = VehicleHull::of_model(&source.model, &params, source.scale);
        let mut e = world.entity_mut(entity);
        // Une forme choisie par l'auteur reste ; celle du moteur suit le modèle.
        let ours = e.get::<Collider3d>().is_none_or(|c| {
            *c == default_collider(&params)
                || e.get::<VehicleHull>().is_some_and(|h| {
                    let lost = e.get::<HullSource>().map_or((0.0, 0.0), |s| s.lost);
                    *c == h.collider(lost)
                })
        });
        let shape = hull
            .as_ref()
            .map_or_else(|| default_collider(&params), |h| h.collider(source.lost));
        // Réécrire la même forme referait le corps et ses contacts en plein choc.
        if ours && e.get::<Collider3d>() != Some(&shape) {
            e.insert(shape);
        }
        match hull {
            Some(hull) if e.get::<VehicleHull>() != Some(&hull) => {
                e.insert(hull);
            }
            Some(_) => {}
            None => {
                e.remove::<VehicleHull>();
            }
        }
        e.insert(source);
    }
    bare
}

/// Donne aux véhicules un corps cinématique et une forme de collision, tirée de leur modèle.
pub fn ensure_vehicle_bodies(world: &mut World) {
    if !refresh_hulls(world) {
        return;
    }
    let bare: Vec<(Entity, Collider3d)> = world
        .query_filtered::<(Entity, &Vehicle, Option<&VehicleHull>), Without<Collider3d>>()
        .iter(world)
        .map(|(e, v, hull)| {
            let shape =
                hull.map_or_else(|| default_collider(&v.params), |h| h.collider((0.0, 0.0)));
            (e, shape)
        })
        .collect();
    for (entity, collider) in bare {
        world.entity_mut(entity).insert(collider);
    }
    let still: Vec<Entity> = world
        .query_filtered::<Entity, (With<Vehicle>, Without<RigidBody3d>)>()
        .iter(world)
        .collect();
    for entity in still {
        world
            .entity_mut(entity)
            .insert(RigidBody3d::new(BodyKind::Kinematic));
    }
    let weightless: Vec<(Entity, f32)> = world
        .query_filtered::<(Entity, &Vehicle), Without<KinematicMass>>()
        .iter(world)
        .map(|(e, v)| (e, v.params.mass()))
        .collect();
    for (entity, mass) in weightless {
        world.entity_mut(entity).insert(KinematicMass(mass));
    }
}

/// Ce qu'un choc avec des objets mobiles ou cassés fait à un véhicule.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Recoil {
    /// Changement de vitesse (m/s).
    pub change: Vec3,
    /// Énergie (J) que le choc mou contre les objets poussés a dissipée, dans la carrosserie et
    /// dans ces objets. Celle qui a brisé ou plié le décor n'y est pas.
    pub energy: f32,
}

/// Effet du choc `felt` sur un véhicule de masse `mass` : il ralentit, sans jamais repartir en
/// arrière.
///
/// La physique pousse les objets comme si le véhicule avait une masse infinie. Une impulsion `J`
/// à la vitesse `v` dit donc la masse `M = J / v` mise en route ; la quantité de mouvement
/// partagée laisse au véhicule `v m / (m + M)`.
#[must_use]
pub fn recoil(velocity: Vec3, felt: &Reaction, mass: f32) -> Recoil {
    let mass = mass.max(1.0);
    let flat = |a: Vec3| Vec3::new(a.x, 0.0, a.z);
    let start = flat(velocity);
    // Élan déjà compté avec la vraie masse : il s'ajoute tel quel, jusqu'à l'arrêt.
    let broken = flat(felt.broken) / mass;
    let into = -start.dot(broken.normalize_or_zero());
    let broken = broken.clamp_length_max(into.max(0.0));
    let start = start + broken;
    let pushed = flat(felt.pushed) / mass;
    let into = -start.dot(pushed.normalize_or_zero());
    if into <= 0.0 {
        return Recoil {
            change: broken,
            energy: 0.0,
        };
    }
    let pushed = pushed / (1.0 + pushed.length() / into);
    Recoil {
        change: broken + pushed,
        energy: 0.5 * mass * into * pushed.length(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blow(pushed: Vec3, broken: Vec3) -> Reaction {
        let mut felt = Reaction::default();
        (felt.pushed, felt.broken) = (pushed, broken);
        felt
    }

    /// Choc mou contre un objet libre : la quantité de mouvement se partage.
    #[test]
    fn a_car_shares_its_momentum_and_never_goes_back() {
        let v = Vec3::new(0.0, 0.0, -20.0);
        for other in [10.0, 1400.0, 1e7] {
            let felt = blow(Vec3::Z * (other * 20.0), Vec3::ZERO);
            let out = recoil(v, &felt, 1400.0);
            let expected = -20.0 * 1400.0 / (1400.0 + other);
            assert!(
                ((v + out.change).z - expected).abs() < 1e-3,
                "{other} : {out:?}"
            );
            // Énergie perdue par les deux corps ensemble.
            let lost = 0.5 * 1400.0 * other / (1400.0 + other) * 400.0;
            assert!((out.energy / lost - 1.0).abs() < 1e-3, "{out:?}");
        }
        // Ce qui a brisé un objet est déjà compté juste, et s'arrête à zéro.
        let felt = blow(Vec3::ZERO, Vec3::Z * (1400.0 * 5.0));
        assert!((recoil(v, &felt, 1400.0).change.z - 5.0).abs() < 1e-4);
        let felt = blow(Vec3::ZERO, Vec3::Z * 1e6);
        assert!((recoil(v, &felt, 1400.0).change.z - 20.0).abs() < 1e-4);
    }
}
