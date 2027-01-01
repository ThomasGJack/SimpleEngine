//! Écoulement complet dans une partie : chaque versement avance dans un fil à part pendant que
//! l'image se dessine, et rend son résultat au tick suivant.
//!
//! L'état reste dans [`LiquidDrops`] : ses particules sont recopiées à chaque tick. Le calcul en
//! cours n'est qu'un outil, refait à partir d'elles s'il manque.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use glam::{DVec3, Vec3};
use se_detail::{Detail, Eye, Law, Need, Pool as Share, Spec, SystemId, ZoneId};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{EntityId, Transform3d};
use se_physics::{NearSolid, Physics3d, QueryFilter3d};

use super::solver::{Matter, Moving};
use super::{Droplet, LOST, LiquidDrops, Pool, REST, STILL, land, pools};
use crate::bulk::{Bulk, Liquid, Nozzle, Parcel, Skin};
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

/// D'où l'image regarde les liquides : un versement lointain se calcule sur de plus grosses cellules.
/// Posé par celui qui dessine ; sans lui, tout reste au plus fin.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct LiquidEye(pub Option<Eye>);

/// Crans de finesse : un cran double le volume des cellules, et six en font des quatre fois plus
/// larges.
const NOTCHES: u8 = 6;
/// Crans au plus quand la scène a trop de cellules.
const MOST_NOTCHES: u8 = 12;
/// Écart entre la surface calculée et la vraie, en cellules.
const BLUNT: f32 = 0.35;
/// Un versement ne redevient fin que si la scène garde cette part de ses cellules libre.
const SPARE: f32 = 0.2;
/// Combien de fois plus visible qu'un liquide grossi il doit l'être pour redevenir fin quand même.
const PLAIN: f32 = 1.4;
/// Écart à l'écran (pixels) à partir duquel un liquide endormi se réveille pour redevenir fin.
const ROUGH: f32 = 2.0;
/// Secondes de calcul bien au large avant de rendre un cran à un versement allégé, et part de tick
/// sous laquelle il l'est : un cran de plus coûte deux fois et demie le temps.
const EASED: f32 = 2.0;
const EASY: f32 = 0.22;
/// La même part avec des pas allongés : les raccourcir double le temps.
const EASY_HURRIED: f32 = 0.3;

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
/// Part d'un tick que le calcul peut prendre, et ticks de suite au-delà avant de l'alléger.
const SHARE: f32 = 0.7;
const SLOW: u32 = 6;
/// Part des ticks qu'un calcul trop long pour un seul remplit.
const FILLED: f32 = 0.85;
/// Un calcul très en retard compte pour tant de ticks lents au plus : deux de suite l'allègent.
const STUCK: f32 = 3.0;
/// Ticks sautés qu'un calcul rattrape d'un coup, au plus.
const CATCH_UP: f32 = 3.0;
/// Plus grosses cellules d'un versement allégé, en rayons de filet. Une chute va jusqu'à la limite
/// admise à son ouverture : une lame plus grossière se voit moins qu'une eau qui tombe au ralenti.
const THICKEST: f32 = 1.0;
const THICKEST_FALL: f32 = 2.5 / super::falls::WORST;
/// Endroits, sur la largeur d'une chute, où passe l'eau qu'elle ne peut pas montrer.
const WIDTHS: u32 = 8;
/// Gouttes enregistrées au plus.
const SAVED: usize = 1500;

/// Peau habillée pour le dessin, dans le type que l'habilleur a choisi.
pub type Dressed = Arc<dyn Any + Send + Sync>;

/// Prépare chaque peau pour le dessin, dans le fil du calcul : l'image n'a plus qu'à la montrer.
/// Posé par celui qui dessine.
#[derive(Resource, Clone)]
pub struct SkinDresser(pub Arc<dyn Fn(&Skin) -> Dressed + Send + Sync>);

/// Peau à un instant du tick.
pub struct Shown {
    /// Secondes avant la fin du tick.
    early: f32,
    pub skin: Skin,
    pub dressed: Option<Dressed>,
}

