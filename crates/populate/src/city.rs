//! Villes procédurales : réseau de rues (grille déformée : espacements et largeurs
//! aléatoires, avenues), îlots, trottoirs, parcelles, bâtiments du kit, places, parcs,
//! lampadaires et arbres d'alignement. Tout est déterministe par graine.

use bevy_ecs::prelude::Component;
use glam::{Vec2, Vec3};
use se_ecs::SerializedComponents;
use se_nav::{FlatGround, Footprint, Ground, ObstacleShape, Rng};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::vegetation::{Instance, ScatterRules, Species, default_species, scatter};
use crate::{
    BuildingPlan, Kit, PieceKind, Placement, PopulateError, Side, Style, assemble_building,
};

/// Composant des entités générées par la ville (requêtes, suppression groupée).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CityPiece {
    /// Sorte : `building`, `wall`, `road`, `sidewalk`, `plaza`, `park`, `lamp`…
    pub kind: String,
    /// Numéro du bâtiment (pièces d'un bâtiment).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub building: Option<u32>,
}

/// Lieu remarquable (destination des foules) : place ou carrefour.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Landmark {
    /// `plaza` ou `crossroad`.
    pub kind: String,
}

/// Paramètres de génération.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CityParams {
    /// Graine.
    pub seed: u64,
    /// Taille `[x, z]` (m).
    pub size: [f32; 2],
    /// Centre `[x, z]`.
    pub center: [f32; 2],
    /// Taille moyenne d'un îlot (m).
    pub block_size: f32,
    /// Variation des espacements (0 à 0,45).
    pub jitter: f32,
    /// Largeur des rues (m).
    pub road_width: f32,
    /// Largeur des avenues (m).
    pub avenue_width: f32,
    /// Une avenue toutes les `avenue_every` rues.
    pub avenue_every: u32,
    /// Largeur des trottoirs (m).
    pub sidewalk: f32,
    /// Côté maximal d'une parcelle (m).
    pub max_parcel: f32,
    /// Recul des bâtiments dans leur parcelle (m).
    pub setback: f32,
    /// Fraction des parcelles bâties (0 à 1).
    pub density: f32,
    /// Étages `[min, max]` (le centre est plus haut).
    pub floors: [u32; 2],
    /// Part des îlots en places.
    pub plaza_ratio: f32,
    /// Part des îlots en parcs.
    pub park_ratio: f32,
    /// Style.
    pub style: Style,
    /// Densité de la végétation des parcs (0 à 1).
    pub vegetation: f32,
    /// Espacement des lampadaires (m, 0 = aucun).
    pub lamp_spacing: f32,
    /// Espacement des arbres d'alignement des avenues (m, 0 = aucun).
    pub street_tree_spacing: f32,
}

impl Default for CityParams {
    fn default() -> Self {
        Self {
            seed: 1,
            size: [300.0, 300.0],
            center: [0.0, 0.0],
            block_size: 70.0,
            jitter: 0.25,
            road_width: 8.0,
            avenue_width: 14.0,
            avenue_every: 3,
            sidewalk: 3.0,
            max_parcel: 26.0,
            setback: 1.5,
            density: 0.85,
            floors: [1, 5],
            plaza_ratio: 0.06,
            park_ratio: 0.08,
            style: Style::Mixed,
            vegetation: 0.6,
            lamp_spacing: 30.0,
            street_tree_spacing: 14.0,
        }
    }
}

/// Rectangle `(min, max)` du plan XZ.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Coin minimal.
    pub min: Vec2,
    /// Coin maximal.
    pub max: Vec2,
}

impl Rect {
    /// Rectangle.
    #[must_use]
    pub fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    /// Taille.
    #[must_use]
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    /// Centre.
    #[must_use]
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Rétréci de `d` sur chaque côté.
    #[must_use]
    pub fn shrink(&self, d: f32) -> Self {
        Self::new(self.min + Vec2::splat(d), self.max - Vec2::splat(d))
    }

    /// `true` si `p` est dedans.
    #[must_use]
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.min.x && p.y >= self.min.y && p.x <= self.max.x && p.y <= self.max.y
    }
}

/// Destination d'un îlot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    /// Parcelles bâties.
    Buildings,
    /// Place (fontaine, bancs, arbres).
    Plaza,
    /// Parc arboré.
    Park,
}

