//! Le décor au départ de la partie : ce qu'un joueur voit, où c'est, et ce qui semble solide.

use std::collections::BTreeMap;

use glam::Vec3;
use se_core::SessionEntity;
use serde_json::Value;

/// Un objet du jeu.
#[derive(Debug, Clone)]
pub struct Thing {
    /// Numéro.
    pub id: u64,
    /// Nom.
    pub name: String,
    /// Position au départ.
    pub place: Vec3,
    /// Demi-taille de l'image ou du modèle, si elle est connue.
    pub half: Option<Vec3>,
    /// Demi-taille de sa forme solide, si c'est une boîte.
    pub core: Option<Vec3>,
    /// Image ou modèle.
    pub look: String,
    /// Forme solide, telle qu'écrite dans la scène.
    pub solid: Option<Value>,
    /// Ne bloque pas : simple détecteur.
    pub sensor: bool,
    /// Bouge tout seul ou se pousse.
    pub loose: bool,
    /// Script.
    pub script: Option<String>,
    /// Nombre et vrai/faux de son composant `Data`.
    pub data: bool,
}

/// Le décor.
#[derive(Debug, Clone, Default)]
pub struct Scenery {
    /// Objets visibles ou animés par un script.
    pub things: Vec<Thing>,
    /// Coins du monde visible.
    pub low: Vec3,
    /// Voir [`Self::low`].
    pub high: Vec3,
    /// Jeu en 2D.
    pub flat: bool,
    /// Étendues d'eau : leur milieu et leur demi-taille (X, Z). On y nage, ce n'est pas le vide.
    pub waters: Vec<(Vec3, Vec3)>,
}

pub(crate) fn vector(value: Option<&Value>) -> Option<Vec3> {
    let list = value?.as_array()?;
    let at = |i: usize| list.get(i).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    Some(Vec3::new(at(0), at(1), at(2)))
}

fn text(value: Option<&Value>, field: &str) -> Option<String> {
    Some(value?.get(field)?.as_str()?.to_owned())
}