/// Écoulement complet d'un versement.
#[derive(Clone)]
pub(super) struct Full {
    parcels: Arc<Vec<Parcel>>,
    cell: f32,
    shown: Arc<Vec<Shown>>,
    /// Durée du dernier calcul (s) par tick de jeu, et cellules de liquide.
    cost: (f32, usize),
    /// Finesse demandée, et la plus fine que cette machine tient.
    notch: u8,
    least: u8,
    /// Côté des cellules au cran zéro.
    finest: f32,
    /// Centre et rayon du liquide au dernier calcul.
    ball: (Vec3, f32),
    /// Volume, en particules ordinaires : une grosse en vaut plusieurs.
    grains: f64,
    /// Volume (m³) donné au bec et pas encore lancé, puis celui que le calcul en cours fait sortir.
    given: f64,
    coming: f64,
    /// Temps passé avec un calcul très en avance (s).
    eased: f32,
    /// Ticks de suite où le calcul n'a pas tenu dans sa part de tick.
    slow: u32,
    /// Pas allongés, le temps que la machine suive.
    hurried: bool,
    pace: Pace,
    /// Le calcul a pris du retard : la dernière image reste, sans revenir en arrière.
    held: bool,
    /// Temps de jeu passé sans que le liquide avance (s).
    skipped: f32,
    /// Part de ce temps jamais rattrapée, depuis le début (s).
    lost: f32,
    /// Où était le liquide, et le temps passé depuis (s).
    mark: Option<(Extent, f32)>,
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
            notch: 0,
            least: 0,
            finest: cell,
            ball: (Vec3::ZERO, 0.0),
            grains: 0.0,
            given: 0.0,
            coming: 0.0,
            eased: 0.0,
            slow: 0,
            hurried: false,
            pace: Pace::default(),
            held: false,
            skipped: 0.0,
            lost: 0.0,
            mark: None,
        }
    }

    /// Vrai si, depuis [`REST`] secondes, le liquide tremble sur place : ni son centre ni son
    /// étalement n'avancent. Plus mince que ses cellules, un film ne s'arrête jamais de trembler.
    fn goes_nowhere(&mut self, now: &Extent, span: f32) -> bool {
        let Some((mark, age)) = &mut self.mark else {
            self.mark = Some((*now, 0.0));
            return false;
        };
        *age += span;
        if *age < REST {
            return false;
        }
        let moved = (now.middle.distance(mark.middle)).max(now.spread.distance(mark.spread));
        let still = moved < DRIFT * *age && now.mean < TREMBLE;
        self.mark = Some((*now, 0.0));
        still
    }

    /// Cellule adaptée à un filet de rayon `radius`.
    pub fn cell_for(radius: f32) -> f32 {
        (radius / ACROSS).max(FINE)
    }

    pub fn is_empty(&self) -> bool {
        self.parcels.is_empty() && self.pending() <= 0.0
    }

    /// Donne au bec `volume` m³ à faire couler.
    pub fn give(&mut self, volume: f64) {
        self.given += volume;
    }

    /// Volume parti de sa source, qui n'est pas encore en particules (m³).
    pub fn pending(&self) -> f64 {
        self.given + self.coming
    }

    pub fn count(&self) -> usize {
        self.parcels.len()
    }

    pub fn volume(&self) -> f64 {
        self.grains * f64::from(self.cell.powi(3) / 8.0) + self.pending()
    }

    pub fn cell(&self) -> f32 {
        self.cell
    }

    pub fn cost(&self) -> (f32, usize) {
        self.cost
    }

    pub fn lost(&self) -> f32 {
        self.lost
    }

    /// Peau à dessiner `behind` secondes avant la fin du tick, et son avance sur cet instant.
    pub fn skin(&self, behind: f32) -> Option<(usize, &Shown, f32)> {
        let behind = if self.held { 0.0 } else { behind };
        let first = self.shown.first()?;
        let n = (self.shown.iter())
            .position(|s| s.early <= behind + 1e-4)
            .unwrap_or(0);
        let shown = self.shown.get(n).unwrap_or(first);
        Some((n, shown, (behind - shown.early).max(0.0)))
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
                bin.0 += p.at * p.weight;
                bin.1 += p.velocity * p.weight;
                bin.2 += p.weight;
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
    result: Outcome,
}

/// Ce qu'un calcul rend au jeu.
struct Outcome {
    /// Copie des particules, pour le composant.
    parcels: Arc<Vec<Parcel>>,
    shown: Vec<Shown>,
    seconds: f32,
    pace: Pace,
    /// Temps de jeu calculé (s).
    span: f32,
    extent: Extent,
    /// Du liquide est tombé trop loin de sa source : il est perdu.
    lost: bool,
}

/// Ce que coûte un calcul : ses pas, et ce qui n'en dépend pas.
#[derive(Clone, Copy, Default)]
struct Pace {
    /// Plus long pas possible (s de jeu).
    step: f32,
    /// Durée d'un pas, puis du reste (s).
    each: f32,
    rest: f32,
}

impl Pace {
    /// Temps de jeu à calculer (s), entre un tick `dt` et `most`. Rendu entre deux ticks, un calcul
    /// attend le suivant, et un pas écourté coûte autant qu'un pas entier : le meilleur remplit de
    /// pas entiers les ticks qu'il prend de toute façon.
    fn span(self, dt: f32, most: f32) -> f32 {
        let steps = |span: f32| (span / self.step.max(1e-4) - 0.01).ceil().max(1.0);
        let speed = |span: f32| {
            let seconds = steps(span) * self.each + self.rest;
            span / (seconds / (FILLED * dt)).ceil().max(1.0)
        };
        let whole = (1..=16).map(|n| n as f32 * self.step);
        let mut best = dt;
        for span in whole.chain([most]).filter(|s| *s > dt && *s <= most) {
            if speed(span) > 1.01 * speed(best) {
                best = span;
            }
        }
        best
    }
}

