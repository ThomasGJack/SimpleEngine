//! Petits volumes de liquide en gouttes (phase 161) : seau renversé, robinet, cuve percée.
//!
//! Une goutte porte un volume exact. Dès qu'elle touche une eau plus grande (étendue qui coule,
//! cuve, lac), elle s'y ajoute et disparaît ; dans un verre ou un seau, elle reste. Un choc
//! rapide renvoie une part en éclaboussures, prise sur ce volume : rien ne se crée ni ne se perd.

mod falls;
mod full;
mod solver;

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use glam::{DVec3, Vec2, Vec3};
use se_command::entity_by_id;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With};
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{EntityId, LiquidFlow, LiquidSource, LiquidTank, Transform3d, Water};
use se_matter::Fluid;
use se_physics::{NearSolid, Physics3d, QueryFilter3d};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::flow::{FlowField, FlowSheet, FlowView};
use crate::ripples::TankRipples;
use crate::tank::pour_into;
use crate::{Cache, LiquidReport};
pub use falls::{OpenLip, open_lips};
pub use full::{Dressed, LiquidDetail, LiquidEye, Shown, SkinDresser};
use solver::{Matter, Moving, Spout};

/// Gouttes calculées à la fois, au plus.
pub const MAX_DROPS: usize = 4000;
/// Gouttes d'un volume versé d'un coup, au plus.
const PER_SPILL: f64 = 1500.0;
/// Plus petite goutte versée (m³) : un demi-millilitre.
const SMALLEST: f64 = 5e-7;
/// Grossissement des gouttes quand la scène en est pleine.
const COARSER: f32 = 15.0;
/// Plus petit point d'un filet (m³).
const FINEST: f64 = 5e-8;
/// Plus petite éclaboussure (m³).
const SPECK: f32 = 2e-8;
/// Gouttes qu'un jet lâche par seconde, au plus.
const PER_SECOND: f32 = 400.0;
/// Sous cette vitesse moyenne (m/s) pendant [`REST`] secondes, les gouttes dorment.
const STILL: f32 = 0.02;
const REST: f32 = 1.0;
/// Une goutte partie plus loin que cela de sa source est perdue (m).
const LOST: f32 = 300.0;
/// Vitesses de choc (m/s) où l'eau commence à éclabousser, puis éclabousse le plus.
pub(crate) const SPLASH: [f32; 2] = [1.0, 5.0];
/// Gouttes d'une gerbe, au plus.
const CROWN: f64 = 300.0;
/// Débit d'un trou net rapporté à celui d'un fluide parfait : la veine se contracte.
const HOLE: f32 = 0.61;
/// Octets d'une goutte enregistrée.
const BYTES: usize = 28;

/// Point de l'axe d'un filet en l'air.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThreadPoint {
    pub at: Vec3,
    pub velocity: Vec3,
    pub radius: f32,
    /// Temps depuis la sortie du bec (s).
    pub age: f32,
}

/// Goutte de liquide.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Droplet {
    /// Centre (m).
    pub at: Vec3,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Volume (m³).
    pub volume: f32,
    /// Rang dans le filet d'un jet : deux rangs qui se suivent se touchent. 0 : goutte seule.
    pub strand: u32,
    /// `true` tant que le filet est en l'air : il tombe d'un seul tenant, sans se gonfler.
    pub flying: bool,
    /// Temps depuis sa sortie du bec (s) ; négatif : elle y est encore.
    pub age: f32,
    /// Normale de la paroi où elle est posée, zéro ailleurs : un film s'y étale.
    pub rests: Vec3,
}

/// Gouttes versées par une entité : source en jet, ou seau renversé au-dessus d'elle.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct LiquidDrops {
    /// Liquide de la bibliothèque `se_matter`.
    pub liquid: String,
    /// Gouttes en l'air ou retenues dans un récipient.
    pub drops: Vec<Droplet>,
    /// Volume à lâcher, plus petit qu'une goutte (m³).
    owed: f64,
    /// Temps passé sans bouger (s).
    calm: f32,
    /// Seaux versés depuis peu, à montrer aux autres joueurs.
    pub(crate) thrown: Vec<Thrown>,
    /// Change à chaque calcul.
    revision: u32,
    /// Chez un client : retard de l'image sur le calcul (s).
    pub(crate) lag: Option<f32>,
    /// Dernier bec, et enroulement de son filet.
    spout: Option<Spout>,
    /// Rang du dernier point de filet sorti.
    last: u32,
    /// Écoulement complet, s'il est demandé ([`LiquidDetail`]).
    full: Option<full::Full>,
    /// `true` : `drops` ne porte que des éclaboussures, qui restent des gouttes.
    pub(crate) spray: bool,
    /// Température à la sortie du bec (K), si elle est donnée.
    kelvin: Option<f32>,
}

/// Seau versé d'un coup : assez pour que chaque joueur refasse les mêmes gouttes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Thrown {
    pub at: Vec3,
    pub velocity: Vec3,
    /// Volume (m³).
    pub volume: f64,
    /// Rayon (m) du corps dont la chute a soulevé cette gerbe ; 0 pour un seau.
    #[serde(default)]
    pub crown: f32,
    /// Temps écoulé (s).
    #[serde(skip)]
    age: f32,
}