/// Îlot entre quatre rues.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    /// Emprise (trottoir compris).
    pub rect: Rect,
    /// Destination.
    pub kind: BlockKind,
}

/// Rue (rectangle de chaussée).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Road {
    /// Emprise.
    pub rect: Rect,
    /// Avenue ?
    pub avenue: bool,
}

/// Petit élément de décor (lampadaire, banc, fontaine, arbre, buisson…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    /// Pièce du kit (ou espèce de végétation).
    pub piece: String,
    /// Sorte (pour `CityPiece`).
    pub kind: String,
    /// Position au sol.
    pub position: Vec3,
    /// Lacet (degrés).
    pub yaw_degrees: f32,
    /// Échelle uniforme.
    pub scale: f32,
    /// Rayon d'obstacle pour la navigation.
    pub obstacle_radius: Option<f32>,
}

/// Ville générée (plan, sans entités).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct City {
    /// Paramètres.
    pub params: CityParams,
    /// Emprise totale.
    pub bounds: Rect,
    /// Rues.
    pub roads: Vec<Road>,
    /// Îlots.
    pub blocks: Vec<Block>,
    /// Bâtiments.
    pub buildings: Vec<BuildingPlan>,
    /// Décor.
    pub props: Vec<Prop>,
    /// Lieux remarquables : `(position, sorte)`.
    pub landmarks: Vec<(Vec2, String)>,
}

/// Hauteur des trottoirs, places et parcs (le dessus de la dalle).
pub const SIDEWALK_HEIGHT: f32 = 0.15;

fn lines(min: f32, max: f32, step: f32, jitter: f32, rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![min];
    let mut x = min;
    loop {
        x += step * (1.0 + rng.range(-jitter, jitter));
        if x > max - step * 0.5 {
            break;
        }
        out.push(x);
    }
    out.push(max);
    out
}

/// Découpe récursive d'un rectangle en parcelles de côté ≤ `max`.
fn split(rect: Rect, max: f32, rng: &mut Rng, out: &mut Vec<Rect>) {
    let s = rect.size();
    if s.x <= max && s.y <= max {
        out.push(rect);
        return;
    }
    let t = rng.range(0.4, 0.6);
    if s.x >= s.y {
        let x = rect.min.x + s.x * t;
        split(Rect::new(rect.min, Vec2::new(x, rect.max.y)), max, rng, out);
        split(Rect::new(Vec2::new(x, rect.min.y), rect.max), max, rng, out);
    } else {
        let z = rect.min.y + s.y * t;
        split(Rect::new(rect.min, Vec2::new(rect.max.x, z)), max, rng, out);
        split(Rect::new(Vec2::new(rect.min.x, z), rect.max), max, rng, out);
    }
}

const PALETTE: [[f32; 4]; 6] = [
    [1.0, 1.0, 1.0, 1.0],
    [1.0, 0.93, 0.82, 1.0],
    [0.9, 0.95, 1.0, 1.0],
    [1.0, 0.86, 0.8, 1.0],
    [0.93, 1.0, 0.88, 1.0],
    [0.95, 0.9, 1.0, 1.0],
];

