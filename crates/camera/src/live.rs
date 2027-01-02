//! Regard immédiat : la vue tourne avec la souris à chaque image, pas à chaque tick.
//!
//! La logique avance vingt fois par seconde et l'image montre un instant entre les deux derniers
//! ticks. Sans correction, un geste de la souris attend donc le tick suivant, puis se montre peu
//! à peu pendant le tick d'après : 50 ms de retard, un tick entier. La place de la caméra garde cette
//! interpolation (le décor glisse sans à-coup), mais son orientation est recalculée juste avant
//! le dessin avec tout ce que la souris a fait : exactement ce que le prochain tick donnera.
//!
//! Rien ne change pour la simulation : seule la pose montrée ([`se_core::ShownPose`]) bouge, avec
//! ce qui est attaché à la caméra (une arme tenue devant l'œil).
//!
//! Ordre d'une image : [`sample`] une fois les entrées lues, [`settle`] après les ticks, [`show`]
//! avant de lire la scène.

use std::collections::VecDeque;

use glam::{DVec2, DVec3, Quat, Vec2, Vec3};
use se_core::PreviousTransform3d;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_ecs::{Camera3d, CameraLook, PlayerCamera, Transform3d};
use se_script::ScriptActions;

use crate::rig::wrap;

/// Mémoire des gestes (s) : plus que le plus long retard d'affichage.
const MEMORY: f64 = 0.5;
/// Écart toléré entre la caméra d'un script et ce que le geste annonçait : part du geste.
const TRUST: f32 = 0.25;
/// Geste (degrés) trop petit pour juger un script.
const TELLING: f32 = 0.2;
/// Ticks de suite qu'il faut pour changer d'avis sur un script : un recul d'arme ne dure pas.
const DOUBTS: u8 = 3;
/// Bras plus court (m) : rien à heurter entre le pivot et la caméra.
const SHORT_ARM: f32 = 0.3;

/// Ce qui relie les gestes du joueur à l'orientation d'une caméra.
#[derive(Debug, Clone, PartialEq)]
pub struct Turning {
    /// Joueur, à partir de 1.
    pub player: u8,
    /// Actions : gauche, droite, haut, bas.
    pub actions: [String; 4],
    /// Degrés de caméra par degré de geste : vers la droite, vers le haut.
    pub scale: [f32; 2],
    /// Tangage le plus bas et le plus haut (degrés).
    pub limits: [f32; 2],
    /// Entité que le décor ne doit pas compter comme obstacle derrière la caméra.
    pub own: Option<Entity>,
    /// Espace gardé avec les murs (m).
    pub margin: f32,
}

/// Lacet et tangage d'une caméra à un tick, et le point autour duquel elle tourne.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Aim {
    center: DVec3,
    /// Lacet, tangage (degrés).
    look: [f32; 2],
}

/// Regard immédiat d'une caméra. Posé par le moteur, jamais enregistré.
#[derive(Component, Debug, Clone)]
pub struct LiveLook {
    turning: Turning,
    /// Aux deux derniers ticks.
    aims: [Aim; 2],
    /// Geste cumulé (droite, haut, en degrés d'action) à chaque image récente.
    track: VecDeque<(f64, DVec2)>,
    /// Geste cumulé déjà pris en compte par le dernier tick.
    read: DVec2,
    /// Le même au tick d'avant (caméras des scripts).
    applied: DVec2,
    /// Ce que la caméra a tourné d'elle-même au dernier tick, en plus du geste (recul d'une
    /// arme) : lacet, tangage. Cette part reste interpolée.
    extra: [f32; 2],
    /// La caméra tourne comme le geste l'annonce.
    trusted: bool,
    /// Ticks de suite qui disent le contraire de `trusted`.
    doubts: u8,
}

impl LiveLook {
    fn new(turning: Turning, aim: Aim) -> Self {
        Self {
            turning,
            aims: [aim; 2],
            track: VecDeque::new(),
            read: DVec2::ZERO,
            applied: DVec2::ZERO,
            extra: [0.0; 2],
            trusted: true,
            doubts: 0,
        }
    }

    /// Geste cumulé à l'instant `time`. Le système ne date pas les gestes : ceux d'une image
    /// sont répartis sur sa durée.
    fn total_at(&self, time: f64) -> DVec2 {
        let after = self.track.partition_point(|(t, _)| *t <= time);
        match (
            after.checked_sub(1).and_then(|i| self.track.get(i)),
            self.track.get(after),
        ) {
            (Some((t0, a)), Some((t1, b))) => {
                a.lerp(*b, ((time - t0) / (t1 - t0).max(1e-9)).clamp(0.0, 1.0))
            }
            (Some((_, last)), None) => *last,
            (None, Some((_, first))) => *first,
            (None, None) => self.read,
        }
    }

