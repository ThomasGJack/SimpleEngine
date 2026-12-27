//! Saisons et cycle de vie (phase 162) : climat, végétation vivante, animaux, glace.
//!
//! Le calcul est dans le crate `se_seasons`. Ici, seulement l'état : décidé par le serveur,
//! gardé dans les scènes et les sauvegardes.

use std::collections::BTreeMap;

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Climat de la carte, porté par l'entité de l'[`crate::Environment`]. Le temps de chaque jour
/// s'en déduit : la même graine et la même date donnent toujours le même temps.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Climate {
    /// Température moyenne de l'année (°C).
    pub temperature: f32,
    /// Écart entre la moyenne et le mois le plus chaud (°C).
    pub yearly_swing: f32,
    /// Écart entre le jour et la nuit (°C).
    pub daily_swing: f32,
    /// Pluie d'une année (mm).
    pub rain: f32,
    /// Part de jours de pluie (0 à 1).
    pub rainy_days: f32,
    /// Répartition de la pluie : 1 = tout en été, −1 = tout en hiver, 0 = régulière.
    pub summer_rain: f32,
    /// Hauteur (m, axe Y) où ces températures sont mesurées ; il fait plus froid au-dessus.
    pub altitude: f32,
    /// Graine du temps qu'il fait.
    pub seed: u64,
    /// Le climat choisit la météo affichée (pluie, neige, nuages). `false` : seule la pluie
    /// qui tombe vraiment dans la scène arrose les plantes.
    pub drives_weather: bool,
    /// Distance (m) aux joueurs en deçà de laquelle la végétation est calculée chaque jour ;
    /// au-delà, elle attend et rattrape d'un coup à leur retour.
    pub active_radius: f32,
    /// Neige au sol (calculée).
    pub snowpack: Snowpack,
    /// Eau rendue par la fonte et les sols saturés le dernier jour (mm), pour les rivières.
    pub runoff: f32,
    /// Part de `runoff` venue de la fonte de la neige (mm) : elle gonfle les étendues d'eau qui
    /// coulent (phase 161), petit à petit pendant la journée.
    pub melt: f32,
    /// Prochain jour à calculer.
    pub day: i64,
}

impl Default for Climate {
    /// Climat tempéré.
    fn default() -> Self {
        Self {
            temperature: 11.0,
            yearly_swing: 9.0,
            daily_swing: 9.0,
            rain: 780.0,
            rainy_days: 0.38,
            summer_rain: 0.0,
            altitude: 0.0,
            seed: 1,
            drives_weather: true,
            active_radius: 300.0,
            snowpack: Snowpack::default(),
            runoff: 0.0,
            melt: 0.0,
            day: 0,
        }
    }
}

impl Climate {
    /// Climats prêts à l'emploi.
    pub const PRESETS: [&str; 7] = [
        "temperate",
        "oceanic",
        "continental",
        "mediterranean",
        "mountain",
        "boreal",
        "tropical",
    ];

    /// Climat nommé et sa latitude ; l'erreur liste les noms.
    ///
    /// # Errors
    /// Nom inconnu.
    pub fn preset(name: &str) -> Result<(Self, f32), String> {
        let make = |temperature, yearly_swing, daily_swing, rain, rainy_days, summer_rain| Self {
            temperature,
            yearly_swing,
            daily_swing,
            rain,
            rainy_days,
            summer_rain,
            ..Self::default()
        };
        Ok(match name {
            "temperate" => (Self::default(), 46.0),
            "oceanic" => (make(11.5, 5.5, 7.0, 1100.0, 0.5, -0.2), 48.0),
            "continental" => (make(8.5, 12.5, 10.0, 620.0, 0.36, 0.35), 50.0),
            "mediterranean" => (make(15.5, 8.0, 9.5, 600.0, 0.18, -0.6), 43.0),
            "mountain" => (make(4.0, 8.5, 10.0, 1300.0, 0.45, 0.1), 45.0),
            "boreal" => (make(1.5, 14.0, 9.0, 550.0, 0.4, 0.3), 62.0),
            "tropical" => (make(26.0, 1.5, 9.0, 2200.0, 0.55, 0.4), 8.0),
            _ => {
                return Err(format!(
                    "climat « {name} » inconnu ; climats possibles : {}",
                    Self::PRESETS.join(", ")
                ));
            }
        })
    }
}

/// Neige au sol.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Snowpack {
    /// Eau contenue dans la neige (mm, soit kg/m²).
    pub water: f32,
    /// Masse volumique (kg/m³) : 100 fraîche, 350 à 400 tassée.
    pub density: f32,
}

