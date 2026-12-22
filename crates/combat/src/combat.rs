//! Résolution des tirs : validation, rembobinage, rayon, dégâts.

use std::collections::{BTreeMap, VecDeque};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;
use se_command::{EntityId, Noise, Noises};
use se_ecs::Transform;
use se_net::{CombatEvent, FireRequest, NetId};
use se_physics::{Aabb, Collider, ColliderShape, RigidBody};
use serde::Serialize;

use crate::components::{Health, Weapon};
use crate::history::PositionHistory;
use crate::ray::ray_aabb;

/// Niveau sonore d'un coup de feu (dB à 1 m).
const SHOT_DB: f32 = 140.0;
/// Réglages du combat côté serveur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatConfig {
    /// Fréquence logique (Hz), pour convertir ticks ↔ ms.
    pub tick_rate: f64,
    /// Plafond de rembobinage (ms) : un tir « vu » plus tôt est refusé.
    pub max_rewind_ms: f32,
    /// Ticks d'historique gardés (≈ 1 s).
    pub history_ticks: usize,
    /// Demi-taille de la boîte de touche d'une cible sans `Collider` (m).
    pub hitbox_half: Vec2,
    /// Arme donnée à un tireur qui n'en a pas (`None` : tir refusé).
    pub default_weapon: Option<Weapon>,
    /// Santé donnée aux joueurs (et bots) qui n'en ont pas (`None` : aucune).
    pub player_health: Option<f32>,
}

impl CombatConfig {
    /// Réglages par défaut pour `tick_rate` : rembobinage ≤ 300 ms, 1 s d'historique,
    /// boîte de 0,9 m, arme par défaut ([`Weapon::default`]).
    #[must_use]
    pub fn new(tick_rate: f64) -> Self {
        Self {
            tick_rate,
            max_rewind_ms: 300.0,
            history_ticks: tick_rate.round().max(2.0) as usize + 2,
            hitbox_half: Vec2::splat(0.45),
            default_weapon: Some(Weapon::default()),
            player_health: Some(100.0),
        }
    }
}

/// Verdict d'un tir (pour les statistiques et l'IA).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotVerdict {
    /// Cible touchée.
    Hit,
    /// Tir valide qui ne touche rien.
    Miss,
    /// Ligne de vue bloquée par un obstacle.
    Blocked,
    /// Tireur introuvable ou mort.
    InvalidShooter,
    /// Tir trop rapproché du précédent (triche de cadence).
    Cooldown,
    /// Plus de munitions.
    NoAmmo,
    /// Point visé au-delà de la portée (triche de portée).
    OutOfRange,
    /// Tick annoncé trop ancien (au-delà du plafond) ou dans le futur.
    BadTick,
}

impl ShotVerdict {
    /// `true` si le tir est refusé par la validation (rien n'est consommé).
    #[must_use]
    pub fn refused(self) -> bool {
        !matches!(self, Self::Hit | Self::Miss | Self::Blocked)
    }
}

/// Trace d'un tir : sert aux outils MCP et à la visualisation (position rembobinée de la
/// cible vs sa position actuelle).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShotRecord {
    /// Résultat envoyé aux clients.
    pub event: CombatEventView,
    /// Verdict.
    pub verdict: ShotVerdict,
    /// Tick serveur de la résolution.
    pub tick: u32,
    /// Tick vu par le tireur.
    pub render_tick: f64,
    /// Départ du tir (m).
    pub origin: [f32; 2],
    /// Point visé (m).
    pub aim: [f32; 2],
    /// Position rembobinée de la cible touchée (ou de la plus proche du rayon).
    pub target_rewound: Option<[f32; 2]>,
    /// Position actuelle de cette cible.
    pub target_now: Option<[f32; 2]>,
}

/// Copie sérialisable d'un [`CombatEvent`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CombatEventView {
    /// Tireur.
    pub shooter: u32,
    /// Numéro du tir.
    pub seq: u32,
    /// Cible touchée.
    pub target: Option<u32>,
    /// Touché.
    pub hit: bool,
    /// Dégâts.
    pub damage: f32,
    /// Raison (échec / refus).
    pub reason: Option<String>,
}