impl City {
    /// Génère le plan d'une ville.
    ///
    /// # Errors
    /// Paramètres invalides (taille, largeurs, étages…).
    #[allow(clippy::too_many_lines)]
    pub fn generate(params: &CityParams, kit: &Kit) -> Result<Self, PopulateError> {
        let p = params;
        let bad = |m: String| Err(PopulateError::InvalidParam(m));
        if !(p.size[0] >= 40.0 && p.size[1] >= 40.0 && p.size[0] <= 8000.0 && p.size[1] <= 8000.0) {
            return bad(format!("taille {:?} : entre 40 et 8000 m par côté", p.size));
        }
        if !(p.block_size >= 20.0 && p.road_width >= 3.0 && p.avenue_width >= p.road_width) {
            return bad(format!(
                "block_size = {} (≥ 20), road_width = {} (≥ 3), avenue_width = {} (≥ road_width)",
                p.block_size, p.road_width, p.avenue_width
            ));
        }
        if p.floors[0] == 0 || p.floors[0] > p.floors[1] || p.floors[1] > 40 {
            return bad(format!("étages {:?} : 1 ≤ min ≤ max ≤ 40", p.floors));
        }
        if p.block_size < p.avenue_width + 2.0 * p.sidewalk + 2.0 * kit.grid {
            return bad(format!(
                "îlots de {} m trop petits pour des rues de {} m, des trottoirs de {} m et des bâtiments de {} m",
                p.block_size,
                p.avenue_width,
                p.sidewalk,
                2.0 * kit.grid
            ));
        }
        let mut rng = Rng::new(p.seed);
        let center = Vec2::from(p.center);
        let half = Vec2::from(p.size) * 0.5;
        let bounds = Rect::new(center - half, center + half);
        let jitter = p.jitter.clamp(0.0, 0.45);
        let xs = lines(bounds.min.x, bounds.max.x, p.block_size, jitter, &mut rng);
        let zs = lines(bounds.min.y, bounds.max.y, p.block_size, jitter, &mut rng);
        let every = p.avenue_every.max(1) as usize;
        let width = |i: usize, n: usize| {
            if i == 0 || i + 1 == n || i.is_multiple_of(every) {
                p.avenue_width
            } else {
                p.road_width
            }
        };
        let wx: Vec<f32> = (0..xs.len()).map(|i| width(i, xs.len())).collect();
        let wz: Vec<f32> = (0..zs.len()).map(|i| width(i, zs.len())).collect();
        let mut roads = Vec::new();
        for (i, &x) in xs.iter().enumerate() {
            roads.push(Road {
                rect: Rect::new(
                    Vec2::new(x - wx[i] * 0.5, bounds.min.y - wz[0] * 0.5),
                    Vec2::new(x + wx[i] * 0.5, bounds.max.y + wz[zs.len() - 1] * 0.5),
                ),
                avenue: wx[i] > p.road_width,
            });
        }
        for (j, &z) in zs.iter().enumerate() {
            roads.push(Road {
                rect: Rect::new(
                    Vec2::new(bounds.min.x - wx[0] * 0.5, z - wz[j] * 0.5),
                    Vec2::new(bounds.max.x + wx[xs.len() - 1] * 0.5, z + wz[j] * 0.5),
                ),
                avenue: wz[j] > p.road_width,
            });
        }
        // Îlots ; celui du centre est la grande place.
        let mut blocks = Vec::new();
        for j in 0..zs.len() - 1 {
            for i in 0..xs.len() - 1 {
                let rect = Rect::new(
                    Vec2::new(xs[i] + wx[i] * 0.5, zs[j] + wz[j] * 0.5),
                    Vec2::new(xs[i + 1] - wx[i + 1] * 0.5, zs[j + 1] - wz[j + 1] * 0.5),
                );
                let roll = rng.next_f32();
                let kind = if roll < p.plaza_ratio {
                    BlockKind::Plaza
                } else if roll < p.plaza_ratio + p.park_ratio {
                    BlockKind::Park
                } else {
                    BlockKind::Buildings
                };
                blocks.push(Block { rect, kind });
            }
        }
        if let Some(central) = blocks.iter_mut().min_by(|a, b| {
            a.rect
                .center()
                .distance(center)
                .total_cmp(&b.rect.center().distance(center))
        }) {
            central.kind = BlockKind::Plaza;
        }
        let radius = half.length().max(1.0);
        let mut city = Self {
            params: p.clone(),
            bounds,
            roads,
            blocks: blocks.clone(),
            buildings: Vec::new(),
            props: Vec::new(),
            landmarks: Vec::new(),
        };
        // Carrefours intérieurs : destinations des foules.
        for &x in &xs[1..xs.len() - 1] {
            for &z in &zs[1..zs.len() - 1] {
                city.landmarks
                    .push((Vec2::new(x, z), "crossroad".to_owned()));
            }
        }
        let species = default_species(kit);
        let mut block_rng = rng.fork(17);
        for (bi, block) in blocks.iter().enumerate() {
            let mut r = block_rng.fork(bi as u64);
            let inner = block.rect.shrink(p.sidewalk);
            match block.kind {
                BlockKind::Buildings => city.fill_buildings(kit, inner, center, radius, &mut r)?,
                BlockKind::Plaza => city.fill_plaza(inner, &mut r),
                BlockKind::Park => {
                    city.scatter_props(&species, inner.shrink(1.0), p.vegetation, &mut r, &[])?;
                }
            }
            city.street_furniture(block, &mut r);
        }
        Ok(city)
    }

