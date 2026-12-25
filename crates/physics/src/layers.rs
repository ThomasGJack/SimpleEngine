//! Groupes de collision du monde physique unique (phase 114).
//!
//! Chaque collider appartient à une [`CollisionLayer`] et liste celles qu'il touche
//! ([`CollisionMask`], toutes par défaut). Deux colliders se touchent si chacun accepte la
//! couche de l'autre. Les rayons et balayages ([`crate::QueryFilter3d`]) utilisent les mêmes
//! couches.

use rapier3d::prelude as rp;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Couche d'un collider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollisionLayer {
    /// Objet du décor ou caisse (défaut).
    #[default]
    Object,
    /// Terrain, relief, grottes.
    Terrain,
    /// Bâtiments et constructions des joueurs.
    Building,
    /// Personnages (joueurs, PNJ).
    Character,
    /// Véhicules et montures.
    Vehicle,
    /// Membres d'un corps physique (ragdoll).
    Ragdoll,
    /// Projectiles simulés.
    Projectile,
    /// Débris (petits morceaux).
    Debris,
}

impl CollisionLayer {
    /// Toutes les couches, dans l'ordre de leur bit.
    pub const ALL: [Self; 8] = [
        Self::Object,
        Self::Terrain,
        Self::Building,
        Self::Character,
        Self::Vehicle,
        Self::Ragdoll,
        Self::Projectile,
        Self::Debris,
    ];

    /// Nom utilisé dans les scènes, Luau et le MCP.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Terrain => "terrain",
            Self::Building => "building",
            Self::Character => "character",
            Self::Vehicle => "vehicle",
            Self::Ragdoll => "ragdoll",
            Self::Projectile => "projectile",
            Self::Debris => "debris",
        }
    }

    /// Couche de ce nom.
    ///
    /// # Errors
    /// Nom inconnu : le message liste les couches existantes.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|l| l.name() == name)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|l| l.name()).collect();
                format!(
                    "couche de collision « {name} » inconnue ; couches : {}",
                    names.join(", ")
                )
            })
    }

    fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// Ensemble de couches. JSON : `"all"`, ou une liste (`["terrain", "building"]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CollisionMask(u32);

impl Default for CollisionMask {
    fn default() -> Self {
        Self::ALL
    }
}

impl CollisionMask {
    /// Toutes les couches.
    pub const ALL: Self = Self((1 << CollisionLayer::ALL.len()) - 1);
    /// Aucune.
    pub const NONE: Self = Self(0);

    /// Les couches données.
    #[must_use]
    #[inline]
    pub fn of(layers: &[CollisionLayer]) -> Self {
        Self(layers.iter().fold(0, |m, l| m | l.bit()))
    }

    /// Le même ensemble sans `layer`.
    #[must_use]
    pub fn without(self, layer: CollisionLayer) -> Self {
        Self(self.0 & !layer.bit())
    }

    /// `true` si `layer` en fait partie.
    #[must_use]
    pub fn contains(self, layer: CollisionLayer) -> bool {
        self.0 & layer.bit() != 0
    }

    /// `true` si toutes les couches y sont (valeur par défaut, absente des fichiers).
    #[must_use]
    pub fn is_all(&self) -> bool {
        *self == Self::ALL
    }

    /// Couches de l'ensemble.
    pub fn layers(self) -> impl Iterator<Item = CollisionLayer> {
        CollisionLayer::ALL
            .into_iter()
            .filter(move |l| self.contains(*l))
    }

    /// Groupes `rapier3d` d'un collider de la couche `member` qui touche ces couches.
    #[must_use]
    pub fn groups(self, member: CollisionLayer) -> rp::InteractionGroups {
        rp::InteractionGroups::new(
            rp::Group::from_bits_truncate(member.bit()),
            rp::Group::from_bits_truncate(self.0),
            rp::InteractionTestMode::And,
        )
    }
}

/// Couche d'un collider `rapier3d` du monde commun.
pub(crate) fn layer_of(collider: &rp::Collider) -> CollisionLayer {
    let bits = collider.collision_groups().memberships.bits();
    CollisionLayer::ALL
        .into_iter()
        .find(|l| bits & l.bit() != 0)
        .unwrap_or_default()
}

impl Serialize for CollisionMask {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.is_all() {
            s.serialize_str("all")
        } else {
            s.collect_seq(self.layers())
        }
    }
}

impl<'de> Deserialize<'de> for CollisionMask {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Word(String),
            List(Vec<String>),
        }
        match Raw::deserialize(d)? {
            Raw::Word(w) if w == "all" => Ok(Self::ALL),
            Raw::Word(w) => CollisionLayer::parse(&w)
                .map(|l| Self::of(&[l]))
                .map_err(D::Error::custom),
            Raw::List(list) => {
                let layers: Result<Vec<_>, _> =
                    list.iter().map(|n| CollisionLayer::parse(n)).collect();
                layers.map(|l| Self::of(&l)).map_err(D::Error::custom)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_forms_and_readable_error() {
        let m: CollisionMask = serde_json::from_str(r#"["terrain", "vehicle"]"#).unwrap();
        assert!(m.contains(CollisionLayer::Terrain) && !m.contains(CollisionLayer::Object));
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"["terrain","vehicle"]"#
        );
        assert_eq!(
            serde_json::from_str::<CollisionMask>("\"all\"").unwrap(),
            CollisionMask::ALL
        );
        let e = serde_json::from_str::<CollisionMask>(r#"["mur"]"#)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("« mur » inconnue") && e.contains("building"),
            "{e}"
        );
    }
}