    fn note(&mut self, time: f64, total: DVec2) {
        while self.track.front().is_some_and(|(t, _)| *t < time - MEMORY) {
            self.track.pop_front();
        }
        match self.track.back_mut() {
            Some((t, last)) if *t >= time => *last = total,
            _ => self.track.push_back((time, total)),
        }
    }

    /// Lacet et tangage après le geste `turned` (degrés d'action), depuis le dernier tick.
    fn wanted(&self, turned: DVec2) -> [f32; 2] {
        let [yaw, pitch] = self.aims[1].look;
        let [right, up] = self.turning.scale;
        let turned = turned.as_vec2() * Vec2::new(right, up);
        let [low, high] = self.turning.limits;
        // Une caméra déjà au-delà (placée par un script) y reste.
        let (low, high) = (low.min(pitch), high.max(pitch));
        [yaw - turned.x, (pitch + turned.y).clamp(low, high)]
    }

    /// Pose à montrer : `base` est la pose interpolée à `alpha`, `turned` le geste à ajouter au
    /// dernier tick.
    fn pose(&self, base: &Transform3d, alpha: f32, turned: DVec2) -> Transform3d {
        let [from, to] = self.aims;
        let between = [
            from.look[0] + wrap(to.look[0] - from.look[0]) * alpha,
            from.look[1] + (to.look[1] - from.look[1]) * alpha,
        ];
        let late = 1.0 - alpha;
        let [yaw, pitch] = self.wanted(turned);
        let wanted = [yaw - self.extra[0] * late, pitch - self.extra[1] * late];
        let add = [wrap(wanted[0] - between[0]), wanted[1] - between[1]];
        if add == [0.0; 2] {
            return *base;
        }
        let center = from.center.lerp(to.center, f64::from(alpha));
        let arm = (base.position() - center).as_vec3();
        let turn = quat(wanted) * quat(between).inverse();
        let mut shown = *base;
        shown.rotation.x += add[1];
        shown.rotation.y += add[0];
        shown.set_position(center + (turn * arm).as_dvec3());
        shown
    }
}

fn quat([yaw, pitch]: [f32; 2]) -> Quat {
    Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(pitch.to_radians())
}

/// Geste du joueur que le prochain tick lira : vers la droite, vers le haut.
fn waiting(world: &World, turning: &Turning) -> DVec2 {
    let actions = world.get_resource::<ScriptActions>();
    let Some(actions) = actions.and_then(|a| a.player(turning.player).ok()) else {
        return DVec2::ZERO;
    };
    let [left, right, up, down] =
        (turning.actions.each_ref()).map(|a| f64::from(actions.motion(a)));
    DVec2::new(right - left, up - down)
}

/// La caméra `entity` tourne autour de `center` avec le regard `look` (lacet, tangage) à la fin de
/// ce tick.
pub fn hold(world: &mut World, entity: Entity, turning: Turning, center: DVec3, look: [f32; 2]) {
    let aim = Aim { center, look };
    let Ok(mut camera) = world.get_entity_mut(entity) else {
        return;
    };
    match camera.get_mut::<LiveLook>() {
        Some(mut live) => {
            live.turning = turning;
            live.aims = [live.aims[1], aim];
            live.extra = [0.0; 2];
            live.trusted = true;
        }
        None => {
            camera.insert(LiveLook::new(turning, aim));
        }
    }
}

/// La caméra `entity` ne suit plus le regard du joueur.
pub fn release(world: &mut World, entity: Entity) {
    let held = world
        .get_entity_mut(entity)
        .is_ok_and(|mut camera| camera.take::<LiveLook>().is_some());
    if held {
        se_core::show_at(world, entity, None);
    }
}

fn cameras(world: &mut World) -> Vec<Entity> {
    world
        .query_filtered::<Entity, With<LiveLook>>()
        .iter(world)
        .collect()
}

/// Note le geste du joueur à l'instant `now` (s). À appeler une fois les entrées lues, avant les
/// ticks. `unread` : ce que la souris a fait et qui n'est pas encore dans les actions.
pub fn sample(world: &mut World, now: f64, unread: impl Fn(&Turning) -> DVec2) {
    for entity in cameras(world) {
        let Some(live) = world.get::<LiveLook>(entity) else {
            continue;
        };
        let total = live.read + waiting(world, &live.turning) + unread(&live.turning);
        if let Some(mut live) = world.get_mut::<LiveLook>(entity) {
            live.note(now, total);
        }
    }
}

/// À appeler après les ticks d'une image, s'il y en a eu : le geste noté est maintenant dans la
/// caméra. Suit aussi les caméras tournées par un script ([`CameraLook`]).
pub fn settle(world: &mut World) {
    for entity in cameras(world) {
        if let Some(mut live) = world.get_mut::<LiveLook>(entity) {
            let total = live.track.back().map_or(live.read, |k| k.1);
            live.read = total;
        }
    }
    follow_scripts(world);
}