    fn fill_buildings(
        &mut self,
        kit: &Kit,
        inner: Rect,
        center: Vec2,
        radius: f32,
        rng: &mut Rng,
    ) -> Result<(), PopulateError> {
        let p = self.params.clone();
        let mut parcels = Vec::new();
        split(
            inner,
            p.max_parcel.max(2.0 * kit.grid + 2.0 * p.setback),
            rng,
            &mut parcels,
        );
        let species = default_species(kit);
        for parcel in parcels {
            let eps = 0.01;
            let touching: Vec<Side> = Side::ALL
                .into_iter()
                .filter(|s| match s {
                    Side::West => (parcel.min.x - inner.min.x).abs() < eps,
                    Side::East => (parcel.max.x - inner.max.x).abs() < eps,
                    Side::South => (parcel.min.y - inner.min.y).abs() < eps,
                    Side::North => (parcel.max.y - inner.max.y).abs() < eps,
                })
                .collect();
            let garden = touching.is_empty() || !rng.chance(p.density);
            let door_side = touching
                .iter()
                .copied()
                .max_by(|a, b| {
                    let len = |s: &Side| {
                        if matches!(s, Side::North | Side::South) {
                            parcel.size().x
                        } else {
                            parcel.size().y
                        }
                    };
                    len(a).total_cmp(&len(b))
                })
                .unwrap_or(Side::South);
            let avail = parcel.size() - Vec2::splat(2.0 * p.setback);
            let cells = [
                ((avail.x / kit.grid).floor() as u32).min(8),
                ((avail.y / kit.grid).floor() as u32).min(8),
            ];
            if garden || cells[0] < 2 || cells[1] < 2 {
                let excl: Vec<Footprint> = Vec::new();
                self.scatter_props(&species, parcel.shrink(1.0), p.vegetation * 0.5, rng, &excl)?;
                continue;
            }
            let size = Vec2::new(cells[0] as f32, cells[1] as f32) * kit.grid;
            // Collé au recul côté rue, centré dans l'autre sens.
            let mut c = parcel.center();
            let n = door_side.normal();
            if n.x != 0.0 {
                c.x = if n.x > 0.0 {
                    parcel.max.x - p.setback - size.x * 0.5
                } else {
                    parcel.min.x + p.setback + size.x * 0.5
                };
            } else {
                c.y = if n.y > 0.0 {
                    parcel.max.y - p.setback - size.y * 0.5
                } else {
                    parcel.min.y + p.setback + size.y * 0.5
                };
            }
            let r = (c.distance(center) / radius).clamp(0.0, 1.0);
            let (fmin, fmax) = (p.floors[0] as f32, p.floors[1] as f32);
            let base = fmax - (fmax - fmin) * r * 1.3;
            let mut floors = (base * rng.range(0.7, 1.15)).round().clamp(fmin, fmax) as u32;
            let gable = match p.style {
                Style::Modern => false,
                Style::Village => true,
                Style::Mixed => r > 0.45 && rng.chance(0.8),
            };
            if gable {
                floors = floors.min(2);
            }
            self.buildings.push(BuildingPlan {
                center: c,
                cells,
                floors: floors.max(1),
                door_side,
                gable_roof: gable,
                brick: rng.chance(0.35),
                tint: PALETTE[rng.below(PALETTE.len())],
            });
        }
        Ok(())
    }

    fn fill_plaza(&mut self, inner: Rect, rng: &mut Rng) {
        let c = inner.center();
        self.landmarks.push((c, "plaza".to_owned()));
        self.props.push(Prop {
            piece: "fontaine".into(),
            kind: "fountain".into(),
            position: Vec3::new(c.x, SIDEWALK_HEIGHT, c.y),
            yaw_degrees: 0.0,
            scale: 1.0,
            obstacle_radius: Some(3.2),
        });
        // Bancs face à la fontaine, arbres aux coins.
        for k in 0..8 {
            let a = k as f32 / 8.0 * std::f32::consts::TAU;
            let d = Vec2::new(a.cos(), a.sin());
            let pos = c + d * 7.0;
            self.props.push(Prop {
                piece: "banc".into(),
                kind: "bench".into(),
                position: Vec3::new(pos.x, SIDEWALK_HEIGHT, pos.y),
                // Le dossier (+Z local) tourné vers l'extérieur.
                yaw_degrees: d.x.atan2(d.y).to_degrees(),
                scale: 1.0,
                obstacle_radius: Some(0.5),
            });
        }
        let s = inner.size();
        for (fx, fz) in [(0.15, 0.15), (0.85, 0.15), (0.15, 0.85), (0.85, 0.85)] {
            let pos = inner.min + Vec2::new(s.x * fx, s.y * fz);
            self.props.push(Prop {
                piece: "arbre".into(),
                kind: "tree".into(),
                position: Vec3::new(pos.x, SIDEWALK_HEIGHT, pos.y),
                yaw_degrees: rng.range(0.0, 360.0),
                scale: rng.range(1.1, 1.4),
                obstacle_radius: Some(0.35),
            });
        }
    }

