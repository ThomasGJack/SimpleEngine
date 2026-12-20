//! Carte des zones d'un cluster (fichier `.secluster`, TOML versionné).
//!
//! ```toml
//! version = 1
//! handoff_margin = 4.0     # hystérésis (m) : on ne change de zone qu'à 4 m au-delà de la frontière
//! ghost_margin = 60.0      # les entités à moins de 60 m d'une zone y sont répliquées en fantômes
//!
//! [[zones]]
//! name = "ouest"
//! min = [-450.0, -300.0]
//! max = [-150.0, 300.0]
//! addr = "127.0.0.1:5101"  # adresse UDP du serveur de la zone (port 0 : choisi au lancement)
//! spawn = [-300.0, 0.0]    # optionnel (défaut : centre)
//! scene = "scenes/ouest.sescene"  # optionnel : scène chargée par le serveur de la zone
//!
//! [instances]
//! max = 16                 # instances ouvertes au plus
//! idle_close_secs = 30.0   # une instance vide depuis 30 s se ferme seule
//! ```

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;

use glam::Vec2;
use se_net::NET_ID_STRIDE;
use serde::{Deserialize, Serialize};

use crate::ShardError;

/// Version actuelle du format `.secluster`.
pub const CLUSTER_MAP_VERSION: u32 = 1;
/// Extension des cartes de zones.
pub const CLUSTER_EXTENSION: &str = "secluster";
/// Premier numéro de plage de `NetId` des instances (les zones prennent 1, 2, 3…).
const INSTANCE_RANGE_START: u32 = 64;

/// Rectangle du monde (m), `min` inclus, `max` exclu.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Coin bas-gauche.
    pub min: Vec2,
    /// Coin haut-droit.
    pub max: Vec2,
}

impl Rect {
    /// Rectangle `[min, max[`.
    #[must_use]
    pub fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    /// `true` si `p` est dans le rectangle.
    #[must_use]
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.y >= self.min.y && p.x < self.max.x && p.y < self.max.y
    }

    /// Rectangle agrandi de `margin` de chaque côté.
    #[must_use]
    pub fn expanded(&self, margin: f32) -> Self {
        Self::new(
            self.min - Vec2::splat(margin),
            self.max + Vec2::splat(margin),
        )
    }

    /// Centre.
    #[must_use]
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// `true` si les deux rectangles se chevauchent (bords communs exclus).
    #[must_use]
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.min.x < other.max.x
            && other.min.x < self.max.x
            && self.min.y < other.max.y
            && other.min.y < self.max.y
    }

    /// Ramène `p` dans le rectangle (bords compris, à 1 cm près).
    #[must_use]
    pub fn clamp(&self, p: Vec2) -> Vec2 {
        p.clamp(self.min, self.max - Vec2::splat(0.01))
    }
}

/// Une zone : un rectangle du monde servi par un serveur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneDef {
    /// Nom (lettres, chiffres, `_`, `-`).
    pub name: String,
    /// Coin bas-gauche (m).
    pub min: Vec2,
    /// Coin haut-droit (m).
    pub max: Vec2,
    /// Adresse UDP du serveur de la zone (port 0 : choisi au lancement).
    pub addr: SocketAddr,
    /// Point d'apparition (défaut : centre).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawn: Option<Vec2>,
    /// Scène `.sescene` chargée par le serveur de la zone (défaut : aucune).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<std::path::PathBuf>,
}

impl ZoneDef {
    /// Rectangle de la zone.
    #[must_use]
    pub fn rect(&self) -> Rect {
        Rect::new(self.min, self.max)
    }

    /// Point d'apparition.
    #[must_use]
    pub fn spawn_point(&self) -> Vec2 {
        self.spawn.unwrap_or_else(|| self.rect().center())
    }
}

/// Réglages des serveurs d'instances.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceSettings {
    /// Instances ouvertes au plus en même temps.
    #[serde(default = "InstanceSettings::default_max")]
    pub max: usize,
    /// Une instance vide depuis ce délai (s) se ferme seule.
    #[serde(default = "InstanceSettings::default_idle")]
    pub idle_close_secs: f32,
    /// Adresse IP d'écoute des instances (port choisi par le système).
    #[serde(default = "InstanceSettings::default_bind")]
    pub bind: IpAddr,
}