/// Sous cette vitesse d'ensemble (m/s), un liquide qui tremble sur place est posé : celle d'un miel qui
/// s'endort déjà parce que ses particules ralentissent.
const DRIFT: f32 = 3e-4;
/// Plus grande vitesse moyenne (m/s) de ce tremblement. Au-delà, il tourne peut-être sur lui-même.
const TREMBLE: f32 = 0.025;

/// Particules voisines dont la vitesse est moyennée pour savoir si le liquide va quelque part.
const GROUP: usize = 32;

/// Place et vitesses du liquide.
#[derive(Clone, Copy)]
struct Extent {
    low: Vec3,
    high: Vec3,
    /// Plus grande vitesse, et moyenne quadratique de celles des groupes de particules (m/s).
    pace: f32,
    mean: f32,
    /// Volume, en particules ordinaires.
    grains: f64,
    /// Centre du volume, et étalement autour de lui selon chaque axe (m).
    middle: Vec3,
    spread: Vec3,
}

impl Extent {
    /// Boule qui contient tout le liquide.
    fn ball(&self) -> (Vec3, f32) {
        if self.low.cmpgt(self.high).any() {
            return (Vec3::ZERO, 0.0);
        }
        let middle = (self.low + self.high) / 2.0;
        (middle, self.low.distance(self.high) / 2.0)
    }

    fn of(parcels: &[Parcel]) -> Self {
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        let (mut most, mut sum, mut grains) = (0.0_f32, 0.0, 0.0);
        let (mut place, mut square) = (DVec3::ZERO, DVec3::ZERO);
        // Près du liquide, les carrés gardent leurs décimales.
        let from = parcels.first().map_or(Vec3::ZERO, |p| p.at);
        // Rangées par blocs, celles d'un même groupe sont voisines. La tension fait frémir les
        // particules d'une eau posée, chacune de son côté : ensemble, elles ne vont nulle part.
        for group in parcels.chunks(GROUP) {
            let (mut way, mut weight) = (Vec3::ZERO, 0.0);
            for p in group {
                low = low.min(p.at);
                high = high.max(p.at);
                most = most.max(p.velocity.length_squared());
                way += p.velocity * p.weight;
                weight += p.weight;
                let away = (p.at - from).as_dvec3();
                place += away * f64::from(p.weight);
                square += away * away * f64::from(p.weight);
            }
            sum += f64::from(way.length_squared() / weight);
            grains += f64::from(weight);
        }
        let (place, square) = (place / grains.max(1.0), square / grains.max(1.0));
        Self {
            low,
            high,
            middle: from + place.as_vec3(),
            spread: (square - place * place)
                .max(DVec3::ZERO)
                .as_vec3()
                .map(f32::sqrt),
            pace: most.sqrt(),
            mean: (sum / grains.max(1.0)).sqrt() as f32,
            grains,
        }
    }
}

enum State {
    /// Repris par [`take_back`].
    Taken,
    Idle(Box<Bulk>),
    Busy(se_core::beside::Job<Done>),
}

struct Work {
    state: State,
    /// Solides relevés au dernier lancement, et la région où ils l'ont été.
    solids: Vec<NearSolid>,
    region: (Vec3, Vec3),
    extent: Extent,
}

impl Work {
    fn is_running(&self) -> bool {
        matches!(&self.state, State::Busy(job) if !job.is_finished())
    }
}

/// Calculs en cours.
#[derive(Resource, Default)]
struct Works(BTreeMap<Entity, Work>);

