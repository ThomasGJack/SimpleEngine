//! Électricité à l'écran (phase 155) : lampes selon leur tension, câbles posés et éclairs.
//!
//! Tout est lu dans `Power`, `Cable` et `Bolt`, reçus du serveur : rien n'est écrit dans l'ECS.

use glam::{DVec3, Mat4, Quat, Vec3};
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With};
use se_ecs::world::World;
use se_ecs::{Bolt, BulbKind, Cable, Device, Electric, EntityId, Model3d, Power, Transform3d};
use se_net::NetId;
use se_render::{
    HEAT_POINTS, HeatLook, InstanceList, MaterialOverride, ModelId, ModelInstance, PointLight,
};

/// Morceaux dessinés pour un câble qui pend.
const SAG: usize = 12;
/// Morceaux de câble dessinés au plus, du plus proche au plus loin.
const MOST: usize = 4000;
/// Température (°C) à partir de laquelle un métal rougit.
const GLOWS: f32 = 430.0;
/// Température (K) d'un filament à sa tension prévue.
const FILAMENT: f32 = 2700.0;

/// Part (rouge, vert, bleu) de sa lumière qu'une lampe donne ; `None` si ce n'en est pas une, ou
/// si rien ne l'a encore calculée.
pub(crate) fn lamp_light(electric: Option<&Electric>, power: Option<&Power>) -> Option<Vec3> {
    let Device::Lamp { kind, .. } = electric?.device else {
        return None;
    };
    let level = power?.level.clamp(0.0, 4.0);
    if level <= 0.0 {
        return Some(Vec3::ZERO);
    }
    if kind == BulbKind::Led {
        return Some(Vec3::splat(level));
    }
    // La lumière suit la tension puissance 3,4 et la température, puissance 0,42 : un filament
    // sous-alimenté rougit.
    let hue = |kelvin: f32| {
        let c = Vec3::from(se_render::heat_glow(kelvin));
        c / c.dot(Vec3::new(0.2126, 0.7152, 0.0722)).max(1e-12)
    };
    Some(hue(FILAMENT * level.powf(0.42 / 3.4)) / hue(FILAMENT).max(Vec3::splat(1e-6)) * level)
}

/// Lampes de la scène et part de lumière de chacune.
pub(crate) fn lamps(world: &mut World) -> Vec<(Entity, Vec3)> {
    let mut query = world.query_filtered::<(Entity, &Electric, Option<&Power>), With<Model3d>>();
    query
        .iter(world)
        .filter_map(|(e, electric, power)| Some((e, lamp_light(Some(electric), power)?)))
        .collect()
}

/// La scène a-t-elle des câbles ou un éclair à dessiner ?
pub(crate) fn any(world: &mut World) -> bool {
    let mut query = world.query_filtered::<(), Or<(With<Cable>, With<Bolt>)>>();
    query.iter(world).next().is_some()
}

/// Boîte fine de `a` à `b`.
fn stick(a: Vec3, b: Vec3, width: f32) -> Mat4 {
    let along = b - a;
    let turn = Quat::from_rotation_arc(Vec3::X, along.normalize_or(Vec3::X));
    // Un léger recouvrement ferme les angles.
    let size = Vec3::new(along.length() + width * 0.5, width, width);
    Mat4::from_scale_rotation_translation(size, turn, (a + b) / 2.0)
}

/// Point du monde `p`, mesuré depuis `origin`.
fn near(p: [f32; 3], origin: DVec3) -> Vec3 {
    (Vec3::from_array(p).as_dvec3() - origin).as_vec3()
}

/// Points par où passe un câble, mesurés depuis `origin`. Plus long que son chemin direct, il pend.
fn course(cable: &Cable, from: Vec3, to: Vec3, origin: DVec3) -> Vec<Vec3> {
    let mut points = vec![from];
    points.extend(cable.path.iter().map(|p| near(*p, origin)));
    points.push(to);
    let span = from.distance(to);
    let slack = cable.length.unwrap_or(0.0) - span;
    if points.len() > 2 || slack <= 0.01 * span || span <= 0.0 {
        return points;
    }
    // Parabole de même longueur : flèche = √(3/8 · portée · mou), un mètre au plus de mou visible
    // par mètre de portée.
    let depth = (0.375 * span * slack.min(span)).sqrt();
    (0..=SAG)
        .map(|i| {
            let s = i as f32 / SAG as f32;
            from.lerp(to, s) - Vec3::Y * (4.0 * depth * s * (1.0 - s))
        })
        .collect()
}

