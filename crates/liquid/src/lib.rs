//! Liquides réels en mouvement (phase 153) : flottaison, traînée, cuves et objets mouillés.
//!
//! Rien n'est réglé à la main : la poussée vient de la densité du liquide et du volume
//! réellement immergé, la traînée et l'écoulement de sa viscosité (données de `se_matter`).
//!
//! Le système tourne **avant** la physique 3D et lui donne des forces ([`ExternalForce3d`]) :
//! contacts, joints et sommeil restent à `rapier3d`. L'état vit dans l'ECS ([`se_ecs::Water`],
//! [`se_ecs::LiquidTank`], [`se_ecs::WetFilm`]) ; [`LiquidReport`] ne sert qu'à l'observer.
//!
//! Phase 161 : l'eau qui coule ([`flow`]) est une hauteur de liquide par case, en nombres entiers,
//! donc sans perte et identique sur toutes les machines ; les petits volumes sont des gouttes
//! ([`LiquidDrops`]). Le serveur calcule et envoie ce qui change ([`stream`]).
//!
//! Limites : une hauteur par case, donc pas d'eau sur deux étages au même endroit ni de vague qui
//! s'enroule ; un seul liquide par étendue ; les liquides d'une cuve se superposent sans se
//! mélanger ; la tension de surface ne retient pas les gouttes à la sortie d'un tube.

// Le client navigateur ne reçoit pas encore l'eau qui coule (module `stream`).
#![cfg_attr(target_arch = "wasm32", expect(dead_code))]

mod authoring;
mod body;
pub mod bulk;
mod drops;
mod flow;
mod flow_authoring;
mod geometry;
mod ripples;
mod river;
mod sea;
mod sea_authoring;
mod slosh;
mod tank;
mod waves;
mod wetting;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{DVec2, DVec3, Quat, Vec2, Vec3, Vec3Swizzles as _};
use se_core::{Engine, FixedStep};
use se_ecs::entity::Entity;
use se_ecs::query::{Or, QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{
    ComponentRegistry, EntityId, Environment, LiquidFlow, LiquidSource, LiquidTank, Transform3d,
    Water, WaterKind, WetFilm,
};
use se_matter::{Fluid, Library, PipeFlow};
use se_physics::{
    BodyKind, CharacterWater, Collider3d, ColliderShape3d, ExternalForce3d, ImposedDrag, Physics3d,
    Physics3dConfig, Polyhedron, RigidBody3d,
};
use se_sea::{Point, SeaNow};
use serde::Serialize;

pub use authoring::{
    OutletRequest, Plan, Pour, SurfaceRequest, TankRequest, describe_optics, describe_state,
    surface_command, tank_command,
};
pub use body::{Immersion, LiquidSlice, apply_liquid};
pub use drops::{
    Dressed, Droplet, LiquidDetail, LiquidDrops, LiquidEye, MAX_DROPS, OpenLip, Shown, SkinDresser,
    ThreadPoint, open_lips,
};
#[cfg(any(not(target_arch = "wasm32"), target_os = "wasi"))]
pub use flow::stream;
pub use flow::{
    Carrying, Edge, FlowField, FlowGrid, FlowSample, FlowSheet, FlowView, Flowing, Ledger,
    MAX_SIDE, PATCH_SIDE, Patch, PatchKey, SOILS, SiltVolumes, Soil, Swell, Wet, carrying,
    murk_share,
};
pub use flow_authoring::{
    EdgesRequest, FlowGround, FlowRequest, GateRequest, SourceRequest, SpillRequest, describe_cost,
    describe_drops, describe_flows, flow_command, gate_command, source_command, spill_command,
};
pub use geometry::{Cut, Solid};
pub use ripples::{RIPPLE_SIDE, TankRipples};
pub use river::{river_cell, river_pieces};
pub use sea::{prepare_seas, sea_key, sea_now};
pub use sea_authoring::{SeaRequest, describe_sea, sea_command};
pub use slosh::OpenVessel;
pub use tank::{TankChange, step_tank};
pub use waves::{WavePoint, Waves};

/// Vitesses (m/s, rad/s) sous lesquelles un objet plongé est immobile.
const STILL: (f32, f32) = (0.002, 0.005);
/// Vent d'une scène sans `Environment`, celui du ciel par défaut (m/s).
const DEFAULT_WIND: Vec2 = Vec2::new(2.0, 1.0);

/// Objet touché par un liquide au dernier tick.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WetBody {
    /// Objet.
    pub id: Option<EntityId>,
    /// Étendue d'eau ou cuve.
    pub inside: Option<EntityId>,
    /// Part du volume sous la surface, de 0 à 1.
    pub submerged: f32,
    /// Densité de l'objet (kg/m³).
    pub density: f32,
    /// Poussée d'Archimède (N).
    pub buoyancy: f32,
    /// Vitesse (m/s).
    pub speed: f32,
}

/// Écoulement d'une cuve au dernier tick.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TankFlow {
    /// Cuve.
    pub id: Option<EntityId>,
    /// Liquide qui sort.
    pub liquid: String,
    /// Écoulement dans le tube.
    pub flow: PipeFlow,
}

