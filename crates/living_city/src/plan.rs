//! Réglages et plan d'une ville vivante, identiques au serveur et chez chaque client.

use glam::{Vec2, Vec3};
use se_ecs::component::Component;
use se_ecs::world::World;
use se_ecs::{Name, ScatterField, Transform3d};
use se_populate::{
    City, CityParams, Kit, Rect, SIDEWALK_HEIGHT, Side, Street, TrafficNetwork, default_kit,
};
use serde::{Deserialize, Serialize};

use crate::LivingCityError;

/// Côté maximal (m) : au-delà, le décor dépasse 60 000 pièces.
pub const MAX_CITY_SIZE: f32 = 1000.0;

/// Ville vivante : une entité de la scène du serveur en porte un. Lu au démarrage.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LivingCity {
    /// Graine : même graine, même ville.
    pub seed: u64,
    /// Taille `[x, z]` (m, 150 à [`MAX_CITY_SIZE`]).
    pub size: [f32; 2],
    /// Étages `[min, max]`.
    pub floors: [u32; 2],
    /// Piétons.
    pub walkers: u32,
    /// Voitures de la circulation.
    pub cars: u32,
    /// Voitures garées que les joueurs peuvent conduire.
    pub parked: u32,
    /// Avions au-dessus de la ville (décor calculé par chaque client).
    pub planes: u32,
    /// Commerces.
    pub shops: u32,
    /// Arbres de la forêt autour de la ville (décor).
    pub trees: u32,
    /// Heure figée du jour (0 à 24).
    pub hour: f32,
    /// Pièces données à un joueur qui arrive.
    pub coins: i64,
}

impl Default for LivingCity {
    fn default() -> Self {
        Self {
            seed: 65,
            size: [600.0, 600.0],
            floors: [2, 6],
            walkers: 1500,
            cars: 400,
            parked: 40,
            planes: 8,
            shops: 40,
            trees: 300_000,
            hour: 16.5,
            coins: 200,
        }
    }
}

impl LivingCity {
    /// Vérifie les limites. Un client valide aussi ce qu'il reçoit du serveur.
    ///
    /// # Errors
    /// Champ hors limites, avec la valeur reçue et les bornes.
    pub fn validate(&self) -> Result<(), LivingCityError> {
        let bad = |text: String| Err(LivingCityError::Invalid(text));
        if self
            .size
            .iter()
            .any(|s| !(150.0..=MAX_CITY_SIZE).contains(s))
        {
            return bad(format!(
                "size = {:?} hors limites (150 à {MAX_CITY_SIZE} m par côté)",
                self.size
            ));
        }
        if self.floors[0] == 0 || self.floors[1] < self.floors[0] || self.floors[1] > 30 {
            return bad(format!(
                "floors = {:?} invalide ([min, max], 1 à 30)",
                self.floors
            ));
        }
        for (name, value, max) in [
            ("walkers", self.walkers, 10_000),
            ("cars", self.cars, 5_000),
            ("parked", self.parked, 500),
            ("planes", self.planes, 200),
            ("shops", self.shops, 500),
            ("trees", self.trees, 2_000_000),
        ] {
            if value > max {
                return bad(format!("{name} = {value} hors limites (0 à {max})"));
            }
        }
        if !(0.0..=24.0).contains(&self.hour) {
            return bad(format!("hour = {} hors limites (0 à 24)", self.hour));
        }
        if !(0..=1_000_000).contains(&self.coins) {
            return bad(format!(
                "coins = {} hors limites (0 à 1 000 000)",
                self.coins
            ));
        }
        Ok(())
    }

    /// Réglages passés à la génération de la ville.
    #[must_use]
    pub fn params(&self) -> CityParams {
        CityParams {
            seed: self.seed,
            size: self.size,
            floors: self.floors,
            ..CityParams::default()
        }
    }
}

