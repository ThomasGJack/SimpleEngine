//! Abris au combat (phase 139).
//!
//! Un PNJ qui porte un [`NavCover`] court derrière ce qui arrête vraiment les balles entre
//! lui et ses adversaires (murs, caisses, talus : les colliders du monde physique), s'y cache,
//! puis se montre par moments, debout au-dessus d'un muret ou d'un pas de côté au coin d'un
//! mur. Il change d'abri dès que l'adversaire le contourne, et deux PNJ ne prennent pas la
//! même place.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::system::{Query, Res};
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{FixedStep, Tick};
use se_ecs::Transform3d;
use se_physics::{Physics3d, QueryFilter3d, RayQuery3d};
use serde::{Deserialize, Serialize};

use crate::agent::{NavAgent, NavWorld};
use crate::mesh::NavMesh;

/// Où en est un PNJ qui se met à l'abri.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverState {
    /// Personne à craindre.
    #[default]
    Safe,
    /// Court vers son abri.
    Moving,
    /// Caché.
    Hidden,
    /// Se montre (c'est le moment de tirer).
    Peeking,
    /// Aucun abri à portée : à découvert.
    Exposed,
}

/// Cherche et tient un abri face à `threats`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavCover {
    /// Adversaires dont on se cache.
    pub threats: Vec<EntityId>,
    /// Distance maximale d'un abri (m).
    pub radius: f32,
    /// Temps caché entre deux sorties (s).
    pub hide_s: f32,
    /// Durée d'une sortie (s). 0 : ne se montre jamais.
    pub peek_s: f32,
    /// État (écrit par le moteur).
    pub state: CoverState,
    /// Abri choisi (écrit par le moteur).
    pub spot: Option<Vec3>,
    /// Endroit d'où l'on voit l'adversaire (écrit par le moteur) ; égal à `spot` derrière un
    /// muret, où il suffit de se lever.
    pub peek: Option<Vec3>,
    /// Temps passé dans l'état (écrit par le moteur, s).
    pub since_s: f32,
}

impl Default for NavCover {
    fn default() -> Self {
        Self {
            threats: Vec::new(),
            radius: 20.0,
            hide_s: 3.0,
            peek_s: 1.5,
            state: CoverState::Safe,
            spot: None,
            peek: None,
            since_s: 0.0,
        }
    }
}

/// Un abri trouvé.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CoverSpot {
    /// Où se cacher (au sol).
    pub position: Vec3,
    /// D'où voir l'adversaire le plus proche, s'il y a un endroit.
    pub peek: Option<Vec3>,
    /// Abri bas : accroupi on est caché, debout on voit.
    pub low: bool,
}

/// Yeux d'un adversaire debout (m).
const EYE: f32 = 1.6;
/// Haut de la tête d'un PNJ accroupi (m).
const CROUCHED: f32 = 1.0;
/// Rayons lancés autour de l'adversaire.
const RAYS: usize = 72;
/// Recherches d'abri au plus par tick.
const SEARCHES: usize = 4;

/// Rien n'arrête un tir de `from` à `to`.
fn clear(physics: &Physics3d, from: Vec3, to: Vec3) -> bool {
    let d = to - from;
    let hit = physics.cast_ray(
        &RayQuery3d {
            origin: from,
            dir: d,
            max_distance: d.length(),
        },
        &QueryFilter3d::solid_ground(),
    );
    hit.is_none_or(|h| h.distance >= d.length() - 0.05)
}

fn hidden(physics: &Physics3d, spot: Vec3, threats: &[Vec3]) -> bool {
    // Tête et buste : un poteau trop fin ne suffit pas.
    threats.iter().all(|t| {
        let eye = *t + Vec3::Y * EYE;
        let across = Vec2::new(spot.x - t.x, spot.z - t.z)
            .normalize_or_zero()
            .perp()
            * 0.2;
        [across, -across].into_iter().all(|o| {
            let body = spot + Vec3::new(o.x, 0.0, o.y);
            [CROUCHED, 0.5]
                .into_iter()
                .all(|h| !clear(physics, eye, body + Vec3::Y * h))
        })
    })
}

