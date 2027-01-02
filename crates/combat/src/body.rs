//! Corps touchable (phase 141) : capsules par partie du corps, dans la pose que le tireur
//! voyait.
//!
//! La forme vient, dans l'ordre : du composant [`HitBody`] de l'entité ; de son squelette
//! (os du personnage du moteur ou de Mixamo) dans son animation ; de sa forme de collision si
//! ce n'est pas un personnage (caisse, tourelle) ; sinon d'un corps debout à sa taille.
//!
//! Le serveur et le joueur appellent les mêmes fonctions : l'impact affiché tout de suite est
//! celui que le serveur calcule pour la même image.

use glam::{Mat4, Vec3};
use se_anim::{
    AnimAssets, LocalPose, Skeleton, Stride, evaluate_entity, has_told_anim, standard_name,
};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Animator, Model3d, Transform3d};
use se_net::BodyPart;
use se_physics::{Collider3d, ColliderShape3d, RayQuery3d, ray_shape};
use serde::{Deserialize, Serialize};

/// Taille d'un personnage sans forme de collision (m).
const DEFAULT_HEIGHT: f32 = 1.8;
/// Rayon de la sphère qui contient un corps de 1 m, pour écarter vite les tirs lointains.
const BOUND: f32 = 0.75;

/// Capsule d'une partie du corps (sphère si `a` = `b`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    /// Partie.
    pub part: BodyPart,
    /// Premier bout (m).
    pub a: Vec3,
    /// Second bout (m).
    pub b: Vec3,
    /// Rayon (m).
    pub radius: f32,
}

impl Zone {
    fn new(part: BodyPart, a: Vec3, b: Vec3, radius: f32) -> Self {
        Self { part, a, b, radius }
    }

    fn transformed(&self, m: &Mat4, scale: f32) -> Self {
        Self {
            part: self.part,
            a: m.transform_point3(self.a),
            b: m.transform_point3(self.b),
            radius: self.radius * scale,
        }
    }
}

/// Corps dessiné à la main, dans le repère de l'entité (Y en haut, avant = −Z). Facultatif :
/// un personnage a déjà ses zones.
/// `{"HitBody": {"zones": [{"part": "head", "a": [0,1.6,0], "b": [0,1.6,0], "radius": 0.15}]}}`.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitBody {
    /// Zones.
    pub zones: Vec<Zone>,
}

/// Où et comment est le corps au moment du tir.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyAt<'a> {
    /// Pieds (m).
    pub position: Vec3,
    /// Cap (degrés).
    pub yaw: f32,
    /// Animation jouée et son temps (s) ; `None` : celle de l'entité.
    pub clip: Option<(&'a str, f32)>,
    /// Secondes écoulées depuis (animations calculées par le serveur).
    pub back: f32,
}

/// Temps d'une animation en boucle, commun au serveur et à tous les joueurs : il ne dépend que
/// du tick affiché et de l'entité (décalage pour que la foule ne marche pas au même pas).
#[must_use]
pub fn clip_seconds(net_id: u32, tick: f64, tick_rate: f64) -> f32 {
    (tick / tick_rate.max(1.0) + f64::from(net_id % 97) * 0.37) as f32
}

/// Personnage debout de `height` mètres, bras le long du corps.
#[must_use]
pub fn standing_body(height: f32) -> Vec<Zone> {
    let h = height / DEFAULT_HEIGHT;
    let v = |x: f32, y: f32| Vec3::new(x, y, 0.0) * h;
    let mut zones = vec![
        Zone::new(BodyPart::Head, v(0.0, 1.63), v(0.0, 1.66), 0.13 * h),
        Zone::new(BodyPart::Torso, v(0.0, 0.98), v(0.0, 1.34), 0.18 * h),
    ];
    for side in [-1.0, 1.0] {
        zones.push(Zone::new(
            BodyPart::Arms,
            v(side * 0.27, 1.4),
            v(side * 0.27, 0.85),
            0.055 * h,
        ));
        zones.push(Zone::new(
            BodyPart::Legs,
            v(side * 0.1, 0.9),
            v(side * 0.1, 0.08),
            0.075 * h,
        ));
    }
    zones
}