/// Bec d'un jet : le débit fixe le rayon du filet, sauf s'il devait gonfler à la sortie.
fn nozzle_of(spout: &super::Spout) -> Nozzle {
    if spout.half != Vec3::ZERO {
        // Le bord d'où tombe une nappe : sa forme change peu, son débit à chaque tick.
        return Nozzle {
            at: spout.at,
            velocity: spout.velocity,
            radius: spout.radius,
            open: spout.open,
            half: spout.half,
            rate: None,
        };
    }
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
        ..Nozzle::default()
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
    let dresser = world.get_resource::<SkinDresser>().cloned();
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
        LiquidDetail::Full { cells, live } => (cells, live),
        LiquidDetail::Drops => (0, false),
    };
    let mut blobs: Vec<(Entity, LiquidDrops)> = order
        .into_iter()
        // Prêté, pas retiré : changer d'archétype coûte plus que tout le reste d'une flaque endormie.
        .filter_map(|(_, e)| Some((e, std::mem::take(&mut *world.get_mut::<LiquidDrops>(e)?))))
        .collect();
    let waters = pools(world);
    let notches = choose(world, &blobs, budget, dt);
    let eases = !(world.get_resource::<Detail>()).is_some_and(|d| d.settings().everything);
    let mut arrived = Vec::new();
    for (n, (entity, blob)) in blobs.iter_mut().enumerate() {
        // Au rythme réel, le jeu n'attend jamais l'eau : une seule attente retarde l'image, le tick
        // suivant arrive aussitôt, attend à son tour, et la partie n'en sort plus.
        if live && works.0.get(entity).is_some_and(Work::is_running) {
            if let Some(full) = &mut blob.full {
                full.held = true;
                full.skipped += dt;
                let most = CATCH_UP * dt;
                if full.skipped > most
                    && let Some(slot) = &blob.spout
                {
                    let share = most / full.skipped.min(most + dt);
                    let water = blob.liquid.as_str();
                    arrived.extend(spare((full, slot), share, gravity, (&waters, water, n)));
                }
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
        let liquid = Liquid::of(&fluid, blob.kelvin);
        // Endormi, sans rien autour qui ait changé : tout reste en place.
        if budget > 0
            && blob.is_asleep()
            && blob.drops.is_empty()
            && blob.spout.is_none_or(|s| !s.open)
            && waters.is_empty()
            && let (Some(full), Some(kept)) = (&blob.full, works.0.get(entity))
            && let State::Idle(bulk) = &kept.state
            && notches[n].max(full.least) == full.notch
            && (bulk.gravity, bulk.liquid) == (gravity, liquid)
            && full.given == 0.0
            && full.skipped == 0.0
            && (world.get_resource::<Physics3d>()).is_some_and(|p| {
                p.still_near(kept.region, &QueryFilter3d::solid_ground(), &kept.solids)
            })
        {
            continue;
        }
        let mut work = works.0.remove(entity);
        // Les particules rendues par le calcul, tant que rien ici ne les change.
        let (mut same, mut extent) = match &work {
            Some(Work {
                state: State::Idle(_),
                extent,
                ..
            }) => (blob.full.as_ref().map(|f| f.parcels.clone()), Some(*extent)),
            _ => (None, None),
        };
        let (mut bulk, result) = take_back(blob, work.as_mut(), liquid);
        if let Some(result) = result {
            blob.revision = blob.revision.wrapping_add(1);
            let one = bulk.parcel_volume();
            let matter = Matter {
                density: liquid.density,
                viscosity: liquid.thickness.at(liquid.kelvin) / liquid.density,
                yield_stress: liquid.yield_stress,
                tension: liquid.tension,
            };
            let near = work.as_ref().map_or(&[][..], |w| &w.solids);
            let each = result.seconds * dt / result.span;
            let late = live && each > SHARE * dt;
            let sunk = sink(&mut bulk, &waters, &blob.liquid, near);
            same = sunk.is_empty().then_some(result.parcels);
            arrived.extend(sunk.into_iter().map(|p| {
                let drop = Droplet {
                    at: p.at,
                    velocity: p.velocity,
                    volume: one * p.weight,
                    ..Droplet::default()
                };
                Moving::new(drop, matter, n)
            }));
            if result.lost {
                report.problems.push(format!(
                    "du liquide « {} » tombe sans fin : aucun sol sous lui, il est perdu",
                    blob.liquid
                ));
            }
            let still = STILL / (1.0 + matter.viscosity / 1e-5).sqrt();
            let steady =
                (blob.full.as_mut()).is_some_and(|f| f.goes_nowhere(&result.extent, result.span));
            blob.calm = if steady {
                blob.calm.max(REST)
            } else if result.extent.mean < still {
                blob.calm + result.span
            } else {
                0.0
            };
            extent = Some(result.extent);
            if let Some(full) = &mut blob.full {
                full.shown = Arc::new(result.shown);
                full.held = false;
                full.coming = 0.0;
                full.cost = (each, bulk.effort().cells);
                full.pace = result.pace;
                full.slow = if late {
                    full.slow + (each / dt).ceil().min(STUCK) as u32
                } else {
                    0
                };
                full.hurried |= late;
                let easy = if full.hurried { EASY_HURRIED } else { EASY };
                full.eased = if each < easy * dt {
                    full.eased + result.span
                } else {
                    0.0
                };
                let largest = (blob.spout).map_or(COARSE, |s| {
                    let widest = if s.half == Vec3::ZERO {
                        THICKEST
                    } else {
                        THICKEST_FALL
                    };
                    widest * s.radius
                });
                if full.slow >= SLOW && bulk.cell() * 2.0_f32.cbrt() <= 1.001 * largest {
                    (full.slow, full.eased) = (0, 0.0);
                    full.least = full.notch + 1;
                } else if full.eased > EASED && full.hurried {
                    (full.eased, full.hurried) = (0.0, false);
                } else if full.eased > EASED && full.least > 0 {
                    full.eased = 0.0;
                    full.least -= 1;
                }
            }
        }
        blob.spray &= !blob.drops.is_empty();
        if !blob.spray {
            for d in blob.drops.drain(..) {
                bulk.add(d.at, d.volume, d.velocity);
                (same, extent) = (None, None);
                blob.calm = 0.0;
            }
        }
        // Plus gros tout de suite, plus fin un cran à la fois ; le fil du calcul s'en charge.
        let notch = blob.full.as_ref().map_or(0, |f| {
            notches[n].max(f.least).max(f.notch.saturating_sub(1))
        });
        let now = blob.full.as_ref().map_or(0, |f| f.notch);
        if notch < now {
            blob.calm = 0.0;
        }
        let spout = blob.spout.take();
        // Les ticks sautés se rattrapent si la machine va plus vite que le jeu ; sinon l'eau coule un
        // peu moins vite.
        let (span, slower) = blob.full.as_mut().map_or((dt, 1.0), |f| {
            let skipped = std::mem::take(&mut f.skipped);
            let most = dt + skipped.min(CATCH_UP * dt);
            let more = if f.cost.0 < SHARE * dt {
                most - dt
            } else {
                f.pace.span(dt, most) - dt
            };
            f.lost += skipped - more;
            // Un calcul très en retard a déjà laissé passer une partie de l'eau.
            (dt + more, (dt + more) / (dt + skipped.min(CATCH_UP * dt)))
        });
        if slower < 1.0 {
            let water = blob.liquid.as_str();
            if let (Some(full), Some(slot)) = (&mut blob.full, &spout) {
                arrived.extend(spare((full, slot), slower, gravity, (&waters, water, n)));
            }
        }
        // Ce que la source a donné sort en entier, même si le calcul précédent était en retard.
        let given = blob.full.as_ref().map_or(0.0, |f| f.given);
        let pouring = given > 0.0;
        bulk.nozzles = (spout.iter())
            .map(|s| Nozzle {
                open: pouring,
                rate: Some((given / f64::from(span)) as f32),
                ..nozzle_of(s)
            })
            .collect();
        // Au tick suivant, le bec dira s'il coule encore.
        blob.spout = spout.map(|s| super::Spout { open: false, ..s });
        bulk.gravity = gravity;
        bulk.liquid = liquid;
        // « Tout calculer » : le cœur aussi reste fin.
        bulk.ease_core(eases);
        bulk.hurry(blob.full.as_ref().is_some_and(|f| f.hurried));
        let full = blob.full.get_or_insert_with(|| Full::new(bulk.cell()));
        full.cell = bulk.cell();
        full.grains = match (&same, &extent) {
            (Some(_), Some(e)) => e.grains,
            _ => bulk.parcels.iter().map(|p| f64::from(p.weight)).sum(),
        };
        full.parcels = same.unwrap_or_else(|| Arc::new(bulk.parcels.clone()));
        if budget == 0 {
            // Le réglage vient de changer : tout repasse en gouttes.
            blob.drops = full.droplets();
            blob.owed += full.pending();
            blob.full = None;
            continue;
        }
        if bulk.parcels.is_empty() && !pouring {
            blob.full = None;
            continue;
        }
        let extent = extent.unwrap_or_else(|| Extent::of(&bulk.parcels));
        if let Some(full) = &mut blob.full {
            full.ball = match bulk.nozzles.first() {
                Some(nozzle) if bulk.parcels.is_empty() => (nozzle.at, 0.0),
                _ => extent.ball(),
            };
        }
        let widest = bulk.cell() * (f32::from(notch.saturating_sub(now)) / 3.0).exp2();
        let region = region(&bulk, extent, span, widest);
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
            if let Some(full) = &mut blob.full {
                full.mark = None;
            }
        }
        let state = if blob.calm >= REST && !pouring && notch == now {
            Some(State::Idle(bulk))
        } else {
            let dressing = (home, dresser.clone());
            launch(
                bulk,
                solids.clone(),
                dressing,
                (now, notch),
                (span, dt, live),
            )
        };
        if let (Some(State::Busy(_)), Some(full)) = (&state, &mut blob.full) {
            (full.coming, full.given) = (full.given, 0.0);
            full.notch = notch;
        }
        // Sans fil pour le calculer, il sera refait des particules gardées.
        if let Some(state) = state {
            works.0.insert(
                *entity,
                Work {
                    state,
                    solids,
                    region,
                    extent,
                },
            );
        }
    }
    let sprayed = blobs.iter().map(|(_, b)| b.drops.len()).collect::<Vec<_>>();
    land(world, waters, arrived, pours, &mut blobs);
    for ((entity, mut blob), before) in blobs.into_iter().zip(sprayed) {
        blob.spray |= blob.drops.len() > before;
        blob.thrown.retain_mut(|t| {
            t.age += dt;
            t.age < super::ANNOUNCED
        });
        if let Some(mut place) = world.get_mut::<LiquidDrops>(entity) {
            *place = blob;
        }
    }
    world.insert_resource(works);
}