    fn scatter_props(
        &mut self,
        species: &[Species],
        area: Rect,
        density: f32,
        rng: &mut Rng,
        exclusions: &[Footprint],
    ) -> Result<(), PopulateError> {
        let s = area.size();
        if s.x < 2.0 || s.y < 2.0 || density <= 0.0 {
            return Ok(());
        }
        let rules = ScatterRules {
            species: species.to_vec(),
            min: area.min.to_array(),
            max: area.max.to_array(),
            density: density.clamp(0.0, 1.0),
            clearance: 0.5,
            seed: rng.next_u64(),
        };
        let ground = FlatGround::new(SIDEWALK_HEIGHT);
        for i in scatter(&rules, &ground, exclusions)? {
            self.push_instance(&i, species);
        }
        Ok(())
    }

    fn push_instance(&mut self, i: &Instance, species: &[Species]) {
        let sp = species.iter().find(|s| s.name == i.species);
        self.props.push(Prop {
            piece: i.species.clone(),
            kind: "vegetation".into(),
            position: i.position,
            yaw_degrees: i.yaw_degrees,
            scale: i.scale,
            obstacle_radius: sp.and_then(|s| s.obstacle_radius).map(|r| r * i.scale),
        });
    }

    fn street_furniture(&mut self, block: &Block, rng: &mut Rng) {
        let p = &self.params;
        let r = block.rect;
        let (lamp, tree) = (p.lamp_spacing, p.street_tree_spacing);
        let avenue_side = |side: Side| {
            // L'îlot borde-t-il une avenue de ce côté ?
            let probe = r.center()
                + match side {
                    Side::North => Vec2::new(0.0, r.size().y * 0.5 + 1.0),
                    Side::South => Vec2::new(0.0, -r.size().y * 0.5 - 1.0),
                    Side::East => Vec2::new(r.size().x * 0.5 + 1.0, 0.0),
                    Side::West => Vec2::new(-r.size().x * 0.5 - 1.0, 0.0),
                };
            self.roads
                .iter()
                .any(|road| road.avenue && road.rect.contains(probe))
        };
        let mut props = Vec::new();
        for side in Side::ALL {
            let along_x = matches!(side, Side::North | Side::South);
            let len = if along_x { r.size().x } else { r.size().y };
            let edge_point = |t: f32, inset: f32| -> Vec2 {
                match side {
                    Side::North => Vec2::new(r.min.x + t, r.max.y - inset),
                    Side::South => Vec2::new(r.min.x + t, r.min.y + inset),
                    Side::East => Vec2::new(r.max.x - inset, r.min.y + t),
                    Side::West => Vec2::new(r.min.x + inset, r.min.y + t),
                }
            };
            if lamp > 1.0 {
                let n = (len / lamp).floor() as usize;
                for k in 0..n {
                    let pos = edge_point((k as f32 + 0.5) * len / n as f32, 0.5);
                    props.push(Prop {
                        piece: "lampadaire".into(),
                        kind: "lamp".into(),
                        position: Vec3::new(pos.x, SIDEWALK_HEIGHT, pos.y),
                        yaw_degrees: 0.0,
                        scale: 1.0,
                        obstacle_radius: Some(0.15),
                    });
                }
            }
            if tree > 1.0 && avenue_side(side) {
                let n = (len / tree).floor() as usize;
                for k in 1..n {
                    let pos = edge_point(k as f32 * len / n as f32, 0.9);
                    props.push(Prop {
                        piece: "arbre".into(),
                        kind: "tree".into(),
                        position: Vec3::new(pos.x, SIDEWALK_HEIGHT, pos.y),
                        yaw_degrees: rng.range(0.0, 360.0),
                        scale: rng.range(0.8, 1.1),
                        obstacle_radius: Some(0.3),
                    });
                }
            }
        }
        self.props.extend(props);
    }

