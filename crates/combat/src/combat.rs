//! Résolution des tirs : validation, rembobinage, rayon, dégâts.

use std::collections::{BTreeMap, VecDeque};

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{With, Without};
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::{EntityId, Noise, Noises, Signal, Signals};
use se_ecs::{Animator, Transform, Transform3d};
use se_net::{BodyPart, CombatEvent, FireRequest, NetId};
use se_physics::{
    Aabb, Collider, Collider3d, CollisionLayer, CollisionMask, Physics3d, QueryFilter3d,
    RayQuery3d, RigidBody,
};
use serde::Serialize;

use crate::body::{BodyAt, Zone, body_zones, clip_seconds, ray_body};
use crate::components::{Health, Weapon};
use crate::history::{PositionHistory, Stance};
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

    /// `true` si un client honnête n'a pas pu envoyer ce tir : portée dépassée (le client la
    /// connaît) ou image venue du futur. `rewind_ticks` : retard annoncé. Un tick trop vieux ou
    /// une arme pas prête peuvent venir d'une coupure du réseau.
    #[must_use]
    pub fn suspicious(self, rewind_ticks: f64) -> bool {
        match self {
            Self::OutOfRange => true,
            Self::BadTick => rewind_ticks.is_nan() || rewind_ticks < 0.0,
            _ => false,
        }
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
    /// Phase 114, monde 3D : départ de la balle, puis point où elle s'arrête (m, Y en haut).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_3d: Option<[[f32; 3]; 2]>,
}

/// Ce que [`Combat::judge`] a mesuré en jugeant un tir.
#[derive(Debug, Default)]
struct ShotTrace {
    origin: Vec2,
    target_rewound: Option<Vec2>,
    target_now: Option<Vec2>,
    path_3d: Option<[Vec3; 2]>,
}

/// Avance tolérée d'un tir sur la cadence (ticks) : deux tirs partis au bon rythme peuvent
/// arriver un peu plus serrés. L'avance est retenue sur le tir suivant : la cadence moyenne ne
/// dépasse jamais celle de l'arme.
const JITTER_TICKS: i32 = 2;

/// Le joueur vise au plus à la portée de son arme depuis sa position prédite ; au serveur il
/// peut être un pas plus loin (m). La balle, elle, ne dépasse jamais la portée.
const AIM_MARGIN: f32 = 1.0;

/// Balle de 9 mm : masse (kg), vitesse (m/s), rayon (m).
const BULLET: (f32, f32, f32) = (0.008, 375.0, 0.0045);
/// Quantité de mouvement (N·s) donnée par une balle à l'objet qui l'arrête.
const BULLET_MOMENTUM: f32 = BULLET.0 * BULLET.1;
/// Hauteur (m) des yeux au-dessus des pieds d'un personnage sans forme de collision.
const EYE_HEIGHT: f32 = 1.6;

