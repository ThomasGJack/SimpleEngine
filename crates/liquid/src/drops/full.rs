//! Écoulement complet dans une partie : chaque versement avance dans un fil à part pendant que
//! l'image se dessine, et rend son résultat au tick suivant.
//!
//! L'état reste dans [`LiquidDrops`] : ses particules sont recopiées à chaque tick. Le calcul en
//! cours n'est qu'un outil, refait à partir d'elles s'il manque.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{EntityId, Transform3d};
use se_matter::Fluid;
use se_physics::{NearSolid, Physics3d, QueryFilter3d};

use super::solver::{Matter, Moving};
use super::{Droplet, LOST, LiquidDrops, Pool, REST, STILL, land, pools};
use crate::bulk::{Bulk, Cooling, Liquid, Nozzle, Parcel, Skin, Thickness};
use crate::{Cache, LiquidReport};

/// Finesse des petits versements.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiquidDetail {
    /// Des gouttes qui se repoussent : léger, pour un serveur ou une petite machine.
    #[default]
    Drops,
    /// Écoulement complet, sur `cells` cellules de liquide au plus pour toute la scène.
    Full {
        cells: usize,
        /// Grossit les cellules d'un versement que cette machine ne calcule pas en temps réel.
        /// À couper pour filmer image par image.
        live: bool,
    },
}

/// Cellules dans le rayon d'un filet.
const ACROSS: f32 = 3.3;
/// Plus petite cellule (m).
const FINE: f32 = 0.0008;
/// Au-delà, une étendue sèche reprend le liquide qui s'y pose (m).
const COARSE: f32 = 0.01;
/// Durée d'une image calculée (s).
const PICTURE: f32 = 1.0 / 60.0;
/// Parois relevées autour du liquide, en cellules.
const REACH: f32 = 4.0;
/// Température (K) au-dessus de laquelle le refroidissement est calculé, et échange avec l'air
/// d'une surface brûlante (W/(m².K)).
const HOT: f32 = 500.0;
const AIR: f32 = 30.0;
/// Part d'un tick que le calcul peut prendre, et ticks de suite au-delà avant de l'alléger.
const SHARE: f32 = 0.7;
const SLOW: u32 = 6;
/// Ticks au bout desquels le jeu attend tout de même un calcul en retard.
const PATIENCE: f32 = 6.0;
/// Plus grosses cellules d'un versement allégé, en rayons de filet.
const THICKEST: f32 = 0.8;
/// Gouttes enregistrées au plus.
const SAVED: usize = 1500;

/// Peau à un instant du tick : secondes avant sa fin.
type Shown = Vec<(f32, Skin)>;

/// Écoulement complet d'un versement.
#[derive(Clone)]
pub(super) struct Full {
    parcels: Arc<Vec<Parcel>>,
    cell: f32,
    shown: Arc<Shown>,
    /// Durée du dernier calcul (s), et cellules de liquide.
    cost: (f32, usize),
    /// Ticks de suite où le calcul n'a pas tenu dans sa part de tick.
    slow: u32,
    /// Le calcul a pris du retard : la dernière image reste, sans revenir en arrière.
    held: bool,
}

impl std::fmt::Debug for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Full({} particules de {} m)",
            self.parcels.len(),
            self.cell
        )
    }
}

impl PartialEq for Full {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.parcels, &other.parcels)
    }
}

impl Full {
    pub fn new(cell: f32) -> Self {
        Self {
            parcels: Arc::default(),
            cell,
            shown: Arc::default(),
            cost: (0.0, 0),
            slow: 0,
            held: false,
        }
    }

    /// Cellule adaptée à un filet de rayon `radius`.
    pub fn cell_for(radius: f32) -> f32 {
        (radius / ACROSS).max(FINE)
    }

    pub fn is_empty(&self) -> bool {
        self.parcels.is_empty()
    }

    pub fn count(&self) -> usize {
        self.parcels.len()
    }

    pub fn volume(&self) -> f64 {
        self.parcels.len() as f64 * f64::from(self.cell.powi(3) / 8.0)
    }

    pub fn cost(&self) -> (f32, usize) {
        self.cost
    }