    /// Obstacles pour le navmesh : bâtiments (rectangles) et décor solide (disques).
    #[must_use]
    pub fn obstacles(&self, kit: &Kit) -> Vec<Footprint> {
        let mut out: Vec<Footprint> = self
            .buildings
            .iter()
            .map(|b| Footprint::rect(b.center, b.half_extents(kit)))
            .collect();
        out.extend(self.props.iter().filter_map(|p| {
            p.obstacle_radius.map(|r| Footprint {
                center: Vec2::new(p.position.x, p.position.z),
                shape: ObstacleShape::Circle { radius: r },
                yaw: 0.0,
                vertical: None,
            })
        }));
        out
    }

    /// Empreintes des bâtiments seuls (rectangles).
    #[must_use]
    pub fn building_footprints(&self, kit: &Kit) -> Vec<Footprint> {
        self.buildings
            .iter()
            .map(|b| Footprint::rect(b.center, b.half_extents(kit)))
            .collect()
    }

    /// Points des rues et trottoirs (là où faire apparaître des PNJ).
    pub fn street_point(&self, rng: &mut Rng) -> Vec2 {
        let road = &self.roads[rng.below(self.roads.len())];
        let r = road.rect;
        let p = r.min + Vec2::new(rng.next_f32(), rng.next_f32()) * r.size();
        Vec2::new(
            p.x.clamp(self.bounds.min.x, self.bounds.max.x),
            p.y.clamp(self.bounds.min.y, self.bounds.max.y),
        )
    }

    /// Hauteur du sol de la ville en `p` (dalle des îlots, chaussée à 0).
    #[must_use]
    pub fn ground_height(&self, p: Vec2) -> f32 {
        if self.blocks.iter().any(|b| b.rect.contains(p)) {
            SIDEWALK_HEIGHT
        } else {
            0.0
        }
    }