/// Un commerce : sa porte, son enseigne, ses articles.
#[derive(Debug, Clone, PartialEq)]
pub struct ShopSpot {
    /// Nom affiché.
    pub name: String,
    /// Devant la porte `(x, z)`.
    pub door: Vec2,
    /// Hauteur du sol devant la porte (m).
    pub ground: f32,
    /// Lacet de l'enseigne (degrés).
    pub yaw_degrees: f32,
    /// Couleur de l'enseigne.
    pub color: [f32; 4],
    /// Articles vendus.
    pub items: [&'static str; 3],
}

impl ShopSpot {
    /// Placement de l'enseigne (cube étiré au-dessus de la porte).
    #[must_use]
    pub fn sign(&self) -> Transform3d {
        Transform3d {
            translation: Vec3::new(self.door.x, self.ground + 3.4, self.door.y),
            rotation: Vec3::new(0.0, self.yaw_degrees, 0.0),
            scale: Vec3::new(2.6, 0.7, 0.25),
            ..Transform3d::IDENTITY
        }
    }
}

/// Place d'une voiture garée, à conduire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParkedSpot {
    /// Position `(x, z)`.
    pub position: Vec2,
    /// Lacet (rad).
    pub yaw: f32,
}

/// Sorte de commerce, couleur de l'enseigne, articles.
const SHOP_KINDS: [(&str, [f32; 4], [&str; 3]); 6] = [
    (
        "Boulangerie",
        [0.95, 0.70, 0.25, 1.0],
        ["pain", "croissant", "tarte"],
    ),
    ("Épicerie", [0.30, 0.75, 0.35, 1.0], ["pomme", "eau", "riz"]),
    (
        "Pharmacie",
        [0.20, 0.85, 0.45, 1.0],
        ["bandage", "médicament", "vitamines"],
    ),
    (
        "Garage",
        [0.85, 0.25, 0.20, 1.0],
        ["pneu", "essence", "huile"],
    ),
    (
        "Vêtements",
        [0.65, 0.35, 0.85, 1.0],
        ["veste", "chapeau", "chaussures"],
    ),
    ("Café", [0.55, 0.35, 0.20, 1.0], ["café", "thé", "sandwich"]),
];

/// Plan complet d'une ville vivante.
#[derive(Debug, Clone)]
pub struct LivingPlan {
    /// Réglages d'origine.
    pub settings: LivingCity,
    /// Kit de pièces (celui du moteur).
    pub kit: Kit,
    /// Rues, îlots, bâtiments, décor.
    pub city: City,
    /// Rues vues par la circulation.
    pub network: TrafficNetwork,
    /// Commerces.
    pub shops: Vec<ShopSpot>,
    /// Voitures garées.
    pub parked: Vec<ParkedSpot>,
}

impl LivingPlan {
    /// Calcule le plan (même résultat partout pour les mêmes réglages).
    ///
    /// # Errors
    /// Réglages hors limites, génération impossible.
    pub fn new(settings: &LivingCity) -> Result<Self, LivingCityError> {
        settings.validate()?;
        let kit = default_kit();
        let city = City::generate(&settings.params(), &kit)?;
        let network = TrafficNetwork::from_city(&city)?;
        let shops = Self::place_shops(&city, &kit, settings.shops);
        let parked = Self::place_parked(&city, &kit, settings.parked);
        Ok(Self {
            settings: settings.clone(),
            kit,
            city,
            network,
            shops,
            parked,
        })
    }