/// Statistiques cumulées (outil MCP `combat_stats`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CombatStats {
    /// Tirs reçus.
    pub shots: u64,
    /// Touches.
    pub hits: u64,
    /// Tirs valides sans touche.
    pub misses: u64,
    /// Tirs bloqués par un obstacle.
    pub blocked: u64,
    /// Tirs refusés, par raison.
    pub refused: BTreeMap<String, u64>,
    /// Morts.
    pub kills: u64,
    /// Rembobinage moyen des tirs valides (ms).
    pub avg_rewind_ms: f64,
    /// Rembobinage maximal des tirs valides (ms).
    pub max_rewind_ms: f64,
    #[serde(skip)]
    rewind_sum: f64,
}

/// Système de combat du serveur.
#[derive(Debug, Clone)]
pub struct Combat {
    /// Réglages.
    pub config: CombatConfig,
    history: PositionHistory,
    stats: CombatStats,
    recent: VecDeque<ShotRecord>,
}

/// Tirs gardés pour les outils MCP.
const RECENT_SHOTS: usize = 256;

impl Combat {
    /// Système vide.
    #[must_use]
    pub fn new(config: CombatConfig) -> Self {
        Self {
            history: PositionHistory::new(config.history_ticks),
            config,
            stats: CombatStats::default(),
            recent: VecDeque::new(),
        }
    }

    /// Historique des positions.
    #[must_use]
    pub fn history(&self) -> &PositionHistory {
        &self.history
    }

    /// Statistiques cumulées.
    #[must_use]
    pub fn stats(&self) -> &CombatStats {
        &self.stats
    }

    /// Derniers tirs (le plus récent en dernier).
    pub fn recent_shots(&self) -> impl Iterator<Item = &ShotRecord> {
        self.recent.iter()
    }

    /// Donne [`CombatConfig::player_health`] aux joueurs (`se_net::Player`) qui n'ont pas
    /// encore de [`Health`]. Renvoie leur nombre.
    pub fn equip_players(&mut self, world: &mut World) -> usize {
        let Some(max) = self.config.player_health else {
            return 0;
        };
        let mut query = world.query_filtered::<Entity, (
            bevy_ecs::query::With<se_net::Player>,
            bevy_ecs::query::Without<Health>,
        )>();
        let new: Vec<Entity> = query.iter(world).collect();
        for entity in &new {
            world.entity_mut(*entity).insert(Health::full(max));
        }
        new.len()
    }

    /// Enregistre les positions des entités avec `NetId` + `Health` au tick réseau `tick`
    /// (celui des instantanés qui viennent de partir). À appeler après chaque envoi.
    pub fn record(&mut self, tick: u32, world: &mut World) {
        let mut query = world.query::<(&NetId, &Transform, &Health)>();
        let positions: Vec<(u32, Vec2)> = query
            .iter(world)
            .map(|(id, t, _)| (id.0, t.translation))
            .collect();
        self.history.record(tick, positions);
    }

    fn ms(&self, ticks: f64) -> f32 {
        (ticks * 1000.0 / self.config.tick_rate.max(1.0)) as f32
    }

    /// Valide et résout un tir reçu au tick serveur `now` (dernier tick envoyé).
    pub fn resolve(&mut self, world: &mut World, request: &FireRequest, now: u32) -> CombatEvent {
        let mut event = CombatEvent {
            shooter: request.shooter,
            seq: request.seq,
            target: None,
            hit: false,
            damage: 0.0,
            health_left: None,
            killed: false,
            rewind_ms: 0.0,
            reason: None,
        };
        let mut origin = Vec2::ZERO;
        let mut target_rewound = None;
        let mut target_now = None;
        let verdict = self.judge(
            world,
            request,
            now,
            &mut event,
            &mut origin,
            &mut target_rewound,
            &mut target_now,
        );
        self.stats.shots += 1;
        match verdict {
            ShotVerdict::Hit => self.stats.hits += 1,
            ShotVerdict::Miss => self.stats.misses += 1,
            ShotVerdict::Blocked => self.stats.blocked += 1,
            refused => {
                let key = serde_name(refused);
                *self.stats.refused.entry(key).or_default() += 1;
            }
        }
        if event.killed {
            self.stats.kills += 1;
        }
        if !verdict.refused() {
            let rewind = f64::from(event.rewind_ms);
            self.stats.rewind_sum += rewind;
            let valid = self.stats.hits + self.stats.misses + self.stats.blocked;
            self.stats.avg_rewind_ms = (self.stats.rewind_sum / valid as f64 * 10.0).round() / 10.0;
            self.stats.max_rewind_ms = self.stats.max_rewind_ms.max(rewind.round());
        }
        if !verdict.refused() {
            // Phase 138 : un coup de feu s'entend de loin.
            let source = entity_index(world)
                .get(&event.shooter)
                .and_then(|e| world.get::<EntityId>(*e).copied());
            world
                .get_resource_or_insert_with(Noises::default)
                .push(Noise {
                    position: origin.extend(0.0),
                    loudness: SHOT_DB,
                    kind: "shot".to_owned(),
                    source,
                    flat: true,
                });
        }
        self.recent.push_back(ShotRecord {
            event: CombatEventView {
                shooter: event.shooter,
                seq: event.seq,
                target: event.target,
                hit: event.hit,
                damage: event.damage,
                reason: event.reason.clone(),
            },
            verdict,
            tick: now,
            render_tick: request.render_tick,
            origin: origin.to_array(),
            aim: request.aim.to_array(),
            target_rewound: target_rewound.map(|v| v.to_array()),
            target_now: target_now.map(|v| v.to_array()),
        });
        while self.recent.len() > RECENT_SHOTS {
            self.recent.pop_front();
        }
        event
    }