fn ground(mesh: &NavMesh, p: Vec3) -> Option<Vec3> {
    let flat = Vec2::new(p.x, p.z);
    if mesh.has_levels() {
        mesh.walk(p.y, flat)
            .or_else(|| {
                // Un autre sol à peu près à la même hauteur (pente), pas le dessus du mur.
                let y = mesh.locate(p, 0.1)?.world().y;
                ((y - p.y).abs() < 1.5).then_some(y)
            })
            .map(|y| Vec3::new(p.x, y, p.z))
    } else {
        mesh.is_walkable(flat)
            .then(|| Vec3::new(p.x, mesh.height(flat), p.z))
    }
}

/// Meilleur abri autour de `from` face à `threats` (positions au sol) : juste derrière ce qui
/// arrête le regard de l'adversaire, sans prendre une place de `taken`.
#[must_use]
pub fn find_cover(
    physics: &Physics3d,
    mesh: &NavMesh,
    from: Vec3,
    threats: &[Vec3],
    radius: f32,
    taken: &[Vec3],
) -> Option<CoverSpot> {
    let near = *threats
        .iter()
        .min_by(|a, b| a.distance(from).total_cmp(&b.distance(from)))?;
    let eye = near + Vec3::Y * EYE;
    let reach = near.distance(from) + radius;
    let mut best: Option<(f32, Vec3)> = None;
    for k in 0..RAYS {
        let a = k as f32 / RAYS as f32 * std::f32::consts::TAU;
        let dir = Vec2::from_angle(a);
        // Un rayon qui descend jusqu'à hauteur d'accroupi : il voit aussi les murets.
        for depth in [6.0_f32, 14.0, 30.0] {
            let target = near + Vec3::new(dir.x * depth, CROUCHED, dir.y * depth);
            let Some(hit) = physics.cast_ray(
                &RayQuery3d {
                    origin: eye,
                    dir: target - eye,
                    max_distance: depth.min(reach),
                },
                &QueryFilter3d::solid_ground(),
            ) else {
                continue;
            };
            // Juste derrière l'obstacle.
            let spot = (1..=12).find_map(|i| {
                let d = hit.point + Vec3::new(dir.x, 0.0, dir.y) * (0.4 * i as f32);
                ground(mesh, Vec3::new(d.x, near.y, d.z))
            });
            let Some(spot) = spot else { continue };
            let walk = spot.distance(from);
            if walk > radius || taken.iter().any(|t| t.distance(spot) < 0.9) {
                continue;
            }
            let close = (6.0 - spot.distance(near)).max(0.0) * 3.0;
            let score = walk + close;
            if best.is_none_or(|(b, _)| score < b - 1e-3) && hidden(physics, spot, threats) {
                best = Some((score, spot));
            }
        }
    }
    let (_, position) = best?;
    let low = clear(physics, eye, position + Vec3::Y * EYE);
    let across = Vec2::new(position.x - near.x, position.z - near.z)
        .normalize_or_zero()
        .perp();
    let peek = if low {
        Some(position)
    } else {
        // Le coin le plus proche d'où l'on voit l'adversaire.
        (1..=15).find_map(|i| {
            [1.0_f32, -1.0].into_iter().find_map(|s| {
                let o = across * (s * 0.3 * i as f32);
                let p = ground(mesh, position + Vec3::new(o.x, 0.0, o.y))?;
                clear(physics, eye, p + Vec3::Y * EYE).then_some(p)
            })
        })
    };
    Some(CoverSpot {
        position,
        peek,
        low,
    })
}