/// Point du monde 3D → plan du réseau `(x, −z)`.
fn plane(p: Vec3) -> Vec2 {
    Vec2::new(p.x, -p.z)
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
    /// Partie du corps touchée (monde 3D).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<BodyPart>,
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
    /// Positions du monde 3D (`Transform3d` seul).
    history_3d: PositionHistory<Stance>,
    /// Animations des avatars 3D en marche et à l'arrêt (celles que les clients affichent).
    pub avatar_clips: Option<[String; 2]>,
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
            history_3d: PositionHistory::new(config.history_ticks),
            avatar_clips: None,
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
    pub fn recent_shots(&self) -> impl DoubleEndedIterator<Item = &ShotRecord> {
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
        let mut query =
            world.query_filtered::<(&NetId, &Transform3d), (With<Health>, Without<Transform>)>();
        let positions: Vec<(u32, Stance)> = query
            .iter(world)
            .map(|(id, t)| (id.0, Stance::new(t.translation, t.rotation.y)))
            .collect();
        self.history_3d.record(tick, positions);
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
            part: None,
            point: None,
        };
        let mut trace = ShotTrace::default();
        let verdict = self.judge(world, request, now, &mut event, &mut trace);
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
            let shooter = entity_index(world).get(&event.shooter).copied();
            let source = shooter.and_then(|e| world.get::<EntityId>(e).copied());
            let place = shooter.and_then(|e| {
                let flat = world.get::<Transform>(e);
                let solid = world.get::<Transform3d>(e);
                flat.map(|t| (t.translation.extend(0.0), true))
                    .or_else(|| solid.map(|t| (t.translation, false)))
            });
            if let Some((position, flat)) = place {
                world
                    .get_resource_or_insert_with(Noises::default)
                    .push(Noise {
                        position,
                        loudness: SHOT_DB,
                        kind: "shot".to_owned(),
                        source,
                        flat,
                    });
            }
        }
        self.recent.push_back(ShotRecord {
            event: CombatEventView {
                shooter: event.shooter,
                seq: event.seq,
                target: event.target,
                hit: event.hit,
                damage: event.damage,
                reason: event.reason.clone(),
                part: event.part,
            },
            verdict,
            tick: now,
            render_tick: request.render_tick,
            origin: trace.origin.to_array(),
            aim: request.aim.to_array(),
            target_rewound: trace.target_rewound.map(|v| v.to_array()),
            target_now: trace.target_now.map(|v| v.to_array()),
            path_3d: trace.path_3d.map(|p| p.map(|v| v.to_array())),
        });
        while self.recent.len() > RECENT_SHOTS {
            self.recent.pop_front();
        }
        event
    }

    fn judge(
        &mut self,
        world: &mut World,
        request: &FireRequest,
        now: u32,
        event: &mut CombatEvent,
        trace: &mut ShotTrace,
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
        // Phase 114 : tireur d'un monde 3D, la balle part de ses yeux.
        let shot_3d = match world.get::<Transform3d>(shooter) {
            Some(t) if world.get::<Transform>(shooter).is_none() => {
                let from = eye_of(world, shooter).unwrap_or(t.translation);
                let height = request.aim_height.unwrap_or(from.y);
                Some((from, Vec3::new(request.aim.x, height, -request.aim.y)))
            }
            _ => None,
        };
        let origin = shot_3d.map_or(origin, |(from, _)| plane(from));
        trace.origin = origin;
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
            let since = now.wrapping_sub(last) as i32;
            if since < weapon.cooldown_ticks as i32 - JITTER_TICKS {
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
        let distance = shot_3d.map_or(to_aim.length(), |(from, aim)| from.distance(aim));
        if !distance.is_finite() || distance > weapon.range + AIM_MARGIN {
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
            // Un tir arrivé en avance fait attendre le suivant d'autant.
            let due = w
                .last_fire_tick
                .map_or(now, |t| t.wrapping_add(w.cooldown_ticks));
            let early = now.wrapping_sub(due) as i32 > -(JITTER_TICKS + 1)
                && (now.wrapping_sub(due) as i32) < 0;
            w.last_fire_tick = Some(if early { due } else { now });
        }
        if distance < 1e-4 {
            event.reason = Some("point visé sur le tireur".into());
            return ShotVerdict::Miss;
        }
        if let Some((from, aim)) = shot_3d {
            let ray = RayQuery3d {
                origin: from,
                dir: aim - from,
                max_distance: weapon.range,
            };
            return self.trace_3d(
                world, request, &entities, shooter, &ray, &weapon, event, trace,
            );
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
        trace.target_rewound = Some(pos);
        let target_entity = entities.get(&target).copied();
        trace.target_now = target_entity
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
        hurt(world, shooter, target, target_entity, &weapon, event);
        ShotVerdict::Hit
    }

    /// Phase 114 : trajectoire dans le monde physique commun. Les cibles avec de la santé sont
    /// testées là où le tireur les voyait ; tout le reste (terrain, murs, véhicules, caisses)
    /// arrête la balle là où il est, et un objet mobile encaisse son élan.
    #[allow(clippy::too_many_arguments)]
    fn trace_3d(
        &self,
        world: &mut World,
        request: &FireRequest,
        entities: &BTreeMap<u32, Entity>,
        shooter: Entity,
        ray: &RayQuery3d,
        weapon: &Weapon,
        event: &mut CombatEvent,
        trace: &mut ShotTrace,
    ) -> ShotVerdict {
        let dir = ray.dir.normalize_or_zero();
        let mut best: Option<(f32, u32, Vec3, BodyPart)> = None;
        let mut rewound = Vec::new();
        let back = event.rewind_ms / 1000.0;
        for id in self.history_3d.ids_near(request.render_tick) {
            let (Some(&entity), Some(stance)) = (
                entities.get(&id),
                self.history_3d.sample(id, request.render_tick),
            ) else {
                continue;
            };
            rewound.push(entity);
            if entity == shooter {
                continue;
            }
            let at = BodyAt {
                position: stance.position,
                yaw: stance.yaw_degrees(),
                clip: self.shown_clip(world, id, entity, request.render_tick),
                back,
            };
            if let Some((t, part)) = ray_body(world, entity, &at, ray)
                && best.is_none_or(|b| (t, id) < (b.0, b.1))
            {
                best = Some((t, id, stance.position, part));
            }
        }
        let reach = best.map_or(ray.max_distance, |b| b.0);
        let filter = QueryFilter3d {
            layers: CollisionMask::ALL.without(CollisionLayer::Projectile),
            fixed_only: false,
            exclude: Some(shooter),
            ..QueryFilter3d::default()
        };
        let blocker = world.get_resource::<Physics3d>().and_then(|physics| {
            let path = RayQuery3d {
                max_distance: reach,
                ..*ray
            };
            // Une cible rembobinée ne se protège pas elle-même.
            physics.cast_ray_where(&path, &filter, &|e| !rewound.contains(&e))
        });
        let end = ray.origin + dir * blocker.map_or(reach, |b| b.distance);
        trace.path_3d = Some([ray.origin, end]);
        event.point = Some(end.to_array());
        if let Some((_, id, at, _)) = best {
            trace.target_rewound = Some(plane(at));
            trace.target_now = entities
                .get(&id)
                .and_then(|e| world.get::<Transform3d>(*e))
                .map(|t| plane(t.translation));
        }
        if let Some(hit) = blocker {
            if let Some(mut physics) = world.remove_resource::<Physics3d>() {
                if physics.apply_impulse(hit.entity, dir * BULLET_MOMENTUM, hit.point.as_dvec3()) {
                    physics.publish_velocity(world, hit.entity);
                }
                world.insert_resource(physics);
            }
            if let Some(mut impacts) = world.get_resource_mut::<se_physics::BulletImpacts>() {
                impacts.0.push(se_physics::BulletImpact {
                    entity: hit.entity,
                    shooter,
                    point: hit.point,
                    direction: dir,
                    mass: BULLET.0,
                    speed: BULLET.1,
                    radius: BULLET.2,
                });
            }
            // Un objet du monde visible des joueurs porte les deux identifiants : c'est celui de
            // la scène que connaissent les outils de l'éditeur et du MCP.
            let name = match (
                world.get::<NetId>(hit.entity),
                world.get::<EntityId>(hit.entity),
            ) {
                (_, Some(id)) => format!("entité de scène {}", id.0),
                (Some(id), None) => format!("entité {}", id.0),
                (None, None) => format!("couche « {} »", hit.layer.name()),
            };
            event.reason = Some(format!("balle arrêtée par {name} à {:.2} m", hit.distance));
            return if best.is_some() {
                ShotVerdict::Blocked
            } else {
                ShotVerdict::Miss
            };
        }
        let Some((_, target, _, part)) = best else {
            event.reason =
                Some("aucune cible sur la trajectoire (au moment vu par le tireur)".into());
            return ShotVerdict::Miss;
        };
        let entity = entities.get(&target).copied();
        if entity
            .and_then(|e| world.get::<Health>(e))
            .is_some_and(|h| !h.alive())
        {
            event.reason = Some(format!("la cible {target} est déjà morte"));
            return ShotVerdict::Miss;
        }
        event.part = Some(part);
        hurt(world, shooter, target, entity, weapon, event);
        ShotVerdict::Hit
    }

    /// Zones du corps de l'entité `id` telles qu'un tireur les voyait au tick `tick` : celles
    /// que [`Combat::resolve`] utilise. `None` : entité absente de l'historique 3D à ce tick
    /// (sans `Health`, ou tick trop ancien).
    #[must_use]
    pub fn body_at(&self, world: &World, id: u32, entity: Entity, tick: f64) -> Option<Vec<Zone>> {
        let stance = self.history_3d.sample(id, tick)?;
        let now = self.history_3d.range().map_or(tick, |r| f64::from(r.1));
        let at = BodyAt {
            position: stance.position,
            yaw: stance.yaw_degrees(),
            clip: self.shown_clip(world, id, entity, tick),
            back: ((now - tick).max(0.0) / self.config.tick_rate.max(1.0)) as f32,
        };
        Some(body_zones(world, entity, &at))
    }

    /// Animation affichée par les clients au tick `tick`, et son temps : marche ou repos d'un
    /// avatar d'après ses déplacements, sinon la boucle de son `Animator`. `None` : pose
    /// calculée par le serveur lui-même.
    fn shown_clip<'a>(
        &'a self,
        world: &'a World,
        id: u32,
        entity: Entity,
        tick: f64,
    ) -> Option<(&'a str, f32)> {
        let seconds = clip_seconds(id, tick, self.config.tick_rate);
        if let Some(animator) = world.get::<Animator>(entity) {
            return animator
                .looping
                .then_some((animator.clip.as_str(), seconds * animator.speed));
        }
        let [walk, idle] = self.avatar_clips.as_ref()?;
        world.get::<se_net::Player>(entity)?;
        let at = |back: u32| {
            self.history_3d
                .sample(id, tick.floor() - f64::from(back))
                .map(|s| s.position)
        };
        let moving = (0..se_net::MOVING_HOLD_TICKS.into()).any(|i| at(i) != at(i + 1));
        Some((if moving { walk } else { idle }, seconds))
    }
}