impl Default for Snowpack {
    fn default() -> Self {
        Self {
            water: 0.0,
            density: 100.0,
        }
    }
}

impl Snowpack {
    /// Épaisseur (m).
    #[must_use]
    pub fn depth(&self) -> f32 {
        self.water / self.density.max(1.0)
    }

    /// Part du sol cachée (0 à 1) : tout est blanc à partir de 5 cm.
    #[must_use]
    pub fn cover(&self) -> f32 {
        (self.depth() / 0.05).clamp(0.0, 1.0)
    }
}

/// Sol d'une plantation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Soil {
    /// Sable : l'eau file.
    Sand,
    /// Limon : le meilleur sol.
    #[default]
    Loam,
    /// Argile.
    Clay,
    /// Caillouteux et mince.
    Rocky,
}

impl Soil {
    /// Tous les sols.
    pub const ALL: [Self; 4] = [Self::Sand, Self::Loam, Self::Clay, Self::Rocky];

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Sand => "sand",
            Self::Loam => "loam",
            Self::Clay => "clay",
            Self::Rocky => "rocky",
        }
    }

    /// Sol nommé `name` ; l'erreur liste les noms.
    ///
    /// # Errors
    /// Nom inconnu.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .ok_or_else(|| {
                format!(
                    "sol « {name} » inconnu ; sols possibles : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Eau utile aux plantes par mètre de sol (mm/m ; FAO-56, tableau 19).
    #[must_use]
    pub fn water_per_metre(self) -> f32 {
        match self {
            Self::Sand => 70.0,
            Self::Loam => 160.0,
            Self::Clay => 140.0,
            Self::Rocky => 45.0,
        }
    }
}

/// Plante d'une plantation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sown {
    /// Espèce (`oak`, `wheat`… : `se_seasons::SPECIES`).
    pub species: String,
    /// Plants par mètre carré.
    pub density: f32,
}

/// Forêt, champ, verger ou prairie vivants : une seule entité, centrée sur son `Transform3d`,
/// pour des milliers à des millions de plantes. Les plantes se déduisent des graines ; leur
/// santé est calculée par zones.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Planting {
    /// Taille (X, Z) en mètres.
    pub area: [f32; 2],
    /// Espèces et leur densité.
    pub plants: Vec<Sown>,
    /// Côté d'une zone de calcul (m).
    #[serde(default = "Planting::default_zone")]
    pub zone: f32,
    /// Écart entre deux rangs (m) ; 0 : placement naturel.
    #[serde(default)]
    pub rows: f32,
    /// Sol.
    #[serde(default)]
    pub soil: Soil,
    /// Arrosage automatique par jour (mm) ; 0 : la pluie seulement.
    #[serde(default)]
    pub irrigation: f32,
    /// Les plantes mortes ou coupées repoussent d'elles-mêmes (forêt, prairie).
    #[serde(default = "Planting::yes")]
    pub regrows: bool,
    /// Graine du placement.
    #[serde(default)]
    pub seed: u64,
    /// Âge des plantes vivaces au départ (0 = semis, 1 = adultes).
    #[serde(default = "Planting::one")]
    pub maturity: f32,
    /// Distance d'affichage (m).
    #[serde(default = "Planting::default_draw_distance")]
    pub draw_distance: f32,
}

impl Planting {
    /// Plantes au plus dans une plantation.
    pub const MAX_PLANTS: f64 = 16_000_000.0;
    /// Zones au plus dans une plantation.
    pub const MAX_ZONES: usize = 16_384;

    fn default_zone() -> f32 {
        64.0
    }
    fn yes() -> bool {
        true
    }
    fn one() -> f32 {
        1.0
    }
    fn default_draw_distance() -> f32 {
        800.0
    }

    /// Plantation de `area` mètres portant `plants`.
    #[must_use]
    pub fn new(area: [f32; 2], plants: Vec<Sown>) -> Self {
        Self {
            area,
            plants,
            zone: Self::default_zone(),
            rows: 0.0,
            soil: Soil::default(),
            irrigation: 0.0,
            regrows: true,
            seed: 0,
            maturity: 1.0,
            draw_distance: Self::default_draw_distance(),
        }
    }

    /// Zones sur X et Z.
    #[must_use]
    pub fn grid(&self) -> [usize; 2] {
        self.area
            .map(|a| ((a / self.zone.max(1.0)).ceil() as usize).max(1))
    }