    /// Entités de la ville (composants par nom) : sol, rues, îlots, bâtiments (une entité
    /// racine `NavObstacle` + ses pièces), décor, lieux remarquables, soleil.
    ///
    /// # Errors
    /// Pièce manquante dans le kit.
    pub fn entities(&self, kit: &Kit) -> Result<Vec<SerializedComponents>, PopulateError> {
        let mut out = Vec::new();
        let mut rng = Rng::new(self.params.seed ^ 0xC17E);
        let tr = |pos: Vec3, yaw: f32, scale: Vec3| json!({"translation": pos.to_array(), "rotation": [0.0, yaw, 0.0], "scale": scale.to_array()});
        let model = |m: &str, tint: [f32; 4]| json!({"model": m, "tint": tint});
        let mut push = |name: String, items: Vec<(&str, Value)>| {
            let mut c = SerializedComponents::new();
            c.insert("Name".into(), Value::String(name));
            for (k, v) in items {
                c.insert(k.into(), v);
            }
            out.push(c);
        };
        // Soleil.
        push(
            "soleil".into(),
            vec![(
                "DirectionalLight",
                json!({"direction": [-0.4, -1.0, -0.3], "intensity": 3.2, "ambient": [0.38, 0.4, 0.45], "shadows": true}),
            )],
        );
        let b = self.bounds;
        let margin = self.params.avenue_width * 2.0 + 20.0;
        let ground = kit.first(PieceKind::Ground)?;
        push(
            "sol".into(),
            vec![
                (
                    "Transform3d",
                    tr(
                        Vec3::new(b.center().x, -0.02, b.center().y),
                        0.0,
                        Vec3::new(b.size().x + margin * 2.0, 1.0, b.size().y + margin * 2.0),
                    ),
                ),
                ("Model3d", model(&ground.model, [1.0; 4])),
                ("CityPiece", json!({"kind": "ground"})),
            ],
        );
        let road = kit.first(PieceKind::Road)?;
        for (i, r) in self.roads.iter().enumerate() {
            let s = r.rect.size();
            push(
                format!("{} {i}", if r.avenue { "avenue" } else { "rue" }),
                vec![
                    (
                        "Transform3d",
                        tr(
                            Vec3::new(r.rect.center().x, 0.0, r.rect.center().y),
                            0.0,
                            Vec3::new(s.x, 1.0, s.y),
                        ),
                    ),
                    ("Model3d", model(&road.model, [1.0; 4])),
                    ("CityPiece", json!({"kind": "road"})),
                ],
            );
        }
        for (i, block) in self.blocks.iter().enumerate() {
            let (kind, name) = match block.kind {
                BlockKind::Buildings => (PieceKind::Sidewalk, "trottoir"),
                BlockKind::Plaza => (PieceKind::Plaza, "place"),
                BlockKind::Park => (PieceKind::Park, "parc"),
            };
            let piece = kit.first(kind)?;
            let s = block.rect.size();
            let y_scale = SIDEWALK_HEIGHT / piece.size[1].max(0.01);
            push(
                format!("{name} {i}"),
                vec![
                    (
                        "Transform3d",
                        tr(
                            Vec3::new(block.rect.center().x, 0.0, block.rect.center().y),
                            0.0,
                            Vec3::new(s.x, y_scale, s.y),
                        ),
                    ),
                    ("Model3d", model(&piece.model, [1.0; 4])),
                    ("CityPiece", json!({"kind": name})),
                ],
            );
        }
        for (i, plan) in self.buildings.iter().enumerate() {
            let id = i as u32;
            let h = plan.half_extents(kit);
            push(
                format!("bâtiment {i}"),
                vec![
                    (
                        "Transform3d",
                        tr(
                            Vec3::new(plan.center.x, SIDEWALK_HEIGHT, plan.center.y),
                            0.0,
                            Vec3::ONE,
                        ),
                    ),
                    (
                        "NavObstacle",
                        json!({"shape": {"box": {"half_extents": [h.x, h.y]}}}),
                    ),
                    ("CityPiece", json!({"kind": "building", "building": id})),
                ],
            );
            for piece in assemble_building(kit, plan, SIDEWALK_HEIGHT, &mut rng)? {
                push(
                    format!("bâtiment {i} / {}", piece.piece),
                    placement_components(&piece, id),
                );
            }
        }
        for prop in &self.props {
            let Some(piece) = kit.by_id(&prop.piece) else {
                return Err(kit.first(PieceKind::Barrier).err().unwrap_or_else(|| {
                    PopulateError::MissingPiece {
                        kind: prop.piece.clone(),
                        kit: kit.name.clone(),
                        available: kit
                            .pieces
                            .iter()
                            .map(|p| p.id.clone())
                            .collect::<Vec<_>>()
                            .join(", "),
                    }
                }));
            };
            let mut items = vec![
                (
                    "Transform3d",
                    tr(prop.position, prop.yaw_degrees, Vec3::splat(prop.scale)),
                ),
                ("Model3d", model(&piece.model, [1.0; 4])),
            ];
            if prop.kind == "vegetation" {
                items.push(("Vegetation", json!({"species": prop.piece})));
            } else {
                items.push(("CityPiece", json!({"kind": prop.kind})));
            }
            if let Some(r) = prop.obstacle_radius {
                // Rayon en unités locales (l'échelle de l'entité s'applique).
                items.push((
                    "NavObstacle",
                    json!({"shape": {"circle": {"radius": r / prop.scale.max(0.01)}}}),
                ));
            }
            push(prop.piece.clone(), items);
        }
        for (pos, kind) in &self.landmarks {
            push(
                if kind == "plaza" {
                    "place (lieu)".into()
                } else {
                    "carrefour".into()
                },
                vec![
                    (
                        "Transform3d",
                        tr(
                            Vec3::new(pos.x, self.ground_height(*pos), pos.y),
                            0.0,
                            Vec3::ONE,
                        ),
                    ),
                    ("Landmark", json!({"kind": kind})),
                ],
            );
        }
        Ok(out)
    }

