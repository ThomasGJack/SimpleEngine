//! Végétation : placement procédural par règles (Poisson disk, pente, altitude, distance
//! aux routes et bâtiments, mélange d'espèces), pinceau (ajouter / retirer dans un rayon)
//! et fichier d'instances texte (`.seinstances`) pour les très grands nombres.

use std::collections::BTreeMap;

use bevy_ecs::prelude::Component;
use glam::{Vec2, Vec3};
use se_nav::{Footprint, Ground, Rng};
use serde::{Deserialize, Serialize};

use crate::{Kit, PieceKind, PopulateError};

/// Version du format `.seinstances`.
pub const INSTANCES_VERSION: u32 = 1;
/// Extension des fichiers d'instances.
pub const INSTANCES_EXTENSION: &str = "seinstances";

/// Composant des entités de végétation (retrouvées par le pinceau).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vegetation {
    /// Espèce.
    pub species: String,
}

/// Une espèce et ses règles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Species {
    /// Nom.
    pub name: String,
    /// Modèle `.glb`.
    pub model: String,
    /// Poids dans le mélange.
    pub weight: f32,
    /// Distance minimale aux autres plantes (m).
    pub spacing: f32,
    /// Échelle aléatoire `[min, max]`.
    pub scale: [f32; 2],
    /// Pente maximale (degrés).
    pub max_slope: f32,
    /// Altitude `[min, max]`.
    pub altitude: [f32; 2],
    /// Rayon d'obstacle pour la navigation (`None` : on marche à travers).
    pub obstacle_radius: Option<f32>,
}

impl Default for Species {
    fn default() -> Self {
        Self {
            name: String::new(),
            model: String::new(),
            weight: 1.0,
            spacing: 3.0,
            scale: [0.8, 1.2],
            max_slope: 30.0,
            altitude: [-1000.0, 10_000.0],
            obstacle_radius: None,
        }
    }
}

/// Espèces par défaut, d'après les pièces du kit (arbres, buissons, rochers).
#[must_use]
pub fn default_species(kit: &Kit) -> Vec<Species> {
    let mut out = Vec::new();
    for piece in &kit.pieces {
        let s = match piece.kind {
            PieceKind::Tree => Species {
                weight: if piece.id.contains("sapin") { 0.6 } else { 1.0 },
                spacing: 4.5,
                max_slope: 35.0,
                obstacle_radius: Some(0.35),
                ..Species::default()
            },
            PieceKind::Bush => Species {
                weight: 1.2,
                spacing: 2.0,
                ..Species::default()
            },
            PieceKind::Rock => Species {
                weight: 0.3,
                spacing: 3.0,
                max_slope: 60.0,
                obstacle_radius: Some(0.6),
                ..Species::default()
            },
            _ => continue,
        };
        out.push(Species {
            name: piece.id.clone(),
            model: piece.model.clone(),
            ..s
        });
    }
    out
}

/// Règles de placement procédural.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScatterRules {
    /// Espèces (mélange pondéré).
    pub species: Vec<Species>,
    /// Coin minimal `(x, z)` de la zone.
    pub min: [f32; 2],
    /// Coin maximal `(x, z)` de la zone.
    pub max: [f32; 2],
    /// Fraction des points Poisson gardés (0 à 1).
    pub density: f32,
    /// Distance minimale aux exclusions (routes, bâtiments).
    pub clearance: f32,
    /// Graine.
    pub seed: u64,
}

impl Default for ScatterRules {
    fn default() -> Self {
        Self {
            species: Vec::new(),
            min: [-20.0, -20.0],
            max: [20.0, 20.0],
            density: 0.7,
            clearance: 1.0,
            seed: 1,
        }
    }
}

/// Une plante placée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    /// Espèce.
    pub species: String,
    /// Position (au sol).
    pub position: Vec3,
    /// Lacet (degrés).
    pub yaw_degrees: f32,
    /// Échelle uniforme.
    pub scale: f32,
}

