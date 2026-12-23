//! Détails animés d'une voiture, d'après la fin du nom de leur objet : volant, aiguilles,
//! écrans et feux (`interior.steering_wheel`, `headlight_l.low`…).
//!
//! Un objet qui tourne a son origine sur son axe, et son axe est son Z local dans Blender
//! (Y dans le `.glb`), tourné vers le conducteur. Les aiguilles sont dessinées à zéro.

use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3};
use serde_json::Value;

use se_core::glb_objects::matrix;

use super::parts::{Named, Role, named, sides};

/// Course d'une aiguille de vitesse ou de régime, de zéro au maximum.
pub const DIAL_SWEEP: f32 = 240.0 * std::f32::consts::PI / 180.0;
/// Course d'une aiguille d'essence ou de température.
pub const SMALL_SWEEP: f32 = std::f32::consts::FRAC_PI_2;
/// Tours de volant pour un tour de roue.
pub const STEERING_RATIO: f32 = 14.0;

/// Ce que mesure une aiguille.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Gauge {
    /// Vitesse ; graduation maximale (km/h).
    Speed(u16),
    /// Régime du moteur ; graduation maximale (tr/min).
    Rpm(u16),
    /// Essence, de vide à plein.
    Fuel,
    /// Température du moteur.
    Temp,
}

/// Côté d'un clignotant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(missing_docs)]
pub enum Side {
    Left,
    Right,
}

/// Surface lumineuse d'un feu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lamp {
    /// Feu de croisement.
    Low,
    /// Plein phare.
    High,
    /// Feu de jour.
    Day,
    /// Clignotant.
    Indicator(Side),
    /// Feu de position arrière.
    Tail,
    /// Feu de frein.
    Brake,
    /// Feu de recul.
    Reverse,
}

/// Détail animé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Detail {
    /// Volant.
    SteeringWheel,
    /// Aiguille.
    Needle(Gauge),
    /// Écran ou cadran éclairé.
    Dial,
    /// Feu.
    Lamp(Lamp),
}

impl Detail {
    /// Il tourne sur un axe.
    #[must_use]
    pub fn turns(self) -> bool {
        matches!(self, Self::SteeringWheel | Self::Needle(_))
    }
}

/// Fin d'un nom, sans accent ni majuscule, sans le numéro que Blender ajoute aux doubles.
fn ending(name: &str) -> Option<String> {
    let end = name.split('.').nth(1)?;
    let plain = end.chars().flat_map(char::to_lowercase).map(|c| match c {
        'é' | 'è' | 'ê' => 'e',
        ' ' | '-' => '_',
        c => c,
    });
    Some(plain.collect())
}

/// `text` est ce mot, seul ou suivi de précisions (`low_2`).
fn is(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        text.strip_prefix(word)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
    })
}