    /// Taille exacte (X, Z) d'une zone (m).
    #[must_use]
    pub fn zone_size(&self) -> [f32; 2] {
        let grid = self.grid();
        [self.area[0] / grid[0] as f32, self.area[1] / grid[1] as f32]
    }

    /// Vérifie les valeurs ; le message dit ce qui ne va pas.
    ///
    /// # Errors
    /// Message lisible.
    pub fn validate(&self) -> Result<(), String> {
        let finite = |v: f32, low: f32, high: f32| (low..=high).contains(&v);
        if !self.area.iter().all(|a| finite(*a, 0.5, 100_000.0)) {
            return Err(format!(
                "Planting.area = {:?} : deux côtés de 0,5 à 100 000 m attendus",
                self.area
            ));
        }
        if !finite(self.zone, 1.0, 1024.0) {
            return Err(format!(
                "Planting.zone = {} : un côté de 1 à 1024 m attendu",
                self.zone
            ));
        }
        let grid = self.grid();
        if grid[0].saturating_mul(grid[1]) > Self::MAX_ZONES {
            return Err(format!(
                "Planting : {} × {} zones, {} au plus ; agrandir `zone`",
                grid[0],
                grid[1],
                Self::MAX_ZONES
            ));
        }
        if self.plants.is_empty() || self.plants.len() > 16 {
            return Err("Planting.plants : de 1 à 16 espèces attendues".to_owned());
        }
        if let Some(bad) = self
            .plants
            .iter()
            .find(|p| !finite(p.density, 1e-5, 1000.0))
        {
            return Err(format!(
                "Planting : densité {} de « {} » hors de 0,00001 à 1000 plants par m²",
                bad.density, bad.species
            ));
        }
        let density: f64 = self.plants.iter().map(|p| f64::from(p.density)).sum();
        let count = density * f64::from(self.area[0]) * f64::from(self.area[1]);
        if count > Self::MAX_PLANTS {
            return Err(format!(
                "Planting : {count:.0} plantes, {:.0} au plus ; découper ou éclaircir",
                Self::MAX_PLANTS
            ));
        }
        if !(finite(self.rows, 0.0, 100.0)
            && finite(self.irrigation, 0.0, 200.0)
            && finite(self.maturity, 0.0, 1.0)
            && finite(self.draw_distance, 1.0, 20_000.0))
        {
            return Err(
                "Planting : rows de 0 à 100 m, irrigation de 0 à 200 mm, maturity de 0 à 1, \
                 draw_distance de 1 à 20 000 m attendus"
                    .to_owned(),
            );
        }
        Ok(())
    }
}

/// État calculé d'une plantation, gardé dans les sauvegardes et jamais envoyé aux clients
/// (voir [`PlantView`]).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantLife {
    /// Une zone après l'autre, rangée par rangée.
    pub zones: Vec<PlantZone>,
}

/// Une zone de calcul.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PlantZone {
    /// Prochain jour à calculer (jours depuis l'an 0).
    pub day: i64,
    /// Eau utile dans le sol (mm).
    pub water: f32,
    /// Neige au sol.
    pub snow: Snowpack,
    /// Feuilles mortes au sol (g/m²).
    pub litter: f32,
    /// Herbe et jeunes pousses à brouter (g/m²).
    pub grass: f32,
    /// Prochain numéro de génération.
    pub next: u16,
    /// Plantes semées ou nées ensemble.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cohorts: Vec<Cohort>,
    /// Eau tombée en plus du climat (averses de la scène, arrosage à la main) : jour et mm.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub showers: Vec<(i64, f32)>,
    /// Plantes enlevées une à une : numéro de génération et rang dans la génération.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<(u16, u32)>,
    /// Arbres tués par le feu et encore debout, comptés aussi dans `removed`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub charred: Vec<(u16, u32)>,
}

/// Plantes de même espèce et de même âge dans une zone. Chacune a sa place, sa taille et sa
/// robustesse, déduites de la graine ; les plus fragiles meurent les premières.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Cohort {
    /// Numéro dans la zone (donne les places).
    pub id: u16,
    /// Rang de l'espèce dans [`Planting::plants`].
    pub plant: u8,
    /// Plantes au départ.
    pub count: u32,
    /// Part encore en vie (0 à 1).
    pub alive: f32,
    /// Croissance accumulée : 1 = adulte, au-delà elle vieillit.
    pub age: f32,
    /// Taille (part de la hauteur adulte).
    pub height: f32,
    /// Feuillage (0 à 1).
    pub leaves: f32,
    /// Jaunissement des feuilles (0 à 1).
    pub turn: f32,
    /// Fleurs (0 à 1).
    pub bloom: f32,
    /// Fruits ou grains (0 à 1) : mûrs à 1.
    pub fruit: f32,
    /// Manque d'eau accumulé (jours).
    pub thirst: f32,
    /// Chaleur accumulée dans la saison (degrés-jours).
    pub warmth: f32,
    /// Matière sèche produite dans la saison (g/m²).
    pub mass: f32,
}

