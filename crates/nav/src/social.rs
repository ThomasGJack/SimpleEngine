//! Files d'attente et groupes (phase 139).
//!
//! - [`NavQueue`] : un guichet, un comptoir, un arrêt de bus. Un PNJ qui porte un
//!   [`NavQueueTicket`] y prend sa place dans l'ordre d'arrivée, avance quand la file avance,
//!   est servi, puis reprend sa route. Contre un mur, la file se replie.
//! - [`NavGroup`] : une famille, une patrouille. Les membres marchent de front autour de leur
//!   chef, passent en file dans un passage étroit, et le chef attend les retardataires.
//!
//! Les systèmes ne font que donner des destinations et des vitesses : chemins, évitement et
//! passages restent ceux de `nav_step_agents`.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::system::{Commands, Query, Res, ResMut};
use glam::{Vec2, Vec3};
use se_command::{EntityId, Signal, Signals};
use se_core::FixedStep;
use se_ecs::Transform3d;
use serde::{Deserialize, Serialize};

use crate::agent::{NavAgent, NavMode, NavPath, NavState, NavWorld};
use crate::mesh::NavMesh;

/// File d'attente : la tête est à la position de l'entité, la file part vers l'arrière
/// (+Z local) et se replie contre un mur.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NavQueue {
    /// Écart entre deux personnes (m). À 1,1 m, un passant peut encore couper la file.
    pub spacing: f32,
    /// Temps passé en tête avant d'être servi (s). 0 : la tête attend `crowd.serve`.
    pub serve_s: f32,
    /// Places ; au-delà, on attend plus loin qu'une place se libère.
    pub places: u32,
    /// Où aller une fois servi (`null` : reprendre sa destination d'avant).
    pub exit: Option<Vec3>,
    /// Temps déjà passé avec la personne en tête (écrit par le moteur).
    pub serving_s: f32,
    /// Personnes servies (écrit par le moteur).
    pub served: u32,
}

impl Default for NavQueue {
    fn default() -> Self {
        Self {
            spacing: 1.1,
            serve_s: 5.0,
            places: 30,
            exit: None,
            serving_s: 0.0,
            served: 0,
        }
    }
}

/// PNJ qui fait la queue. Retiré quand il est servi ou que la file disparaît.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavQueueTicket {
    /// Entité qui porte la [`NavQueue`].
    pub queue: EntityId,
    /// Rang dans la file (0 = en tête ; `null` : pas encore arrivé au bout).
    #[serde(default)]
    pub place: Option<u32>,
    /// Destination à reprendre ensuite.
    #[serde(default)]
    pub resume: Option<Vec3>,
    /// Rayon d'arrivée à rendre ensuite (m).
    #[serde(default)]
    pub arrive_radius: Option<f32>,
}

impl NavQueueTicket {
    /// Fait la queue à `queue`.
    #[must_use]
    pub fn new(queue: EntityId) -> Self {
        Self {
            queue,
            place: None,
            resume: None,
            arrive_radius: None,
        }
    }
}

/// Distance au bout de la file à laquelle on y prend place (m).
const JOIN_M: f32 = 2.5;
/// Rayon d'arrivée dans la file : on se tient à sa place (m).
const PLACE_RADIUS: f32 = 0.2;

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// Avant d'une entité tournée de `yaw` degrés (0 : −Z).
fn forward(yaw: f32) -> Vec2 {
    let (s, c) = yaw.to_radians().sin_cos();
    Vec2::new(-s, -c)
}

/// Lacet (degrés) pour regarder vers `dir`.
fn yaw_to(dir: Vec2) -> f32 {
    (-dir.x).atan2(-dir.y).to_degrees()
}

/// `n` premières places de la file. Contre un mur, elle fait un pas de côté et repart en sens
/// inverse.
#[must_use]
pub fn queue_places(mesh: &NavMesh, head: Vec3, yaw: f32, spacing: f32, n: usize) -> Vec<Vec3> {
    let gap = spacing.max(0.55);
    let open = |from: Vec3, to: Vec2| -> Option<Vec3> {
        if mesh.has_levels() {
            mesh.walkable_from(flat(from), from.y, to)
                .then(|| mesh.walk(from.y, to))
                .flatten()
                .map(|y| Vec3::new(to.x, y, to.y))
        } else {
            mesh.segment_walkable(flat(from), to)
                .then(|| Vec3::new(to.x, mesh.height(to), to.y))
        }
    };
    let mut back = -forward(yaw);
    let side = back.perp();
    let start = mesh.locate(head, 2.0).map_or(head, |p| p.world());
    let mut places = Vec::with_capacity(n);
    places.push(start);
    let mut at = start;
    while places.len() < n {
        let next = open(at, flat(at) + back * gap).or_else(|| {
            back = -back;
            open(at, flat(at) + side * gap)
        });
        let Some(next) = next else { break };
        places.push(next);
        at = next;
    }
    places.truncate(n);
    places
}