/// Aiguille ou rien. Une graduation absente vaut celle d'une voiture ordinaire.
fn needle(text: &str) -> Option<Gauge> {
    let rest = ["needle_", "aiguille_"]
        .iter()
        .find_map(|w| text.strip_prefix(w))?;
    let most = |usual: u16| {
        rest.split('_')
            .find_map(|w| w.parse::<u16>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(usual)
    };
    if is(rest, &["speed", "vitesse"]) {
        Some(Gauge::Speed(most(240)))
    } else if is(rest, &["rpm", "regime"]) {
        Some(Gauge::Rpm(most(8000)))
    } else if is(rest, &["fuel", "essence"]) {
        Some(Gauge::Fuel)
    } else if is(rest, &["temp", "temperature"]) {
        Some(Gauge::Temp)
    } else {
        None
    }
}

/// Détail animé désigné par le nom d'un objet ; `None` : il suit sa pièce.
#[must_use]
pub fn detail(name: &str) -> Option<Detail> {
    let Named::One(role) = named(name)? else {
        return None;
    };
    let text = ending(name)?;
    if role == Role::Interior {
        return if is(&text, &["steering_wheel", "volant"]) {
            Some(Detail::SteeringWheel)
        } else if is(&text, &["dial", "cadran", "ecran"]) {
            Some(Detail::Dial)
        } else {
            needle(&text).map(Detail::Needle)
        };
    }
    if role.wheel().is_some() || role.is_glass() {
        return None;
    }
    let ahead = matches!(
        role,
        Role::HeadlightL | Role::HeadlightR | Role::BumperFront
    );
    let behind = matches!(
        role,
        Role::TaillightL
            | Role::TaillightR
            | Role::BumperRear
            | Role::Trunk
            | Role::Spoiler
            | Role::Body
    );
    let lamp = if ahead && is(&text, &["low", "croisement", "codes"]) {
        Lamp::Low
    } else if ahead && is(&text, &["high", "route", "pleins_phares"]) {
        Lamp::High
    } else if ahead && is(&text, &["drl", "jour"]) {
        Lamp::Day
    } else if behind && is(&text, &["tail", "position"]) {
        Lamp::Tail
    } else if behind && is(&text, &["brake", "frein", "stop"]) {
        Lamp::Brake
    } else if behind && is(&text, &["reverse", "recul"]) {
        Lamp::Reverse
    } else if is(&text, &["indicator", "clignotant"]) {
        let (_, _, _, right) = sides(role.name());
        let (_, _, _, own) = sides(&text);
        Lamp::Indicator(if right || own {
            Side::Right
        } else {
            Side::Left
        })
    } else {
        return None;
    };
    Some(Detail::Lamp(lamp))
}

/// Axe d'un détail qui tourne, dans le repère du modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axle {
    /// Point de l'axe.
    pub pivot: Vec3,
    /// Direction, vers le conducteur.
    pub axis: Vec3,
}

impl Axle {
    /// Rotation de `angle` (rad) dans le sens des aiguilles d'une montre pour le conducteur.
    #[must_use]
    pub fn clockwise(&self, angle: f32) -> Mat4 {
        Mat4::from_translation(self.pivot)
            * Mat4::from_quat(Quat::from_axis_angle(self.axis, -angle))
            * Mat4::from_translation(-self.pivot)
    }

    /// Axe d'un objet dont le fichier ne dit rien : le milieu de sa boîte, vers le conducteur.
    #[must_use]
    pub fn of_box(low: Vec3, high: Vec3) -> Self {
        let size = high - low;
        // Un disque penché : sa hauteur et sa profondeur donnent sa pente.
        let tilt = size.z.max(0.0).atan2(size.y.max(1e-3)).min(1.2);
        Self {
            pivot: (low + high) * 0.5,
            axis: Quat::from_rotation_x(-tilt) * Vec3::Z,
        }
    }
}

/// Axes des détails d'un `.glb` qui tournent. Vide si le fichier est illisible, ou si ses
/// objets n'ont plus d'origine propre (transformations appliquées dans Blender).
#[must_use]
pub fn axles(bytes: &[u8]) -> BTreeMap<Detail, Axle> {
    read(bytes).unwrap_or_default()
}