/// Index spatial des zones exclues (cases de 16 m).
pub struct Exclusions<'a> {
    items: &'a [Footprint],
    bins: BTreeMap<(i32, i32), Vec<usize>>,
    clearance: f32,
}

const BIN: f32 = 16.0;

impl<'a> Exclusions<'a> {
    /// Indexe `items` agrandis de `clearance`.
    #[must_use]
    pub fn new(items: &'a [Footprint], clearance: f32) -> Self {
        let mut bins: BTreeMap<(i32, i32), Vec<usize>> = BTreeMap::new();
        for (i, f) in items.iter().enumerate() {
            let (a, b) = f.aabb(clearance);
            for z in (a.y / BIN).floor() as i32..=(b.y / BIN).floor() as i32 {
                for x in (a.x / BIN).floor() as i32..=(b.x / BIN).floor() as i32 {
                    bins.entry((x, z)).or_default().push(i);
                }
            }
        }
        Self {
            items,
            bins,
            clearance,
        }
    }

    /// `true` si `p` est dans une zone exclue.
    #[must_use]
    pub fn hit(&self, p: Vec2) -> bool {
        let key = ((p.x / BIN).floor() as i32, (p.y / BIN).floor() as i32);
        self.bins.get(&key).is_some_and(|list| {
            list.iter()
                .any(|&i| self.items[i].contains(p, self.clearance))
        })
    }
}

/// Grille d'acceptation pour l'espacement entre plantes.
struct Spacing {
    cell: f32,
    max_spacing: f32,
    cells: BTreeMap<(i32, i32), Vec<(Vec2, f32)>>,
}

impl Spacing {
    fn new(max_spacing: f32) -> Self {
        Self {
            cell: max_spacing.max(0.5),
            max_spacing: max_spacing.max(0.5),
            cells: BTreeMap::new(),
        }
    }

    fn key(&self, p: Vec2) -> (i32, i32) {
        (
            (p.x / self.cell).floor() as i32,
            (p.y / self.cell).floor() as i32,
        )
    }

    fn free(&self, p: Vec2, spacing: f32) -> bool {
        let (cx, cz) = self.key(p);
        let r = (self.max_spacing.max(spacing) / self.cell).ceil() as i32;
        for z in cz - r..=cz + r {
            for x in cx - r..=cx + r {
                if let Some(list) = self.cells.get(&(x, z))
                    && list
                        .iter()
                        .any(|(q, s)| q.distance_squared(p) < s.max(spacing).powi(2))
                {
                    return false;
                }
            }
        }
        true
    }

    fn insert(&mut self, p: Vec2, spacing: f32) {
        let key = self.key(p);
        self.cells.entry(key).or_default().push((p, spacing));
    }
}

fn pick_species<'s>(species: &'s [Species], rng: &mut Rng) -> Option<&'s Species> {
    let total: f32 = species.iter().map(|s| s.weight.max(0.0)).sum();
    if total <= 0.0 {
        return None;
    }
    let mut t = rng.range(0.0, total);
    for s in species {
        t -= s.weight.max(0.0);
        if t < 0.0 {
            return Some(s);
        }
    }
    species.last()
}

fn accept(s: &Species, p: Vec2, ground: &dyn Ground, exclusions: &Exclusions<'_>) -> Option<f32> {
    if ground.is_blocked(p.x, p.y) || exclusions.hit(p) {
        return None;
    }
    let h = ground.height(p.x, p.y);
    if h < s.altitude[0] || h > s.altitude[1] || ground.slope_degrees(p.x, p.y) > s.max_slope {
        return None;
    }
    Some(h)
}

fn validate(species: &[Species]) -> Result<f32, PopulateError> {
    if species.is_empty() {
        return Err(PopulateError::InvalidParam(
            "aucune espèce : donnez au moins une espèce (nom, modèle, poids, espacement)".into(),
        ));
    }
    let min = species
        .iter()
        .map(|s| s.spacing)
        .fold(f32::INFINITY, f32::min);
    if min < 0.3 {
        return Err(PopulateError::InvalidParam(format!(
            "espacement {min} m trop petit (minimum 0,3 m)"
        )));
    }
    Ok(min)
}