/// Ressource d'observation, refaite à chaque tick.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize)]
pub struct LiquidReport {
    /// Objets au contact d'un liquide.
    pub bodies: Vec<WetBody>,
    /// Cuves qui coulent.
    pub flows: Vec<TankFlow>,
    /// Liquides demandés mais introuvables, avec le remède.
    pub problems: Vec<String>,
}

/// Bibliothèque et fluides déjà lus, plus le registre pour changer la matière d'un objet.
#[derive(Resource, Default)]
struct Cache {
    registry: ComponentRegistry,
    library: Option<Library>,
    fluids: BTreeMap<String, Result<Fluid, String>>,
    shapes: Shapes,
}

/// Solides déjà calculés des formes sans formule directe : refaits si la forme ou l'échelle
/// change.
type Shapes = BTreeMap<Entity, (ColliderShape3d, Vec3, Option<Polyhedron>)>;

impl Cache {
    fn refresh(&mut self, world: &World) {
        let changed = world
            .get_resource_ref::<se_command::MatterLibrary>()
            .is_some_and(|l| se_ecs::change_detection::DetectChanges::is_changed(&l));
        if self.library.is_none() || changed {
            self.fluids.clear();
            self.library = se_command::MatterLibrary::of(world).ok();
        }
    }

    fn fluid(&mut self, name: &str) -> Result<Fluid, String> {
        if let Some(known) = self.fluids.get(name) {
            return known.clone();
        }
        let found = self
            .library
            .as_ref()
            .ok_or_else(|| "bibliothèque de matériaux illisible".to_owned())
            .and_then(|l| l.fluid(name).map_err(|e| e.to_string()));
        self.fluids.insert(name.to_owned(), found.clone());
        found
    }
}

/// Une étendue d'eau ou une cuve, prête pour le calcul.
#[derive(Clone)]
struct Basin {
    id: Option<EntityId>,
    /// Place exacte : le bord d'un lac loin du centre du monde est au même endroit (phase 113).
    center: DVec3,
    half: [f32; 2],
    bottom: f32,
    /// Hauteur maximale où un objet est encore « dans » ce bassin.
    top: f32,
    tank: bool,
    /// Du fond vers la surface : (haut de la couche, nom du liquide, fluide).
    layers: Vec<(f32, Fluid)>,
    current: Vec3,
    /// Pente de la surface (X, Z) : l'eau pousse vers le bas de la vague.
    slope: Vec3,
    /// Houle d'une mer ou d'un lac.
    waves: Option<Heave>,
    /// Eau calculée case par case : un corps y fait des vagues.
    flowing: bool,
}

/// Ce qui agite une étendue au niveau fixe.
#[derive(Clone)]
enum Heave {
    /// Hauteur réglée à la main.
    Set(Waves),
    /// Mer réelle (phase 196).
    Sea(Arc<SeaNow>),
}

impl Heave {
    fn at(&self, p: DVec2) -> Point {
        match self {
            Self::Set(waves) => {
                let here = waves.at(p.as_vec2());
                Point {
                    rise: here.rise,
                    slope: here.slope,
                    velocity: here.velocity,
                    // Le mouvement s'éteint avec la profondeur : e⁻ᵏᶻ pour une vague de 20 m.
                    fade: std::f32::consts::TAU / 20.0,
                    breaking: 0.0,
                }
            }
            Self::Sea(sea) => sea.at(p),
        }
    }
}

/// Instant affiché par un client (s) : ses vagues sont alors celles du serveur. Absent, c'est
/// le tick du moteur.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct WaterClock(pub f64);

/// Liquides de la scène au dernier tick, pour les corps qui ne sont pas des entités simples
/// (débris, corps mous).
#[derive(Resource, Default, Clone)]
pub struct Basins(Arc<Pools>);

#[derive(Default)]
struct Pools {
    /// Cuves puis étendues au niveau fixe.
    still: Vec<Basin>,
    /// Étendues qui coulent.
    flows: Vec<Stream>,
}

/// Étendue qui coule et son liquide.
struct Stream {
    entity: Option<Entity>,
    id: Option<EntityId>,
    fluid: Fluid,
    water: Sheet,
}

/// Eau d'une étendue : calculée ici, ou reçue du serveur.
enum Sheet {
    Grid(FlowView),
    Received(FlowSheet),
}

impl Sheet {
    fn sample(&self, p: Vec3) -> Option<FlowSample> {
        match self {
            Self::Grid(view) => view.sample(p),
            Self::Received(sheet) => sheet.sample(p),
        }
    }
}

impl Stream {
    /// L'eau autour de `p`, comme un petit bassin.
    fn around(&self, p: Vec3) -> Option<Basin> {
        self.basin(p, self.water.sample(p)?)
    }

    /// L'eau autour d'un corps qui y prend de la place.
    fn around_body(&self, solid: &Solid) -> Option<Basin> {
        let sample = match &self.water {
            Sheet::Grid(view) => view.around(solid),
            Sheet::Received(sheet) => sheet.sample(solid.center),
        };
        self.basin(solid.center, sample?)
    }