/// Relève la pose des caméras qui portent un [`CameraLook`].
fn follow_scripts(world: &mut World) {
    let mut query = world.query::<(
        Entity,
        &CameraLook,
        &Camera3d,
        &Transform3d,
        Option<&PreviousTransform3d>,
        Option<&PlayerCamera>,
    )>();
    let found: Vec<_> = query
        .iter(world)
        .filter(|(.., player)| !player.is_some_and(|p| p.enabled))
        .map(|(entity, look, camera, now, before, _)| {
            let held = look.enabled && camera.target.is_none();
            (
                entity,
                held.then(|| look.clone()),
                *now,
                before.map_or(*now, |b| b.0),
            )
        })
        .collect();
    for (entity, look, now, before) in found {
        let Some(look) = look else {
            release(world, entity);
            continue;
        };
        let pivot = Vec3::from(look.pivot);
        let aim = |t: &Transform3d| Aim {
            center: t.position() + (t.quat() * pivot).as_dvec3(),
            look: [t.rotation.y, t.rotation.x],
        };
        let aims = [aim(&before), aim(&now)];
        let [low, high] = look.pitch;
        let turning = Turning {
            player: look.player,
            actions: [look.left, look.right, look.up, look.down],
            scale: [look.scale; 2],
            limits: [low.min(high), high.max(low)],
            own: None,
            margin: 0.0,
        };
        let Ok(mut camera) = world.get_entity_mut(entity) else {
            continue;
        };
        let Some(mut live) = camera.get_mut::<LiveLook>() else {
            let mut live = LiveLook::new(turning, aims[1]);
            live.aims = aims;
            camera.insert(live);
            continue;
        };
        live.settle_script(turning, aims);
    }
    // Composant retiré : la caméra n'est plus suivie.
    let left: Vec<Entity> = world
        .query_filtered::<(Entity, Option<&PlayerCamera>), (
            With<LiveLook>,
            se_ecs::query::Without<CameraLook>,
        )>()
        .iter(world)
        .filter(|(_, player)| player.is_none())
        .map(|(entity, _)| entity)
        .collect();
    for entity in left {
        release(world, entity);
    }
}

impl LiveLook {
    /// Compare la caméra du script à ce que le geste annonçait, puis en repart.
    fn settle_script(&mut self, turning: Turning, aims: [Aim; 2]) {
        // `self.aims[1]` est encore l'orientation d'avant.
        let before = self.aims[1].look;
        let gap = |a: [f32; 2], b: [f32; 2]| Vec2::new(wrap(a[0] - b[0]), a[1] - b[1]);
        let expected = self.wanted(self.read - self.applied);
        let gesture = gap(expected, before);
        self.extra = gap(aims[1].look, expected).to_array();
        if gesture.length() > TELLING {
            let done = gap(aims[1].look, before).dot(gesture) / gesture.length_squared();
            let agrees = (done - 1.0).abs() <= TRUST;
            self.doubts = if agrees == self.trusted {
                0
            } else {
                self.doubts + 1
            };
            if self.doubts >= DOUBTS {
                self.trusted = agrees;
                self.doubts = 0;
            }
        }
        self.applied = self.read;
        self.turning = turning;
        self.aims = aims;
    }
}

/// Montre les caméras avec le regard le plus récent, pour l'image entre les deux derniers ticks à
/// `alpha`. `lag` (s) : retard voulu sur les gestes ; zéro, sauf quand des ticks longs obligent
/// l'image à suivre un mouvement passé pour rester régulière.
pub fn show(world: &mut World, now: f64, lag: f64, alpha: f32) {
    for entity in cameras(world) {
        let Some(live) = world.get::<LiveLook>(entity) else {
            continue;
        };
        let Some(current) = world.get::<Transform3d>(entity) else {
            continue;
        };
        let base = world
            .get::<PreviousTransform3d>(entity)
            .map_or(*current, |p| p.0.lerp(current, alpha));
        if !live.trusted {
            se_core::show_at(world, entity, None);
            continue;
        }
        let turned = live.total_at(now - lag) - live.read;
        let mut shown = live.pose(&base, alpha, turned);
        let center = live.aims[0]
            .center
            .lerp(live.aims[1].center, f64::from(alpha));
        keep_out_of_walls(world, live, center, &mut shown);
        se_core::show_now(world, entity, shown);
    }
}

/// Un mur entré entre le pivot et la caméra depuis le dernier tick la rapproche.
fn keep_out_of_walls(world: &World, live: &LiveLook, center: DVec3, shown: &mut Transform3d) {
    let arm = (shown.position() - center).as_vec3();
    let length = arm.length();
    if live.turning.own.is_none() || length < SHORT_ARM {
        return;
    }
    let dir = arm / length;
    let margin = live.turning.margin;
    let wall = crate::sight::blocked(world, live.turning.own, center, dir, length + margin);
    if let Some(free) = wall.map(|d| (d - margin).max(0.0))
        && free < length
    {
        shown.set_position(center + (dir * free).as_dvec3());
    }
}