impl Thing {
    fn read(entity: &SessionEntity) -> Option<Self> {
        let part = |name: &str| entity.components.get(name);
        let flat = part("Transform");
        let deep = part("Transform3d");
        let place = vector(flat.or(deep)?.get("translation")).unwrap_or_default();
        let scale = vector(flat.or(deep)?.get("scale")).unwrap_or(Vec3::ONE);
        let sprite = part("Sprite");
        let model = part("Model3d");
        let look = text(sprite, "image")
            .or_else(|| text(model, "model"))
            .unwrap_or_default();
        let half = if let Some(sprite) = sprite {
            vector(sprite.get("size")).map(|s| (s * scale * 0.5).abs())
        } else if look == "@cube" {
            Some((scale * 0.5).abs())
        } else {
            None
        };
        let collider = part("Collider").or(part("Collider3d"));
        let body = part("RigidBody").or(part("RigidBody3d"));
        let kind = text(body, "kind");
        Some(Self {
            id: entity.id,
            name: part("Name")
                .and_then(Value::as_str)
                .map_or_else(|| format!("objet {}", entity.id), str::to_owned),
            place,
            half,
            core: vector(collider.and_then(|c| c.pointer("/shape/box/half_extents")))
                .map(|h| (h * scale).abs()),
            look,
            solid: collider.cloned(),
            sensor: collider
                .and_then(|c| c.get("sensor"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            loose: kind.is_some_and(|k| k != "fixed") || part("CharacterController").is_some(),
            script: text(part("Script"), "path"),
            data: part("Data").is_some(),
        })
    }

    /// Nom sans son numéro : « plateforme 3 » et « plateforme 4 » vont ensemble.
    #[must_use]
    pub fn family(&self) -> String {
        let stem = self
            .name
            .trim_end_matches(|c: char| c.is_ascii_digit() || " _-()#".contains(c));
        format!(
            "{stem}|{}|{}",
            self.look,
            self.script.as_deref().unwrap_or("")
        )
    }

    /// Dernier nombre du nom (« porte 5 » : 5).
    #[must_use]
    pub fn rank(&self) -> Option<i64> {
        let stem = self.name.trim_end_matches(|c: char| c.is_ascii_digit());
        self.name[stem.len()..].parse().ok()
    }

    /// Un point est-il dans une boîte de demi-taille `half` posée là, avec cette marge ?
    #[must_use]
    pub fn holds(&self, half: Vec3, point: Vec3, margin: f32, flat: bool) -> bool {
        let gap = (point - self.place).abs() - half + Vec3::splat(margin);
        gap.x < 0.0 && gap.y < 0.0 && (flat || gap.z < 0.0)
    }

    /// Un joueur a une raison d'y aller : quelque chose peut s'y passer.
    #[must_use]
    pub fn invites(&self) -> bool {
        (self.script.is_some() || self.data || self.sensor) && !self.look.is_empty()
    }
}

impl Scenery {
    /// Décor de ces entités.
    #[must_use]
    pub fn read(entities: &[SessionEntity]) -> Self {
        let things: Vec<Thing> = entities.iter().filter_map(Thing::read).collect();
        let flat = entities
            .iter()
            .filter(|e| e.components.contains_key("Transform"))
            .count()
            * 2
            > things.len();
        let mut low = Vec3::splat(f32::MAX);
        let mut high = Vec3::splat(f32::MIN);
        for thing in things.iter().filter(|t| !t.look.is_empty()) {
            let half = thing.half.unwrap_or(Vec3::ONE);
            low = low.min(thing.place - half);
            high = high.max(thing.place + half);
        }
        if low.x > high.x {
            (low, high) = (Vec3::splat(-50.0), Vec3::splat(50.0));
        }
        let waters = entities
            .iter()
            .filter_map(|e| {
                let size = e.components.get("Water")?.get("size")?.as_array()?;
                let side = |i: usize| size.get(i).and_then(Value::as_f64).unwrap_or(0.0) as f32;
                let place = vector(e.components.get("Transform3d")?.get("translation"));
                Some((
                    place.unwrap_or_default(),
                    Vec3::new(side(0), 0.0, side(1)) * 0.5,
                ))
            })
            .collect();
        Self {
            things,
            low,
            high,
            flat,
            waters,
        }
    }

    /// Ce point est-il au-dessus ou dans une étendue d'eau ?
    #[must_use]
    pub fn over_water(&self, point: Vec3) -> bool {
        self.waters.iter().any(|(middle, half)| {
            let gap = (point - *middle).abs() - *half;
            gap.x < 0.0 && gap.z < 0.0
        })
    }

    /// Objet par son numéro.
    #[must_use]
    pub fn thing(&self, id: u64) -> Option<&Thing> {
        self.things.iter().find(|t| t.id == id)
    }

    /// Objets qui semblent solides comme leurs semblables, mais ne le sont pas : le numéro, et
    /// un semblable solide de même taille à copier.
    #[must_use]
    pub fn hollow(&self) -> Vec<(u64, u64)> {
        let mut families: BTreeMap<String, Vec<&Thing>> = BTreeMap::new();
        for thing in self.things.iter().filter(|t| !t.look.is_empty()) {
            families.entry(thing.family()).or_default().push(thing);
        }
        let mut out = Vec::new();
        for family in families.values() {
            let solid: Vec<&&Thing> = family
                .iter()
                .filter(|t| t.solid.is_some() && !t.sensor)
                .collect();
            for thing in family {
                let missing = thing.solid.is_none() || thing.sensor;
                if missing
                    && solid.len() * 2 > family.len()
                    && let Some(model) = solid.iter().min_by(|a, b| {
                        let gap = |t: &Thing| {
                            (t.half.unwrap_or_default() - thing.half.unwrap_or_default()).length()
                        };
                        gap(a).total_cmp(&gap(b))
                    })
                {
                    out.push((thing.id, model.id));
                }
            }
        }
        out
    }

    /// Cet endroit fait-il partie du monde ? Sous le décor ou loin des bords, il n'y a rien à
    /// visiter.
    #[must_use]
    pub fn contains(&self, at: Vec3) -> bool {
        let edge = (self.size() * 0.1).max(5.0);
        let gap = (self.low - at).max(at - self.high);
        at.y > self.low.y - 5.0 && gap.x < edge && (self.flat || gap.z < edge)
    }

    /// Grandeur du monde visible (m), pour juger ce qui est loin.
    #[must_use]
    pub fn size(&self) -> f32 {
        let span = self.high - self.low;
        if self.flat {
            span.x.max(span.y)
        } else {
            span.x.max(span.z)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(id: u64, components: Value) -> SessionEntity {
        SessionEntity {
            id,
            order: Some(id),
            components: serde_json::from_value(components).unwrap(),
        }
    }

    fn platform(id: u64, x: f32, solid: bool) -> SessionEntity {
        let mut parts = serde_json::json!({
            "Name": format!("plateforme {id}"),
            "Transform": { "translation": [x, 0.0] },
            "Sprite": { "image": "images/plateforme.png", "size": [4.0, 1.0] },
        });
        if solid {
            parts["Collider"] =
                serde_json::json!({ "shape": { "box": { "half_extents": [2.0, 0.5] } } });
        }
        entity(id, parts)
    }

    #[test]
    fn the_sea_is_not_the_void() {
        let scenery = Scenery::read(&[
            entity(
                1,
                serde_json::json!({
                    "Name": "ile",
                    "Transform3d": { "translation": [0.0, 0.0, 0.0], "scale": [20.0, 1.0, 20.0] },
                    "Model3d": { "model": "@cube" },
                }),
            ),
            entity(
                2,
                serde_json::json!({
                    "Name": "mer",
                    "Transform3d": { "translation": [0.0, -0.6, 0.0] },
                    "Water": { "size": [400.0, 100.0] },
                }),
            ),
        ]);
        // La mer ne change pas la taille du monde à explorer.
        assert!(scenery.high.x < 11.0);
        assert!(scenery.over_water(Vec3::new(150.0, -0.6, 0.0)));
        assert!(!scenery.over_water(Vec3::new(150.0, -0.6, 60.0)));
        assert!(!scenery.over_water(Vec3::new(210.0, -0.6, 0.0)));
    }

    #[test]
    fn the_only_platform_without_a_shape_is_found() {
        let scenery = Scenery::read(&[
            platform(1, 0.0, true),
            platform(2, 6.0, true),
            platform(3, 12.0, false),
        ]);
        assert!(scenery.flat);
        assert_eq!(scenery.hollow(), [(3, 1)]);
        assert!(scenery.things[2].holds(
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(12.5, 0.1, 0.0),
            0.1,
            true
        ));
        assert!(!scenery.things[2].holds(
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(15.0, 0.1, 0.0),
            0.1,
            true
        ));
        // Un décor sans aucune forme solide est un choix, pas un oubli.
        let clouds = Scenery::read(&[platform(1, 0.0, false), platform(2, 6.0, false)]);
        assert!(clouds.hollow().is_empty());
    }
}