    fn basin(&self, p: Vec3, sample: FlowSample) -> Option<Basin> {
        // Sous un pont ou dans une cave, l'eau du dessus ne compte pas.
        (p.y >= sample.bed).then(|| Basin {
            id: self.id,
            center: p.as_dvec3(),
            half: [0.0; 2],
            bottom: sample.bed,
            top: f32::MAX,
            tank: false,
            layers: vec![(sample.surface, self.fluid.clone())],
            current: Vec3::new(sample.velocity.x, 0.0, sample.velocity.y),
            slope: Vec3::new(sample.slope.x, 0.0, sample.slope.y),
            waves: None,
            flowing: true,
        })
    }
}

/// Liquide trouvé à un endroit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pool<'a> {
    /// Rang du bassin : deux points du même bassin baignent dans la même eau.
    pub index: usize,
    /// Identifiant du liquide.
    pub liquid: &'a str,
    /// Étendue d'eau posée sur le sol ; `false` : cuve, isolée de la terre.
    pub earthed: bool,
}

/// Au-dessus (K), une étendue brûle ce qu'elle touche ; aucun liquide courant n'y reste liquide.
const MOLTEN: f64 = 700.0;

/// Lave ou métal fondu à un endroit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Molten {
    /// Température du liquide (K).
    pub kelvin: f64,
    /// Roche fondue : une croûte plus froide couvre sa surface.
    pub rocky: bool,
    /// Hauteur de la surface (m).
    pub surface: f32,
    /// Hauteur du fond (m).
    pub bed: f32,
}

/// Ce qu'un liquide fait à un solide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Push {
    /// Force au centre de masse (N), poids exclu.
    pub force: Vec3,
    /// Couple (N·m).
    pub torque: Vec3,
    /// Le corps bouge encore : à garder éveillé.
    pub settling: bool,
    /// Part du volume plongée (0 à 1).
    pub submerged: f32,
}