impl Thrown {
    pub fn fresh(self) -> Self {
        Self { age: 0.0, ..self }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    liquid: String,
    #[serde(default)]
    owed: f64,
    /// Position, vitesse et volume de chaque goutte : sept nombres de 4 octets, en base64.
    #[serde(default)]
    drops: String,
    /// Filets en l'air : place dans `drops`, rang, et temps depuis la sortie du bec (s).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    strands: Vec<(u32, u32, f32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    thrown: Vec<Thrown>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kelvin: Option<f32>,
}

impl Serialize for LiquidDrops {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Un écoulement complet est gardé en grosses gouttes : il repart d'elles.
        let coarse = (self.full.as_ref()).map(|full| {
            let mut all = self.drops.clone();
            all.extend(full.droplets());
            all
        });
        let drops = coarse.as_ref().unwrap_or(&self.drops);
        let mut raw = Vec::with_capacity(drops.len() * BYTES);
        for d in drops {
            let numbers = [d.at.to_array(), d.velocity.to_array()];
            for v in numbers.as_flattened().iter().chain([&d.volume]) {
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
        Saved {
            liquid: self.liquid.clone(),
            owed: self.owed + self.full.as_ref().map_or(0.0, full::Full::pending),
            drops: STANDARD.encode(raw),
            strands: (0_u32..)
                .zip(drops)
                .filter(|(_, d)| d.flying)
                .map(|(i, d)| (i, d.strand, d.age))
                .collect(),
            thrown: self.thrown.clone(),
            kelvin: self.kelvin,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for LiquidDrops {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let saved = Saved::deserialize(deserializer)?;
        let raw = STANDARD.decode(&saved.drops).map_err(D::Error::custom)?;
        if raw.len() % BYTES != 0 || raw.len() > BYTES * MAX_DROPS * 4 {
            return Err(D::Error::custom("gouttes enregistrées illisibles"));
        }
        let mut drops = Vec::with_capacity(raw.len() / BYTES);
        for bytes in raw.as_chunks::<BYTES>().0 {
            let n = |i: usize| {
                f32::from_le_bytes([
                    bytes[i * 4],
                    bytes[i * 4 + 1],
                    bytes[i * 4 + 2],
                    bytes[i * 4 + 3],
                ])
            };
            let drop = Droplet {
                at: Vec3::new(n(0), n(1), n(2)),
                velocity: Vec3::new(n(3), n(4), n(5)),
                volume: n(6),
                ..Droplet::default()
            };
            let sane = drop.at.is_finite() && drop.velocity.is_finite();
            if !sane || !(drop.volume > 0.0 && drop.volume <= 1.0) {
                return Err(D::Error::custom("goutte invalide"));
            }
            drops.push(drop);
        }
        let mut last = 0;
        for (place, strand, age) in saved.strands {
            if let Some(drop) = drops.get_mut(place as usize) {
                (drop.strand, drop.age, drop.flying) = (strand, age, true);
                last = last.max(strand);
            }
        }
        Ok(Self {
            liquid: saved.liquid,
            drops,
            owed: if saved.owed.is_finite() {
                saved.owed
            } else {
                0.0
            },
            calm: 0.0,
            thrown: saved.thrown,
            revision: 0,
            lag: None,
            spout: None,
            last,
            full: None,
            spray: false,
            kelvin: saved.kelvin.filter(|k| *k > 0.0),
        })
    }
}

impl LiquidDrops {
    /// Rejoue un seau versé ailleurs.
    pub(crate) fn replay(liquid: &str, thrown: &Thrown) -> Self {
        let mut out = Self::new(liquid);
        let volume = thrown.volume.clamp(0.0, 1.0);
        if thrown.crown > 0.0 {
            out.splash(thrown.at, volume, thrown.velocity, thrown.crown.min(50.0));
        } else {
            out.spill(thrown.at, volume, thrown.velocity);
        }
        out
    }

    /// Aucune goutte de `liquid`.
    #[must_use]
    pub fn new(liquid: &str) -> Self {
        Self {
            liquid: liquid.to_owned(),
            ..Self::default()
        }
    }

    /// `true` s'il ne reste ni goutte ni écoulement.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.drops.is_empty() && self.full.as_ref().is_none_or(full::Full::is_empty)
    }

    /// Gouttes, ou particules de l'écoulement complet.
    #[must_use]
    pub fn count(&self) -> usize {
        self.drops.len() + self.full.as_ref().map_or(0, full::Full::count)
    }

    /// Écoulement complet : numéro de la peau à dessiner `behind` secondes avant la fin du tick,
    /// cette peau, et ce qu'il lui reste à reculer (s).
    #[must_use]
    pub fn flowing_skin(&self, behind: f32) -> Option<(usize, &Shown, f32)> {
        self.full.as_ref()?.skin(behind)
    }

    /// Écoulement complet : durée du dernier calcul (s), et cellules de liquide.
    #[must_use]
    pub fn flowing_cost(&self) -> Option<(f32, usize)> {
        self.full.as_ref().map(full::Full::cost)
    }

    /// Temps de jeu (s) que l'écoulement complet n'a pas suivi, sur une machine trop lente : l'eau a
    /// coulé au ralenti d'autant.
    #[must_use]
    pub fn slowed(&self) -> f32 {
        self.full.as_ref().map_or(0.0, full::Full::lost)
    }

    /// Écoulement complet : côté d'une cellule (m).
    #[must_use]
    pub fn cell(&self) -> Option<f32> {
        self.full.as_ref().map(full::Full::cell)
    }

    /// `true` si l'eau s'est arrêtée : elle ne coûte plus rien.
    #[must_use]
    pub fn is_asleep(&self) -> bool {
        self.calm >= REST
    }

    /// Numéro du dernier calcul : tant qu'il ne change pas, l'image non plus.
    #[must_use]
    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// Chez un client en réseau : retard de l'image sur le calcul (s).
    #[must_use]
    pub fn lag(&self) -> Option<f32> {
        self.lag
    }

    /// Filets en l'air, du bec vers le bas : leur axe et leur rayon.
    #[must_use]
    pub fn threads(&self) -> Vec<Vec<ThreadPoint>> {
        let shown = |d: &&Droplet| d.flying && d.age >= 0.0;
        let mut line: Vec<&Droplet> = self.drops.iter().filter(shown).collect();
        line.sort_unstable_by_key(|d| std::cmp::Reverse(d.strand));
        let mut out = Vec::new();
        for (n, run) in line.chunk_by(|a, b| a.strand == b.strand + 1).enumerate() {
            let mut points: Vec<ThreadPoint> = Vec::with_capacity(run.len() + 2);
            let spout = self.spout.filter(|s| n == 0 && s.open);
            for (i, d) in run.iter().enumerate() {
                let above = match i {
                    0 => spout.map(|s| s.at),
                    _ => Some(run[i - 1].at),
                };
                let above = above.map(|p| p.distance(d.at));
                let below = run.get(i + 1).map(|b| b.at.distance(d.at));
                let ball = (3.0 * d.volume / (4.0 * std::f32::consts::PI)).cbrt();
                let length = match (above.filter(|_| i > 0), below) {
                    (Some(a), Some(b)) => (a + b) / 2.0,
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => above.unwrap_or(2.0 * ball),
                };
                let radius = (d.volume / (std::f32::consts::PI * length.max(1e-6))).sqrt();
                points.push(ThreadPoint {
                    at: d.at + self.sway(d.at),
                    velocity: d.velocity,
                    radius: radius.min(2.2 * ball),
                    age: d.age,
                });
            }
            if let (Some(s), Some(first)) = (spout, points.first().copied()) {
                let start = ThreadPoint {
                    at: s.at,
                    velocity: s.velocity,
                    radius: first.radius.max(s.radius.min(1.5 * first.radius)),
                    age: 0.0,
                };
                points.insert(0, start);
            }
            out.push(points);
        }
        out
    }

    /// `true` si le bas du filet reste au même endroit d'un tick à l'autre : il se pose, ou s'y
    /// brise en gouttes.
    #[must_use]
    pub fn is_steady(&self) -> bool {
        self.spout.is_some_and(|s| s.steady)
    }

    /// Place d'un point de filet en `at` autour de l'axe de sa chute : un liquide épais tourne en
    /// se posant.
    #[must_use]
    pub fn sway(&self, at: Vec3) -> Vec3 {
        self.spout.map_or(Vec3::ZERO, |s| s.coil.sway(at.y))
    }

    /// Réveille les gouttes.
    pub(crate) fn wake(&mut self) {
        self.calm = 0.0;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Volume en gouttes (m³).
    #[must_use]
    pub fn volume(&self) -> f64 {
        self.drops.iter().map(|d| f64::from(d.volume)).sum::<f64>()
            + self.full.as_ref().map_or(0.0, full::Full::volume)
            + self.owed
    }

    /// Ajoute une boule de `volume` m³ centrée en `at`, lancée à `velocity`.
    pub fn spill(&mut self, at: Vec3, volume: f64, velocity: Vec3) {
        let count = (volume / SMALLEST).clamp(1.0, PER_SPILL).ceil() as usize;
        let one = (volume / count as f64) as f32;
        let side = one.cbrt();
        // Les places d'une grille les plus proches du centre, dans un ordre fixe.
        let reach = ((count as f32).cbrt() * 0.62).ceil() as i32 + 1;
        let mut places = Vec::new();
        for y in -reach..=reach {
            for z in -reach..=reach {
                for x in -reach..=reach {
                    places.push((x * x + y * y + z * z, [y, z, x]));
                }
            }
        }
        places.sort_unstable();
        self.calm = 0.0;
        self.revision = self.revision.wrapping_add(1);
        self.thrown.push(Thrown {
            at,
            velocity,
            volume,
            crown: 0.0,
            age: 0.0,
        });
        self.drops
            .extend(places.iter().take(count).map(|(_, [y, z, x])| Droplet {
                at: at + Vec3::new(*x as f32, *y as f32, *z as f32) * side,
                velocity,
                volume: one,
                ..Droplet::default()
            }));
    }

    /// Gerbe soulevée par un corps de rayon `radius` entré dans l'eau en `at` à `velocity` : une
    /// couronne de gouttes projetées vers le haut et l'extérieur.
    pub(crate) fn splash(&mut self, at: Vec3, volume: f64, velocity: Vec3, radius: f32) {
        self.calm = 0.0;
        self.revision = self.revision.wrapping_add(1);
        self.thrown.push(Thrown {
            at,
            velocity,
            volume,
            crown: radius,
            age: 0.0,
        });
        self.spray = self.drops.is_empty() || self.spray;
        let count = (volume / SMALLEST).clamp(8.0, CROWN).ceil() as u32;
        let one = (volume / f64::from(count)) as f32;
        let seed = at.x.to_bits() ^ at.z.to_bits().rotate_left(16);
        let fall = -velocity.y.min(0.0);
        let along = Vec3::new(velocity.x, 0.0, velocity.z) * 0.3;
        self.drops.extend((0..count).map(|i| {
            let random = |n: u32| chance(seed.wrapping_add(i * 4 + n));
            let turn = (i as f32 + random(0)) / count as f32 * std::f32::consts::TAU;
            let out = Vec3::new(turn.cos(), 0.0, turn.sin());
            // Le bord de la couronne part le plus vite ; le reste retombe au pied.
            let pace = fall * (0.25 + 0.75 * random(1));
            Droplet {
                at: at + out * radius * (1.05 + 0.15 * random(2)) + Vec3::Y * 0.02,
                velocity: along + out * pace * (0.25 + 0.25 * random(3)) + Vec3::Y * pace * 0.8,
                volume: one,
                ..Droplet::default()
            }
        }));
    }
}

/// Solides relevés au tick précédent : tant qu'ils ne bougent pas, une eau calme peut dormir.
#[derive(Resource, Default)]
struct Rested(Vec<NearSolid>);

/// Nombre fixe entre 0 et 1 tiré de `seed`.
pub(crate) fn chance(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    (x % 65_536) as f32 / 65_536.0
}

/// Temps pendant lequel un seau versé est annoncé aux joueurs (s).
const ANNOUNCED: f32 = 2.0;

/// Eau plus grande que les gouttes rejoignent.
enum Pool {
    /// Étendue reçue du serveur : la case mouillée, ou le sol sec dessous.
    Seen(FlowSheet),
    Flow(Entity, FlowView, String),
    Tank {
        entity: Entity,
        low: Vec3,
        size: Vec3,
        level: f32,
    },
    Lake {
        center: Vec3,
        half: Vec2,
        bottom: f32,
    },
}

/// `true` si un objet qui n'est pas du décor sépare `p` du sol `bed` : l'eau d'un seau posé dans une
/// flaque reste dans le seau, même plus bas que la flaque.
fn carried(p: Vec3, bed: f32, solids: &[NearSolid]) -> bool {
    let foot = Vec3::new(p.x, bed.min(p.y - 1e-3), p.z);
    (solids.iter())
        .filter(|s| !s.fixed && s.meets(foot, p))
        .any(|s| s.crossing(p, foot, 0.0).is_some())
}

impl Pool {
    /// `true` si une goutte de rayon `r` posée en `p` touche cette eau (ou le sol qui la porte).
    fn takes(&self, p: Vec3, r: f32, liquid: &str, solids: &[NearSolid]) -> bool {
        match self {
            Self::Seen(sheet) => {
                let local = p - sheet.origin;
                let inside = local.x >= 0.0
                    && local.z >= 0.0
                    && local.x < sheet.size[0] as f32 * sheet.cell
                    && local.z < sheet.size[1] as f32 * sheet.cell;
                sheet.liquid == liquid
                    && inside
                    && match sheet.sample(p) {
                        Some(s) => {
                            p.y - 1.3 * r <= s.surface
                                && p.y + r >= s.bed - 0.1
                                && !carried(p, s.bed, solids)
                        }
                        None => solids.iter().any(|s| {
                            s.fixed
                                && s.within(p, 1.5 * r)
                                && s.nearest(p, 0.0)
                                    .is_some_and(|n| n.distance < 1.5 * r && n.normal.y > 0.3)
                        }),
                    }
            }
            Self::Flow(_, view, own) => {
                own == liquid
                    && view.cell_at(p).is_some_and(|(x, z)| {
                        let y = p.y - view.origin().y;
                        // Posée sur le sol, une goutte peut en être écartée d'un rien.
                        y - 1.3 * r <= view.grid().surface(x, z)
                            && y + r >= view.grid().bed(x, z) - 0.1
                            && !carried(p, view.origin().y + view.grid().bed(x, z), solids)
                    })
            }
            Self::Tank {
                low, size, level, ..
            } => {
                let local = p - *low;
                (0.0..=size.x).contains(&local.x)
                    && (0.0..=size.z).contains(&local.z)
                    && local.y >= -r
                    && local.y - r <= level.max(0.5 * r)
            }
            Self::Lake {
                center,
                half,
                bottom,
            } => {
                (p.x - center.x).abs() <= half.x
                    && (p.z - center.z).abs() <= half.y
                    && p.y - r <= center.y
                    && p.y >= *bottom
            }
        }
    }
}

fn pools(world: &mut World) -> Vec<Pool> {
    let mut out: Vec<Pool> = world
        .query::<(Entity, &LiquidTank, &Transform3d)>()
        .iter(world)
        .map(|(entity, tank, t)| {
            let size = Vec3::from(tank.size);
            Pool::Tank {
                entity,
                low: t.translation - Vec3::new(size.x / 2.0, 0.0, size.z / 2.0),
                size,
                level: tank.tops().last().copied().unwrap_or(0.0),
            }
        })
        .collect();
    out.sort_by_key(|p| match p {
        Pool::Tank { entity, .. } => *entity,
        _ => Entity::PLACEHOLDER,
    });
    let mut flows: Vec<Pool> = world
        .query::<(Entity, &LiquidFlow, &FlowField)>()
        .iter(world)
        .filter(|(_, _, field)| field.is_ready())
        .map(|(entity, flow, field)| Pool::Flow(entity, field.view().clone(), flow.liquid.clone()))
        .collect();
    flows.sort_by_key(|p| match p {
        Pool::Flow(entity, ..) => *entity,
        _ => Entity::PLACEHOLDER,
    });
    out.extend(flows);
    let mut seen = world.query::<&FlowSheet>();
    out.extend(seen.iter(world).cloned().map(Pool::Seen));
    out.extend(
        world
            .query::<(&Water, &Transform3d)>()
            .iter(world)
            .map(|(water, t)| Pool::Lake {
                center: t.translation,
                half: Vec2::from(water.size) / 2.0,
                bottom: t.translation.y - water.depth.max(0.0),
            }),
    );
    out
}

/// Débit (m³/s) et vitesse d'un jet : ceux demandés, ou ceux que donne le poids du liquide
/// au-dessus du trou d'une cuve (Torricelli).
struct Stream {
    rate: f32,
    velocity: Vec3,
    liquid: String,
    /// Volume disponible (m³).
    left: f64,
}

fn stream_of(world: &mut World, source: &LiquidSource, at: Vec3, gravity: f32) -> Option<Stream> {
    let jet = Vec3::from(source.jet?);
    let area = std::f32::consts::PI * source.radius * source.radius;
    let Some(from) = source.from else {
        return Some(Stream {
            rate: source.rate,
            velocity: jet,
            liquid: source.liquid.clone().unwrap_or_else(|| "water".to_owned()),
            left: f64::MAX,
        });
    };
    let entity = entity_by_id(world, from).ok()?;
    let (tank, t) = (
        world.get::<LiquidTank>(entity)?,
        world.get::<Transform3d>(entity)?,
    );
    let hole = (at.y - t.translation.y).max(0.0);
    let tops = tank.tops();
    let layer = tops.iter().position(|top| *top > hole)?;
    let head = tops.last()? - hole;
    let speed = (2.0 * gravity * head).sqrt();
    Some(Stream {
        rate: HOLE * area * speed,
        velocity: jet.normalize_or(Vec3::X) * speed * 0.97,
        liquid: tank.layers.get(layer)?.liquid.clone(),
        left: f64::from(tops[layer] - hole) * tank.base_area(),
    })
}

/// Ce qu'un client a besoin de savoir d'un jet pour refaire le même.
pub(crate) fn seen_jet(world: &mut World, source: &LiquidSource, at: Vec3) -> Option<LiquidSource> {
    if !source.open || source.radius <= 0.0 {
        return None;
    }
    let gravity = world
        .get_resource::<se_physics::Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let stream = stream_of(world, source, at, gravity.length())?;
    // Une cuve qui se vide change son jet sans cesse : l'annoncer par pas de 5 % suffit.
    let coarse = |v: f32| {
        let step = 2.0_f32.powf((v.abs().max(1e-6).log2() * 14.0).round() / 14.0);
        if v == 0.0 { 0.0 } else { step.copysign(v) }
    };
    Some(LiquidSource {
        radius: source.radius,
        jet: Some(stream.velocity.to_array().map(coarse)),
        liquid: Some(stream.liquid),
        celsius: source.celsius,
        ..LiquidSource::new(coarse(stream.rate))
    })
}

/// Fait couler les jets : ajoute leurs gouttes de ce tick.
fn emit(world: &mut World, gravity: Vec3, dt: f32) {
    let mut sources: Vec<(Option<EntityId>, Entity, LiquidSource, Vec3)> = world
        .query::<(Option<&EntityId>, Entity, &LiquidSource, &Transform3d)>()
        .iter(world)
        .filter(|(_, _, s, _)| s.open && s.jet.is_some() && s.radius > 0.0)
        .map(|(id, e, s, t)| (id.copied(), e, s.clone(), t.translation))
        .collect();
    sources.sort_by_key(|(id, e, ..)| (id.map_or(u64::MAX, |i| i.0), *e));
    let whole = !matches!(
        world.get_resource::<LiquidDetail>(),
        None | Some(LiquidDetail::Drops)
    );
    let mut total: usize = world
        .query::<&LiquidDrops>()
        .iter(world)
        .map(|d| d.drops.len())
        .sum();
    for (_, entity, source, at) in sources {
        let Some(stream) = stream_of(world, &source, at, gravity.length()) else {
            continue;
        };
        if !(stream.rate > 0.0 && stream.rate.is_finite() && stream.velocity.is_finite()) {
            continue;
        }
        let known = world.entity_mut(entity).take::<LiquidDrops>();
        let mut drops = known
            .filter(|d| d.liquid == stream.liquid || !d.is_empty())
            .unwrap_or_else(|| LiquidDrops::new(&stream.liquid));
        if drops.liquid == stream.liquid {
            drops.kelvin = source.celsius.map(|c| c + 273.15);
        }
        if whole && drops.liquid == stream.liquid {
            let given = (f64::from(stream.rate) * f64::from(dt)).min(stream.left);
            if let Some(from) = source.from {
                drain(world, from, &stream.liquid, given);
            }
            drops.spout = Some(Spout {
                owner: 0,
                at,
                velocity: stream.velocity,
                radius: source.radius,
                half: Vec3::ZERO,
                rate: (given / f64::from(dt)) as f32,
                open: given > 0.0,
                steady: false,
                coil: solver::Coil::default(),
            });
            let cell = full::Full::cell_for(source.radius);
            let full = drops.full.get_or_insert_with(|| full::Full::new(cell));
            full.give(given);
            drops.calm = 0.0;
        } else if total < MAX_DROPS && drops.liquid == stream.liquid {
            let given = (f64::from(stream.rate) * f64::from(dt)).min(stream.left);
            if let Some(from) = source.from {
                drain(world, from, &stream.liquid, given);
            }
            let before = drops.owed;
            drops.owed += given;
            // Un point de filet par longueur de l'ordre du rayon.
            let bead = (0.7 * source.radius).powi(3);
            // Plus il y a de gouttes en scène, plus les suivantes sont grosses : le jet ne s'arrête pas.
            let crowd = (total as f32 / MAX_DROPS as f32).powi(2);
            let one = f64::from(bead.max(stream.rate / PER_SECOND)).max(FINEST)
                * f64::from(1.0 + COARSER * crowd);
            let mut released = 0;
            while drops.owed >= one {
                drops.owed -= one;
                released += 1;
                drops.last = drops.last.wrapping_add(1).max(1);
                // Il attend derrière le bec l'instant du prochain tick où il en sort.
                let out = ((f64::from(released) * one - before) / given.max(1e-12)) as f32;
                let wait = dt * out.clamp(0.0, 1.0);
                drops.drops.push(Droplet {
                    at: at - stream.velocity * wait,
                    velocity: stream.velocity,
                    volume: one as f32,
                    strand: drops.last,
                    flying: true,
                    age: -wait,
                    rests: Vec3::ZERO,
                });
            }
            // Un jet rouvert repart d'un filet neuf.
            let before = drops
                .spout
                .filter(|_| drops.drops.iter().any(|d| d.flying && d.age >= 0.0));
            drops.spout = Some(Spout {
                owner: 0,
                at,
                velocity: stream.velocity,
                radius: source.radius,
                half: Vec3::ZERO,
                rate: stream.rate,
                open: true,
                steady: before.is_some_and(|s| s.steady),
                coil: before.map(|s| s.coil).unwrap_or_default(),
            });
            total += released as usize;
            drops.calm = 0.0;
            drops.revision = drops.revision.wrapping_add(1);
        }
        world.entity_mut(entity).insert(drops);
    }
}

fn drain(world: &mut World, tank: EntityId, liquid: &str, volume: f64) {
    if let Ok(entity) = entity_by_id(world, tank)
        && let Some(mut tank) = world.get_mut::<LiquidTank>(entity)
        && let Some(layer) = tank.layers.iter_mut().find(|l| l.liquid == liquid)
    {
        layer.volume = (layer.volume - volume).max(0.0);
        tank.levels.clear();
    }
}

/// Groupes de gouttes dont les boîtes se touchent : calculés ensemble.
fn clusters(blobs: &[(Entity, LiquidDrops)]) -> Vec<(Vec<usize>, Vec3, Vec3)> {
    const MARGIN: f32 = 0.5;
    let mut out: Vec<(Vec<usize>, Vec3, Vec3)> = Vec::new();
    for (i, (_, blob)) in blobs.iter().enumerate() {
        if blob.drops.is_empty() {
            continue;
        }
        let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
        for d in &blob.drops {
            low = low.min(d.at - MARGIN).min(d.at + d.velocity * 0.05);
            high = high.max(d.at + MARGIN).max(d.at + d.velocity * 0.05);
        }
        let mut members = vec![i];
        out.retain(|(others, l, h)| {
            let apart = l.cmpgt(high).any() || h.cmplt(low).any();
            if !apart {
                members.extend(others);
                low = low.min(*l);
                high = high.max(*h);
            }
            apart
        });
        members.sort_unstable();
        out.push((members, low, high));
    }
    out
}

/// Un pas de toutes les gouttes.
pub(crate) fn step(
    world: &mut World,
    cache: &mut Cache,
    (dt, gravity): (f32, Vec3),
    report: &mut LiquidReport,
) {
    full::step(world, cache, (dt, gravity), true, report);
    fall(world, cache, (dt, gravity), true, report);
    falls::step(world, (dt, gravity), true);
    // Ce qui sort du bec pendant le prochain tick.
    emit(world, gravity, dt);
}

/// Client : les gouttes que ce joueur voit, calculées chez lui. Le serveur seul dit où l'eau
/// arrive. `dt` : temps depuis la dernière image.
pub(crate) fn mirror(world: &mut World, cache: &mut Cache, dt: f32) {
    type Any = Or<(With<LiquidDrops>, With<LiquidSource>, With<FlowSheet>)>;
    let mut any = world.query_filtered::<(), Any>();
    if any.iter(world).next().is_none() {
        world.remove_resource::<Ahead>();
        return;
    }
    let mut ahead = world.remove_resource::<Ahead>().unwrap_or_default().0 + dt.clamp(0.0, 0.25);
    let gravity = world
        .get_resource::<se_physics::Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    while ahead >= TICK {
        ahead -= TICK;
        full::step(
            world,
            cache,
            (TICK, gravity),
            false,
            &mut LiquidReport::default(),
        );
        fall(
            world,
            cache,
            (TICK, gravity),
            false,
            &mut LiquidReport::default(),
        );
        falls::step(world, (TICK, gravity), false);
        emit(world, gravity, TICK);
    }
    for mut drops in world.query::<&mut LiquidDrops>().iter_mut(world) {
        drops.lag = Some(TICK - ahead);
    }
    world.insert_resource(Ahead(ahead));
}

/// Pas du calcul chez un client (s), et temps d'avance de l'image sur lui.
const TICK: f32 = 0.05;
#[derive(Resource, Default)]
struct Ahead(f32);

/// Viscosité (Pa.s) d'un liquide versé à `kelvin`, ou à la température où il est connu.
fn thickness_of(fluid: &Fluid, kelvin: Option<f32>) -> f32 {
    fluid.viscosity_at(f64::from(kelvin.unwrap_or(fluid.kelvin as f32))) as f32
}

fn fall(
    world: &mut World,
    cache: &mut Cache,
    (dt, gravity): (f32, Vec3),
    pours: bool,
    report: &mut LiquidReport,
) {
    let mut query = world.query::<(Entity, Option<&EntityId>, &LiquidDrops)>();
    let mut order: Vec<(u64, Entity)> = query
        .iter(world)
        .filter(|(_, _, d)| !d.drops.is_empty())
        .map(|(e, id, _)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    if order.is_empty() {
        return;
    }
    order.sort_unstable();
    let mut blobs: Vec<(Entity, LiquidDrops)> = order
        .into_iter()
        .filter_map(|(_, e)| Some((e, world.entity_mut(e).take::<LiquidDrops>()?)))
        .collect();
    let fluids: Vec<Option<Fluid>> = blobs
        .iter()
        .map(|(_, blob)| match cache.fluid(&blob.liquid) {
            Ok(fluid) => Some(fluid),
            Err(e) => {
                report.problems.push(e);
                None
            }
        })
        .collect();
    let mut rested = world.remove_resource::<Rested>().unwrap_or_default();
    let before = std::mem::take(&mut rested.0);
    let pools = pools(world);
    let mut arrived: Vec<Moving> = Vec::new();
    for (members, low, high) in clusters(&blobs) {
        let mut solids = world
            .get_resource::<Physics3d>()
            .map(|p| p.solids_near(low, high, &QueryFilter3d::solid_ground()))
            .unwrap_or_default();
        // Un solide qui part ou arrive réveille aussi les gouttes.
        let quiet = solids
            .iter()
            .all(|s| before.iter().any(|b| b.same_place(s)))
            && members.iter().all(|m| blobs[*m].1.calm >= REST);
        if quiet {
            rested.0.append(&mut solids);
            continue;
        }
        let mut cloud: Vec<Moving> = Vec::new();
        for m in &members {
            let Some(fluid) = &fluids[*m] else {
                continue;
            };
            let density = fluid.density as f32;
            let matter = Matter {
                density,
                viscosity: thickness_of(fluid, blobs[*m].1.kelvin) / density,
                yield_stress: fluid.yield_stress as f32,
                tension: fluid.surface_tension.unwrap_or(0.05) as f32,
            };
            let taken = std::mem::take(&mut blobs[*m].1.drops);
            cloud.extend(taken.into_iter().map(|d| Moving::new(d, matter, *m)));
        }
        let sink = |m: &Moving| {
            let r = m.drop.volume.cbrt() / 2.0;
            let liquid = &blobs[m.owner].1.liquid;
            let at = m.touched.unwrap_or(m.drop.at);
            pools.iter().any(|p| p.takes(at, r, liquid, &solids))
        };
        let mut spouts: Vec<Spout> = members
            .iter()
            .filter_map(|m| {
                Some(Spout {
                    owner: *m,
                    ..blobs[*m].1.spout?
                })
            })
            .collect();
        let (sunk, shoves) = solver::step(&mut cloud, &solids, &mut spouts, (gravity, dt), &sink);
        for spout in spouts {
            // Le bec dira lui-même, ce tick, s'il coule encore.
            blobs[spout.owner].1.spout = Some(Spout {
                open: false,
                ..spout
            });
        }
        arrived.extend(sunk);
        let mut energy: BTreeMap<usize, f32> = members.iter().map(|m| (*m, 0.0)).collect();
        for m in cloud {
            if let Some(e) = energy.get_mut(&m.owner) {
                *e += m.drop.velocity.length_squared();
            }
            blobs[m.owner].1.drops.push(m.drop);
        }
        for (m, energy) in energy {
            let blob = &mut blobs[m].1;
            blob.revision = blob.revision.wrapping_add(1);
            let mean = (energy / blob.drops.len().max(1) as f32).sqrt();
            let thickness = fluids[m]
                .as_ref()
                .map_or(0.0, |f| thickness_of(f, blob.kelvin) / f.density as f32);
            // Un miel presque arrêté coule encore : il ne dort que plus tard.
            let still = STILL / (1.0 + thickness / 1e-5).sqrt();
            blob.calm = if mean < still { blob.calm + dt } else { 0.0 };
        }
        shove(world, &solids, &shoves);
        rested.0.append(&mut solids);
    }
    land(world, pools, arrived, pours, &mut blobs);
    for (entity, mut blob) in blobs {
        let home = world.get::<Transform3d>(entity).map(|t| t.translation);
        let lost = blob.drops.len();
        blob.drops
            .retain(|d| home.is_none_or(|h| h.distance_squared(d.at) < LOST * LOST));
        if blob.drops.len() < lost {
            report.problems.push(format!(
                "des gouttes de « {} » tombent sans fin : aucun sol sous elles, elles sont perdues",
                blob.liquid
            ));
        }
        blob.thrown.retain_mut(|t| {
            t.age += dt;
            t.age < ANNOUNCED
        });
        world.entity_mut(entity).insert(blob);
    }
    world.insert_resource(rested);
}

/// Rend aux corps ce que les gouttes leur ont donné.
fn shove(world: &mut World, solids: &[NearSolid], shoves: &[solver::Shove]) {
    if shoves.is_empty() {
        return;
    }
    let mut sums: BTreeMap<usize, (Vec3, DVec3, f64)> = BTreeMap::new();
    for s in shoves {
        let sum = sums.entry(s.solid).or_default();
        let weight = f64::from(s.impulse.length());
        sum.0 += s.impulse;
        sum.1 += s.at.as_dvec3() * weight;
        sum.2 += weight;
    }
    if let Some(mut physics) = world.get_resource_mut::<Physics3d>() {
        for (solid, (impulse, at, weight)) in sums {
            if weight > 0.0 {
                physics.apply_impulse(solids[solid].entity, impulse, at / weight);
            }
        }
    }
}

/// Ce qui arrive : où, quel liquide, combien (m³).
type Drip = (Vec3, String, f64);

/// Verse les gouttes arrivées, et relance leurs éclaboussures.
fn land(
    world: &mut World,
    pools: Vec<Pool>,
    arrived: Vec<Moving>,
    pours: bool,
    blobs: &mut [(Entity, LiquidDrops)],
) {
    let mut count: usize = blobs.iter().map(|(_, b)| b.drops.len()).sum();
    let mut given: BTreeMap<usize, Vec<Drip>> = BTreeMap::new();
    for (n, m) in arrived.into_iter().enumerate() {
        let (drop, r) = (m.drop, m.drop.volume.cbrt() / 2.0);
        let liquid = blobs[m.owner].1.liquid.clone();
        let mut kept = f64::from(drop.volume);
        let speed = drop.velocity.length();
        let t = ((speed - SPLASH[0]) / (SPLASH[1] - SPLASH[0])).clamp(0.0, 1.0);
        let speck = drop.volume * 0.3 * t / 3.0;
        // Un liquide épais n'éclabousse pas.
        let thin = m.matter.viscosity * 200.0 < speed * r;
        if speck > SPECK && thin && count + 3 <= MAX_DROPS {
            for k in 0..3_u32 {
                let seed = (n as u32 * 3 + k) ^ drop.at.x.to_bits() ^ drop.at.z.to_bits();
                let angle = (k as f32 + chance(seed)) * std::f32::consts::TAU / 3.0;
                let (sin, cos) = angle.sin_cos();
                let side = drop.velocity * Vec3::new(0.4, 0.0, 0.4);
                let up = speed * (0.2 + 0.35 * chance(seed ^ 0xA5A5));
                let out = Vec3::new(cos, 0.0, sin) * speed * 0.2 + side + Vec3::Y * up;
                blobs[m.owner].1.drops.push(Droplet {
                    // Juste au-dessus de la surface, sinon elle y retombe aussitôt.
                    at: drop.at + Vec3::Y * 2.0 * r + out.normalize_or_zero() * r,
                    velocity: out,
                    volume: speck,
                    ..Droplet::default()
                });
                blobs[m.owner].1.calm = 0.0;
                kept -= f64::from(speck);
            }
            count += 3;
        }
        if let Some(Pool::Tank {
            entity, low, size, ..
        }) = pools.iter().find(|p| p.takes(drop.at, r, &liquid, &[]))
        {
            let middle = *low + *size * Vec3::new(0.5, 0.0, 0.5);
            let falls = (drop.volume, -drop.velocity.y);
            world
                .get_resource_or_insert_with(TankRipples::default)
                .pour(*entity, drop.at - middle, falls);
        }
        if pours && let Some(pool) = pools.iter().position(|p| p.takes(drop.at, r, &liquid, &[])) {
            let into = given.entry(pool).or_default();
            into.push((drop.at, liquid, kept));
        }
    }
    // Les vues des étendues sont rendues avant d'y verser : sinon, chacune serait recopiée.
    let given: Vec<(Entity, Vec<Drip>)> = given
        .into_iter()
        .filter_map(|(pool, waters)| match &pools[pool] {
            Pool::Flow(entity, ..) | Pool::Tank { entity, .. } => Some((*entity, waters)),
            Pool::Lake { .. } | Pool::Seen(_) => None,
        })
        .collect();
    drop(pools);
    for (entity, waters) in given {
        if let Some(mut field) = world.get_mut::<FlowField>(entity) {
            for (at, _, volume) in waters {
                field.receive(at, volume);
            }
        } else if let Some(mut tank) = world.get_mut::<LiquidTank>(entity) {
            for (_, liquid, volume) in waters {
                pour_into(&mut tank, &liquid, volume);
            }
        }
    }
}