/// Placement procédural : échantillonnage de Poisson (Bridson) à l'espacement de la plus
/// petite espèce, puis espèce tirée au poids et filtrée par ses règles. Déterministe.
///
/// # Errors
/// Aucune espèce, espacement trop petit, zone vide ou trop grande.
pub fn scatter(
    rules: &ScatterRules,
    ground: &dyn Ground,
    exclusions: &[Footprint],
) -> Result<Vec<Instance>, PopulateError> {
    let r = validate(&rules.species)?;
    let (min, max) = (Vec2::from(rules.min), Vec2::from(rules.max));
    let size = max - min;
    if !(size.x > 0.0 && size.y > 0.0) {
        return Err(PopulateError::InvalidParam(format!(
            "zone vide : min {:?}, max {:?}",
            rules.min, rules.max
        )));
    }
    if size.x * size.y / (r * r) > 4_000_000.0 {
        return Err(PopulateError::InvalidParam(format!(
            "zone de {:.0} × {:.0} m trop grande pour un espacement de {r} m (4 millions de points maximum)",
            size.x, size.y
        )));
    }
    let excl = Exclusions::new(exclusions, rules.clearance);
    let max_spacing = rules.species.iter().map(|s| s.spacing).fold(r, f32::max);
    let mut spacing = Spacing::new(max_spacing);
    let mut rng = Rng::new(rules.seed);
    // Bridson : grille de cellules r/√2, 30 essais autour de chaque point actif.
    let cell = r / std::f32::consts::SQRT_2;
    let (gw, gh) = (
        (size.x / cell).ceil() as usize + 1,
        (size.y / cell).ceil() as usize + 1,
    );
    let mut grid: Vec<Option<Vec2>> = vec![None; gw * gh];
    let gi = |p: Vec2| -> usize {
        let q = (p - min) / cell;
        (q.y as usize).min(gh - 1) * gw + (q.x as usize).min(gw - 1)
    };
    let first = min + Vec2::new(rng.next_f32(), rng.next_f32()) * size;
    let mut active = vec![first];
    grid[gi(first)] = Some(first);
    let mut points = vec![first];
    while !active.is_empty() {
        let k = rng.below(active.len());
        let base = active[k];
        let mut placed = false;
        for _ in 0..30 {
            let a = rng.range(0.0, std::f32::consts::TAU);
            let d = rng.range(r, 2.0 * r);
            let p = base + Vec2::new(a.cos(), a.sin()) * d;
            if p.x < min.x || p.y < min.y || p.x >= max.x || p.y >= max.y {
                continue;
            }
            let q = ((p - min) / cell).as_ivec2();
            let mut ok = true;
            'n: for z in (q.y - 2).max(0)..=(q.y + 2).min(gh as i32 - 1) {
                for x in (q.x - 2).max(0)..=(q.x + 2).min(gw as i32 - 1) {
                    if let Some(o) = grid[z as usize * gw + x as usize]
                        && o.distance_squared(p) < r * r
                    {
                        ok = false;
                        break 'n;
                    }
                }
            }
            if ok {
                grid[gi(p)] = Some(p);
                active.push(p);
                points.push(p);
                placed = true;
                break;
            }
        }
        if !placed {
            active.swap_remove(k);
        }
    }
    let mut out = Vec::new();
    for p in points {
        let keep = rng.chance(rules.density.clamp(0.0, 1.0));
        let Some(s) = pick_species(&rules.species, &mut rng) else {
            break;
        };
        let yaw = rng.range(0.0, 360.0);
        let scale = rng.range(s.scale[0], s.scale[1].max(s.scale[0]));
        if !keep || !spacing.free(p, s.spacing) {
            continue;
        }
        if let Some(h) = accept(s, p, ground, &excl) {
            spacing.insert(p, s.spacing);
            out.push(Instance {
                species: s.name.clone(),
                position: Vec3::new(p.x, h, p.y),
                yaw_degrees: yaw,
                scale,
            });
        }
    }
    Ok(out)
}