    /// Peau à dessiner `behind` secondes avant la fin du tick, et son avance sur cet instant.
    pub fn skin(&self, behind: f32) -> Option<(usize, &Skin, f32)> {
        let behind = if self.held { 0.0 } else { behind };
        let first = self.shown.first()?;
        let n = (self.shown.iter())
            .position(|(early, _)| *early <= behind + 1e-4)
            .unwrap_or(0);
        let (early, skin) = self.shown.get(n).unwrap_or(first);
        Some((n, skin, (behind - early).max(0.0)))
    }

    /// Les mêmes volumes en grosses gouttes : ce qu'une sauvegarde garde.
    pub fn droplets(&self) -> Vec<Droplet> {
        let one = self.cell.powi(3) / 8.0;
        let mut side = 2.0 * self.cell;
        loop {
            let mut bins: BTreeMap<[i32; 3], (Vec3, Vec3, f32)> = BTreeMap::new();
            for p in self.parcels.iter() {
                let key = (p.at / side).floor().as_ivec3().to_array();
                let bin = bins.entry(key).or_default();
                bin.0 += p.at;
                bin.1 += p.velocity;
                bin.2 += 1.0;
            }
            if bins.len() <= SAVED {
                return bins
                    .into_values()
                    .map(|(at, velocity, n)| Droplet {
                        at: at / n,
                        velocity: velocity / n,
                        volume: n * one,
                        ..Droplet::default()
                    })
                    .collect();
            }
            side *= 1.3;
        }
    }
}

struct Done {
    bulk: Box<Bulk>,
    shown: Shown,
    seconds: f32,
}

enum State {
    Idle(Box<Bulk>),
    Busy(JoinHandle<Done>),
}

struct Work {
    state: State,
    /// Solides relevés au dernier lancement, et la région où ils l'ont été.
    solids: Vec<NearSolid>,
    region: (Vec3, Vec3),
    /// Heure du lancement.
    since: Instant,
}

impl Work {
    /// `true` si le jeu tourne au rythme réel et que le calcul n'a pas fini à temps. Le liquide
    /// coule alors un peu moins vite, au lieu de retenir toute l'image.
    fn is_late(&self, dt: f32) -> bool {
        let past = self.since.elapsed().as_secs_f32();
        matches!(&self.state, State::Busy(job) if !job.is_finished())
            && (0.7 * dt..PATIENCE * dt).contains(&past)
    }
}

/// Calculs en cours.
#[derive(Resource, Default)]
struct Works(BTreeMap<Entity, Work>);

/// Le liquide de la bibliothèque, tel que l'écoulement le lit.
fn matter_of(fluid: &Fluid, kelvin: Option<f32>) -> Liquid {
    let kelvin = kelvin.unwrap_or(fluid.kelvin as f32);
    // Seul un liquide brûlant refroidit assez vite pour que cela se voie.
    let heat = fluid.specific_heat.filter(|_| kelvin > HOT);
    Liquid {
        density: fluid.density as f32,
        thickness: Thickness::Arrhenius {
            measured: fluid.viscosity.value as f32,
            kelvin: fluid.viscosity_kelvin as f32,
            energy: fluid.viscosity_activation as f32,
        },
        yield_stress: fluid.yield_stress as f32,
        tension: fluid.surface_tension.unwrap_or(0.05) as f32,
        contact: 0.8,
        kelvin,
        cooling: heat.map(|heat| Cooling {
            heat: heat as f32,
            emissivity: fluid.emissivity.unwrap_or(0.9) as f32,
            air: AIR,
        }),
    }
}

/// Bec d'un jet : le débit fixe le rayon du filet, sauf s'il devait gonfler à la sortie.
fn nozzle_of(spout: &super::Spout) -> Nozzle {
    let area = std::f32::consts::PI * spout.radius * spout.radius;
    let least = spout.rate / area;
    let speed = spout.velocity.length();
    let (speed, radius) = if speed < 0.5 * least {
        (least, spout.radius)
    } else {
        (speed, (spout.rate / (std::f32::consts::PI * speed)).sqrt())
    };
    Nozzle {
        at: spout.at,
        velocity: spout.velocity.normalize_or(Vec3::NEG_Y) * speed,
        radius,
        open: spout.open,
    }
}