/// Ce que les clients voient d'une plantation : une ligne compacte par zone
/// (`se_seasons::view`), remplacée quand la zone change.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlantView {
    /// Numéro de zone → état compact.
    pub zones: BTreeMap<u32, String>,
}

/// Troupeau, meute ou volée : des animaux qui naissent, se déplacent et meurent. L'entité est
/// le centre du groupe ; les animaux proches d'un joueur deviennent de vraies entités.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Herd {
    /// Espèce (`deer`, `wolf`… : `se_seasons::ANIMALS`).
    pub species: String,
    /// Animaux par classe d'âge : la première a moins d'un an, la dernière est la plus vieille.
    #[serde(default)]
    pub ages: Vec<u32>,
    /// Réserves (0 = affamés, 1 = bien nourris).
    #[serde(default = "Herd::full")]
    pub condition: f32,
    /// Centre du domaine (X, Z).
    pub home: [f32; 2],
    /// Rayon du domaine (m).
    #[serde(default = "Herd::default_range")]
    pub range: f32,
    /// Quartier d'hiver (X, Z) ; absent : le groupe reste dans son domaine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winter_home: Option<[f32; 2]>,
    /// Prochain jour à calculer.
    #[serde(default)]
    pub day: i64,
    /// Naissances et morts depuis le début.
    #[serde(default)]
    pub born: u32,
    /// Morts de vieillesse, de faim, de froid ou tués.
    #[serde(default)]
    pub died: u32,
    /// Graine.
    #[serde(default)]
    pub seed: u64,
    /// Multiplie les distances d'écoute et de fuite : 1 d'habitude, moins pour un groupe habitué
    /// aux gens.
    #[serde(default = "Herd::usual")]
    pub shyness: f32,
    /// Espèce inventée : son corps, sa masse et son nom ; `species` donne sa façon de vivre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breed: Option<Breed>,
}

/// Corps d'une espèce inventée (phase 199).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breed {
    /// Nom.
    pub label: String,
    /// Modèle : `@bete:<base>:<garrot>:<longueur>:<épaisseur>:<pattes>:<robe>`.
    pub model: String,
    /// Hauteur au garrot (m).
    pub shoulder: f32,
    /// Masse (kg).
    pub mass: f32,
}

/// Nuée d'oiseaux, vol d'oies ou banc de poissons (phase 199). `Transform3d` place le centre de
/// son domaine. Chaque écran calcule ses individus autour du même chemin.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flock {
    /// Espèce (`starling`, `sardine`… : `se_seasons::FLOCKS`).
    pub species: String,
    /// Nombre d'individus.
    pub count: u32,
    /// Rayon du domaine (m).
    pub radius: f32,
    /// Graine de son chemin.
    #[serde(default)]
    pub seed: u64,
    /// Un rapace (ou un gros poisson) l'attaque toutes les quarante secondes.
    #[serde(default)]
    pub hunted: bool,
}

impl Herd {
    fn usual() -> f32 {
        1.0
    }
    fn full() -> f32 {
        1.0
    }
    fn default_range() -> f32 {
        400.0
    }

    /// Nombre d'animaux.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.ages.iter().fold(0, |all, n| all.saturating_add(*n))
    }
}

/// Animal présent dans la scène, sorti de son [`Herd`] parce qu'un joueur est proche.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HerdMember {
    /// Entité du groupe.
    pub herd: u64,
    /// Rang dans le groupe.
    pub index: u32,
    /// Moins d'un an.
    #[serde(default)]
    pub young: bool,
}

/// Glace sur une étendue d'eau douce ou salée (phase 162), calculée depuis le froid.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct IceCover {
    /// Épaisseur (m). On marche dessus à partir de [`IceCover::BEARS`].
    pub thickness: f32,
}

impl IceCover {
    /// Épaisseur (m) qui porte une personne (repère de sécurité usuel : 10 cm).
    pub const BEARS: f32 = 0.10;
}