    /// Un bâtiment sur quelques-uns reçoit une boutique à sa porte, si l'on peut s'y tenir :
    /// une porte qui donne sur le mur d'un voisin ou contre un arbre reste fermée.
    #[must_use]
    pub fn place_shops(city: &City, kit: &Kit, wanted: u32) -> Vec<ShopSpot> {
        let obstacles = city.obstacles(kit);
        let clear = |p: Vec2| !obstacles.iter().any(|o| o.contains(p, 0.5));
        let doors: Vec<(usize, Vec2, f32)> = city
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(index, plan)| {
                let half = plan.half_extents(kit);
                let (normal, yaw_degrees) = match plan.door_side {
                    Side::North => (Vec2::new(0.0, 1.0), 0.0),
                    Side::South => (Vec2::new(0.0, -1.0), 0.0),
                    Side::East => (Vec2::new(1.0, 0.0), 90.0),
                    Side::West => (Vec2::new(-1.0, 0.0), 90.0),
                };
                let door = plan.center + normal * (half.dot(normal.abs()) + 1.2);
                let open = clear(door) && clear(door + normal) && clear(door + normal * 2.0);
                open.then_some((index, door, yaw_degrees))
            })
            .collect();
        if doors.is_empty() || wanted == 0 {
            return Vec::new();
        }
        let every = (doors.len() / wanted as usize).max(1);
        doors
            .into_iter()
            .step_by(every)
            .take(wanted as usize)
            .enumerate()
            .map(|(made, (index, door, yaw_degrees))| {
                let (kind, color, items) = SHOP_KINDS[made % SHOP_KINDS.len()];
                ShopSpot {
                    name: format!("{kind} {index}"),
                    door,
                    ground: city.ground_height(door),
                    yaw_degrees,
                    color,
                    items,
                }
            })
            .collect()
    }

    /// Voitures garées au bord des trottoirs, des îlots du centre vers la périphérie, là où
    /// ni lampadaire ni arbre ne gêne.
    fn place_parked(city: &City, kit: &Kit, wanted: u32) -> Vec<ParkedSpot> {
        const INSET: f32 = 1.1;
        let center = city.bounds.center();
        let mut blocks: Vec<Rect> = city.blocks.iter().map(|b| b.rect).collect();
        blocks.sort_by(|a, b| {
            a.center()
                .distance_squared(center)
                .total_cmp(&b.center().distance_squared(center))
        });
        let obstacles = city.obstacles(kit);
        let clear = |p: Vec2, along: Vec2| {
            [-1.6, 0.0, 1.6]
                .iter()
                .all(|k| !obstacles.iter().any(|o| o.contains(p + along * *k, 1.0)))
        };
        let mut out = Vec::new();
        for rect in blocks {
            // Un côté est-ouest et un côté nord-sud par îlot, loin des passages piétons.
            let sides = [
                (Vec2::new(rect.max.x - INSET, rect.min.y), Vec2::Y, 0.0),
                (
                    Vec2::new(rect.min.x, rect.max.y - INSET),
                    Vec2::X,
                    std::f32::consts::FRAC_PI_2,
                ),
            ];
            for (corner, along, yaw) in sides {
                if out.len() >= wanted as usize {
                    return out;
                }
                let length = rect.size().dot(along);
                let mut at = length * 0.3;
                while at < length * 0.7 {
                    let position = corner + along * at;
                    if clear(position, along) {
                        out.push(ParkedSpot { position, yaw });
                        break;
                    }
                    at += 1.0;
                }
            }
        }
        out
    }

    /// Lieux où vont les piétons : portes des commerces, puis places et carrefours.
    #[must_use]
    pub fn destinations(&self) -> Vec<Vec3> {
        let shops = self
            .shops
            .iter()
            .map(|s| Vec3::new(s.door.x, s.ground, s.door.y));
        // Repères au milieu des carrefours : on s'y retrouve au coin du trottoir.
        let places = self.city.landmarks.iter().enumerate().map(|(i, (p, _))| {
            let street = |streets: &[Street], at: f32| {
                streets
                    .iter()
                    .find(|s| (at - s.center).abs() < s.half_width)
                    .map(|s| (s.center, s.half_width + 1.5))
            };
            let mut p = *p;
            if let (Some((x, dx)), Some((z, dz))) = (
                street(&self.network.north_south, p.x),
                street(&self.network.east_west, p.y),
            ) {
                // Vers l'intérieur de la ville : au bord, il n'y a pas de trottoir dehors.
                let c = self.city.bounds.center();
                let side = |at: f32, center: f32, flip: bool| {
                    if (at - center).abs() > 20.0 {
                        (center - at).signum()
                    } else if flip {
                        1.0
                    } else {
                        -1.0
                    }
                };
                p = Vec2::new(
                    x + dx * side(x, c.x, i % 2 == 0),
                    z + dz * side(z, c.y, i % 4 < 2),
                );
            }
            Vec3::new(p.x, self.city.ground_height(p), p.y)
        });
        shops.chain(places).collect()
    }

    /// Arrivée du premier joueur `(x, z)` : sur le trottoir, près de la voiture garée la plus
    /// centrale (on peut donc conduire tout de suite). Les suivants se rangent à côté, vers les
    /// `x` et les `z` croissants ([`Self::ARRIVALS`]) : toutes ces places sont libres.
    #[must_use]
    pub fn spawn_point(&self) -> Vec2 {
        let obstacles = self.city.obstacles(&self.kit);
        let free = |p: Vec2| {
            self.city.ground_height(p) == SIDEWALK_HEIGHT
                && !obstacles.iter().any(|o| o.contains(p, 0.4))
                && self.parked.iter().all(|c| c.position.distance(p) > 3.0)
        };
        let side = Self::ARRIVALS as usize;
        let all_free = |base: Vec2| {
            (0..side * side).all(|k| {
                free(base + Vec2::new((k % side) as f32, (k / side) as f32) * Self::ARRIVAL_STEP)
            })
        };
        let width = (Self::ARRIVALS - 1) as f32 * Self::ARRIVAL_STEP;
        let near_car = self.parked.iter().find_map(|spot| {
            // Du plus près au plus loin de la voiture, autour d'elle.
            let steps = (0..400).map(|k| Vec2::new((k % 20) as f32, (k / 20) as f32));
            let mut bases: Vec<Vec2> = steps
                .map(|s| spot.position + s - Vec2::splat(10.0 + width / 2.0))
                .collect();
            let gap = |b: &Vec2| (*b + Vec2::splat(width / 2.0)).distance(spot.position);
            bases.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
            bases.into_iter().find(|b| all_free(*b))
        });
        let center = self.city.bounds.center();
        near_car
            .or_else(|| {
                self.city
                    .blocks
                    .iter()
                    .map(|b| b.rect.min + Vec2::splat(1.0))
                    .min_by(|a, b| {
                        a.distance_squared(center)
                            .total_cmp(&b.distance_squared(center))
                    })
            })
            .unwrap_or(center)
    }

    /// Joueurs par rangée à l'arrivée, et nombre de rangées (celles de `se_net`).
    pub const ARRIVALS: u32 = 5;
    /// Écart entre deux joueurs à l'arrivée (m), celui de `se_net`.
    pub const ARRIVAL_STEP: f32 = 1.5;
}