impl Basins {
    /// `true` s'il n'y a aucun liquide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.still.is_empty() && self.0.flows.is_empty()
    }

    /// Liquide qui entoure `p`.
    fn find(&self, p: Vec3) -> Option<Cow<'_, Basin>> {
        self.find_exactly(p.into())
    }

    fn find_exactly(&self, exact: DVec3) -> Option<Cow<'_, Basin>> {
        let p = exact.as_vec3();
        if let Some(basin) = self.0.still.iter().find(|b| b.holds(exact)) {
            return Some(match &basin.waves {
                Some(waves) => Cow::Owned(basin.lifted(waves, exact)),
                None => Cow::Borrowed(basin),
            });
        }
        self.0
            .flows
            .iter()
            .find_map(|f| f.around(p))
            .map(Cow::Owned)
    }

    /// Liquide autour d'un corps, sans la bosse ou le creux qu'il fait lui-même.
    fn around_body(&self, solid: &Solid) -> Option<Cow<'_, Basin>> {
        self.around_body_but(solid, |_| false)
    }

    /// Bassin où se trouve un corps, sans compter ceux que `skip` écarte.
    fn around_body_but(
        &self,
        solid: &Solid,
        skip: impl Fn(&Basin) -> bool,
    ) -> Option<Cow<'_, Basin>> {
        let still = self.0.still.iter();
        still
            .filter(|b| !skip(b))
            .find(|b| b.holds(solid.center))
            .map(|b| match &b.waves {
                Some(waves) => Cow::Owned(b.lifted(waves, solid.center.into())),
                None => Cow::Borrowed(b),
            })
            .or_else(|| {
                let mut flows = self.0.flows.iter();
                flows.find_map(|f| f.around_body(solid)).map(Cow::Owned)
            })
    }

    /// `true` si `p` peut toucher un liquide (à `margin` mètres près).
    #[must_use]
    pub fn near(&self, p: Vec3, margin: f32) -> bool {
        self.find(p)
            .is_some_and(|b| b.layers.last().is_some_and(|(top, _)| p.y - margin <= *top))
    }

    /// Poussée et traînée sur un solide de masse `mass`, `None` hors de l'eau.
    #[must_use]
    pub fn push(
        &self,
        solid: &Solid,
        mass: f32,
        (velocity, spin): (Vec3, Vec3),
        gravity: Vec3,
        dt: f32,
    ) -> Option<Push> {
        let basin = self.around_body(solid)?;
        let slices = slices(solid, &basin);
        if slices.is_empty() {
            return None;
        }
        let body = RigidBody3d {
            velocity,
            angular_velocity: spin,
            ..RigidBody3d::new(BodyKind::Dynamic)
        };
        let submerged: f32 = slices.iter().map(|s| s.cut.volume).sum();
        let (force, torque) = apply_liquid(
            &body,
            &Immersion {
                solid,
                mass,
                slices: &slices,
                current: basin.current,
                gravity,
                law: None,
            },
            dt,
        );
        let force = force - basin.slope * buoyancy(&slices, gravity);
        Some(Push {
            force,
            torque,
            settling: velocity.length() > STILL.0
                || spin.length() > STILL.1
                || basin.current != Vec3::ZERO,
            submerged: (submerged / solid.volume).min(1.0),
        })
    }

    /// Surface, fond, courant et pente à la verticale de `p`, vagues comprises : la même
    /// réponse au serveur et chez le client. `None` hors de l'eau (ou plus bas que son fond).
    #[must_use]
    pub fn surface_at(&self, p: Vec3) -> Option<FlowSample> {
        self.surface_exactly(p.into())
    }

    /// Comme [`Self::surface_at`], sans arrondir `p` loin du centre du monde : en simple
    /// précision, une rive à 100 km bougerait de 8 mm.
    #[must_use]
    pub fn surface_exactly(&self, p: DVec3) -> Option<FlowSample> {
        let basin = self.find_exactly(p)?;
        let (surface, _) = basin.layers.last()?;
        Some(FlowSample {
            surface: *surface,
            bed: basin.bottom,
            velocity: Vec2::new(basin.current.x, basin.current.z),
            slope: Vec2::new(basin.slope.x, basin.slope.z),
        })
    }

    /// Niveau de la surface au-dessus de points proches (X, Z, comptés depuis `centre`), comme
    /// [`Self::surface_exactly`] : une coque entière coûte à peine plus qu'un point.
    pub fn levels(&self, centre: DVec3, points: &[Vec2], out: &mut [Option<f32>]) {
        let place = |p: Vec2| centre + DVec3::new(p.x.into(), 0.0, p.y.into());
        let mut from: Option<(usize, se_sea::Patch<'_>)> = None;
        for (p, out) in points.iter().zip(out) {
            let at = place(*p);
            let still = self.0.still.iter().position(|b| b.holds(at));
            let sea = still.and_then(|i| match &self.0.still[i].waves {
                Some(Heave::Sea(sea)) => Some((i, sea)),
                _ => None,
            });
            let Some((i, sea)) = sea else {
                *out = self.surface_exactly(at).map(|s| s.surface);
                continue;
            };
            if from.as_ref().is_none_or(|(known, _)| *known != i) {
                from = Some((i, sea.around(centre.xz())));
            }
            let rise = from.as_ref().map_or(0.0, |(_, patch)| patch.height(*p));
            *out = (self.0.still[i].layers.last()).map(|(top, _)| top + rise);
        }
    }

    /// Pression du liquide au point `p` (Pa), au-dessus de celle de l'air : le poids de la
    /// colonne au-dessus, couche par couche. `None` hors du liquide.
    #[must_use]
    pub fn pressure(&self, p: Vec3, gravity: f32) -> Option<f32> {
        let basin = self.find(p)?;
        let mut from = p.y;
        let mut total = 0.0;
        for (top, fluid) in &basin.layers {
            if *top > from {
                total += (top - from) * fluid.density as f32;
                from = *top;
            }
        }
        (total > 0.0).then_some(total * gravity)
    }

    /// Bassin et liquide au point `p`, pour l'électricité (phase 155).
    #[must_use]
    pub fn pool(&self, p: Vec3) -> Option<Pool<'_>> {
        let still = &self.0.still;
        if let Some(index) = still.iter().position(|b| b.holds(p)) {
            let basin = &still[index];
            let at = p.as_dvec3();
            let rise = (basin.waves.as_ref()).map_or(0.0, |w| w.at(at.xz()).rise);
            let (_, fluid) = basin.layers.iter().find(|(top, _)| p.y - rise <= *top)?;
            return Some(Pool {
                index,
                liquid: &fluid.id,
                earthed: !basin.tank,
            });
        }
        let (rank, stream) = self.0.flows.iter().enumerate().find(|(_, f)| {
            f.water
                .sample(p)
                .is_some_and(|s| p.y >= s.bed && p.y <= s.surface)
        })?;
        Some(Pool {
            index: still.len() + rank,
            liquid: &stream.fluid.id,
            earthed: true,
        })
    }

    /// `true` si `a` et `b`, trouvés dans le bassin `index`, baignent dans la même eau : deux
    /// flaques d'une même étendue séparées par du sec ne se touchent pas.
    #[must_use]
    pub fn joined(&self, index: usize, a: Vec3, b: Vec3) -> bool {
        match index
            .checked_sub(self.0.still.len())
            .and_then(|rank| self.0.flows.get(rank))
            .map(|f| &f.water)
        {
            Some(Sheet::Grid(view)) => view.joined(a, b),
            _ => true,
        }
    }

    /// Lave ou métal fondu à la verticale de `p`, hors des cuves.
    #[must_use]
    pub fn molten(&self, p: Vec3) -> Option<Molten> {
        let still = self.0.still.iter().filter(|b| !b.tank).find_map(|b| {
            let (top, fluid) = b.layers.last().filter(|(_, f)| f.kelvin > MOLTEN)?;
            b.holds(p).then_some((*top, b.bottom, fluid))
        });
        let (surface, bed, fluid) = still.or_else(|| {
            self.0.flows.iter().find_map(|f| {
                let hot = f.fluid.kelvin > MOLTEN;
                let sample = hot.then(|| f.water.sample(p)).flatten()?;
                (p.y >= sample.bed).then_some((sample.surface, sample.bed, &f.fluid))
            })
        })?;
        Some(Molten {
            kelvin: fluid.kelvin,
            rocky: fluid.viscosity.value > 1.0,
            surface,
            bed,
        })
    }

    /// `true` si une lave ou un métal fondu s'étend dans la scène.
    #[must_use]
    pub fn any_molten(&self) -> bool {
        self.0.flows.iter().any(|f| f.fluid.kelvin > MOLTEN)
            || self
                .0
                .still
                .iter()
                .any(|b| !b.tank && b.layers.iter().any(|(_, f)| f.kelvin > MOLTEN))
    }

    /// Liquide au point `p` : densité (kg/m³), viscosité (Pa·s) et courant (m/s).
    #[must_use]
    pub fn at(&self, p: Vec3) -> Option<(f32, f32, Vec3)> {
        let basin = self.find(p)?;
        let (_, fluid) = basin.layers.iter().find(|(top, _)| p.y <= *top)?;
        Some((
            fluid.density as f32,
            fluid.viscosity.value as f32,
            basin.current,
        ))
    }

    /// Eau autour d'un personnage dont les pieds sont en `feet`.
    #[must_use]
    pub fn around_character(&self, feet: Vec3) -> Option<CharacterWater> {
        // Les pieds posés au fond peuvent être un rien plus bas que lui.
        let basin = self.find(feet + Vec3::Y * 0.1)?;
        let (surface, fluid) = basin.layers.last()?;
        Some(CharacterWater {
            surface: *surface,
            velocity: basin.current,
            density: fluid.density as f32,
        })
    }

    /// Étendues qui coulent, calculées ici : entité, liquide, eau.
    pub(crate) fn views(&self) -> impl Iterator<Item = (Entity, &str, &FlowView)> {
        self.0.flows.iter().filter_map(|f| match &f.water {
            Sheet::Grid(view) => Some((f.entity?, f.fluid.id.as_str(), view)),
            Sheet::Received(_) => None,
        })
    }

    /// Fait connaître (ou oublier) l'eau aux personnages.
    fn share(&self, world: &mut World) {
        if let Some(mut physics) = world.get_resource_mut::<Physics3d>() {
            let basins = self.clone();
            physics.set_waters((!self.is_empty()).then(|| {
                Arc::new(move |feet: Vec3| basins.around_character(feet)) as se_physics::WaterMap
            }));
        }
    }
}

