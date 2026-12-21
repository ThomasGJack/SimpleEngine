//! Sol et murs de la ville, partagés par le serveur et la prédiction des clients.

use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_nav::{Footprint, ObstacleShape};
use se_net::WalkRule;
use se_physics::{CollisionLayer, Physics3d, StaticCollider3d, StaticShape3d};
use se_populate::{Rect, SIDEWALK_HEIGHT};

use crate::{LivingCityError, LivingPlan};

/// Côté des cases de recherche (m).
const CELL: f32 = 16.0;
/// Plus grand rayon de recherche (m) : les murs sont rangés dans toutes les cases à cette
/// distance, une seule case suffit donc à la lecture.
const MAX_RADIUS: f32 = 3.0;
/// Rayon d'un joueur à pied (m).
pub const PLAYER_RADIUS: f32 = 0.35;
/// Distance (m) au-delà du bord de la ville où les joueurs sont arrêtés (avant la forêt).
const EDGE: f32 = 30.0;
/// Épaisseur et hauteur (m) du mur invisible au bord.
const EDGE_WALL: f32 = 4.0;
const EDGE_WALL_HEIGHT: f32 = 60.0;
/// Hauteur (m) des lampadaires et des troncs.
const POST_HEIGHT: f32 = 5.0;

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

    /// La ville en formes solides pour le monde physique commun (phase 114) : chaussée,
    /// trottoirs, bâtiments jusqu'au toit, poteaux et troncs, et le bord où l'on s'arrête.
    /// Le serveur et les clients en déduisent les mêmes, dans le même ordre.
    #[must_use]
    pub fn solids(&self) -> Vec<StaticCollider3d> {
        let slab = |center: Vec2, half: Vec2, bottom: f32, top: f32, layer| {
            StaticCollider3d::new(
                StaticShape3d::Box {
                    half_extents: Vec3::new(half.x, (top - bottom) * 0.5, half.y),
                },
                Vec3::new(center.x, (top + bottom) * 0.5, center.y),
                layer,
            )
        };
        let l = self.limits;
        let (center, half) = ((l.min + l.max) * 0.5, (l.max - l.min) * 0.5);
        let mut out = vec![slab(
            center,
            half + Vec2::splat(EDGE_WALL),
            -2.0,
            0.0,
            CollisionLayer::Terrain,
        )];
        for b in &self.blocks {
            let (center, half) = ((b.min + b.max) * 0.5, (b.max - b.min) * 0.5);
            out.push(slab(
                center,
                half,
                -1.0,
                SIDEWALK_HEIGHT,
                CollisionLayer::Terrain,
            ));
        }
        for (i, wall) in self.walls.iter().enumerate() {
            let top = self.heights.get(i).copied().unwrap_or(POST_HEIGHT);
            out.push(match wall.shape {
                ObstacleShape::Box { half_extents } => slab(
                    wall.center,
                    Vec2::from(half_extents),
                    -1.0,
                    top,
                    CollisionLayer::Building,
                ),
                ObstacleShape::Circle { radius } => StaticCollider3d::new(
                    StaticShape3d::Cylinder {
                        half_height: (top + 1.0) * 0.5,
                        radius,
                    },
                    Vec3::new(wall.center.x, (top - 1.0) * 0.5, wall.center.y),
                    CollisionLayer::Building,
                ),
            });
        }
        for side in [Vec2::X, Vec2::NEG_X, Vec2::Y, Vec2::NEG_Y] {
            let along = Vec2::new(side.y.abs(), side.x.abs());
            out.push(slab(
                center + side * (half + Vec2::splat(EDGE_WALL * 0.5)),
                side.abs() * EDGE_WALL * 0.5 + along * (half + Vec2::splat(EDGE_WALL)),
                -2.0,
                EDGE_WALL_HEIGHT,
                CollisionLayer::Building,
            ));
        }
        out
    }

    /// Pose [`CityGround::solids`] dans le monde physique, au nom de `owner`.
    ///
    /// # Errors
    /// Forme refusée par le monde physique.
    pub fn make_solid(&self, world: &mut World, owner: Entity) -> Result<(), LivingCityError> {
        let mut physics = world.get_resource_or_insert_with(Physics3d::default);
        physics.remove_statics(owner);
        for (key, solid) in self.solids().iter().enumerate() {
            physics
                .insert_static(owner, key as u64, solid)
                .map_err(|e| LivingCityError::Invalid(e.to_string()))?;
        }
        Ok(())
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

    /// Règle de marche des joueurs, dans le plan réseau `(x, −z)`. Dans un passage plus
    /// étroit que le joueur, il n'avance pas.
    #[must_use]
    pub fn walk_rule(self: &Arc<Self>) -> WalkRule {
        let ground = Arc::clone(self);
        Arc::new(move |from, to| {
            let p = ground.push_out(Vec2::new(to.x, -to.y), PLAYER_RADIUS);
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
    fn heights_match_the_city_and_edges_hold() {
        let (plan, ground) = setup();
        for i in 0..2000 {
            let p = Vec2::new((i % 50) as f32 * 6.0 - 150.0, (i / 50) as f32 * 7.0 - 140.0);
            assert_eq!(ground.height(p.x, p.y), plan.city.ground_height(p), "{p}");
        }
        let far = ground.push_out(Vec2::new(5000.0, 0.0), 0.35);
        assert!(far.x <= plan.city.bounds.max.x + EDGE + 0.01, "{far}");
    }

    /// Le monde physique et le sol de la ville disent la même chose : mêmes hauteurs, mêmes
    /// murs.
    #[test]
    fn solid_city_matches_its_ground() {
        let (plan, ground) = setup();
        let mut world = World::new();
        let owner = world.spawn_empty().id();
        ground.make_solid(&mut world, owner).unwrap();
        let mut physics = world.resource_mut::<Physics3d>();
        physics.refresh_queries();
        let filter = se_physics::QueryFilter3d::fixed();
        for i in 0..2000 {
            let p = Vec2::new((i % 50) as f32 * 6.0 - 150.0, (i / 50) as f32 * 7.0 - 140.0);
            let inside = ground.blocked(p, 0.05);
            let hit = physics
                .ground_below(Vec3::new(p.x, 200.0, p.y), 300.0, &filter)
                .expect("sol partout");
            assert_eq!(
                hit.layer == CollisionLayer::Building,
                inside,
                "{p} : {hit:?}"
            );
            if !inside {
                assert!((hit.point.y - ground.height(p.x, p.y)).abs() < 1e-3, "{p}");
            }
        }
        assert_eq!(physics.static_count(), ground.solids().len());
        assert!(plan.city.buildings.len() > 10);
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