impl InstanceSettings {
    fn default_max() -> usize {
        16
    }
    fn default_idle() -> f32 {
        30.0
    }
    fn default_bind() -> IpAddr {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    }
}

impl Default for InstanceSettings {
    fn default() -> Self {
        Self {
            max: Self::default_max(),
            idle_close_secs: Self::default_idle(),
            bind: Self::default_bind(),
        }
    }
}

/// Carte des zones d'un cluster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClusterMap {
    /// Version du format ([`CLUSTER_MAP_VERSION`]).
    pub version: u32,
    /// Hystérésis des transferts (m) : une entité ne change de zone qu'une fois à cette
    /// distance au-delà de la frontière (pas d'allers-retours sur la ligne).
    #[serde(default = "ClusterMap::default_handoff_margin")]
    pub handoff_margin: f32,
    /// Distance (m) en deçà de laquelle une entité est répliquée en fantôme sur la zone
    /// voisine (les joueurs voient au-delà de la frontière). Doit dépasser `handoff_margin`.
    #[serde(default = "ClusterMap::default_ghost_margin")]
    pub ghost_margin: f32,
    /// Zones (sans chevauchement).
    pub zones: Vec<ZoneDef>,
    /// Serveurs d'instances.
    #[serde(default)]
    pub instances: InstanceSettings,
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

impl ClusterMap {
    fn default_handoff_margin() -> f32 {
        4.0
    }
    fn default_ghost_margin() -> f32 {
        60.0
    }

    /// Carte de `zones` avec les réglages par défaut (tests, outils).
    ///
    /// # Errors
    /// Comme [`Self::validate`].
    pub fn new(zones: Vec<ZoneDef>) -> Result<Self, ShardError> {
        let map = Self {
            version: CLUSTER_MAP_VERSION,
            handoff_margin: Self::default_handoff_margin(),
            ghost_margin: Self::default_ghost_margin(),
            zones,
            instances: InstanceSettings::default(),
        };
        map.validate("(en mémoire)")?;
        Ok(map)
    }

    /// `count` zones en bandes verticales de `width` × `height` m, côte à côte, centrées
    /// sur l'origine, nommées `zone_0`, `zone_1`… (ports 0).
    ///
    /// # Errors
    /// `count` nul ou dimensions invalides.
    pub fn strips(count: usize, width: f32, height: f32) -> Result<Self, ShardError> {
        let total = width * count as f32;
        let zones = (0..count)
            .map(|i| {
                let x0 = -total * 0.5 + width * i as f32;
                ZoneDef {
                    name: format!("zone_{i}"),
                    min: Vec2::new(x0, -height * 0.5),
                    max: Vec2::new(x0 + width, height * 0.5),
                    addr: SocketAddr::from(([127, 0, 0, 1], 0)),
                    spawn: None,
                    scene: None,
                }
            })
            .collect();
        Self::new(zones)
    }

    /// Lit une carte depuis du TOML. `path` sert aux messages d'erreur.
    ///
    /// # Errors
    /// [`ShardError::Map`] : TOML invalide, version inconnue, zone invalide ou chevauchement.
    pub fn from_toml(text: &str, path: &str) -> Result<Self, ShardError> {
        let map: Self = toml::from_str(text).map_err(|e| ShardError::Map {
            path: path.to_owned(),
            reason: e.to_string(),
        })?;
        map.validate(path)?;
        Ok(map)
    }

    /// Lit un fichier `.secluster`.
    ///
    /// # Errors
    /// Fichier introuvable ou invalide.
    pub fn load(path: &Path) -> Result<Self, ShardError> {
        let text = std::fs::read_to_string(path).map_err(|e| ShardError::Map {
            path: path.display().to_string(),
            reason: format!("lecture impossible : {e}"),
        })?;
        Self::from_toml(&text, &path.display().to_string())
    }

    /// TOML de la carte.
    ///
    /// # Errors
    /// Valeur non représentable en TOML (ne devrait pas arriver).
    pub fn to_toml(&self) -> Result<String, ShardError> {
        toml::to_string_pretty(self).map_err(|e| ShardError::Map {
            path: "(écriture)".to_owned(),
            reason: e.to_string(),
        })
    }