/// Zones d'après les os. Vide si ce n'est pas un personnage reconnu.
fn skeleton_zones(skeleton: &Skeleton, globals: &[Mat4], scale: f32) -> Vec<Zone> {
    let at = |name: &str| {
        let i = skeleton.nodes.iter().position(|n| {
            n.name == name || standard_name(&n.name).is_some_and(|standard| standard == name)
        })?;
        globals.get(i).map(|m| m.w_axis.truncate())
    };
    let (Some(hips), Some(head)) = (at("bassin"), at("tete")) else {
        return Vec::new();
    };
    let spine = head - hips;
    // Rayons d'un corps de 1,8 m, dont le bassin et la base du crâne sont à 55 cm. Mesuré os
    // par os : un dos penché ne rapetisse pas le corps.
    let length = at("torse").map_or(spine.length(), |chest| {
        hips.distance(chest) + chest.distance(head)
    });
    let size = (length / 0.55).clamp(0.2 * scale, 5.0 * scale);
    let up = spine.normalize_or(Vec3::Y);
    let mut zones = vec![
        Zone::new(
            BodyPart::Head,
            head + up * 0.13 * size,
            head + up * 0.15 * size,
            0.13 * size,
        ),
        Zone::new(BodyPart::Torso, hips, head - up * 0.16 * size, 0.18 * size),
    ];
    for side in ["G", "D"] {
        let bone = |name: &str| at(&format!("{name}.{side}"));
        for (part, from, to, radius) in [
            (BodyPart::Arms, "bras", "avant-bras", 0.055),
            (BodyPart::Arms, "avant-bras", "main", 0.055),
            (BodyPart::Legs, "cuisse", "tibia", 0.075),
            (BodyPart::Legs, "tibia", "pied", 0.07),
        ] {
            if let (Some(a), Some(b)) = (bone(from), bone(to)) {
                zones.push(Zone::new(part, a, b, radius * size));
            }
        }
    }
    zones
}

/// Zones du corps de `entity` placé en `at`, dans le monde.
#[must_use]
pub fn body_zones(world: &World, entity: Entity, at: &BodyAt<'_>) -> Vec<Zone> {
    let Ok(e) = world.get_entity(entity) else {
        return Vec::new();
    };
    let transform = Transform3d {
        translation: at.position,
        rotation: Vec3::new(0.0, at.yaw, 0.0),
        scale: e.get::<Transform3d>().map_or(Vec3::ONE, |t| t.scale),
        ..Transform3d::IDENTITY
    };
    let root = transform.matrix();
    let scale = transform.scale.abs().max_element();
    if let Some(body) = e.get::<HitBody>() {
        return body
            .zones
            .iter()
            .map(|z| z.transformed(&root, scale))
            .collect();
    }
    if let (Some(assets), Some(model)) = (world.get_resource::<AnimAssets>(), e.get::<Model3d>())
        && let Ok(skeleton) = assets.skeleton(&model.model)
        && !skeleton.nodes.is_empty()
    {
        let zones = if has_told_anim(&e) {
            evaluate_entity(world, entity, -at.back, Some(transform)).map_or_else(Vec::new, |p| {
                skeleton_zones(&skeleton, &p.world_globals(), scale)
            })
        } else {
            let clip = at
                .clip
                .or_else(|| e.get::<Animator>().map(|a| (a.clip.as_str(), a.time)))
                .and_then(|(name, time)| Some((assets.clip(&model.model, name).ok()?, time)));
            let zones_at = |ahead: f32| {
                let pose = clip.as_ref().map_or_else(
                    || LocalPose::rest(&skeleton),
                    |(clip, time)| {
                        let time = time + ahead * clip.duration;
                        LocalPose::sample(&skeleton, clip, time, true)
                    },
                );
                skeleton_zones(&skeleton, &pose.globals(&skeleton, root), scale)
            };
            let mut zones = zones_at(0.0);
            if clip.is_some() && e.contains::<Stride>() {
                // Les pas affichés suivent le terrain et le chemin vu par chaque machine : les
                // jambes comptent partout où ce pas peut les porter, pareil pour tout le monde.
                for ahead in [0.25, 0.5, 0.75] {
                    let legs = zones_at(ahead).into_iter();
                    zones.extend(legs.filter(|z| z.part == BodyPart::Legs));
                }
            }
            zones
        };
        if !zones.is_empty() {
            return zones;
        }
    }
    let height = match e.get::<Collider3d>().map(|c| &c.shape) {
        Some(&ColliderShape3d::Capsule {
            half_height,
            radius,
        }) => 2.0 * (half_height + radius),
        Some(_) => return Vec::new(),
        None => DEFAULT_HEIGHT,
    };
    standing_body(height)
        .iter()
        .map(|z| z.transformed(&root, scale))
        .collect()
}