/// Applique les dégâts de `weapon` à la cible touchée, et l'annonce aux scripts et aux
/// habitants comme un coup porté à la main.
fn hurt(
    world: &mut World,
    shooter: Entity,
    target: u32,
    entity: Option<Entity>,
    weapon: &Weapon,
    event: &mut CombatEvent,
) {
    event.target = Some(target);
    event.hit = true;
    event.damage = weapon.damage * weapon.parts.of(event.part);
    if let Some(entity) = entity
        && let Some(mut health) = world.get_mut::<Health>(entity)
    {
        health.current = (health.current - event.damage).max(0.0);
        event.health_left = Some(health.current);
        event.killed = !health.alive();
        if let Some(target) = world.get::<EntityId>(entity).copied() {
            let by = world.get::<EntityId>(shooter).copied();
            world
                .get_resource_or_insert_with(Signals::default)
                .push(Signal::Hurt {
                    target,
                    damage: event.damage,
                    by,
                });
        }
    }
}

/// Yeux de `entity` dans un monde 3D (m) : d'où part sa balle, au serveur comme chez le joueur.
#[must_use]
pub fn eye_of(world: &World, entity: Entity) -> Option<Vec3> {
    let t = world.get::<Transform3d>(entity)?;
    let eye = world
        .get::<Collider3d>(entity)
        .map_or(EYE_HEIGHT, eye_height);
    Some(t.translation + Vec3::Y * eye)
}

/// Hauteur des yeux au-dessus des pieds : 20 cm sous le haut du corps (accroupi compris).
fn eye_height(collider: &Collider3d) -> f32 {
    collider.offset.y + collider.shape.bounds().1.y - 0.2
}

fn collider_half(c: &Collider) -> Vec2 {
    c.shape.half_size()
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
            aim_height: None,
            render_tick,
            received_tick: 0,
        }
    }

    /// Tireur immobile en (0, 0) ; cible qui avance de 0,5 m par tick sur x à y = 5.
    fn setup() -> (World, Combat, Entity) {
        let mut world = World::new();
        world.spawn((
            NetId(1),
            EntityId(11),
            Transform::from_xy(0.0, 0.0),
            Health::full(100.0),
        ));
        let target = world
            .spawn((
                NetId(2),
                EntityId(12),
                Transform::from_xy(0.0, 5.0),
                Health::full(100.0),
            ))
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
        // Les scripts et les habitants l'apprennent, avec le nom du tireur.
        let said: Vec<Signal> = world.resource::<Signals>().since(0).0.cloned().collect();
        assert_eq!(
            said,
            vec![Signal::Hurt {
                target: EntityId(12),
                damage: 25.0,
                by: Some(EntityId(11)),
            }]
        );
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