impl Basin {
    /// Le même, avec la vague qui passe en `p`.
    fn lifted(&self, waves: &Heave, p: DVec3) -> Self {
        let here = waves.at(p.xz());
        let mut out = self.clone();
        let mut below = 0.0;
        if let Some((top, _)) = out.layers.last_mut() {
            *top += here.rise;
            below = (*top - p.y as f32).max(0.0);
        }
        let fade = (-below * here.fade).exp();
        out.current += here.velocity * fade;
        out.slope += Vec3::new(here.slope.x, 0.0, here.slope.y) * fade;
        out
    }

    fn holds(&self, p: impl Into<DVec3>) -> bool {
        let p = p.into();
        (p.x - self.center.x).abs() <= f64::from(self.half[0])
            && (p.z - self.center.z).abs() <= f64::from(self.half[1])
            && p.y >= f64::from(self.bottom)
            && p.y <= f64::from(self.top)
    }
}

/// Poids du liquide au-dessus d'un point.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiquidDepth {
    /// Liquide autour du point.
    pub liquid: String,
    /// Profondeur sous la surface (m).
    pub depth: f32,
    /// Pression due au liquide seul (Pa), sans l'air du dessus.
    pub pressure: f64,
    /// Hauteur de la surface (m).
    pub surface: f32,
}

/// Pression du liquide en `point`, dans une cuve ou une étendue ; `None` : à l'air.
pub fn liquid_depth(world: &mut World, point: Vec3) -> Option<LiquidDepth> {
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    cache.refresh(world);
    let mut basins = Vec::new();
    collect_basins(world, &mut cache, &mut basins, &mut LiquidReport::default());
    world.insert_resource(cache);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity)
        .y
        .abs();
    let basin = basins.iter().find(|b| b.holds(point))?;
    let mut around = None;
    let mut pressure = 0.0;
    let mut bottom = basin.bottom;
    for (top, fluid) in &basin.layers {
        let above = top - point.y.max(bottom);
        if above > 0.0 {
            around.get_or_insert_with(|| fluid.id.clone());
            pressure += fluid.density * f64::from(above * gravity);
        }
        bottom = *top;
    }
    let surface = basin.layers.last()?.0;
    Some(LiquidDepth {
        liquid: around?,
        depth: surface - point.y,
        pressure,
        surface,
    })
}