/// Forêt massive autour de la ville : quatre bandes de [`ScatterField`] (culling GPU, LOD,
/// imposteurs). Renvoie les entités créées et le nombre d'arbres.
pub fn spawn_forest(
    world: &mut World,
    city: &City,
    trees: u32,
) -> (Vec<se_ecs::entity::Entity>, u64) {
    let mut entities = Vec::new();
    let mut placed = 0u64;
    if trees == 0 {
        return (entities, placed);
    }
    let b = city.bounds;
    let margin = 40.0;
    let band = 900.0;
    let w = b.size().x + 2.0 * (margin + band);
    let h = b.size().y + 2.0 * margin;
    let c = b.center();
    let bands = [
        (Vec2::new(c.x, b.max.y + margin + band * 0.5), [w, band]),
        (Vec2::new(c.x, b.min.y - margin - band * 0.5), [w, band]),
        (Vec2::new(b.max.x + margin + band * 0.5, c.y), [band, h]),
        (Vec2::new(b.min.x - margin - band * 0.5, c.y), [band, h]),
    ];
    let total_area: f32 = bands.iter().map(|(_, a)| a[0] * a[1]).sum();
    for (k, (center, area)) in bands.into_iter().enumerate() {
        let count = (f64::from(trees) * f64::from(area[0] * area[1] / total_area)) as u32;
        let entity = world
            .spawn((
                Name(format!("Forêt {k}")),
                ScatterField {
                    model: if k % 2 == 0 { "@sapin" } else { "@arbre" }.to_owned(),
                    count,
                    area,
                    seed: 650 + k as u64,
                    scale: [0.8, 1.6],
                    draw_distance: 2500.0,
                    cell_size: 128.0,
                    lod1_distance: None,
                    impostor_distance: None,
                    maille: false,
                    variants: 0,
                },
                Transform3d::from_xyz(center.x, 0.0, center.y),
            ))
            .id();
        entities.push(entity);
        placed += u64::from(count);
    }
    (entities, placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_is_the_same_on_both_sides_after_json() {
        let settings = LivingCity {
            size: [300.0, 300.0],
            ..LivingCity::default()
        };
        let text = serde_json::to_string(&settings).unwrap();
        let received: LivingCity = serde_json::from_str(&text).unwrap();
        let (a, b) = (
            LivingPlan::new(&settings).unwrap(),
            LivingPlan::new(&received).unwrap(),
        );
        assert_eq!(a.city.buildings, b.city.buildings);
        assert_eq!(a.shops, b.shops);
        assert_eq!(a.parked, b.parked);
        assert_eq!(a.spawn_point(), b.spawn_point());
        assert!(
            a.shops.len() == 40 && a.parked.len() > 10,
            "{}",
            a.parked.len()
        );
    }

    #[test]
    fn parked_cars_and_spawn_are_on_free_sidewalk() {
        let plan = LivingPlan::new(&LivingCity::default()).unwrap();
        let obstacles = plan.city.obstacles(&plan.kit);
        let points = plan
            .parked
            .iter()
            .map(|p| p.position)
            .chain([plan.spawn_point()]);
        for p in points {
            assert_eq!(plan.city.ground_height(p), SIDEWALK_HEIGHT, "{p}");
            assert!(!obstacles.iter().any(|o| o.contains(p, 0.3)), "{p}");
        }
    }

    /// Un joueur arrivait debout sur une voiture garée.
    #[cfg(feature = "play")]
    #[test]
    fn every_player_arrives_on_free_ground_near_a_car() {
        for seed in [65, 1, 2, 3] {
            let plan = LivingPlan::new(&LivingCity {
                seed,
                ..LivingCity::default()
            })
            .unwrap();
            let obstacles = plan.city.obstacles(&plan.kit);
            let base = plan.spawn_point();
            for index in 0..25 {
                // Le plan réseau a son `y` vers le nord (−z).
                let p = se_net::spawn_point(Vec2::new(base.x, -base.y), index);
                let p = Vec2::new(p.x, -p.y);
                assert_eq!(plan.city.ground_height(p), SIDEWALK_HEIGHT, "{seed} : {p}");
                assert!(
                    !obstacles.iter().any(|o| o.contains(p, 0.3)),
                    "{seed} : {p}"
                );
                let car = plan
                    .parked
                    .iter()
                    .map(|c| c.position.distance(p))
                    .fold(f32::MAX, f32::min);
                assert!((2.5..20.0).contains(&car), "{seed} : voiture à {car} m");
            }
        }
    }

    #[test]
    fn limits_are_explained() {
        let error = |s: LivingCity| s.validate().unwrap_err().to_string();
        let e = error(LivingCity {
            size: [5000.0, 300.0],
            ..LivingCity::default()
        });
        assert!(e.contains("5000") && e.contains("1000"), "{e}");
        let e = error(LivingCity {
            walkers: 1_000_000,
            ..LivingCity::default()
        });
        assert!(e.contains("walkers") && e.contains("10000"), "{e}");
    }
}
