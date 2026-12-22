//! Sol et murs de la ville, partagés par le serveur et la prédiction des clients.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use glam::{Vec2, Vec3};
use se_nav::{Footprint, ObstacleShape};
use se_net::WalkRule;
use se_populate::{Rect, SIDEWALK_HEIGHT};

use crate::LivingPlan;

/// Côté des cases de recherche (m).
const CELL: f32 = 16.0;
/// Plus grand rayon de recherche (m) : les murs sont rangés dans toutes les cases à cette
/// distance, une seule case suffit donc à la lecture.
const MAX_RADIUS: f32 = 3.0;
/// Rayon d'un joueur à pied (m).
pub const PLAYER_RADIUS: f32 = 0.35;
/// Distance (m) au-delà du bord de la ville où les joueurs sont arrêtés (avant la forêt).
const EDGE: f32 = 30.0;

/// Demi-tailles (largeur, longueur) de la carrosserie d'une voiture (m).
const CAR_BODY: Vec2 = Vec2::new(0.95, 2.2);

type Grid = HashMap<(i32, i32), Vec<u32>>;

/// Sol de la ville : chaussée à 0, trottoirs à [`SIDEWALK_HEIGHT`], murs des bâtiments,
/// lampadaires et troncs.
#[derive(Debug, Clone)]
pub struct CityGround {
    blocks: Vec<Rect>,
    block_grid: Grid,
    walls: Vec<Footprint>,
    wall_grid: Grid,
    /// Hauteur de chaque bâtiment ; les `heights.len()` premiers murs sont des bâtiments.
    heights: Vec<f32>,
    limits: Rect,
    /// Voitures garées et vides (centre, avant), que les joueurs à pied ne traversent pas.
    cars: Arc<RwLock<Vec<[f32; 4]>>>,
}