fn read(bytes: &[u8]) -> Option<BTreeMap<Detail, Axle>> {
    let size = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?) as usize;
    let doc: Value = serde_json::from_slice(bytes.get(20..20usize.checked_add(size)?)?).ok()?;
    let nodes = doc["nodes"].as_array()?;
    let children = |v: &Value| -> Vec<usize> {
        let list = v.as_array().into_iter().flatten();
        list.filter_map(|i| usize::try_from(i.as_u64()?).ok())
            .collect()
    };
    let scene = usize::try_from(doc["scene"].as_u64().unwrap_or(0)).ok()?;
    let mut stack: Vec<(usize, Mat4)> = children(&doc["scenes"][scene]["nodes"])
        .into_iter()
        .map(|i| (i, Mat4::IDENTITY))
        .collect();
    let mut found = BTreeMap::new();
    // Un fichier abîmé peut faire tourner ses nœuds en rond.
    let mut left = nodes.len();
    while let Some((i, parent)) = stack.pop() {
        let (Some(node), true) = (nodes.get(i), left > 0) else {
            continue;
        };
        left -= 1;
        let world = parent * matrix(node);
        stack.extend(children(&node["children"]).into_iter().map(|c| (c, world)));
        let Some(detail) = node["name"].as_str().and_then(detail) else {
            continue;
        };
        let pivot = world.w_axis.truncate();
        if !detail.turns() || pivot.length_squared() < 1e-6 {
            continue;
        }
        let mut axis = world.y_axis.truncate().normalize_or(Vec3::Z);
        // Objet jamais tourné dans Blender : son Z est la verticale, pas l'axe d'un volant.
        if axis.y > 0.95 {
            axis = Quat::from_rotation_x(-0.4) * Vec3::Z;
        }
        found.entry(detail).or_insert(Axle { pivot, axis });
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_in_both_languages() {
        for (name, wanted) in [
            ("interior.steering_wheel", Detail::SteeringWheel),
            ("habitacle.volant", Detail::SteeringWheel),
            (
                "interior.needle_speed_280",
                Detail::Needle(Gauge::Speed(280)),
            ),
            (
                "interieur.aiguille_régime_7000.001",
                Detail::Needle(Gauge::Rpm(7000)),
            ),
            ("interior.needle_rpm", Detail::Needle(Gauge::Rpm(8000))),
            ("interior.needle_fuel", Detail::Needle(Gauge::Fuel)),
            ("interior.dial", Detail::Dial),
            ("headlight_l.low", Detail::Lamp(Lamp::Low)),
            ("phare_d.route", Detail::Lamp(Lamp::High)),
            ("headlight_r.drl", Detail::Lamp(Lamp::Day)),
            (
                "headlight_l.indicator",
                Detail::Lamp(Lamp::Indicator(Side::Left)),
            ),
            (
                "feu_arriere_d.clignotant",
                Detail::Lamp(Lamp::Indicator(Side::Right)),
            ),
            (
                "mirror_r.indicator",
                Detail::Lamp(Lamp::Indicator(Side::Right)),
            ),
            ("taillight_r.tail", Detail::Lamp(Lamp::Tail)),
            ("trunk.brake", Detail::Lamp(Lamp::Brake)),
            ("taillight_l.reverse", Detail::Lamp(Lamp::Reverse)),
        ] {
            assert_eq!(detail(name), Some(wanted), "{name}");
        }
        for name in [
            "interior",
            "interior.seat",
            "hub_fl.brake",
            "wheel_fl.brake",
            "door_fl.panel",
            "headlight_l.lens",
            "body.lower",
            "steering_wheel",
        ] {
            assert_eq!(detail(name), None, "{name}");
        }
    }

    #[test]
    fn the_axle_comes_from_the_node() {
        // Quart de tour autour de X : l'axe Y du nœud regarde vers +Z, le conducteur.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let json = format!(
            r#"{{"scenes":[{{"nodes":[0]}}],"nodes":[{{"children":[1],"translation":[0,1,0]}},{{"name":"interior.needle_speed_200","translation":[0.4,0,-0.5],"rotation":[{half},0,0,{half}]}}]}}"#
        );
        let mut glb = vec![0u8; 20];
        glb[12..16].copy_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend(json.bytes());
        let axles = axles(&glb);
        let axle = axles[&Detail::Needle(Gauge::Speed(200))];
        assert!(axle.pivot.distance(Vec3::new(0.4, 1.0, -0.5)) < 1e-5);
        assert!(axle.axis.distance(Vec3::Z) < 1e-5);
        // Vue du conducteur (qui regarde vers −Z), midi passe à droite.
        let tip = axle
            .clockwise(std::f32::consts::FRAC_PI_2)
            .transform_point3(axle.pivot + Vec3::Y);
        assert!(tip.distance(axle.pivot + Vec3::X) < 1e-5);
        assert!(super::axles(b"glTF").is_empty());
        assert!(super::axles(&[0xff; 64]).is_empty());
    }
}