/// Zones des versements dans le socle commun.
#[derive(Resource, Default)]
struct Zoned(BTreeMap<Entity, ZoneId>);

/// Les liquides versés dans le socle du détail variable.
fn system(detail: &mut Detail) -> SystemId {
    // Un cran de moins : cellules plus petites d'un quart, deux fois plus nombreuses, et des pas
    // plus courts d'autant.
    let step = 2.0_f32.cbrt();
    let law = Law::new(NOTCHES + 1, step, 2.0 * step);
    detail.join(
        Spec::new("poured_liquids", "liquides versés", Share::Cpu, law)
            .group("physics")
            .eases("finesse des liquides versés")
            .reference(0.5),
    )
}

/// Cran de chaque versement : le premier dont l'écart tient sous un pixel, puis de plus gros là où
/// cela se voit le moins tant que la scène dépasse `budget` cellules.
fn choose(world: &mut World, blobs: &[(Entity, LiquidDrops)], budget: usize, dt: f32) -> Vec<u8> {
    if budget == 0 {
        // Tout va repasser en gouttes.
        return (blobs.iter())
            .map(|(_, b)| b.full.as_ref().map_or(0, |f| f.notch))
            .collect();
    }
    let eye = world.get_resource::<LiquidEye>().and_then(|e| e.0);
    let mut detail = world.remove_resource::<Detail>().unwrap_or_default();
    let mut zoned = world.remove_resource::<Zoned>().unwrap_or_default();
    let own = system(&mut detail);
    let zones = detail.zones_mut(own);
    zoned.0.retain(|e, zone| {
        let kept = blobs.iter().any(|(b, _)| b == e);
        if !kept {
            zones.remove(*zone);
        }
        kept
    });
    // Cran actuel, cellules, et pixels d'écart au cran zéro.
    let mut seen = Vec::with_capacity(blobs.len());
    let mut spent = 0.0;
    for (entity, blob) in blobs {
        let zone = *zoned.0.entry(*entity).or_insert_with(|| zones.add());
        let (notch, cells, pixels) = blob.full.as_ref().map_or((0, 0.0, 1.0), |f| {
            let (at, radius) = f.ball;
            let blunt = BLUNT * f.finest;
            let pixels = eye.map_or(1e3, |e| e.pixels(at.as_dvec3(), radius, blunt));
            // Les particules gardées datent d'avant le changement de cran en cours.
            let finer = f.cell / (f.finest * (f32::from(f.notch) / 3.0).exp2());
            let cells = (f.grains / 8.0) as f32 * finer.powi(3);
            (f.notch, cells, pixels)
        });
        let asleep = blob.is_asleep();
        // Endormi, il ne coûte rien : inutile de le grossir, ou de lui compter des cellules.
        let (cells, idle) = if asleep { (0.0, cells) } else { (cells, 0.0) };
        if !asleep {
            spent += blob.full.as_ref().map_or(0.0, |f| f.cost.0);
        }
        let coarsest = f32::from(NOTCHES);
        zones.set(
            zone,
            Need {
                error: pixels * (coarsest / 3.0).exp2(),
                work: cells * (f32::from(notch) - coarsest).exp2() / 1000.0,
            },
        );
        seen.push((zone, notch, cells, pixels, asleep.then_some(idle)));
    }
    detail.spent(own, spent * 1e3);
    detail.plan(Share::Cpu, dt);
    let zones = detail.zones(own);
    let mut out: Vec<u8> = (seen.iter())
        .map(|(zone, ..)| NOTCHES - zones.level(*zone).min(NOTCHES))
        .collect();
    let at = |n: usize, notch: u8| {
        let (_, now, cells, ..) = seen[n];
        cells * (f32::from(now) - f32::from(notch)).exp2()
    };
    let total = |out: &[u8]| (0..out.len()).map(|n| at(n, out[n])).sum::<f32>();
    let budget = budget as f32;
    // Écart à l'écran à ce cran (pixels).
    let blunt = |n: usize, notch: u8| seen[n].3 * (f32::from(notch) / 3.0).exp2();
    while total(&out) > budget {
        let least = (0..out.len())
            .filter(|n| out[*n] < MOST_NOTCHES && seen[*n].2 > 0.0)
            .min_by(|a, b| blunt(*a, out[*a]).total_cmp(&blunt(*b, out[*b])));
        let Some(n) = least else { break };
        out[n] += 1;
    }
    // Un versement juste à la limite changerait de finesse à chaque tick : quand la scène est pleine,
    // il ne redevient fin que s'il se voit nettement plus que ceux qu'elle grossit.
    let full = total(&out) > (1.0 - SPARE) * budget;
    let accepted = (0..out.len())
        .filter(|n| out[*n] > 0 && seen[*n].2 > 0.0)
        .map(|n| blunt(n, out[n]))
        .fold(0.0, f32::max);
    let mut spare = (1.0 - SPARE) * budget - total(&out);
    for n in 0..out.len() {
        let now = seen[n].1;
        if let Some(idle) = seen[n].4 {
            // Le rendre fin le réveille : seulement si ses facettes se voient, un à la fois, et si la
            // scène a la place.
            let awake = idle * (f32::from(now) - f32::from(out[n])).exp2();
            let shows = eye.is_some() && blunt(n, now) > ROUGH;
            if out[n] >= now || !shows || spare < awake {
                out[n] = now;
            } else {
                spare = 0.0;
            }
        } else if out[n] < now && full && blunt(n, now) < PLAIN * accepted {
            out[n] = now;
        }
    }
    world.insert_resource(detail);
    world.insert_resource(zoned);
    out
}