/// Un tick de tous les écoulements complets : reprend ce que chacun a calculé, verse ce qui est
/// arrivé, et relance.
pub(super) fn step(
    world: &mut World,
    cache: &mut Cache,
    (dt, gravity): (f32, Vec3),
    pours: bool,
    report: &mut LiquidReport,
) {
    let detail = world
        .get_resource::<LiquidDetail>()
        .copied()
        .unwrap_or_default();
    let mut order: Vec<(u64, Entity)> = world
        .query::<(Entity, Option<&EntityId>, &LiquidDrops)>()
        .iter(world)
        .filter(|(_, _, d)| {
            d.full.is_some() || (detail != LiquidDetail::Drops && !d.spray && !d.drops.is_empty())
        })
        .map(|(e, id, _)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    let mut works = world.remove_resource::<Works>().unwrap_or_default();
    works.0.retain(|e, _| order.iter().any(|(_, o)| o == e));
    if order.is_empty() {
        return;
    }
    order.sort_unstable();
    let (budget, live) = match detail {
        LiquidDetail::Full { cells, live } => (cells / order.len(), live),
        LiquidDetail::Drops => (0, false),
    };
    let mut blobs: Vec<(Entity, LiquidDrops)> = order
        .into_iter()
        .filter_map(|(_, e)| Some((e, world.entity_mut(e).take::<LiquidDrops>()?)))
        .collect();
    let waters = pools(world);
    let mut arrived = Vec::new();
    for (n, (entity, blob)) in blobs.iter_mut().enumerate() {
        if live && works.0.get(entity).is_some_and(|w| w.is_late(dt)) {
            if let Some(full) = &mut blob.full {
                full.held = true;
            }
            continue;
        }
        let fluid = match cache.fluid(&blob.liquid) {
            Ok(fluid) => fluid,
            Err(e) => {
                report.problems.push(e);
                continue;
            }
        };
        let home = world.get::<Transform3d>(*entity).map(|t| t.translation);
        let liquid = matter_of(&fluid, blob.kelvin);
        let mut work = works.0.remove(entity);
        let (mut bulk, shown, seconds) = take_back(blob, work.as_mut(), liquid);
        if let Some(shown) = shown {
            blob.revision = blob.revision.wrapping_add(1);
            let one = bulk.parcel_volume();
            let matter = Matter {
                density: liquid.density,
                viscosity: liquid.thickness.at(liquid.kelvin) / liquid.density,
                yield_stress: liquid.yield_stress,
                tension: liquid.tension,
            };
            let near = work.as_ref().map_or(&[][..], |w| &w.solids);
            let sunk = sink(&mut bulk, &waters, &blob.liquid, near);
            arrived.extend(sunk.into_iter().map(|p| {
                let drop = Droplet {
                    at: p.at,
                    velocity: p.velocity,
                    volume: one,
                    ..Droplet::default()
                };
                Moving::new(drop, matter, n)
            }));
            let before = bulk.parcels.len();
            bulk.parcels
                .retain(|p| home.is_none_or(|h| h.distance_squared(p.at) < LOST * LOST));
            if bulk.parcels.len() < before {
                report.problems.push(format!(
                    "du liquide « {} » tombe sans fin : aucun sol sous lui, il est perdu",
                    blob.liquid
                ));
            }
            let mean = (bulk.parcels.iter())
                .map(|p| p.velocity.length_squared())
                .sum::<f32>()
                / bulk.parcels.len().max(1) as f32;
            let still = STILL / (1.0 + matter.viscosity / 1e-5).sqrt();
            blob.calm = if mean.sqrt() < still {
                blob.calm + dt
            } else {
                0.0
            };
            if let Some(full) = &mut blob.full {
                full.shown = Arc::new(shown);
                full.held = false;
                full.cost = (seconds, bulk.effort().cells);
                full.slow = if live && seconds > SHARE * dt {
                    full.slow + 1
                } else {
                    0
                };
                let largest = (blob.spout).map_or(COARSE, |s| THICKEST * s.radius);
                if full.slow >= SLOW && bulk.cell() < largest {
                    full.slow = 0;
                    bulk.coarsen();
                }
            }
        }
        blob.spray &= !blob.drops.is_empty();
        if !blob.spray {
            for d in blob.drops.drain(..) {
                bulk.add(d.at, d.volume, d.velocity);
                blob.calm = 0.0;
            }
        }
        while budget > 0 && bulk.parcels.len() > budget * 8 {
            bulk.coarsen();
        }
        let spout = blob.spout.take();
        bulk.nozzles = spout.iter().map(nozzle_of).collect();
        let pouring = spout.is_some_and(|s| s.open);
        // Au tick suivant, le bec dira s'il coule encore.
        blob.spout = spout.map(|s| super::Spout { open: false, ..s });
        bulk.gravity = gravity;
        bulk.liquid = liquid;
        let full = blob.full.get_or_insert_with(|| Full::new(bulk.cell()));
        full.cell = bulk.cell();
        full.parcels = Arc::new(bulk.parcels.clone());
        if budget == 0 {
            // Le réglage vient de changer : tout repasse en gouttes.
            blob.drops = full.droplets();
            blob.full = None;
            continue;
        }
        if bulk.parcels.is_empty() && !pouring {
            blob.full = None;
            continue;
        }
        let region = region(&bulk, dt);
        let solids = world
            .get_resource::<Physics3d>()
            .map(|p| p.solids_near(region.0, region.1, &QueryFilter3d::solid_ground()))
            .unwrap_or_default();
        let moved = work
            .as_ref()
            .is_none_or(|w| moved(&w.solids, w.region, &solids));
        if moved {
            bulk.walls_changed();
            blob.calm = 0.0;
        }
        let state = if blob.calm >= REST && !pouring {
            State::Idle(bulk)
        } else {
            launch(bulk, solids.clone(), dt)
        };
        works.0.insert(
            *entity,
            Work {
                state,
                solids,
                region,
                since: Instant::now(),
            },
        );
    }
    let sprayed = blobs.iter().map(|(_, b)| b.drops.len()).collect::<Vec<_>>();
    land(world, waters, arrived, pours, &mut blobs);
    for ((entity, mut blob), before) in blobs.into_iter().zip(sprayed) {
        blob.spray |= blob.drops.len() > before;
        blob.thrown.retain_mut(|t| {
            t.age += dt;
            t.age < super::ANNOUNCED
        });
        world.entity_mut(entity).insert(blob);
    }
    world.insert_resource(works);
}

/// Le liquide après le dernier calcul, ses images, et leur durée ; refait à partir des particules
/// gardées si ce calcul manque.
fn take_back(
    blob: &LiquidDrops,
    work: Option<&mut Work>,
    liquid: Liquid,
) -> (Box<Bulk>, Option<Shown>, f32) {
    let afresh = || {
        let cell = blob.full.as_ref().map_or_else(
            || {
                if let Some(spout) = &blob.spout {
                    return Full::cell_for(spout.radius);
                }
                let total: f32 = blob.drops.iter().map(|d| d.volume).sum();
                (total.cbrt() / 16.0).max(FINE)
            },
            |f| f.cell,
        );
        let mut bulk = Bulk::new(liquid, cell);
        if let Some(full) = &blob.full {
            bulk.parcels.clone_from(&full.parcels);
        }
        Box::new(bulk)
    };
    let (Some(work), Some(_)) = (work, &blob.full) else {
        return (afresh(), None, 0.0);
    };
    let blank = State::Idle(Box::new(Bulk::new(liquid, 1.0)));
    match std::mem::replace(&mut work.state, blank) {
        State::Idle(bulk) => (bulk, None, 0.0),
        State::Busy(handle) => match handle.join() {
            Ok(done) => (done.bulk, Some(done.shown), done.seconds),
            Err(_) => {
                tracing::error!("l'écoulement de « {} » a échoué : repris", blob.liquid);
                (afresh(), None, 0.0)
            }
        },
    }
}

/// Retire du liquide ce qui a rejoint une eau plus grande.
fn sink(bulk: &mut Bulk, waters: &[Pool], liquid: &str, solids: &[NearSolid]) -> Vec<Parcel> {
    if waters.is_empty() {
        return Vec::new();
    }
    let cell = bulk.cell();
    let gone = se_core::par_map(&bulk.parcels, 1024, |_, p| {
        waters.iter().any(|w| {
            let wet = match w {
                Pool::Flow(_, view, _) => view
                    .cell_at(p.at)
                    .is_some_and(|(x, z)| view.grid().surface(x, z) - view.grid().bed(x, z) > cell),
                Pool::Seen(sheet) => (sheet.sample(p.at)).is_some_and(|s| s.surface - s.bed > cell),
                _ => true,
            };
            (wet || cell > COARSE) && w.takes(p.at, cell / 4.0, liquid, solids)
        })
    });
    let mut sunk = Vec::new();
    let mut gone = gone.into_iter();
    bulk.parcels.retain(|p| {
        let goes = gone.next().unwrap_or(false);
        if goes {
            sunk.push(*p);
        }
        !goes
    });
    sunk
}

/// Boîte où le liquide peut aller pendant ce tick.
fn region(bulk: &Bulk, dt: f32) -> (Vec3, Vec3) {
    let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
    let mut pace = 0.0_f32;
    for (at, velocity) in (bulk.parcels.iter().map(|p| (p.at, p.velocity)))
        .chain(bulk.nozzles.iter().map(|n| (n.at, n.velocity)))
    {
        low = low.min(at);
        high = high.max(at);
        pace = pace.max(velocity.length_squared());
    }
    let margin = (pace.sqrt() + 10.0 * dt) * dt + (REACH + 8.0) * bulk.cell();
    (low - margin, high + margin)
}

/// `true` si un solide a bougé, est apparu ou a disparu là où les parois sont déjà relevées.
fn moved(before: &[NearSolid], (low, high): (Vec3, Vec3), now: &[NearSolid]) -> bool {
    let known = |s: &NearSolid| s.meets(low, high);
    let same = |s: &NearSolid, all: &[NearSolid]| all.iter().any(|o| o.same_place(s));
    now.iter().any(|s| known(s) && !same(s, before)) || before.iter().any(|s| !same(s, now))
}

/// Calcule la suite dans un fil à part.
fn launch(bulk: Box<Bulk>, solids: Vec<NearSolid>, dt: f32) -> State {
    let spare = bulk.clone();
    let job = move || {
        let clock = Instant::now();
        let mut bulk = bulk;
        let slices = (dt / PICTURE).round().max(1.0) as u32;
        let slice = dt / slices as f32;
        let moving = solids.iter().any(|s| !s.fixed);
        let cell = bulk.cell();
        let mut shown = Vec::with_capacity(slices as usize);
        for i in 0..slices {
            if moving {
                bulk.walls_changed();
            }
            // Les corps continuent leur mouvement pendant le tick.
            let ahead = -(i as f32 + 0.5) * slice;
            bulk.advance(slice, &|p| around(&solids, p, ahead, cell));
            shown.push(((slices - 1 - i) as f32 * slice, bulk.skin()));
        }
        Done {
            bulk,
            shown,
            seconds: clock.elapsed().as_secs_f32(),
        }
    };
    match std::thread::Builder::new()
        .name("liquide".to_owned())
        .spawn(job)
    {
        Ok(handle) => State::Busy(handle),
        Err(e) => {
            tracing::error!("aucun fil pour l'écoulement ({e}) : il attend");
            State::Idle(spare)
        }
    }
}

/// Paroi la plus proche de `p` : distance et vitesse.
fn around(solids: &[NearSolid], p: Vec3, back: f32, cell: f32) -> (f32, Vec3) {
    let mut best = (REACH * cell, Vec3::ZERO);
    for s in solids {
        if !s.within(p, best.0.max(0.0)) {
            continue;
        }
        let far = s.gap(p, back, cell);
        if far < best.0 {
            let velocity = if s.fixed {
                Vec3::ZERO
            } else {
                s.velocity_at(p)
            };
            best = (far, velocity);
        }
    }
    best
}