    #[allow(clippy::too_many_arguments)]
    fn judge(
        &mut self,
        world: &mut World,
        request: &FireRequest,
        now: u32,
        event: &mut CombatEvent,
        origin_out: &mut Vec2,
        target_rewound: &mut Option<Vec2>,
        target_now: &mut Option<Vec2>,
    ) -> ShotVerdict {
        let entities = entity_index(world);
        let refuse = |event: &mut CombatEvent, verdict: ShotVerdict, reason: String| {
            event.reason = Some(reason);
            verdict
        };
        // 1. Tireur : existe, vivant, armé.
        let Some(&shooter) = entities.get(&request.shooter) else {
            let known: Vec<String> = entities.keys().take(30).map(u32::to_string).collect();
            return refuse(
                event,
                ShotVerdict::InvalidShooter,
                format!(
                    "tireur {} introuvable ; entités existantes : {}",
                    request.shooter,
                    known.join(", ")
                ),
            );
        };
        if world.get::<Health>(shooter).is_some_and(|h| !h.alive()) {
            return refuse(
                event,
                ShotVerdict::InvalidShooter,
                "le tireur est mort".into(),
            );
        }
        let origin = world
            .get::<Transform>(shooter)
            .map_or(Vec2::ZERO, |t| t.translation);
        *origin_out = origin;
        let weapon = match (world.get::<Weapon>(shooter), self.config.default_weapon) {
            (Some(w), _) => *w,
            (None, Some(w)) => {
                world.entity_mut(shooter).insert(w);
                w
            }
            (None, None) => {
                return refuse(
                    event,
                    ShotVerdict::InvalidShooter,
                    "le tireur n'a pas de composant Weapon".into(),
                );
            }
        };
        // 2. Cadence et munitions.
        if let Some(last) = weapon.last_fire_tick {
            let since = now.wrapping_sub(last);
            if since < weapon.cooldown_ticks {
                return refuse(
                    event,
                    ShotVerdict::Cooldown,
                    format!(
                        "cadence trop rapide : {since} ticks depuis le dernier tir, {} minimum",
                        weapon.cooldown_ticks
                    ),
                );
            }
        }
        if weapon.ammo == 0 {
            return refuse(event, ShotVerdict::NoAmmo, "plus de munitions".into());
        }
        // 3. Tick vu par le client : ni futur, ni au-delà du plafond de rembobinage.
        let rewind_ticks = f64::from(now) - request.render_tick;
        let rewind_ms = self.ms(rewind_ticks);
        if !request.render_tick.is_finite() || rewind_ticks < -1.0 {
            return refuse(
                event,
                ShotVerdict::BadTick,
                format!(
                    "tick affiché {} dans le futur (tick serveur {now})",
                    request.render_tick
                ),
            );
        }
        if rewind_ms > self.config.max_rewind_ms {
            return refuse(
                event,
                ShotVerdict::BadTick,
                format!(
                    "rembobinage de {rewind_ms:.0} ms refusé (plafond {:.0} ms)",
                    self.config.max_rewind_ms
                ),
            );
        }
        event.rewind_ms = rewind_ms.max(0.0);
        // 4. Portée.
        let to_aim = request.aim - origin;
        let distance = to_aim.length();
        if !distance.is_finite() || distance > weapon.range {
            return refuse(
                event,
                ShotVerdict::OutOfRange,
                format!(
                    "hors de portée : point visé à {distance:.1} m, portée {:.1} m",
                    weapon.range
                ),
            );
        }
        // Tir accepté : il consomme une munition et lance le délai de cadence.
        if let Some(mut w) = world.get_mut::<Weapon>(shooter) {
            w.ammo -= 1;
            w.last_fire_tick = Some(now);
        }
        if distance < 1e-4 {
            event.reason = Some("point visé sur le tireur".into());
            return ShotVerdict::Miss;
        }
        let dir = to_aim / distance * weapon.range;
        // 5. Cibles rembobinées au tick vu par le tireur.
        let mut best: Option<(f32, u32, Vec2, bool)> = None;
        for id in self.history.ids_near(request.render_tick) {
            if id == request.shooter {
                continue;
            }
            let (Some(&entity), Some(pos)) = (
                entities.get(&id),
                self.history.sample(id, request.render_tick),
            ) else {
                continue;
            };
            let alive = world.get::<Health>(entity).is_none_or(Health::alive);
            let half = world
                .get::<Collider>(entity)
                .map_or(self.config.hitbox_half, collider_half);
            if let Some(t) = ray_aabb(origin, dir, &Aabb::from_center(pos, half))
                && best.is_none_or(|b| t < b.0)
            {
                best = Some((t, id, pos, alive));
            }
        }
        let Some((t_hit, target, pos, alive)) = best else {
            event.reason =
                Some("aucune cible sur la trajectoire (au moment vu par le tireur)".into());
            return ShotVerdict::Miss;
        };
        *target_rewound = Some(pos);
        let target_entity = entities.get(&target).copied();
        *target_now = target_entity
            .and_then(|e| world.get::<Transform>(e))
            .map(|t| t.translation);
        if !alive {
            event.reason = Some(format!("la cible {target} est déjà morte"));
            return ShotVerdict::Miss;
        }
        // 6. Ligne de vue : obstacles immobiles (Collider sans RigidBody ni Health).
        let mut query = world.query::<(Entity, &Transform, &Collider)>();
        let obstacles: Vec<(Entity, Aabb)> = query
            .iter(world)
            .filter(|(_, _, c)| !c.sensor)
            .map(|(e, t, c)| (e, Aabb::from_center(t.translation, collider_half(c))))
            .collect();
        for (entity, aabb) in obstacles {
            if Some(entity) == target_entity
                || entity == shooter
                || world.get::<RigidBody>(entity).is_some()
                || world.get::<Health>(entity).is_some()
            {
                continue;
            }
            if let Some(t) = ray_aabb(origin, dir, &aabb)
                && t < t_hit
            {
                let name = world
                    .get::<NetId>(entity)
                    .map_or_else(|| format!("{entity:?}"), |id| format!("entité {}", id.0));
                event.reason = Some(format!("ligne de vue bloquée par {name}"));
                return ShotVerdict::Blocked;
            }
        }
        // 7. Dégâts.
        event.target = Some(target);
        event.hit = true;
        event.damage = weapon.damage;
        if let Some(entity) = target_entity
            && let Some(mut health) = world.get_mut::<Health>(entity)
        {
            health.current = (health.current - weapon.damage).max(0.0);
            event.health_left = Some(health.current);
            event.killed = !health.alive();
        }
        ShotVerdict::Hit
    }
}