/// Le liquide après le dernier calcul, ses images, et leur durée ; refait à partir des particules
/// gardées si ce calcul manque.
fn take_back(
    blob: &LiquidDrops,
    work: Option<&mut Work>,
    liquid: Liquid,
) -> (Box<Bulk>, Option<Outcome>) {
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
        return (afresh(), None);
    };
    match std::mem::replace(&mut work.state, State::Taken) {
        State::Taken => (afresh(), None),
        State::Idle(bulk) => (bulk, None),
        State::Busy(handle) => match handle.join() {
            Ok(done) => (done.bulk, Some(done.result)),
            Err(_) => {
                tracing::error!("l'écoulement de « {} » a échoué : repris", blob.liquid);
                (afresh(), None)
            }
        },
    }
}

/// Au ralenti, tout ce que la nappe donne s'entasserait dans la chute, qui serait encore plus lourde :
/// elle n'en montre que la part `share`. Rend le reste, qui passe tout de suite à l'eau d'en bas.
fn spare(
    (full, slot): (&mut Full, &super::Spout),
    share: f32,
    gravity: Vec3,
    (waters, liquid, owner): (&[Pool], &str, usize),
) -> Vec<Moving> {
    // Un filet versé n'a pas d'eau d'en bas : il s'épaissit.
    if slot.half == Vec3::ZERO || full.given <= 0.0 {
        return Vec::new();
    }
    let Some(foot) = foot(slot, gravity, waters, liquid) else {
        return Vec::new();
    };
    let spared = full.given * f64::from(1.0 - share);
    full.given -= spared;
    (0..WIDTHS)
        .map(|i| {
            let aside = (i as f32 + 0.5) / WIDTHS as f32 * 2.0 - 1.0;
            let drop = Droplet {
                at: foot + slot.half * aside,
                volume: (spared / f64::from(WIDTHS)) as f32,
                ..Droplet::default()
            };
            Moving::new(drop, Matter::default(), owner)
        })
        .collect()
}