/// Plantes demandées au plus par un coup de pinceau.
const MAX_BRUSH_PLANTS: f32 = 200_000.0;
/// Essais ratés d'affilée au bout desquels le disque est considéré comme plein.
const BRUSH_FULL_AFTER: usize = 5_000;

/// Coup de pinceau : disque `(center, radius)` et densité.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    /// Centre `(x, z)`.
    pub center: Vec2,
    /// Rayon (m).
    pub radius: f32,
    /// Plantes pour 100 m².
    pub per_100m2: f32,
}

/// Pinceau « ajouter » : environ `per_100m2` plantes pour 100 m² dans le disque
/// `(center, radius)`, en respectant l'espacement avec `existing` et les règles.
///
/// # Errors
/// Espèces invalides, rayon ou densité négatifs, ou plus de 200 000 plantes demandées.
pub fn brush_add(
    species: &[Species],
    ground: &dyn Ground,
    existing: &[Instance],
    exclusions: &[Footprint],
    brush: Brush,
    rng: &mut Rng,
) -> Result<Vec<Instance>, PopulateError> {
    let Brush {
        center,
        radius,
        per_100m2,
    } = brush;
    validate(species)?;
    if !(radius > 0.0 && radius <= 500.0 && per_100m2 >= 0.0) {
        return Err(PopulateError::InvalidParam(format!(
            "rayon {radius} m (0 à 500) ou densité {per_100m2} invalides"
        )));
    }
    let wanted = (std::f32::consts::PI * radius * radius / 100.0 * per_100m2).round();
    if wanted > MAX_BRUSH_PLANTS {
        return Err(PopulateError::InvalidParam(format!(
            "densité {per_100m2} sur un rayon de {radius} m : {wanted:.0} plantes demandées, {MAX_BRUSH_PLANTS} au plus par coup de pinceau"
        )));
    }
    let target = wanted as usize;
    let excl = Exclusions::new(exclusions, 0.5);
    let max_spacing = species.iter().map(|s| s.spacing).fold(0.5, f32::max);
    let mut spacing = Spacing::new(max_spacing);
    let lookup: BTreeMap<&str, f32> = species
        .iter()
        .map(|s| (s.name.as_str(), s.spacing))
        .collect();
    for i in existing {
        let p = Vec2::new(i.position.x, i.position.z);
        if p.distance(center) <= radius + max_spacing * 2.0 {
            spacing.insert(p, lookup.get(i.species.as_str()).copied().unwrap_or(1.0));
        }
    }
    let mut out = Vec::new();
    let mut attempts = 0;
    let mut missed = 0;
    while out.len() < target && attempts < target * 30 + 30 && missed < BRUSH_FULL_AFTER {
        attempts += 1;
        missed += 1;
        let a = rng.range(0.0, std::f32::consts::TAU);
        let p = center + Vec2::new(a.cos(), a.sin()) * radius * rng.next_f32().sqrt();
        let Some(s) = pick_species(species, rng) else {
            break;
        };
        if !spacing.free(p, s.spacing) {
            continue;
        }
        if let Some(h) = accept(s, p, ground, &excl) {
            missed = 0;
            spacing.insert(p, s.spacing);
            out.push(Instance {
                species: s.name.clone(),
                position: Vec3::new(p.x, h, p.y),
                yaw_degrees: rng.range(0.0, 360.0),
                scale: rng.range(s.scale[0], s.scale[1].max(s.scale[0])),
            });
        }
    }
    Ok(out)
}