    /// Vérifie la carte.
    ///
    /// # Errors
    /// [`ShardError::Map`] avec ce qui ne va pas.
    pub fn validate(&self, path: &str) -> Result<(), ShardError> {
        let err = |reason: String| ShardError::Map {
            path: path.to_owned(),
            reason,
        };
        if self.version != CLUSTER_MAP_VERSION {
            return Err(err(format!(
                "version {} inconnue ; version prise en charge : {CLUSTER_MAP_VERSION}",
                self.version
            )));
        }
        if self.zones.is_empty() {
            return Err(err(
                "aucune zone ; ajouter au moins une section [[zones]] (name, min, max, addr)"
                    .to_owned(),
            ));
        }
        if !(self.handoff_margin >= 0.0 && self.ghost_margin > self.handoff_margin) {
            return Err(err(format!(
                "ghost_margin ({}) doit être supérieur à handoff_margin ({}) et handoff_margin ≥ 0",
                self.ghost_margin, self.handoff_margin
            )));
        }
        if self.zones.len() >= INSTANCE_RANGE_START as usize - 1 {
            return Err(err(format!(
                "{} zones : {} au plus",
                self.zones.len(),
                INSTANCE_RANGE_START - 2
            )));
        }
        let mut names = HashSet::new();
        for zone in &self.zones {
            if !is_valid_name(&zone.name) {
                return Err(err(format!(
                    "nom de zone « {} » invalide : lettres, chiffres, _ et - seulement (48 au plus)",
                    zone.name
                )));
            }
            if !names.insert(zone.name.as_str()) {
                return Err(err(format!("zone « {} » définie deux fois", zone.name)));
            }
            if !(zone.min.x < zone.max.x && zone.min.y < zone.max.y) {
                return Err(err(format!(
                    "zone « {} » : min {:?} doit être inférieur à max {:?} sur les deux axes",
                    zone.name, zone.min, zone.max
                )));
            }
            if let Some(spawn) = zone.spawn
                && !zone.rect().contains(spawn)
            {
                return Err(err(format!(
                    "zone « {} » : le point d'apparition {spawn:?} est hors de la zone",
                    zone.name
                )));
            }
        }
        for (i, a) in self.zones.iter().enumerate() {
            for b in &self.zones[i + 1..] {
                if a.rect().overlaps(&b.rect()) {
                    return Err(err(format!(
                        "les zones « {} » et « {} » se chevauchent ; chaque point du monde doit appartenir à une seule zone",
                        a.name, b.name
                    )));
                }
            }
        }
        Ok(())
    }

    /// Noms des zones, séparés par des virgules (messages d'erreur).
    #[must_use]
    pub fn zone_names(&self) -> String {
        self.zones
            .iter()
            .map(|z| z.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Indice de la zone `name`.
    ///
    /// # Errors
    /// [`ShardError::UnknownShard`] avec la liste des zones.
    pub fn zone_index(&self, name: &str) -> Result<usize, ShardError> {
        self.zones
            .iter()
            .position(|z| z.name == name)
            .ok_or_else(|| ShardError::UnknownShard {
                name: name.to_owned(),
                known: self.zone_names(),
            })
    }

    /// Zone qui contient `p` (aucune hors du monde).
    #[must_use]
    pub fn zone_at(&self, p: Vec2) -> Option<usize> {
        self.zones.iter().position(|z| z.rect().contains(p))
    }

    /// Nouvelle zone propriétaire d'une entité de la zone `current` qui est en `p`, avec
    /// hystérésis : `None` tant qu'elle reste à moins de `handoff_margin` de sa zone (ou si
    /// elle est hors de toute zone).
    #[must_use]
    pub fn next_owner(&self, current: usize, p: Vec2) -> Option<usize> {
        let zone = self.zones.get(current)?;
        if zone.rect().expanded(self.handoff_margin).contains(p) {
            return None;
        }
        self.zone_at(p).filter(|i| *i != current)
    }

    /// Zones (autres que `owner`) où une entité en `p` doit apparaître en fantôme.
    pub fn ghost_targets(&self, owner: usize, p: Vec2) -> impl Iterator<Item = usize> + '_ {
        let margin = self.ghost_margin;
        self.zones
            .iter()
            .enumerate()
            .filter(move |(i, z)| *i != owner && z.rect().expanded(margin).contains(p))
            .map(|(i, _)| i)
    }

    /// Rectangle qui englobe toutes les zones.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        let mut min = Vec2::splat(f32::MAX);
        let mut max = Vec2::splat(f32::MIN);
        for z in &self.zones {
            min = min.min(z.min);
            max = max.max(z.max);
        }
        Rect::new(min, max)
    }