/// Touche d'un corps par `ray` : distance (m) et partie. Une entité sans zones (caisse) est
/// touchée par sa forme de collision, comptée comme un torse.
#[must_use]
pub fn ray_body(
    world: &World,
    entity: Entity,
    at: &BodyAt<'_>,
    ray: &RayQuery3d,
) -> Option<(f32, BodyPart)> {
    let dir = ray.dir.normalize_or_zero();
    let collider = world.get::<Collider3d>(entity);
    if world.get::<HitBody>(entity).is_none() {
        // Écarte vite les corps loin de la trajectoire, avant de calculer leur pose.
        let scale = world
            .get::<Transform3d>(entity)
            .map_or(1.0, |t| t.scale.abs().max_element());
        let size = scale
            * collider
                .map_or(DEFAULT_HEIGHT, shape_size)
                .max(DEFAULT_HEIGHT);
        let center = at.position + Vec3::Y * 0.5 * size;
        let along = (center - ray.origin)
            .dot(dir)
            .min(ray.max_distance)
            .max(0.0);
        if (ray.origin + dir * along).distance(center) > size * BOUND {
            return None;
        }
    }
    let zones = body_zones(world, entity, at);
    if zones.is_empty() {
        let collider = collider?;
        // Une caisse renversée garde sa rotation du moment ; un corps droit, son cap d'alors.
        let rotation = world
            .get::<Transform3d>(entity)
            .filter(|t| t.rotation.x.abs() > 0.1 || t.rotation.z.abs() > 0.1)
            .map_or_else(
                || glam::Quat::from_rotation_y(at.yaw.to_radians()),
                Transform3d::quat,
            );
        let center = at.position + rotation * collider.offset;
        return ray_shape(ray, &collider.shape, center, rotation).map(|t| (t, BodyPart::Torso));
    }
    ray_zones(ray.origin, dir, ray.max_distance, &zones)
}

fn shape_size(collider: &Collider3d) -> f32 {
    collider.offset.length()
        + 2.0
            * match collider.shape {
                ColliderShape3d::Box { half_extents } => half_extents.length(),
                ColliderShape3d::Sphere { radius } => radius,
                ColliderShape3d::Capsule {
                    half_height,
                    radius,
                } => half_height + radius,
                _ => {
                    let (low, high) = collider.shape.bounds();
                    low.length().max(high.length())
                }
            }
}