/// Où l'eau d'une chute touche celle d'en bas, au milieu de sa largeur.
fn foot(slot: &super::Spout, gravity: Vec3, waters: &[Pool], liquid: &str) -> Option<Vec3> {
    // Trois secondes de chute, soit 45 m.
    (1..360)
        .map(|n| n as f32 / 120.0)
        .map(|t| slot.at + slot.velocity * t + gravity * (0.5 * t * t))
        .find(|at| {
            // Là d'où elle part, la même étendue est au-dessus d'elle.
            slot.at.y - at.y > 2.0 * slot.radius
                && (waters.iter()).any(|w| w.takes(*at, slot.radius, liquid, &[]))
        })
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

/// Boîte où le liquide peut aller pendant ce tick, calculé sur des cellules de côté `cell`.
fn region(bulk: &Bulk, extent: Extent, dt: f32, cell: f32) -> (Vec3, Vec3) {
    let Extent {
        mut low,
        mut high,
        mut pace,
        ..
    } = extent;
    for n in &bulk.nozzles {
        // Une fente va d'un mur à l'autre : sans ses bouts, les murs manqueraient au premier tick.
        let wide = n.half.abs() + n.radius;
        low = low.min(n.at - wide);
        high = high.max(n.at + wide);
        pace = pace.max(n.velocity.length());
    }
    let margin = (pace + 10.0 * dt) * dt + (REACH + 8.0) * cell;
    (low - margin, high + margin)
}

/// `true` si un solide a bougé, est apparu ou a disparu là où les parois sont déjà relevées.
fn moved(before: &[NearSolid], (low, high): (Vec3, Vec3), now: &[NearSolid]) -> bool {
    let known = |s: &NearSolid| s.meets(low, high);
    let same = |s: &NearSolid, all: &[NearSolid]| all.iter().any(|o| o.same_place(s));
    now.iter().any(|s| known(s) && !same(s, before)) || before.iter().any(|s| !same(s, now))
}

/// Calcule la suite dans un fil à part, en passant du cran `now` au cran `notch`.
fn launch(
    bulk: Box<Bulk>,
    solids: Vec<NearSolid>,
    (home, dresser): (Option<Vec3>, Option<SkinDresser>),
    (now, notch): (u8, u8),
    (dt, tick, live): (f32, f32, bool),
) -> Option<State> {
    let job = move || {
        let clock = Instant::now();
        let mut bulk = bulk;
        for _ in now..notch {
            bulk.coarsen();
        }
        for _ in notch..now {
            bulk.refine();
        }
        let slices = (dt / PICTURE).round().max(1.0) as u32;
        let slice = dt / slices as f32;
        let moving = solids.iter().any(|s| !s.fixed);
        let cell = bulk.cell();
        let mut shown = Vec::with_capacity(slices as usize);
        let (mut steps, mut stepping) = (0, 0.0);
        for i in 0..slices {
            if moving {
                bulk.walls_changed();
            }
            // Les corps continuent leur mouvement pendant le tick.
            let ahead = -(i as f32 + 0.5) * slice;
            let begin = clock.elapsed();
            steps += bulk.advance(slice, &|p| around(&solids, p, ahead, cell));
            stepping += (clock.elapsed() - begin).as_secs_f32();
            // Un tick rattrapé est déjà passé : personne ne verra sa peau.
            let early = (slices - 1 - i) as f32 * slice;
            if early > tick - 1e-4 {
                continue;
            }
            let skin = bulk.skin();
            shown.push(Shown {
                early,
                dressed: dresser.as_ref().map(|d| (d.0)(&skin)),
                skin,
            });
        }
        let before = bulk.parcels.len();
        if let Some(home) = home {
            (bulk.parcels).retain(|p| home.distance_squared(p.at) < LOST * LOST);
        }
        let seconds = clock.elapsed().as_secs_f32();
        let result = Outcome {
            parcels: Arc::new(bulk.parcels.clone()),
            shown,
            seconds,
            pace: Pace {
                step: bulk.longest_step(),
                each: stepping / steps.max(1) as f32,
                rest: seconds - stepping,
            },
            span: dt,
            extent: Extent::of(&bulk.parcels),
            lost: bulk.parcels.len() < before,
        };
        Done { bulk, result }
    };
    // Hors du temps réel, le jeu attend de toute façon ce calcul : il prend tous les cœurs.
    let run = move || {
        if live {
            se_core::par_beside(job)
        } else {
            job()
        }
    };
    match se_core::beside::spawn("liquide", run) {
        Ok(handle) => Some(State::Busy(handle)),
        Err(e) => {
            tracing::error!("aucun fil pour l'écoulement ({e}) : il attend");
            None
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Un calcul rendu entre deux ticks attend le suivant : sans rien de plus à faire, un tick de
    /// calcul à peine trop long mettait l'eau à mi-vitesse.
    #[test]
    fn a_long_computation_fills_the_ticks_it_takes() {
        let dt = 1.0 / 60.0;
        // Vitesse de l'eau quand un pas d'un tick prend `each` tick.
        let speed = |each: f32, step: f32| {
            let pace = Pace {
                step: step * dt,
                each: each * dt,
                rest: 0.1 * dt,
            };
            let span = pace.span(dt, (1.0 + CATCH_UP) * dt);
            let steps = (span / pace.step - 0.01).ceil();
            assert!(span >= dt && (steps * pace.step - span).abs() < 1e-3 * dt || span == dt);
            span / dt / (steps * each + 0.1).ceil()
        };
        for (each, step, least) in [
            (0.5, 1.0, 0.99),
            (0.8, 1.0, 0.74),
            (1.1, 1.0, 0.6),
            (1.3, 1.0, 0.6),
            (2.0, 1.0, 0.4),
            (0.8, 0.7, 0.6),
        ] {
            let speed = speed(each, step);
            assert!(speed >= least, "{each} tick par pas de {step} : {speed}");
        }
    }

    /// Sans les murs à ses bouts, une chute neuve jetait des gouttes au travers.
    #[test]
    fn a_new_slot_reads_the_walls_at_its_ends() {
        let water = Liquid {
            density: 998.0,
            thickness: crate::bulk::Thickness::Constant(1e-3),
            yield_stress: 0.0,
            tension: 0.072,
            contact: 0.8,
            kelvin: 293.15,
            cooling: None,
        };
        let mut bulk = Bulk::new(water, 0.006);
        bulk.nozzles.push(Nozzle {
            velocity: Vec3::new(0.6, 0.0, 0.0),
            radius: 0.007,
            open: true,
            half: Vec3::new(0.0, 0.0, 0.5),
            ..Nozzle::default()
        });
        let (low, high) = region(&bulk, Extent::of(&bulk.parcels), 1.0 / 60.0, 0.006);
        assert!(low.z < -0.55 && high.z > 0.55, "{low} {high}");
    }
}