type QueueAgents<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static EntityId,
        &'static mut Transform3d,
        &'static mut NavAgent,
        &'static mut NavQueueTicket,
    ),
>;

/// Système : place, fait avancer et sert ceux qui font la queue.
pub fn nav_step_queues(
    mut queues: Query<(&EntityId, &Transform3d, &mut NavQueue), bevy_ecs::query::Without<NavAgent>>,
    mut agents: QueueAgents,
    nav: Option<Res<NavWorld>>,
    step: Option<Res<FixedStep>>,
    mut signals: Option<ResMut<Signals>>,
    mut commands: Commands,
) {
    let Some(nav) = nav else { return };
    if agents.is_empty() {
        return;
    }
    let dt = step.map_or(0.05, |s| s.0);
    // Ceux de chaque file : (rang, id, entité).
    let mut lines: BTreeMap<u64, Vec<(u32, u64, Entity)>> = BTreeMap::new();
    for (entity, id, _, _, ticket) in agents.iter() {
        let rank = ticket.place.unwrap_or(u32::MAX);
        let line = lines.entry(ticket.queue.0).or_default();
        line.push((rank, id.0, entity));
    }
    for (id, at, mut queue) in &mut queues {
        let Some(mut line) = lines.remove(&id.0) else {
            continue;
        };
        line.sort_unstable();
        let mut standing = line.partition_point(|(rank, ..)| *rank != u32::MAX);
        let capacity = queue.places.max(1) as usize;
        let places = queue_places(
            &nav.mesh,
            at.translation,
            at.rotation.y,
            queue.spacing,
            (standing + 1).min(capacity),
        );
        let Some(&last) = places.last() else { continue };
        let tail = places.get(standing).copied();
        // Le premier arrivé au bout de la file prend la place libre.
        if let Some(tail) = tail {
            let nearest = line[standing..]
                .iter()
                .enumerate()
                .filter_map(|(k, (_, id, e))| {
                    let (_, _, t, ..) = agents.get(*e).ok()?;
                    let far = (t.translation.y - tail.y).abs() > 1.5;
                    let d = flat(t.translation).distance(flat(tail));
                    (!far && d < JOIN_M).then_some((d, *id, k))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            if let Some((_, _, k)) = nearest {
                line.swap(standing, standing + k);
                standing += 1;
            }
        }
        let facing = forward(at.rotation.y);
        let mut head_ready = false;
        for (rank, (_, _, entity)) in line.iter().enumerate() {
            let Ok((_, _, mut transform, mut agent, mut ticket)) = agents.get_mut(*entity) else {
                continue;
            };
            if ticket.arrive_radius.is_none() {
                ticket.arrive_radius = Some(agent.arrive_radius);
                ticket.resume = agent.destination;
            }
            let pos = flat(transform.translation);
            if rank >= standing {
                // Pas encore dans la file : on va vers son bout, sans pousser devant.
                let goal = tail.unwrap_or(last);
                if agent.destination.is_none_or(|d| d.distance(goal) > 0.5)
                    && pos.distance(flat(goal)) > JOIN_M * 0.8
                {
                    agent.destination = Some(goal);
                    agent.arrive_radius = JOIN_M * 0.8;
                }
                continue;
            }
            let place = places.get(rank).copied().unwrap_or(last);
            if ticket.place != Some(rank as u32) {
                ticket.place = Some(rank as u32);
            }
            agent.arrive_radius = PLACE_RADIUS;
            if pos.distance(flat(place)) > PLACE_RADIUS * 1.5 {
                if agent.destination != Some(place) {
                    agent.destination = Some(place);
                }
            } else if agent.destination.is_none() {
                // À sa place : on regarde celui de devant, la tête regarde le guichet.
                let ahead = rank.checked_sub(1).and_then(|r| places.get(r));
                let look = ahead.map_or(facing, |a| (flat(*a) - pos).normalize_or(facing));
                transform.rotation.y = yaw_to(look);
                head_ready |= rank == 0;
            }
        }
        if head_ready && standing > 0 {
            queue.serving_s += dt;
            if queue.serve_s > 0.0 && queue.serving_s >= queue.serve_s {
                queue.serving_s = 0.0;
                queue.served += 1;
                let (_, who, entity) = line[0];
                let exit = queue.exit;
                if let Ok((_, _, _, mut agent, ticket)) = agents.get_mut(entity) {
                    leave_queue(&mut agent, &ticket, exit);
                }
                commands.entity(entity).remove::<NavQueueTicket>();
                if let Some(signals) = signals.as_deref_mut() {
                    signals.push(Signal::Served {
                        queue: *id,
                        entity: EntityId(who),
                    });
                }
            }
        } else if queue.serving_s != 0.0 {
            queue.serving_s = 0.0;
        }
    }
    // La file n'existe plus : chacun reprend sa route.
    for (_, _, entity) in lines.into_values().flatten() {
        if let Ok((_, _, _, mut agent, ticket)) = agents.get_mut(entity) {
            leave_queue(&mut agent, &ticket, None);
        }
        commands.entity(entity).remove::<NavQueueTicket>();
    }
}

/// Rend à un PNJ ses réglages d'avant la file et sa destination (`exit` d'abord).
pub fn leave_queue(agent: &mut NavAgent, ticket: &NavQueueTicket, exit: Option<Vec3>) {
    if let Some(r) = ticket.arrive_radius {
        agent.arrive_radius = r;
        agent.destination = exit.or(ticket.resume);
        agent.stuck_ticks = 0;
    }
}

/// Membre d'un groupe qui marche ensemble. Le chef porte aussi ce composant, avec son propre
/// identifiant ; s'il disparaît, le membre au plus petit identifiant prend sa place et finit
/// le trajet.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavGroup {
    /// Entité du chef.
    pub leader: EntityId,
    /// Personnes de front quand il y a la place (3 par défaut).
    #[serde(default = "default_abreast")]
    pub abreast: u32,
    /// Écart entre deux membres (m).
    #[serde(default = "default_gap")]
    pub gap: f32,
    /// Allure propre du membre, rendue quand il quitte le groupe (écrit par le moteur).
    #[serde(default)]
    pub pace: Option<f32>,
    /// Destination du groupe (écrit par le moteur).
    #[serde(default)]
    pub goal: Option<Vec3>,
}

fn default_abreast() -> u32 {
    3
}

fn default_gap() -> f32 {
    0.9
}

impl NavGroup {
    /// Suit `leader`.
    #[must_use]
    pub fn new(leader: EntityId) -> Self {
        Self {
            leader,
            abreast: default_abreast(),
            gap: default_gap(),
            pace: None,
            goal: None,
        }
    }
}

/// Place du `k`-ième suiveur (à partir de 1) : `(vers la droite, vers l'arrière)` en m.
fn formation(k: usize, abreast: u32, gap: f32) -> (f32, f32) {
    let width = abreast.max(1) as usize;
    let (row, col) = (k / width, k % width);
    let side = col.div_ceil(2) as f32 * if col.is_multiple_of(2) { -1.0 } else { 1.0 };
    (side * gap, row as f32 * gap * 1.2)
}

/// Un membre, lu avant de décider.
struct Member {
    id: u64,
    entity: Entity,
    pos: Vec3,
    velocity: Vec2,
    yaw: f32,
    goal: Option<Vec3>,
    pace: f32,
    busy: bool,
}

type GroupAgents<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static EntityId,
        &'static Transform3d,
        &'static mut NavAgent,
        &'static mut NavGroup,
        Option<&'static mut NavPath>,
        Option<&'static NavQueueTicket>,
    ),