/// Première zone touchée par le rayon (`dir` unitaire).
#[must_use]
pub fn ray_zones(
    origin: Vec3,
    dir: Vec3,
    max_distance: f32,
    zones: &[Zone],
) -> Option<(f32, BodyPart)> {
    zones
        .iter()
        .filter_map(|z| Some((ray_capsule(origin, dir, z.a, z.b, z.radius)?, z.part)))
        .filter(|(t, _)| *t <= max_distance)
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// Entrée du rayon dans la capsule `a`–`b` (distance, 0 si le départ est dedans).
#[must_use]
pub fn ray_capsule(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, radius: f32) -> Option<f32> {
    let axis = b - a;
    let length2 = axis.length_squared();
    let inside = {
        let t = if length2 > 0.0 {
            ((origin - a).dot(axis) / length2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (origin - (a + axis * t)).length_squared() <= radius * radius
    };
    if inside {
        return Some(0.0);
    }
    let sphere = |center: Vec3| {
        let m = origin - center;
        let half_b = m.dot(dir);
        let disc = half_b * half_b - (m.length_squared() - radius * radius);
        if disc < 0.0 {
            return None;
        }
        let t = -half_b - disc.sqrt();
        (t >= 0.0).then_some(t)
    };
    let side = || {
        if length2 <= 0.0 {
            return None;
        }
        // Cylindre infini d'axe `axis`, borné entre les deux bouts.
        let m = origin - a;
        let (md, nd) = (m.dot(axis), dir.dot(axis));
        let qa = length2 - nd * nd;
        if qa <= 1e-9 * length2 {
            return None;
        }
        let qb = length2 * m.dot(dir) - nd * md;
        let qc = length2 * (m.length_squared() - radius * radius) - md * md;
        let disc = qb * qb - qa * qc;
        if disc < 0.0 {
            return None;
        }
        let t = (-qb - disc.sqrt()) / qa;
        let y = md + t * nd;
        (t >= 0.0 && (0.0..=length2).contains(&y)).then_some(t)
    };
    [side(), sphere(a), sphere(b)]
        .into_iter()
        .flatten()
        .min_by(f32::total_cmp)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn ray_enters_capsule_at_the_exact_surface() {
        let (a, b) = (Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let hit = |o: Vec3, d: Vec3| ray_capsule(o, d.normalize(), a, b, 0.5);
        assert!((hit(Vec3::new(0.0, 0.0, 5.0), Vec3::NEG_Z).unwrap() - 4.5).abs() < 1e-5);
        // Par le bout : la demi-sphère dépasse de 0,5 m.
        assert!((hit(Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y).unwrap() - 3.5).abs() < 1e-5);
        assert_eq!(hit(Vec3::new(0.6, 0.0, 5.0), Vec3::NEG_Z), None);
        assert_eq!(hit(Vec3::new(0.0, 0.0, 5.0), Vec3::Z), None);
        assert_eq!(hit(Vec3::new(0.2, 0.3, 0.1), Vec3::X), Some(0.0));
        // Comparaison avec une avance pas à pas, sur des rayons variés.
        for i in 0..400u32 {
            let f = |k: u32| ((i * 7919 + k * 104_729) % 1000) as f32 / 500.0 - 1.0;
            let o = Vec3::new(f(1), f(2), f(3)).normalize_or(Vec3::X) * 4.0;
            let d = (Vec3::new(f(4), f(5), f(6)) * 1.3 - o).normalize();
            let inside = |p: Vec3| {
                let t = ((p - a).dot(b - a) / 4.0).clamp(0.0, 1.0);
                p.distance(a + (b - a) * t) <= 0.5
            };
            let marched = (0..16_000)
                .map(|s| s as f32 * 0.0005)
                .find(|t| inside(o + d * *t));
            match (ray_capsule(o, d, a, b, 0.5), marched) {
                (Some(t), Some(m)) => assert!((t - m).abs() < 1e-3, "rayon {i} : {t} / {m}"),
                (t, m) => {
                    // Rayon rasant : la marche peut le manquer, jamais l'inverse.
                    assert!(m.is_none() || t.is_some(), "rayon {i} : {t:?} / {m:?}");
                }
            }
        }
    }

    #[test]
    fn every_part_is_hit_where_it_is_drawn() {
        let mut world = World::new();
        let entity = world.spawn(Transform3d::IDENTITY).id();
        let at = BodyAt {
            position: Vec3::new(3.0, 1.0, -10.0),
            yaw: 0.0,
            clip: None,
            back: 0.0,
        };
        let shot = |x: f32, y: f32| {
            let ray = RayQuery3d {
                origin: Vec3::new(3.0 + x, 1.0 + y, 0.0),
                dir: Vec3::NEG_Z,
                max_distance: 50.0,
            };
            ray_body(&world, entity, &at, &ray).map(|h| h.1)
        };
        assert_eq!(shot(0.0, 1.65), Some(BodyPart::Head));
        assert_eq!(shot(0.0, 1.2), Some(BodyPart::Torso));
        assert_eq!(shot(0.3, 0.85), Some(BodyPart::Arms));
        assert_eq!(shot(-0.1, 0.4), Some(BodyPart::Legs));
        // Entre les jambes, à côté de la tête, au-dessus : rien.
        assert_eq!(shot(0.0, 0.3), None);
        assert_eq!(shot(0.25, 1.65), None);
        assert_eq!(shot(0.0, 1.9), None);
    }

    #[test]
    fn walking_character_is_hit_on_its_moving_leg() {
        let mut world = World::new();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        world.insert_resource(AnimAssets::new(root));
        let entity = world
            .spawn((Transform3d::IDENTITY, Model3d::new("models/personnage.glb")))
            .id();
        let zones = |time: f32| {
            body_zones(
                &world,
                entity,
                &BodyAt {
                    position: Vec3::ZERO,
                    yaw: 0.0,
                    clip: Some(("marche", time)),
                    back: 0.0,
                },
            )
        };
        let still = zones(0.0);
        assert_eq!(still.len(), 10, "{still:?}");
        let head = still.iter().find(|z| z.part == BodyPart::Head).unwrap();
        assert!((1.55..1.7).contains(&head.a.y), "{head:?}");
        // Le pied avance et recule pendant la marche.
        let foot = |time: f32| zones(time)[5].b.z;
        let (min, max) = (0..20)
            .map(|i| foot(i as f32 * 0.05))
            .fold((f32::MAX, f32::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
        assert!(max - min > 0.3, "pied immobile : {min} à {max}");
    }
}