/// Système : mène chacun à son abri, le fait se cacher et se montrer.
pub fn nav_step_cover(
    mut agents: Query<(
        Entity,
        &EntityId,
        &mut Transform3d,
        &mut NavAgent,
        &mut NavCover,
    )>,
    others: Query<(&EntityId, &Transform3d), bevy_ecs::query::Without<NavCover>>,
    nav: Option<Res<NavWorld>>,
    physics: Option<Res<Physics3d>>,
    step: Option<Res<FixedStep>>,
    tick: Option<Res<Tick>>,
) {
    let (Some(nav), Some(physics)) = (nav, physics) else {
        return;
    };
    if agents.is_empty() {
        return;
    }
    let dt = step.map_or(0.05, |s| s.0);
    let tick = tick.map_or(0, |t| t.0);
    // Adversaires cités par au moins un PNJ.
    let mut wanted: Vec<u64> = agents
        .iter()
        .flat_map(|(.., c)| c.threats.iter().map(|t| t.0))
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    let mut seen: Vec<(u64, Vec3)> = others
        .iter()
        .filter(|(id, _)| wanted.binary_search(&id.0).is_ok())
        .map(|(id, t)| (id.0, t.translation))
        .collect();
    let mut order: Vec<(u64, Entity)> = Vec::new();
    let mut taken: Vec<(u64, Vec3)> = Vec::new();
    for (e, id, t, _, cover) in agents.iter() {
        order.push((id.0, e));
        if wanted.binary_search(&id.0).is_ok() {
            seen.push((id.0, t.translation));
        }
        taken.extend(cover.spot.map(|s| (id.0, s)));
    }
    order.sort_unstable_by_key(|(id, _)| *id);
    seen.sort_unstable_by_key(|(id, _)| *id);
    let mut searches = SEARCHES;
    for (id, entity) in order {
        let Ok((_, _, mut transform, mut agent, mut cover)) = agents.get_mut(entity) else {
            continue;
        };
        cover.since_s += dt;
        let threats: Vec<Vec3> = cover
            .threats
            .iter()
            .filter_map(|t| {
                let i = seen.binary_search_by_key(&t.0, |s| s.0).ok()?;
                Some(seen[i].1)
            })
            .collect();
        let enter = |cover: &mut NavCover, state| {
            if cover.state != state {
                cover.state = state;
                cover.since_s = 0.0;
            }
        };
        if threats.is_empty() {
            if cover.state != CoverState::Safe {
                cover.spot = None;
                cover.peek = None;
                enter(&mut cover, CoverState::Safe);
            }
            continue;
        }
        // Deux fois par seconde : l'abri tient-il encore ?
        if (tick + id).is_multiple_of(10) {
            let holds = cover.spot.is_some_and(|s| hidden(&physics, s, &threats));
            if !holds && searches > 0 {
                searches -= 1;
                let used: Vec<Vec3> = taken
                    .iter()
                    .filter(|(who, _)| *who != id)
                    .map(|(_, s)| *s)
                    .collect();
                let from = transform.translation;
                let found = find_cover(&physics, &nav.mesh, from, &threats, cover.radius, &used);
                taken.retain(|(who, _)| *who != id);
                cover.spot = found.map(|f| f.position);
                cover.peek = found.and_then(|f| f.peek);
                taken.extend(cover.spot.map(|s| (id, s)));
                agent.destination = cover.spot;
                agent.arrive_radius = agent.arrive_radius.min(0.3);
                let state = if found.is_some() {
                    CoverState::Moving
                } else {
                    CoverState::Exposed
                };
                enter(&mut cover, state);
            }
        }
        let Some(spot) = cover.spot else { continue };
        let at = transform.translation;
        match cover.state {
            CoverState::Moving => {
                if at.distance(spot) < 0.6 {
                    enter(&mut cover, CoverState::Hidden);
                } else if agent.destination.is_none() {
                    agent.destination = Some(spot);
                }
            }
            CoverState::Hidden => {
                // Sorties décalées d'un PNJ à l'autre : ils ne se lèvent pas tous ensemble.
                let wait = cover.hide_s * (0.8 + (id % 5) as f32 * 0.1);
                if cover.peek_s > 0.0
                    && cover.since_s >= wait
                    && let Some(peek) = cover.peek
                {
                    if peek != spot {
                        agent.destination = Some(peek);
                    }
                    enter(&mut cover, CoverState::Peeking);
                }
            }
            CoverState::Peeking => {
                // La sortie se compte une fois au coin du mur (4 s au plus pour y aller).
                let there = cover.peek.is_none_or(|p| at.distance(p) < 0.6);
                if !there && agent.destination == cover.peek && cover.since_s < 4.0 {
                    continue;
                }
                if there && agent.destination == cover.peek && cover.since_s > cover.peek_s {
                    cover.since_s = 0.0;
                }
                if cover.since_s >= cover.peek_s {
                    if cover.peek != Some(spot) {
                        agent.destination = Some(spot);
                    }
                    let back = if at.distance(spot) < 0.6 {
                        CoverState::Hidden
                    } else {
                        CoverState::Moving
                    };
                    enter(&mut cover, back);
                }
            }
            CoverState::Safe | CoverState::Exposed => {}
        }
        // À l'arrêt, il surveille l'adversaire le plus proche.
        if agent.destination.is_none()
            && let Some(t) = threats
                .iter()
                .min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)))
        {
            let d = *t - at;
            if d.length_squared() > 1e-4 {
                transform.rotation.y = (-d.x).atan2(-d.z).to_degrees();
            }
        }
    }
}