/// Pinceau « retirer » : indices des plantes dans le disque `(center, radius)`
/// (`species` : seulement cette espèce).
#[must_use]
pub fn brush_remove(
    instances: &[Instance],
    center: Vec2,
    radius: f32,
    species: Option<&str>,
) -> Vec<usize> {
    instances
        .iter()
        .enumerate()
        .filter(|(_, i)| {
            Vec2::new(i.position.x, i.position.z).distance(center) <= radius
                && species.is_none_or(|s| s == i.species)
        })
        .map(|(k, _)| k)
        .collect()
}

/// Fichier d'instances `.seinstances` (JSON) : une liste compacte par espèce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstancesFile {
    /// Version du format.
    pub version: u32,
    /// Groupes par espèce.
    pub groups: Vec<InstanceGroup>,
}

/// Instances d'une espèce : `[x, y, z, lacet°, échelle]` chacune.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceGroup {
    /// Espèce.
    pub species: String,
    /// Modèle `.glb`.
    pub model: String,
    /// Instances.
    pub instances: Vec<[f32; 5]>,
}

impl InstancesFile {
    /// Regroupe des instances par espèce (modèles pris dans `species`).
    #[must_use]
    pub fn from_instances(instances: &[Instance], species: &[Species]) -> Self {
        let mut groups: BTreeMap<&str, Vec<[f32; 5]>> = BTreeMap::new();
        for i in instances {
            groups.entry(i.species.as_str()).or_default().push([
                i.position.x,
                i.position.y,
                i.position.z,
                i.yaw_degrees,
                i.scale,
            ]);
        }
        Self {
            version: INSTANCES_VERSION,
            groups: groups
                .into_iter()
                .map(|(name, instances)| InstanceGroup {
                    species: name.to_owned(),
                    model: species
                        .iter()
                        .find(|s| s.name == name)
                        .map(|s| s.model.clone())
                        .unwrap_or_default(),
                    instances,
                })
                .collect(),
        }
    }

    /// Toutes les instances.
    #[must_use]
    pub fn instances(&self) -> Vec<Instance> {
        self.groups
            .iter()
            .flat_map(|g| {
                g.instances.iter().map(|v| Instance {
                    species: g.species.clone(),
                    position: Vec3::new(v[0], v[1], v[2]),
                    yaw_degrees: v[3],
                    scale: v[4],
                })
            })
            .collect()
    }

    /// JSON (une instance par ligne, lisible et compact).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Lecture.
    ///
    /// # Errors
    /// JSON invalide ou mauvaise version.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, PopulateError> {
        let file: Self = serde_json::from_str(text).map_err(|e| PopulateError::InvalidFile {
            path: origin.to_owned(),
            reason: e.to_string(),
        })?;
        if file.version != INSTANCES_VERSION {
            return Err(PopulateError::Version {
                path: origin.to_owned(),
                found: file.version,
                expected: INSTANCES_VERSION,
            });
        }
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::default_kit;
    use se_nav::{FlatGround, HeightGrid};

    fn rules() -> ScatterRules {
        ScatterRules {
            species: default_species(&default_kit()),
            min: [0.0, 0.0],
            max: [60.0, 60.0],
            density: 1.0,
            clearance: 1.0,
            seed: 5,
        }
    }

    fn min_gap_ok(instances: &[Instance], species: &[Species]) -> bool {
        let sp = |n: &str| {
            species
                .iter()
                .find(|s| s.name == n)
                .map_or(0.0, |s| s.spacing)
        };
        instances.iter().enumerate().all(|(i, a)| {
            instances[i + 1..].iter().all(|b| {
                a.position.distance(b.position) + 1e-3 >= sp(&a.species).max(sp(&b.species))
            })
        })
    }