>;

/// Système : garde les groupes ensemble.
pub fn nav_step_groups(mut agents: GroupAgents, nav: Option<Res<NavWorld>>) {
    let Some(nav) = nav else { return };
    if agents.is_empty() {
        return;
    }
    let mesh = &nav.mesh;
    let mut groups: BTreeMap<u64, Vec<Member>> = BTreeMap::new();
    for (entity, id, t, mut agent, mut group, path, ticket) in &mut agents {
        // L'allure se lit une fois : le moteur la fait varier ensuite.
        let pace = *group.pace.get_or_insert(agent.speed);
        if agent.mode == NavMode::Flow {
            agent.mode = NavMode::Path;
        }
        groups.entry(group.leader.0).or_default().push(Member {
            id: id.0,
            entity,
            pos: t.translation,
            velocity: path.map_or(Vec2::ZERO, |p| p.velocity),
            yaw: t.rotation.y,
            goal: group.goal,
            pace,
            busy: agent.crossing.is_some() || ticket.is_some(),
        });
    }
    for (leader, mut members) in groups {
        members.sort_unstable_by_key(|m| m.id);
        let at = members.iter().position(|m| m.id == leader).unwrap_or(0);
        let chief = members.remove(at);
        // Le groupe va au pas du plus lent.
        let pace = members.iter().fold(chief.pace, |p, m| p.min(m.pace));
        let heading = if chief.velocity.length() > 0.3 {
            chief.velocity.normalize()
        } else {
            forward(chief.yaw)
        };
        let mut settings = (3, 0.9);
        let mut goal = None;
        let mut moving = false;
        let lag = members
            .iter()
            .filter(|m| !m.busy && m.pos.distance(chief.pos) < 25.0)
            .map(|m| (flat(chief.pos) - flat(m.pos)).dot(heading))
            .fold(0.0_f32, f32::max);
        if let Ok((_, _, _, mut agent, mut group, ..)) = agents.get_mut(chief.entity) {
            if chief.id != leader {
                // L'ancien chef n'est plus là : on finit le trajet.
                group.leader = EntityId(chief.id);
                agent.destination = chief.goal;
            }
            settings = (group.abreast, group.gap);
            if !chief.busy {
                group.goal = agent.destination;
            }
            goal = group.goal;
            moving = agent.destination.is_some() && agent.state != NavState::Unreachable;
            // Il ralentit pour les retardataires, sans jamais s'arrêter.
            agent.speed = pace * (1.0 - (lag - 2.5).max(0.0) / 6.0).max(0.3);
        }
        let (abreast, gap) = settings;
        let lead = flat(chief.pos);
        let right = heading.perp();
        let aim = heading * if moving { 1.5 } else { 0.0 };
        // Chaque place revient au plus proche : personne ne croise un autre pour changer de côté.
        for k in 0..members.len() {
            let (side, back) = formation(k + 1, abreast, gap);
            let slot = lead + right * side - heading * back;
            let near = |m: &Member| flat(m.pos).distance_squared(slot);
            if let Some(best) =
                (k..members.len()).min_by(|a, b| near(&members[*a]).total_cmp(&near(&members[*b])))
            {
                members[k..=best].rotate_right(1);
            }
        }
        for (k, m) in members.iter().enumerate() {
            let Ok((_, _, _, mut agent, mut group, path, _)) = agents.get_mut(m.entity) else {
                continue;
            };
            if group.leader.0 != chief.id {
                group.leader = EntityId(chief.id);
            }
            group.goal = goal;
            if m.busy {
                continue;
            }
            let pos = flat(m.pos);
            let away = m.pos.distance(chief.pos);
            if away > 12.0 || (m.pos.y - chief.pos.y).abs() > 1.5 {
                // Loin ou à un autre étage : on rejoint le chef par un vrai chemin.
                agent.speed = m.pace.max(pace) * 1.35;
                if agent
                    .destination
                    .is_none_or(|d| d.distance(chief.pos) > 3.0)
                {
                    agent.destination = Some(chief.pos);
                }
                continue;
            }
            // De front s'il y a la place, sinon en file derrière le chef.
            let (side, back) = formation(k + 1, abreast, gap);
            let wide = lead + right * side - heading * back;
            let line = lead - heading * gap * (k + 1) as f32;
            let sees = |to: Vec2| {
                if mesh.has_levels() {
                    mesh.walkable_from(lead, chief.pos.y, to)
                } else {
                    mesh.segment_walkable(lead, to)
                }
            };
            let slot = [wide + aim, line + aim]
                .into_iter()
                .find(|p| sees(*p) && (!moving || sees(*p - aim)))
                .unwrap_or(lead);
            let place = slot - aim;
            if !moving {
                agent.speed = m.pace;
                if pos.distance(place) < 0.7 {
                    agent.destination = None;
                    continue;
                }
            } else {
                // En retard, il presse le pas ; en avance, il ralentit.
                let late = (place - pos).dot(heading);
                let base = chief.velocity.length().max(pace * 0.5);
                agent.speed = (base + late * 0.8).clamp(pace * 0.3, pace * 1.5);
            }
            let y = if mesh.has_levels() {
                mesh.walk(chief.pos.y, slot).unwrap_or(chief.pos.y)
            } else {
                mesh.height(slot)
            };
            let to = Vec3::new(slot.x, y, slot.y);
            agent.arrive_radius = agent.arrive_radius.min(0.5);
            match path {
                // En vue : droit vers sa place, sans chercher de chemin.
                Some(mut path) if !mesh.has_levels() && mesh.segment_walkable(pos, slot) => {
                    path.points.clear();
                    path.points.extend([pos, slot]);
                    path.heights.clear();
                    path.tiles.clear();
                    path.next = 1;
                    path.goal = Some(to);
                    path.failed_version = None;
                    agent.destination = Some(to);
                }
                _ if agent.destination.is_none_or(|d| d.distance(to) > 1.5) => {
                    agent.destination = Some(to);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::formation;

    #[test]
    fn a_family_walks_three_abreast_then_a_second_row() {
        let slots: Vec<_> = (1..6).map(|k| formation(k, 3, 1.0)).collect();
        assert_eq!(slots[0], (1.0, 0.0));
        assert_eq!(slots[1], (-1.0, 0.0));
        assert_eq!(slots[2], (0.0, 1.2));
        assert_eq!(slots[4], (-1.0, 1.2));
        // En file indienne.
        assert_eq!(formation(2, 1, 1.0).1, 2.4);
    }
}