/// Installe la simulation des liquides. À appeler juste avant
/// `se_physics::add_physics3d_systems`, une fois les composants du jeu enregistrés.
pub fn install_liquids(engine: &mut Engine) {
    // Déjà enregistré si le moteur est installé deux fois : rien à faire.
    let _ = engine.registry.register::<FlowField>("FlowField");
    let _ = engine.registry.register::<LiquidDrops>("LiquidDrops");
    let _ = engine.registry.register::<OpenVessel>("OpenVessel");
    engine.world.insert_resource(Cache {
        registry: engine.registry.clone(),
        ..Cache::default()
    });
    engine.world.insert_resource(LiquidReport::default());
    engine.world.insert_resource(Basins::default());
    se_detail::install_detail(engine);
    engine.add_fixed_systems(liquid_step.before(se_physics::physics3d_step));
}

/// Ce qui demande un calcul : un liquide ou un objet mouillé.
type AnyLiquid = Or<(
    With<Water>,
    With<LiquidTank>,
    With<LiquidFlow>,
    With<FlowField>,
    With<LiquidDrops>,
    With<LiquidSource>,
    With<WetFilm>,
)>;

/// Système exclusif : un pas de tous les liquides. Un monde sans liquide ne coûte rien.
pub fn liquid_step(world: &mut World, any: &mut QueryState<(), AnyLiquid>) {
    if any.query(world).is_empty() {
        clear_basins(world);
        clear_report(world);
        return;
    }
    let mut waters = world.query::<(Entity, &Water, &Transform3d)>();
    let mut tanks = world.query::<(Entity, &LiquidTank, &Transform3d)>();
    type Running = Or<(
        With<LiquidFlow>,
        With<FlowField>,
        With<LiquidDrops>,
        With<LiquidSource>,
    )>;
    let mut flows = world.query_filtered::<(), Running>();
    if waters.iter(world).next().is_none()
        && tanks.iter(world).next().is_none()
        && flows.iter(world).next().is_none()
    {
        wetting::dry(world);
        clear_basins(world);
        clear_report(world);
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let mut report = LiquidReport::default();
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    cache.refresh(world);

    // Un liquide versé ou un jet ne porte rien : sans étendue, les corps ne servent pas.
    let mut fields = world.query_filtered::<(), With<LiquidFlow>>();
    let holds = waters.iter(world).next().is_some()
        || tanks.iter(world).next().is_some()
        || fields.iter(world).next().is_some();
    let mut bodies = if holds {
        collect_bodies(world, &mut cache.shapes)
    } else {
        Vec::new()
    };
    // Rendre l'eau du tick précédent : la grille avance alors sans être recopiée.
    world.remove_resource::<Basins>();
    Basins::default().share(world);
    let mut pools = Pools::default();
    tank::step_all(world, &mut cache, &bodies, dt, -gravity.y, &mut report);
    slosh::step(world, dt, gravity);
    drops::step(world, &mut cache, (dt, gravity), &mut report);
    ripples::step(world, &mut cache, (dt, -gravity.y), true);
    // Ce qui vient de tomber a pu ouvrir une étendue.
    if !holds && fields.iter(world).next().is_some() {
        bodies = collect_bodies(world, &mut cache.shapes);
    }
    pools.flows = flow::step_flows(world, &mut cache, &bodies, (dt, -gravity.y), &mut report);
    sea::advance(world);
    sea::prepare(world);
    collect_basins(world, &mut cache, &mut pools.still, &mut report);
    let basins = Basins(Arc::new(pools));
    let touched = push_bodies(world, &bodies, &basins, dt, gravity, &mut report);
    wetting::soak(world, &cache, &touched);
    report.problems.sort();
    report.problems.dedup();
    world.insert_resource(cache);
    basins.share(world);
    world.insert_resource(basins);
    wetting::dry(world);
    if world.get_resource::<LiquidReport>() != Some(&report) {
        world.insert_resource(report);
    }
}

/// `true` si le monde contient une étendue, un lac ou une cuve.
pub(crate) fn has_liquid(world: &mut World) -> bool {
    type Any = Or<(
        With<Water>,
        With<LiquidTank>,
        With<LiquidFlow>,
        With<LiquidSource>,
        With<LiquidDrops>,
    )>;
    let mut query = world.query_filtered::<(), Any>();
    query.iter(world).next().is_some()
}

/// Client : l'eau reçue du serveur entoure le joueur et ce que le client simule.
pub(crate) fn share_received(world: &mut World, dt: f32) {
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    cache.refresh(world);
    let mut report = LiquidReport::default();
    let mut pools = Pools::default();
    let mut sheets = world.query::<&FlowSheet>();
    for sheet in sheets.iter(world) {
        if let Ok(fluid) = cache.fluid(&sheet.liquid) {
            pools.flows.push(Stream {
                entity: None,
                id: None,
                fluid,
                water: Sheet::Received(sheet.clone()),
            });
        }
    }
    sea::prepare(world);
    collect_basins(world, &mut cache, &mut pools.still, &mut report);
    drops::mirror(world, &mut cache, dt);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    ripples::follow(world, &mut cache, dt, -gravity.y);
    world.insert_resource(cache);
    let basins = Basins(Arc::new(pools));
    basins.share(world);
    world.insert_resource(basins);
}

pub(crate) fn clear_basins(world: &mut World) {
    if let Some(mut basins) = world.get_resource_mut::<Basins>()
        && !basins.is_empty()
    {
        *basins = Basins::default();
        Basins::default().share(world);
    }
}

fn clear_report(world: &mut World) {
    if world
        .get_resource::<LiquidReport>()
        .is_some_and(|r| *r != LiquidReport::default())
    {
        world.insert_resource(LiquidReport::default());
    }
}

/// Corps susceptible d'être plongé.
struct Candidate {
    entity: Entity,
    id: Option<EntityId>,
    solid: Solid,
    density: f32,
    dynamic: bool,
    /// Immobile : pour l'eau qui coule, c'est du sol.
    fixed: bool,
}

/// Solide du corps, ou `None` si sa forme n'a pas de volume.
fn solid_of(
    shapes: &mut Shapes,
    entity: Entity,
    collider: &Collider3d,
    t: &Transform3d,
) -> Option<Solid> {
    let turn = rotation(t);
    let at = t.translation + turn * (collider.offset * t.scale);
    if let Some(solid) = Solid::new(&collider.shape, at, turn, t.scale) {
        return Some(solid);
    }
    let fresh = shapes
        .get(&entity)
        .is_some_and(|(shape, scale, _)| *shape == collider.shape && *scale == t.scale);
    if !fresh {
        let body = collider.shape.polyhedron(t.scale);
        shapes.insert(entity, (collider.shape.clone(), t.scale, body));
    }
    let body = shapes.get(&entity)?.2.as_ref()?;
    let round = matches!(collider.shape, ColliderShape3d::Cylinder { .. });
    Solid::from_polyhedron(body, at, turn, round)
}

fn collect_bodies(world: &mut World, shapes: &mut Shapes) -> Vec<Candidate> {
    shapes.retain(|e, _| world.get::<Collider3d>(*e).is_some());
    let mut query = world.query::<(
        Entity,
        Option<&EntityId>,
        &RigidBody3d,
        &Collider3d,
        &Transform3d,
    )>();
    let mut bodies: Vec<Candidate> = query
        .iter(world)
        .filter(|(_, _, _, c, t)| !c.sensor && t.translation.is_finite() && c.density > 0.0)
        .filter_map(|(entity, id, body, collider, t)| {
            Some(Candidate {
                entity,
                id: id.copied(),
                solid: solid_of(shapes, entity, collider, t)?,
                density: collider.density,
                dynamic: body.kind == BodyKind::Dynamic,
                fixed: body.kind == BodyKind::Fixed,
            })
        })
        .collect();
    // Ordre stable : le même monde donne le même résultat.
    bodies.sort_by_key(|b| (b.id.map_or(u64::MAX, |i| i.0), b.entity));
    bodies
}

fn rotation(t: &Transform3d) -> Quat {
    t.quat()
}

/// Instant des vagues (s).
#[must_use]
pub fn water_time(world: &World) -> f32 {
    water_seconds(world) as f32
}

/// Comme [`water_time`], sans l'arrondi qui fait sauter une mer au bout de quelques heures.
#[must_use]
pub fn water_seconds(world: &World) -> f64 {
    world.get_resource::<WaterClock>().map_or_else(
        || {
            let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
            tick as f64
                * world
                    .get_resource::<FixedStep>()
                    .map_or(0.05, |s| f64::from(s.0))
        },
        |clock| clock.0,
    )
}

fn collect_basins(
    world: &mut World,
    cache: &mut Cache,
    basins: &mut Vec<Basin>,
    report: &mut LiquidReport,
) {
    let mut tanks = world.query::<(Entity, Option<&EntityId>, &LiquidTank, &Transform3d)>();
    for (_, id, tank, t) in tanks.iter(world) {
        let layers = tank
            .tops()
            .into_iter()
            .zip(&tank.layers)
            .filter_map(|(top, layer)| match cache.fluid(&layer.liquid) {
                Ok(fluid) => Some((t.translation.y + top, fluid)),
                Err(e) => {
                    report.problems.push(e);
                    None
                }
            })
            .collect();
        basins.push(Basin {
            id: id.copied(),
            center: t.position(),
            half: [tank.size[0] / 2.0, tank.size[2] / 2.0],
            bottom: t.translation.y,
            top: t.translation.y + tank.size[1],
            tank: true,
            layers,
            current: Vec3::ZERO,
            slope: Vec3::ZERO,
            waves: None,
            flowing: false,
        });
    }
    let time = water_time(world);
    let wind = world
        .query::<&Environment>()
        .iter(world)
        .next()
        .map_or(DEFAULT_WIND, |e| Vec2::from(e.wind));
    let mut seas = sea::all(world, water_seconds(world));
    let mut waters = world.query::<(Entity, Option<&EntityId>, &Water, &Transform3d)>();
    for (entity, id, water, t) in waters.iter(world) {
        let waves = match seas.remove(&entity) {
            Some(sea) => Some(Heave::Sea(sea)),
            None => (water.kind == WaterKind::Ocean && water.wave_height > 0.0).then_some(
                Heave::Set(Waves {
                    height: water.wave_height,
                    wind,
                    time,
                }),
            ),
        };
        match cache.fluid(&water.liquid) {
            Ok(fluid) => basins.push(Basin {
                id: id.copied(),
                center: t.position(),
                half: [water.size[0] / 2.0, water.size[1] / 2.0],
                bottom: t.translation.y - water.depth.max(0.0),
                top: f32::MAX,
                tank: false,
                layers: vec![(t.translation.y, fluid)],
                current: Vec3::new(water.flow[0], 0.0, water.flow[1]),
                slope: Vec3::ZERO,
                waves,
                flowing: false,
            }),
            Err(e) => report.problems.push(e),
        }
    }
    // Une cuve posée dans un lac garde son contenu ; entre deux lacs, le plus haut l'emporte.
    basins.sort_by(|a, b| {
        b.tank
            .cmp(&a.tank)
            .then(b.center.y.total_cmp(&a.center.y))
            .then(a.id.cmp(&b.id))
    });
}

/// Poussée d'Archimède (N).
fn buoyancy(slices: &[LiquidSlice<'_>], gravity: Vec3) -> f32 {
    slices
        .iter()
        .map(|s| s.fluid.density as f32 * s.cut.volume * gravity.y.abs())
        .sum()
}

/// Objet au contact d'un liquide.
struct Touched {
    entity: Entity,
    liquid: String,
    /// Tout l'objet prend l'aspect mouillé.
    whole: bool,
}

fn push_bodies(
    world: &mut World,
    bodies: &[Candidate],
    basins: &Basins,
    dt: f32,
    gravity: Vec3,
    report: &mut LiquidReport,
) -> Vec<Touched> {
    let mut touched = Vec::new();
    let mut pushed = Vec::new();
    for body in bodies {
        // Un verre ne flotte pas sur ce qu'il contient.
        let mine = |b: &Basin| b.tank && b.id.is_some() && b.id == body.id;
        let Some(basin) = basins.around_body_but(&body.solid, mine) else {
            continue;
        };
        let slices = slices(&body.solid, &basin);
        let Some(outer) = slices.last() else {
            continue;
        };
        let submerged: f32 = slices.iter().map(|s| s.cut.volume).sum();
        touched.push(Touched {
            entity: body.entity,
            liquid: outer.fluid.id.clone(),
            // Un mur dont l'eau lèche le pied ne change pas d'aspect d'un bloc.
            whole: body.dynamic || submerged >= 0.5 * body.solid.volume,
        });
        let Some(rigid) = world.get::<RigidBody3d>(body.entity).copied() else {
            continue;
        };
        let state = WetBody {
            id: body.id,
            inside: basin.id,
            submerged: (submerged / body.solid.volume).min(1.0),
            density: body.density,
            buoyancy: buoyancy(&slices, gravity),
            speed: rigid.velocity.length(),
        };
        if body.dynamic {
            let immersion = Immersion {
                solid: &body.solid,
                mass: body.density * body.solid.volume,
                slices: &slices,
                current: basin.current,
                gravity,
                law: world.get::<ImposedDrag>(body.entity).copied(),
            };
            let (force, torque) = apply_liquid(&rigid, &immersion, dt);
            // Une surface penchée pousse vers le bas de la pente autant qu'elle porte.
            let mut force = force - basin.slope * state.buoyancy;
            if basin.flowing && submerged < 0.98 * body.solid.volume {
                let depth = outer.surface - basin.bottom;
                let density = outer.fluid.density as f32;
                let brake = flow::radiation(&body.solid, density, depth, gravity.length());
                // Jamais plus que la moitié de l'élan en un tick.
                let brake = brake.min(0.5 * body.density * body.solid.volume / dt);
                force.y -= brake * rigid.velocity.y;
            }
            let settling = rigid.velocity.length() > STILL.0
                || rigid.angular_velocity.length() > STILL.1
                || basin.current != Vec3::ZERO;
            pushed.push((body.entity, force, torque, settling));
        }
        report.bodies.push(state);
    }
    apply_forces(world, &pushed);
    touched
}

/// Ajoute la poussée du liquide à chaque corps plongé. La physique consomme les forces à chaque
/// pas : un corps sorti de l'eau n'a rien à perdre, et celles du vent restent.
fn apply_forces(world: &mut World, pushed: &[(Entity, Vec3, Vec3, bool)]) {
    for (entity, force, torque, settling) in pushed {
        let Ok(mut entity) = world.get_entity_mut(*entity) else {
            continue;
        };
        if !entity.contains::<ExternalForce3d>() {
            entity.insert(ExternalForce3d::default());
        }
        if let Some(mut external) = entity.get_mut::<ExternalForce3d>() {
            external.add(*force, *torque);
            external.settling |= *settling;
        }
    }
}

/// Part de l'objet dans chaque couche.
fn slices<'a>(solid: &Solid, basin: &'a Basin) -> Vec<LiquidSlice<'a>> {
    let mut lower = Cut::default();
    let mut out = Vec::with_capacity(basin.layers.len());
    for (top, fluid) in &basin.layers {
        let cut = solid.below(*top);
        let slice = cut.minus(lower);
        lower = cut;
        if slice.volume > 1e-6 * solid.volume {
            out.push(LiquidSlice {
                fluid,
                cut: slice,
                surface: *top,
            });
        }
    }
    out
}