    #[test]
    fn scatter_is_deterministic_spaced_mixed_and_respects_exclusions() {
        let road = Footprint::rect(Vec2::new(30.0, 30.0), Vec2::new(30.0, 4.0));
        let a = scatter(&rules(), &FlatGround::new(0.0), &[road]).unwrap();
        let b = scatter(&rules(), &FlatGround::new(0.0), &[road]).unwrap();
        assert_eq!(a, b);
        assert!(a.len() > 100, "{}", a.len());
        assert!(min_gap_ok(&a, &rules().species));
        assert!(
            a.iter().all(|i| (i.position.z - 30.0).abs() > 5.0),
            "route exclue (+1 m)"
        );
        let kinds: std::collections::BTreeSet<&str> =
            a.iter().map(|i| i.species.as_str()).collect();
        assert!(kinds.len() >= 4, "{kinds:?}");
        let other = scatter(
            &ScatterRules { seed: 6, ..rules() },
            &FlatGround::new(0.0),
            &[],
        )
        .unwrap();
        assert_ne!(a, other);
    }

    #[test]
    fn slope_and_altitude_rules_filter_points() {
        // Colline : y = x (45°) à gauche, plat à droite.
        let g = HeightGrid::from_fn(
            Vec2::ZERO,
            1.0,
            61,
            61,
            |x, _| if x < 30.0 { x } else { 30.0 },
        );
        let mut r = rules();
        for s in &mut r.species {
            s.max_slope = 20.0;
        }
        let a = scatter(&r, &g, &[]).unwrap();
        assert!(
            a.iter().all(|i| i.position.x > 29.0),
            "pas de plante sur la pente"
        );
        let mut r = rules();
        for s in &mut r.species {
            s.altitude = [10.0, 20.0];
        }
        let b = scatter(&r, &g, &[]).unwrap();
        assert!(!b.is_empty() && b.iter().all(|i| (10.0..=20.0).contains(&i.position.y)));
    }

    #[test]
    fn brush_adds_with_spacing_and_removes_in_radius_and_file_roundtrips() {
        let species = default_species(&default_kit());
        let mut rng = Rng::new(9);
        let g = FlatGround::new(0.0);
        let brush = Brush {
            center: Vec2::ZERO,
            radius: 10.0,
            per_100m2: 6.0,
        };
        let first = brush_add(&species, &g, &[], &[], brush, &mut rng).unwrap();
        assert!(first.len() > 5 && first.iter().all(|i| i.position.length() <= 10.0 + 1e-3));
        let more = brush_add(&species, &g, &first, &[], brush, &mut rng).unwrap();
        let mut all = first.clone();
        all.extend(more);
        assert!(min_gap_ok(&all, &species));
        let gone = brush_remove(&all, Vec2::new(5.0, 0.0), 4.0, None);
        assert!(gone.iter().all(|&k| {
            Vec2::new(all[k].position.x, all[k].position.z).distance(Vec2::new(5.0, 0.0)) <= 4.0
        }));
        let file = InstancesFile::from_instances(&all, &species);
        let text = file.to_json();
        let back = InstancesFile::from_json(&text, "foret.seinstances").unwrap();
        assert_eq!(back.instances().len(), all.len());
        assert!(back.groups.iter().all(|g| g.model.ends_with(".glb")));
        let err = brush_add(&[], &g, &[], &[], brush, &mut rng).unwrap_err();
        assert!(err.to_string().contains("aucune espèce"));
    }

    #[test]
    fn a_full_disc_or_an_absurd_density_stops_quickly() {
        let species = default_species(&default_kit());
        let g = FlatGround::new(0.0);
        let mut rng = Rng::new(3);
        let mut brush = Brush {
            center: Vec2::ZERO,
            radius: 1.0,
            per_100m2: 3.0e6,
        };
        let start = std::time::Instant::now();
        let planted = brush_add(&species, &g, &[], &[], brush, &mut rng).unwrap();
        assert!(!planted.is_empty() && planted.len() < 100);
        assert!(start.elapsed().as_secs() < 5);
        for per_100m2 in [3.0e9, f32::MAX, f32::INFINITY, f32::NAN] {
            brush.per_100m2 = per_100m2;
            let err = brush_add(&species, &g, &[], &[], brush, &mut rng).unwrap_err();
            assert!(err.to_string().contains("densité"), "{err}");
        }
    }
}