    /// Résumé JSON (comptes) pour l'IA.
    #[must_use]
    pub fn summary(&self) -> Value {
        let count = |k: BlockKind| self.blocks.iter().filter(|b| b.kind == k).count();
        json!({
            "bounds": {"min": self.bounds.min.to_array(), "max": self.bounds.max.to_array()},
            "roads": self.roads.len(),
            "avenues": self.roads.iter().filter(|r| r.avenue).count(),
            "blocks": self.blocks.len(),
            "building_blocks": count(BlockKind::Buildings),
            "plazas": count(BlockKind::Plaza),
            "parks": count(BlockKind::Park),
            "buildings": self.buildings.len(),
            "floors_total": self.buildings.iter().map(|b| b.floors).sum::<u32>(),
            "props": self.props.len(),
            "landmarks": self.landmarks.len(),
        })
    }
}

/// Composants d'une pièce de kit posée.
#[must_use]
pub fn placement_components(piece: &Placement, building: u32) -> Vec<(&'static str, Value)> {
    vec![
        (
            "Transform3d",
            json!({"translation": piece.translation.to_array(), "rotation": [0.0, piece.yaw_degrees, 0.0], "scale": piece.scale.to_array()}),
        ),
        ("Model3d", json!({"model": piece.model, "tint": piece.tint})),
        (
            "CityPiece",
            json!({"kind": piece.kind.name(), "building": building}),
        ),
    ]
}

/// Sol plat de la ville (les dalles de 15 cm sont franchissables).
#[must_use]
pub fn city_ground() -> impl Ground {
    FlatGround::new(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_kit;

    fn params() -> CityParams {
        CityParams {
            seed: 3,
            size: [300.0, 240.0],
            ..CityParams::default()
        }
    }

    #[test]
    fn city_is_deterministic_and_buildings_stay_in_their_blocks() {
        let kit = default_kit();
        let a = City::generate(&params(), &kit).unwrap();
        let b = City::generate(&params(), &kit).unwrap();
        assert_eq!(a, b);
        let c = City::generate(
            &CityParams {
                seed: 4,
                ..params()
            },
            &kit,
        )
        .unwrap();
        assert_ne!(a.buildings, c.buildings);
        assert!(a.buildings.len() > 40, "{}", a.summary());
        assert!(a.blocks.iter().any(|b| b.kind == BlockKind::Plaza));
        assert!(a.roads.iter().any(|r| r.avenue));
        for plan in &a.buildings {
            let h = plan.half_extents(&kit);
            let block = a
                .blocks
                .iter()
                .find(|b| b.rect.contains(plan.center))
                .unwrap();
            let inner = block.rect.shrink(a.params.sidewalk - 0.01);
            assert!(
                inner.contains(plan.center - h) && inner.contains(plan.center + h),
                "{plan:?}"
            );
            // Aucun bâtiment sur une rue.
            for road in &a.roads {
                let r = road.rect;
                let overlap = plan.center.x - h.x < r.max.x
                    && plan.center.x + h.x > r.min.x
                    && plan.center.y - h.y < r.max.y
                    && plan.center.y + h.y > r.min.y;
                assert!(!overlap);
            }
        }
        // Les bâtiments ne se chevauchent pas.
        for (i, p) in a.buildings.iter().enumerate() {
            for q in &a.buildings[i + 1..] {
                let (hp, hq) = (p.half_extents(&kit), q.half_extents(&kit));
                let d = (p.center - q.center).abs();
                assert!(d.x >= hp.x + hq.x - 1e-3 || d.y >= hp.y + hq.y - 1e-3);
            }
        }
    }

    #[test]
    fn entities_are_valid_components_and_errors_are_readable() {
        let kit = default_kit();
        let city = City::generate(&params(), &kit).unwrap();
        let entities = city.entities(&kit).unwrap();
        let buildings = entities
            .iter()
            .filter(|e| {
                e.contains_key("NavObstacle")
                    && e.get("CityPiece").is_some_and(|c| c["kind"] == "building")
            })
            .count();
        assert_eq!(buildings, city.buildings.len());
        assert!(entities.iter().any(|e| e.contains_key("Landmark")));
        assert!(entities.iter().any(|e| e.contains_key("DirectionalLight")));
        let err = City::generate(
            &CityParams {
                size: [10.0, 10.0],
                ..params()
            },
            &kit,
        )
        .unwrap_err();
        assert!(err.to_string().contains("entre 40 et 8000"), "{err}");
        let err = City::generate(
            &CityParams {
                block_size: 25.0,
                ..params()
            },
            &kit,
        )
        .unwrap_err();
        assert!(err.to_string().contains("trop petits"), "{err}");
    }
}