    /// Premier `NetId` de la zone n° `index`.
    #[must_use]
    pub fn zone_net_id_base(index: usize) -> u32 {
        (index as u32 + 1).saturating_mul(NET_ID_STRIDE)
    }

    /// Premier `NetId` de l'instance n° `number` (plages au-delà de celles des zones).
    #[must_use]
    pub fn instance_net_id_base(number: u32) -> u32 {
        let max_range = u32::MAX / NET_ID_STRIDE - 1;
        let range = INSTANCE_RANGE_START + number % (max_range - INSTANCE_RANGE_START);
        range.saturating_mul(NET_ID_STRIDE)
    }
}

/// `true` si `name` peut servir de nom de shard (zone ou instance).
#[must_use]
pub fn is_valid_shard_name(name: &str) -> bool {
    is_valid_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = r#"
version = 1
handoff_margin = 4.0
ghost_margin = 50.0

[[zones]]
name = "ouest"
min = [-300.0, -100.0]
max = [0.0, 100.0]
addr = "127.0.0.1:5101"

[[zones]]
name = "est"
min = [0.0, -100.0]
max = [300.0, 100.0]
addr = "127.0.0.1:5102"
spawn = [150.0, 0.0]
"#;

    #[test]
    fn parse_and_ownership_with_hysteresis() {
        let map = ClusterMap::from_toml(MAP, "a.secluster").unwrap();
        assert_eq!(map.zones.len(), 2);
        assert_eq!(map.instances.max, 16);
        assert_eq!(map.zone_at(Vec2::new(-1.0, 0.0)), Some(0));
        assert_eq!(map.zone_at(Vec2::new(0.0, 0.0)), Some(1));
        // Juste après la frontière : on reste (hystérésis), au-delà de 4 m : on passe.
        assert_eq!(map.next_owner(0, Vec2::new(3.0, 0.0)), None);
        assert_eq!(map.next_owner(0, Vec2::new(4.5, 0.0)), Some(1));
        assert_eq!(map.next_owner(1, Vec2::new(-3.0, 0.0)), None);
        assert_eq!(map.next_owner(1, Vec2::new(-4.5, 0.0)), Some(0));
        // Hors du monde : personne d'autre.
        assert_eq!(map.next_owner(1, Vec2::new(400.0, 0.0)), None);
        let targets: Vec<usize> = map.ghost_targets(0, Vec2::new(-30.0, 0.0)).collect();
        assert_eq!(targets, vec![1]);
        assert!(map.ghost_targets(0, Vec2::new(-80.0, 0.0)).next().is_none());
        assert_eq!(map.zones[1].spawn_point(), Vec2::new(150.0, 0.0));
        let back = ClusterMap::from_toml(&map.to_toml().unwrap(), "b").unwrap();
        assert_eq!(back, map);
    }

    #[test]
    fn readable_errors() {
        let overlap = MAP.replace("min = [0.0, -100.0]", "min = [-10.0, -100.0]");
        let err = ClusterMap::from_toml(&overlap, "a.secluster")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("ouest") && err.contains("chevauchent"),
            "{err}"
        );
        let err = ClusterMap::from_toml(&MAP.replace("version = 1", "version = 9"), "a")
            .unwrap_err()
            .to_string();
        assert!(err.contains("version 9"), "{err}");
        let map = ClusterMap::from_toml(MAP, "a").unwrap();
        let err = map.zone_index("nord").unwrap_err().to_string();
        assert!(err.contains("nord") && err.contains("ouest, est"), "{err}");
        assert_ne!(
            ClusterMap::zone_net_id_base(2),
            ClusterMap::instance_net_id_base(0)
        );
    }
}