fn collider_half(c: &Collider) -> Vec2 {
    match c.shape {
        ColliderShape::Box { half_extents } => half_extents,
        ColliderShape::Circle { radius } => Vec2::splat(radius),
    }
}

fn entity_index(world: &mut World) -> BTreeMap<u32, Entity> {
    let mut query = world.query::<(Entity, &NetId)>();
    query.iter(world).map(|(e, id)| (id.0, e)).collect()
}

fn serde_name(verdict: ShotVerdict) -> String {
    match verdict {
        ShotVerdict::Hit => "hit",
        ShotVerdict::Miss => "miss",
        ShotVerdict::Blocked => "blocked",
        ShotVerdict::InvalidShooter => "invalid_shooter",
        ShotVerdict::Cooldown => "cooldown",
        ShotVerdict::NoAmmo => "no_ammo",
        ShotVerdict::OutOfRange => "out_of_range",
        ShotVerdict::BadTick => "bad_tick",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn request(shooter: u32, aim: Vec2, render_tick: f64, seq: u32) -> FireRequest {
        FireRequest {
            shooter,
            client_id: 0,
            seq,
            aim,
            render_tick,
            received_tick: 0,
        }
    }

    /// Tireur immobile en (0, 0) ; cible qui avance de 0,5 m par tick sur x à y = 5.
    fn setup() -> (World, Combat, Entity) {
        let mut world = World::new();
        world.spawn((NetId(1), Transform::from_xy(0.0, 0.0), Health::full(100.0)));
        let target = world
            .spawn((NetId(2), Transform::from_xy(0.0, 5.0), Health::full(100.0)))
            .id();
        let mut combat = Combat::new(CombatConfig::new(20.0));
        for tick in 1..=20u32 {
            world.get_mut::<Transform>(target).unwrap().translation.x = tick as f32 * 0.5;
            combat.record(tick, &mut world);
        }
        (world, combat, target)
    }

    #[test]
    fn lag_compensated_hit_and_honest_miss() {
        let (mut world, mut combat, target) = setup();
        // Le tireur voyait le tick 16 (200 ms plus tôt) : la cible était en x = 8.
        let e = combat.resolve(&mut world, &request(1, Vec2::new(8.0, 5.0), 16.0, 1), 20);
        assert!(e.hit, "{e:?}");
        assert_eq!(e.target, Some(2));
        assert_eq!(e.health_left, Some(75.0));
        assert!((e.rewind_ms - 200.0).abs() < 1e-3);
        assert_eq!(world.get::<Health>(target).unwrap().current, 75.0);
        // Viser là où la cible n'était pas au tick vu (19 : x = 9,5) : raté.
        let e = combat.resolve(&mut world, &request(1, Vec2::new(8.0, 5.0), 19.0, 2), 24);
        assert!(!e.hit, "{e:?}");
        // Cadence : deux tirs au même tick.
        let e = combat.resolve(&mut world, &request(1, Vec2::new(8.0, 5.0), 16.0, 3), 24);
        assert!(e.reason.unwrap().contains("cadence"));
        let stats = combat.stats();
        assert_eq!((stats.hits, stats.misses), (1, 1));
        assert_eq!(stats.refused.get("cooldown"), Some(&1));
        let last = combat.recent_shots().next().unwrap();
        assert_eq!(last.target_rewound, Some([8.0, 5.0]));
    }

    #[test]
    fn cheats_are_refused() {
        let (mut world, mut combat, _) = setup();
        // Portée.
        let e = combat.resolve(&mut world, &request(1, Vec2::new(0.0, 80.0), 19.0, 1), 20);
        assert!(e.reason.unwrap().contains("portée"));
        // Rembobinage trop ancien (600 ms) ou dans le futur.
        let e = combat.resolve(&mut world, &request(1, Vec2::new(4.0, 5.0), 8.0, 2), 20);
        assert!(e.reason.unwrap().contains("plafond"));
        let e = combat.resolve(&mut world, &request(1, Vec2::new(4.0, 5.0), 30.0, 3), 20);
        assert!(e.reason.unwrap().contains("futur"));
        // Munitions.
        world
            .query::<&mut Weapon>()
            .iter_mut(&mut world)
            .for_each(|mut w| w.ammo = 0);
        let e = combat.resolve(&mut world, &request(1, Vec2::new(10.0, 5.0), 19.0, 4), 40);
        assert_eq!(e.reason.as_deref(), Some("plus de munitions"));
        // Tireur inconnu.
        let e = combat.resolve(&mut world, &request(9, Vec2::ZERO, 19.0, 5), 40);
        assert!(e.reason.unwrap().contains("entités existantes : 1, 2"));
        assert_eq!(combat.stats().hits, 0);
    }

    #[test]
    fn wall_blocks_and_dead_targets_are_safe() {
        let (mut world, mut combat, target) = setup();
        let wall = world
            .spawn((Transform::from_xy(5.0, 2.5), Collider::cuboid(2.0, 0.2)))
            .id();
        let e = combat.resolve(&mut world, &request(1, Vec2::new(10.0, 5.0), 20.0, 1), 20);
        assert!(e.reason.unwrap().contains("ligne de vue"));
        world.despawn(wall);
        world.get_mut::<Health>(target).unwrap().current = 20.0;
        let e = combat.resolve(&mut world, &request(1, Vec2::new(10.0, 5.0), 20.0, 2), 24);
        assert!(e.hit && e.killed, "{e:?}");
        let e = combat.resolve(&mut world, &request(1, Vec2::new(10.0, 5.0), 24.0, 3), 28);
        assert!(!e.hit && e.reason.unwrap().contains("morte"));
        assert_eq!(combat.stats().kills, 1);
    }
}