/// Ajoute un point à `at` mètres du départ. Rend aussi le nombre de morceaux qui le précèdent.
fn split(points: &[Vec3], at: f32) -> (Vec<Vec3>, usize) {
    let mut points = points.to_vec();
    let mut left = at;
    for i in 1..points.len() {
        let step = points[i - 1].distance(points[i]);
        if step > left {
            points.insert(i, points[i - 1].lerp(points[i], left / step));
            return (points, i);
        }
        left -= step;
    }
    let pieces = points.len() - 1;
    (points, pieces)
}

fn wire_look(cable: &Cable, power: Option<&Power>) -> MaterialOverride {
    let celsius = power.map_or(20.0, |p| p.celsius);
    let (color, metallic, roughness) = if cable.insulated {
        ([0.02, 0.02, 0.025, 1.0], 0.0, 0.45)
    } else if cable.material.contains("copper") || cable.material == "cuivre" {
        ([0.95, 0.64, 0.54, 1.0], 1.0, 0.35)
    } else {
        ([0.75, 0.75, 0.76, 1.0], 1.0, 0.4)
    };
    MaterialOverride {
        base_color: color,
        metallic,
        roughness,
        heat: (celsius >= GLOWS).then_some(HeatLook {
            axis: 0,
            kelvin: [celsius + 273.15; HEAT_POINTS],
            char: 0.0,
        }),
        ..MaterialOverride::default()
    }
}

/// Câble à dessiner : distance à l'œil, entité, points de passage, réglages, mesures.
type Seen<'a> = (f32, Entity, Vec<Vec3>, &'a Cable, Option<Power>);

/// Câbles et éclairs de la scène, faits du modèle `cube`. `eye` et le résultat sont mesurés depuis
/// `origin`.
pub(crate) fn wires_and_bolts(
    world: &mut World,
    eye: Vec3,
    origin: DVec3,
    cube: ModelId,
) -> (InstanceList, Vec<PointLight>) {
    let mut instances = InstanceList::default();
    let mut lights = Vec::new();
    let mut query = world.query::<(Entity, &Cable, Option<&Power>)>();
    let cables: Vec<(Entity, Cable, Option<Power>)> = query
        .iter(world)
        .map(|(e, c, p)| (e, c.clone(), p.copied()))
        .collect();
    if !cables.is_empty() {
        let ends: std::collections::HashSet<u64> = cables
            .iter()
            .flat_map(|(_, c, _)| [c.from.id, c.to.id])
            .collect();
        // En ligne, un câble cite ses bouts par leur identifiant réseau.
        let mut query = world.query::<(Option<&EntityId>, Option<&NetId>, &Transform3d)>();
        let mut places = std::collections::HashMap::<u64, Vec3>::new();
        for (id, net, t) in query.iter(world) {
            let place = || t.seen_from(origin).translation;
            match (net, id) {
                (Some(net), _) if ends.contains(&u64::from(net.0)) => {
                    places.insert(u64::from(net.0), place());
                }
                // Un objet propre au client peut porter le même numéro : le réseau passe avant.
                (None, Some(id)) if ends.contains(&id.0) => {
                    places.entry(id.0).or_insert_with(place);
                }
                _ => {}
            }
        }
        let mut seen: Vec<Seen<'_>> = cables
            .iter()
            .filter_map(|(e, cable, power)| {
                let ends = (places.get(&cable.from.id)?, places.get(&cable.to.id)?);
                let points = course(cable, *ends.0, *ends.1, origin);
                let distance = points
                    .windows(2)
                    .map(|p| {
                        let along = p[1] - p[0];
                        let t = (eye - p[0]).dot(along) / along.length_squared().max(1e-9);
                        eye.distance(p[0] + along * t.clamp(0.0, 1.0))
                    })
                    .fold(f32::MAX, f32::min);
                Some((distance, *e, points, cable, *power))
            })
            .collect();
        seen.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (_, _, points, cable, power) in seen {
            if instances.len() >= MOST {
                break;
            }
            // Diamètre du fil et de sa gaine (0,8 mm), deux fils côte à côte.
            let copper = (cable.section.max(0.01) * 4.0 / std::f32::consts::PI).sqrt() * 1e-3;
            let sheath = if cable.insulated { 1.6e-3 } else { 0.0 };
            let width = (copper + sheath) * f32::from(cable.wires.max(1)).sqrt();
            let look = wire_look(cable, power.as_ref());
            // Des brins ont cassé : seul cet endroit rougit, et c'est là qu'il se coupe.
            let worn = (cable.broken > 0).then(|| split(&points, Cable::WORN));
            let cold = MaterialOverride { heat: None, ..look };
            let (points, hot) = worn.unwrap_or((points, usize::MAX));
            let cut = if hot == usize::MAX {
                points.len() / 2
            } else {
                hot
            };
            for (i, p) in points.windows(2).enumerate() {
                // Coupé : il manque un bout au milieu.
                let end = if cable.cut && i + 1 == cut.max(1) {
                    p[0].lerp(p[1], 0.9)
                } else {
                    p[1]
                };
                instances.push(ModelInstance {
                    material: Some(if i < hot { look } else { cold }),
                    ..ModelInstance::new(cube, stick(p[0], end, width))
                });
            }
        }
    }
    let mut query = world.query::<(Entity, &Bolt, &Transform3d)>();
    for (entity, bolt, t) in query.iter(world) {
        let Some(to) = bolt.to.map(|to| near(to, origin)) else {
            continue;
        };
        strike(
            (t.seen_from(origin).translation, to),
            eye,
            bolt,
            entity.to_bits(),
            cube,
            &mut instances,
            &mut lights,
        );
    }
    (instances, lights)
}