fn key(p: Vec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

fn insert(grid: &mut Grid, index: u32, min: Vec2, max: Vec2) {
    let (a, b) = (key(min), key(max));
    for x in a.0..=b.0 {
        for z in a.1..=b.1 {
            grid.entry((x, z)).or_default().push(index);
        }
    }
}

/// Repousse un disque hors d'une empreinte alignée sur les axes (celles de la ville le sont).
fn push_out_of(wall: &Footprint, center: Vec2, radius: f32) -> Vec2 {
    let d = center - wall.center;
    match wall.shape {
        ObstacleShape::Circle { radius: r } => {
            let reach = r + radius;
            if d.length_squared() >= reach * reach {
                return center;
            }
            wall.center + d.normalize_or(Vec2::X) * reach
        }
        ObstacleShape::Box { half_extents } => {
            let half = Vec2::from(half_extents);
            let nearest = d.clamp(-half, half);
            let out = d - nearest;
            if out != Vec2::ZERO {
                if out.length_squared() >= radius * radius {
                    return center;
                }
                return wall.center + nearest + out.normalize_or_zero() * radius;
            }
            // Centre dans le bâtiment : sortie par la face la plus proche.
            let depth = half - d.abs();
            let sign = Vec2::new(1.0f32.copysign(d.x), 1.0f32.copysign(d.y));
            if depth.x < depth.y {
                Vec2::new(wall.center.x + sign.x * (half.x + radius), center.y)
            } else {
                Vec2::new(center.x, wall.center.y + sign.y * (half.y + radius))
            }
        }
    }
}

impl CityGround {
    /// Sol et murs du plan.
    #[must_use]
    pub fn new(plan: &LivingPlan) -> Self {
        let blocks: Vec<Rect> = plan.city.blocks.iter().map(|b| b.rect).collect();
        let mut block_grid = Grid::new();
        for (i, b) in blocks.iter().enumerate() {
            insert(&mut block_grid, i as u32, b.min, b.max);
        }
        // `City::obstacles` : les bâtiments d'abord, puis le décor solide.
        let walls = plan.city.obstacles(&plan.kit);
        let mut wall_grid = Grid::new();
        for (i, w) in walls.iter().enumerate() {
            let (min, max) = w.aabb(MAX_RADIUS);
            insert(&mut wall_grid, i as u32, min, max);
        }
        let heights = plan
            .city
            .buildings
            .iter()
            .map(|b| b.height(&plan.kit) + if b.gable_roof { 2.5 } else { 0.5 })
            .collect();
        let b = plan.city.bounds;
        Self {
            blocks,
            block_grid,
            walls,
            wall_grid,
            heights,
            limits: Rect::new(b.min - Vec2::splat(EDGE), b.max + Vec2::splat(EDGE)),
            cars: Arc::default(),
        }
    }

    /// Hauteur du sol en `(x, z)`.
    #[must_use]
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let p = Vec2::new(x, z);
        let on_block = self
            .block_grid
            .get(&key(p))
            .is_some_and(|ids| ids.iter().any(|i| self.blocks[*i as usize].contains(p)));
        if on_block { SIDEWALK_HEIGHT } else { 0.0 }
    }

    /// Centre `(x, z)` d'un disque de `radius` m (3 m au plus) repoussé hors des murs et
    /// gardé dans les limites de la ville.
    #[must_use]
    pub fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
        let radius = radius.min(MAX_RADIUS);
        let mut p = center.clamp(self.limits.min, self.limits.max);
        // Un coin entre deux murs demande quelques passes.
        for _ in 0..4 {
            let before = p;
            if let Some(ids) = self.wall_grid.get(&key(p)) {
                for i in ids {
                    p = push_out_of(&self.walls[*i as usize], p, radius);
                }
            }
            if p == before {
                break;
            }
        }
        p
    }

    /// `true` si un disque de `radius` m en `p` touche un mur (à 1 cm près).
    fn blocked(&self, p: Vec2, radius: f32) -> bool {
        self.wall_grid.get(&key(p)).is_some_and(|ids| {
            ids.iter().any(|i| {
                let out = push_out_of(&self.walls[*i as usize], p, radius);
                out.distance_squared(p) > 1e-4
            })
        })
    }

    /// Voitures garées et vides du moment : `[x, z, avant x, avant z]`. Le serveur les
    /// envoie à chaque changement ([`crate::PARKED_MESSAGE_KIND`]).
    pub fn set_parked_cars(&self, cars: Vec<[f32; 4]>) {
        *self.cars.write().unwrap_or_else(PoisonError::into_inner) = cars;
    }

    /// Voitures données à [`Self::set_parked_cars`].
    #[must_use]
    pub fn parked_cars(&self) -> Vec<[f32; 4]> {
        self.cars
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Repousse un joueur à pied hors des voitures garées.
    fn push_out_of_cars(&self, mut p: Vec2, radius: f32) -> Vec2 {
        let cars = self.cars.read().unwrap_or_else(PoisonError::into_inner);
        for [x, z, fx, fz] in cars.iter().copied() {
            let (center, forward) = (Vec2::new(x, z), Vec2::new(fx, fz));
            let d = p - center;
            if d.length_squared() > (CAR_BODY.length() + radius).powi(2) {
                continue;
            }
            let side = Vec2::new(-forward.y, forward.x);
            let body = Footprint::rect(Vec2::ZERO, CAR_BODY);
            let local = Vec2::new(d.dot(side), d.dot(forward));
            let out = push_out_of(&body, local, radius);
            if out != local {
                p = center + side * out.x + forward * out.y;
            }
        }
        p
    }

    /// Règle de marche des joueurs, dans le plan réseau `(x, −z)`. Dans un passage plus
    /// étroit que le joueur, il n'avance pas.
    #[must_use]
    pub fn walk_rule(self: &Arc<Self>) -> WalkRule {
        let ground = Arc::clone(self);
        Arc::new(move |from, to| {
            let p = ground.push_out(Vec2::new(to.x, -to.y), PLAYER_RADIUS);
            // Entre une voiture et un mur, le mur a le dernier mot.
            let p = ground.push_out(ground.push_out_of_cars(p, PLAYER_RADIUS), PLAYER_RADIUS);
            let stuck = ground.blocked(p, PLAYER_RADIUS)
                && !ground.blocked(Vec2::new(from.x, -from.y), PLAYER_RADIUS);
            if stuck { from } else { Vec2::new(p.x, -p.y) }
        })
    }

    /// Part (0 à 1) du segment `from` → `to` parcourue avant d'entrer dans un bâtiment : la
    /// caméra s'arrête devant les murs.
    #[must_use]
    pub fn free_fraction(&self, from: Vec3, to: Vec3) -> f32 {
        const STEPS: u32 = 32;
        let mut last = 0.0;
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let p = from.lerp(to, t);
            let at = Vec2::new(p.x, p.z);
            let inside = self.wall_grid.get(&key(at)).is_some_and(|ids| {
                ids.iter().any(|i| {
                    let i = *i as usize;
                    self.heights
                        .get(i)
                        .is_some_and(|h| p.y < *h && self.walls[i].contains(at, 0.4))
                })
            });
            if inside {
                return last;
            }
            last = t;
        }
        1.0
    }
}

/// Le même sol pour la navigation et pour les véhicules (types locaux imposés par Rust).
#[derive(Debug, Clone)]
pub(crate) struct SharedGround(pub Arc<CityGround>);