/// Incendie d'une plantation, case par case. Il naît d'un vrai feu (`se_heat`) et suit
/// l'humidité, le vent et la pente (`se_seasons::wildfire`). État du serveur ; les clients
/// reçoivent [`WildfireView`].
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Wildfire {
    /// Cases déjà atteintes par le feu, en suites (première, nombre), dans l'ordre.
    pub reached: Vec<[u32; 2]>,
    /// Cases en feu.
    pub burning: Vec<BurningCell>,
    /// Cases que le feu approche : numéro et part du chemin faite (0 à 1).
    pub warming: Vec<(u32, f32)>,
    /// Plantes tuées depuis le début de l'incendie.
    pub killed: u64,
}

/// Une case en feu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BurningCell {
    /// Numéro, rangée par rangée.
    pub cell: u32,
    /// Depuis combien de temps (s).
    pub age: f32,
    /// Énergie encore à dégager (kJ/m²).
    pub fuel: f32,
    /// Puissance (kW/m²).
    pub power: f32,
    /// Pente du terrain (montée par mètre vers X et vers Z).
    pub slope: [f32; 2],
    /// Hauteur du sol (m).
    pub ground: f32,
    /// Le feu a pris les cimes.
    pub crown: bool,
    /// Pied des flammes au-dessus du sol (m) : le bas du feuillage dans un feu de cimes.
    pub lift: f32,
}

impl Wildfire {
    /// Le feu est-il passé dans la case `cell` ?
    #[must_use]
    pub fn has_reached(&self, cell: u32) -> bool {
        let next = self.reached.partition_point(|r| r[0] <= cell);
        next > 0 && cell < self.reached[next - 1][0] + self.reached[next - 1][1]
    }

    /// Approche `cell` de l'inflammation de la part `by` (1 : elle s'allume au prochain pas).
    /// `false` : le feu y est déjà passé.
    pub fn approach(&mut self, cell: u32, by: f32) -> bool {
        if self.has_reached(cell) {
            return false;
        }
        match self.warming.binary_search_by_key(&cell, |w| w.0) {
            Ok(i) => self.warming[i].1 += by,
            Err(i) => self.warming.insert(i, (cell, by)),
        }
        true
    }

    /// Note le passage du feu dans `cell`. `false` : il y était déjà passé.
    pub fn reach(&mut self, cell: u32) -> bool {
        let next = self.reached.partition_point(|r| r[0] <= cell);
        let joins_next = self.reached.get(next).is_some_and(|r| r[0] == cell + 1);
        if let Some(run) = next.checked_sub(1).and_then(|i| self.reached.get_mut(i)) {
            let end = run[0] + run[1];
            if cell < end {
                return false;
            }
            if cell == end {
                run[1] += 1;
                if joins_next {
                    let more = self.reached.remove(next)[1];
                    self.reached[next - 1][1] += more;
                }
                return true;
            }
        }
        if joins_next {
            self.reached[next][0] = cell;
            self.reached[next][1] += 1;
        } else {
            self.reached.insert(next, [cell, 1]);
        }
        true
    }

    /// Nombre de cases atteintes.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.reached.iter().map(|r| r[1]).sum()
    }
}

/// Foyers d'un incendie tels que les joueurs les voient et que les objets les sentent : les
/// cases voisines sont réunies. Absent quand rien ne brûle.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WildfireView {
    /// Foyers, dans l'ordre de leur numéro.
    pub fires: Vec<VegetationFire>,
}

/// Un foyer de quelques mètres.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct VegetationFire {
    /// Numéro, le même tant que le foyer dure.
    pub block: u32,
    /// Centre du pied des flammes (monde) : au sol, ou au bas du feuillage dans les cimes.
    pub at: [f32; 3],
    /// Rayon (m).
    pub radius: f32,
    /// Puissance (kW).
    pub power: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_planting_needs_only_its_size_and_plants() {
        let p: Planting =
            serde_json::from_str(r#"{"area":[100,60],"plants":[{"species":"wheat","density":4}]}"#)
                .unwrap();
        assert_eq!(p.grid(), [2, 1]);
        assert_eq!(p.zone_size(), [50.0, 60.0]);
        assert!(p.validate().is_ok());
        let dense = Planting {
            area: [10_000.0, 10_000.0],
            zone: 1024.0,
            ..p
        };
        assert!(dense.validate().unwrap_err().contains("plantes"));
        assert!(Climate::preset("lune").unwrap_err().contains("boreal"));
        assert!(Soil::parse("mud").unwrap_err().contains("clay"));
    }
}