/// Nombre entre -1 et 1 tiré de `seed`.
fn noise(seed: u64) -> f32 {
    let mut h = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 40) as f32 / 8_388_608.0 - 1.0
}

/// Chemin brisé entre deux points : chaque milieu est écarté, de moins en moins.
fn zigzag(from: Vec3, to: Vec3, seed: u64, levels: u32) -> Vec<Vec3> {
    let mut points = vec![from, to];
    for level in 0..levels {
        let mut next = Vec::with_capacity(points.len() * 2);
        for (i, p) in points.windows(2).enumerate() {
            let place = seed ^ (u64::from(level) << 32) ^ (i as u64) << 8;
            let reach = p[0].distance(p[1]) * 0.18;
            let off = Vec3::new(
                noise(place),
                noise(place.wrapping_add(1)) * 0.3,
                noise(place.wrapping_add(2)),
            );
            next.push(p[0]);
            next.push((p[0] + p[1]) / 2.0 + off * reach);
        }
        next.push(to);
        points = next;
    }
    points
}

/// Éclair : un canal principal, des branches qui n'atteignent pas le sol et une lumière.
fn strike(
    (from, to): (Vec3, Vec3),
    eye: Vec3,
    bolt: &Bolt,
    seed: u64,
    cube: ModelId,
    instances: &mut InstanceList,
    lights: &mut Vec<PointLight>,
) {
    let whole = Bolt::default().seconds;
    // L'éclat retombe vite, puis un second arc l'avive.
    let age = (1.0 - bolt.seconds / whole).clamp(0.0, 1.0);
    let bright = (-6.0 * age).exp() + 0.6 * (-((age - 0.45) / 0.08).powi(2)).exp() + 0.05;
    let strong = (bolt.kiloamps / 30.0).clamp(0.1, 10.0).sqrt();
    let look = |part: f32| MaterialOverride {
        base_color: [0.0, 0.0, 0.0, 1.0],
        emissive: [0.75, 0.82, 1.0].map(|c| c * 120.0 * bright * part),
        ..MaterialOverride::default()
    };
    let mut draw = |points: &[Vec3], width: f32, part: f32| {
        instances.extend(points.windows(2).map(|p| {
            // Ébloui, l'œil voit le canal bien plus large qu'il n'est : de loin, il garde quatre
            // millièmes de radian au lieu de disparaître entre deux pixels.
            let seen = 0.004 * (0.5 + 0.5 * part) * eye.distance((p[0] + p[1]) / 2.0);
            ModelInstance {
                material: Some(look(part)),
                ..ModelInstance::new(cube, stick(p[0], p[1], width.max(seen)))
            }
        }));
    };
    let main = zigzag(from, to, seed, 6);
    draw(&main, 0.12 * strong, 1.0);
    let length = from.distance(to);
    for branch in 0..5_u64 {
        let place = seed.wrapping_add(1000 + branch * 17);
        let at = ((noise(place) + 1.0) * 0.4 * main.len() as f32) as usize;
        let Some(start) = main.get(at) else { continue };
        let aim = Vec3::new(
            noise(place.wrapping_add(3)),
            -0.8,
            noise(place.wrapping_add(4)),
        );
        let end = *start + aim * length * 0.18;
        draw(&zigzag(*start, end, place, 4), 0.05 * strong, 0.4);
    }
    lights.push(PointLight {
        position: to.lerp(from, 0.15) + Vec3::Y * 2.0,
        color: Vec3::new(0.75, 0.82, 1.0),
        intensity: 4000.0 * bright * strong,
        range: 200.0,
        shadows: true,
        ..PointLight::default()
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_weak_filament_turns_red_and_a_led_keeps_its_hue() {
        let lamp = |kind| Electric {
            device: Device::Lamp {
                volts: 230.0,
                watts: 60.0,
                kind,
            },
            sealed: false,
            burnt: false,
        };
        let power = |level| Power {
            level,
            ..Power::default()
        };
        let full = lamp_light(Some(&lamp(BulbKind::Filament)), Some(&power(1.0))).unwrap();
        assert!((full - Vec3::ONE).length() < 1e-3, "{full}");
        let dim = lamp_light(Some(&lamp(BulbKind::Filament)), Some(&power(0.05))).unwrap();
        assert!(dim.x > 2.0 * dim.z, "{dim}");
        let led = lamp_light(Some(&lamp(BulbKind::Led)), Some(&power(0.5))).unwrap();
        assert_eq!(led, Vec3::splat(0.5));
        assert_eq!(lamp_light(Some(&lamp(BulbKind::Led)), None), None);
    }

    #[test]
    fn a_long_cable_hangs_and_keeps_its_length() {
        let cable = Cable {
            length: Some(11.0),
            ..serde_json::from_value(serde_json::json!({ "from": { "id": 1 }, "to": { "id": 2 } }))
                .unwrap()
        };
        let points = course(&cable, Vec3::ZERO, Vec3::X * 10.0, DVec3::ZERO);
        let length: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
        assert!((length - 11.0).abs() < 0.2, "{length}");
        assert!(points[SAG / 2].y < -1.5);
    }

    /// À 100 km du centre, un câble est dessiné au même endroit devant l'œil qu'au centre.
    #[test]
    fn a_far_cable_is_drawn_in_front_of_the_eye() {
        let far = DVec3::new(100_000.0, 0.0, -100_000.0);
        let drawn = |origin: DVec3| {
            let path = (origin + DVec3::new(2.0, 1.0, 0.5)).as_vec3().to_array();
            let cable: Cable = serde_json::from_value(serde_json::json!({
                "from": { "id": 1 }, "to": { "id": 2 }, "path": [path] }))
            .unwrap();
            let end = |at: DVec3| {
                let mut t = Transform3d::IDENTITY;
                t.set_position(origin + at);
                t.seen_from(origin).translation
            };
            course(&cable, end(DVec3::ZERO), end(DVec3::X * 4.0), origin)
        };
        for (a, b) in drawn(DVec3::ZERO).iter().zip(drawn(far)) {
            assert!(a.distance(b) < 0.01, "{a} et {b}");
        }
    }

    #[test]
    fn a_bolt_always_takes_the_same_way() {
        let a = zigzag(Vec3::Y * 100.0, Vec3::ZERO, 7, 6);
        assert_eq!(a, zigzag(Vec3::Y * 100.0, Vec3::ZERO, 7, 6));
        assert_eq!((a.len(), a[0], a[64]), (65, Vec3::Y * 100.0, Vec3::ZERO));
        assert_ne!(a, zigzag(Vec3::Y * 100.0, Vec3::ZERO, 8, 6));
    }
}