impl se_nav::Ground for SharedGround {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.0.height(x, z)
    }

    /// Bordures de 15 cm franchissables : pas de pente au bord des trottoirs.
    fn normal(&self, _x: f32, _z: f32) -> Vec3 {
        Vec3::Y
    }
}

impl se_vehicle::Ground for SharedGround {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.0.height(x, z)
    }

    fn normal(&self, _x: f32, _z: f32) -> Vec3 {
        Vec3::Y
    }

    fn water_level(&self, _x: f32, _z: f32) -> Option<f32> {
        None
    }

    fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
        self.0.push_out(center, radius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LivingCity;

    fn setup() -> (LivingPlan, Arc<CityGround>) {
        let plan = LivingPlan::new(&LivingCity {
            size: [300.0, 300.0],
            ..LivingCity::default()
        })
        .unwrap();
        let ground = Arc::new(CityGround::new(&plan));
        (plan, ground)
    }

    /// Devant la porte de chaque commerce, et le centre de son bâtiment.
    fn doors(plan: &LivingPlan) -> Vec<(Vec2, Vec2)> {
        plan.shops
            .iter()
            .map(|s| {
                let building = plan
                    .city
                    .buildings
                    .iter()
                    .min_by(|a, b| {
                        let d = |c: Vec2| c.distance_squared(s.door);
                        d(a.center).total_cmp(&d(b.center))
                    })
                    .unwrap();
                (s.door, building.center)
            })
            .collect()
    }

    #[test]
    fn walking_into_a_wall_slides_and_never_enters() {
        let (plan, ground) = setup();
        let rule = ground.walk_rule();
        let footprints = plan.city.building_footprints(&plan.kit);
        for (door, center) in doors(&plan) {
            // Pas de 20 cm vers le bâtiment, dans huit directions autour de la porte.
            for k in 0..8 {
                let turn = Vec2::from_angle(k as f32 * 0.4 - 1.4);
                let dir = turn.rotate((center - door).normalize());
                let mut p = Vec2::new(door.x, -door.y);
                for _ in 0..200 {
                    p = rule(p, p + Vec2::new(dir.x, -dir.y) * 0.2);
                    let at = Vec2::new(p.x, -p.y);
                    // `contains` agrandit la boîte sans arrondir ses coins : 0,24 = 0,35 / √2.
                    let inside = footprints.iter().any(|b| b.contains(at, 0.24));
                    assert!(!inside, "dans un mur : {at}");
                }
            }
        }
    }

    #[test]
    fn a_player_does_not_enter_a_parked_car() {
        let (plan, ground) = setup();
        let rule = ground.walk_rule();
        let spot = plan.parked[0];
        let (sin, cos) = spot.yaw.sin_cos();
        let forward = Vec2::new(-sin, -cos);
        ground.set_parked_cars(vec![[
            spot.position.x,
            spot.position.y,
            forward.x,
            forward.y,
        ]]);
        for k in 0..16 {
            let dir = Vec2::from_angle(k as f32 * 0.4);
            let mut p = spot.position - dir * 4.0;
            for _ in 0..60 {
                let to = rule(
                    Vec2::new(p.x, -p.y),
                    Vec2::new(p.x + dir.x * 0.2, -p.y - dir.y * 0.2),
                );
                p = Vec2::new(to.x, -to.y);
                let d = p - spot.position;
                assert!(
                    d.dot(forward).abs() > CAR_BODY.y + 0.2
                        || d.perp_dot(forward).abs() > CAR_BODY.x + 0.2,
                    "dans la voiture : {d}"
                );
            }
        }
    }

    #[test]
    fn heights_match_the_city_and_edges_hold() {
        let (plan, ground) = setup();
        for i in 0..2000 {
            let p = Vec2::new((i % 50) as f32 * 6.0 - 150.0, (i / 50) as f32 * 7.0 - 140.0);
            assert_eq!(ground.height(p.x, p.y), plan.city.ground_height(p), "{p}");
        }
        let far = ground.push_out(Vec2::new(5000.0, 0.0), 0.35);
        assert!(far.x <= plan.city.bounds.max.x + EDGE + 0.01, "{far}");
    }

    #[test]
    fn camera_stops_before_buildings() {
        let (plan, ground) = setup();
        let (door, center) = doors(&plan)[0];
        let eye = Vec3::new(center.x, 2.0, center.y);
        let from = Vec3::new(door.x, 1.5, door.y);
        let free = ground.free_fraction(from, eye);
        assert!(free < 1.0 && free > 0.0, "{free}");
        assert_eq!(
            ground.free_fraction(eye + Vec3::Y * 200.0, eye + Vec3::Y * 100.0),
            1.0,
            "au-dessus des toits"
        );
    }
}
