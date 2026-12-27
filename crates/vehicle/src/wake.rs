//! Sillage (phase 168) : les vagues d'une coque qui avance, d'après la seule relation de
//! dispersion de l'eau profonde (`ω² = g k`). Une onde plane reste immobile vue du bateau si
//! `k = g / (V cos θ)²` ; leur somme sur toutes les directions θ donne l'image de Kelvin et
//! son ouverture de 19,5°, sans qu'aucun angle ne soit écrit ici.

use std::sync::{Arc, OnceLock};

use glam::{Quat, Vec2, Vec3};
use se_core::FixedStep;
use se_ecs::prelude::*;
use se_ecs::{Transform3d, Wake};

use crate::components::Vehicle;
use crate::ground::Ground;
use crate::machine::{Core, WATER_DENSITY};
use crate::params::VehicleParams;
use crate::physics::GRAVITY;
use crate::solid::WorldGround;

/// Colonnes de la table : distance derrière la coque.
pub const COLUMNS: usize = 384;
/// Lignes : distance de côté.
pub const ROWS: usize = 128;
/// Couches : longueur de la coque face à sa vague.
pub const LAYERS: usize = 8;
/// Étendue des couches lentes derrière la coque et de côté, en unités de `V² / g` ; voir
/// [`zoom`] pour les autres.
pub const EXTENT: Vec2 = Vec2::new(96.0, 40.0);
/// Une coque rapide lève surtout des vagues courtes face à `V² / g` : sa couche couvre moins
/// d'eau, plus finement. Couche `l` : `EXTENT` × `min(1, ZOOM / 2^l)`.
pub const ZOOM: f32 = 10.0;
/// Rapport largeur / longueur de la coque de la table.
const SLENDER: f32 = 0.3;
/// Sous cette vitesse (m/s), pas de sillage.
const SLOWEST: f32 = 0.7;

/// Taille d'une coque dans une couche : demi-étendue (écart type) × `g / V²`.
#[must_use]
pub fn layer_size(layer: usize) -> f32 {
    4.0 * 0.5f32.powi(layer as i32)
}

/// Couche (fractionnaire) d'une coque de longueur `length` à la vitesse `speed`.
#[must_use]
pub fn layer_of(speed: f32, length: f32) -> f32 {
    let size = length / 12f32.sqrt() * GRAVITY / (speed * speed).max(1e-3);
    (4.0 / size).log2().clamp(0.0, (LAYERS - 1) as f32)
}

/// Part de [`EXTENT`] couverte par une couche.
#[must_use]
pub fn zoom(layer: usize) -> f32 {
    (ZOOM * 0.5f32.powi(layer as i32)).min(1.0)
}

/// Hauteur sans unité du sillage au point `p` (derrière, de côté ; unité `V² / g`) d'une
/// coque de taille `size`, sur `steps` directions. La hauteur réelle est
/// [`amplitude`] fois cette valeur.
#[must_use]
pub fn kelvin(p: Vec2, size: f32, steps: usize) -> f32 {
    let mut sum = 0.0f64;
    let mut each = |k: f64, cos: f64, sin: f64, weight: f64| {
        sum += weight * (k * (f64::from(p.x) * cos + f64::from(p.y) * sin)).sin();
    };
    directions(size, steps, &mut each);
    sum as f32
}

/// Ondes immobiles vues de la coque : nombre d'onde, direction, poids. La pression d'une
/// coque étalée entretient mal les ondes plus courtes qu'elle, sans les supprimer : l'étrave et
/// la poupe restent nettes ; celles de moins de trois
/// cases de la table ne sont pas comptées.
fn directions(size: f32, steps: usize, each: &mut impl FnMut(f64, f64, f64, f64)) {
    // t = tan θ : la phase y varie presque uniformément.
    let shortest = (7.8 / f64::from(size / layer_size(0) * ZOOM).min(1.0) - 1.0).sqrt();
    let widest = 1.3 * shortest;
    let step = 2.0 * widest / steps as f64;
    let (long, wide) = (f64::from(size), f64::from(size * SLENDER));
    for i in 0..steps {
        let t = (i as f64 + 0.5) * step - widest;
        let k = 1.0 + t * t;
        let cos = k.sqrt().recip();
        let sin = t * cos;
        let spread = k * k * ((long * cos).powi(2) + (wide * sin).powi(2));
        let ripple = (t / shortest).powi(6);
        // sec⁴ θ dθ = k dt.
        each(
            k,
            cos,
            sin,
            k * (-ripple).exp() / (1.0 + 0.5 * spread) * step,
        );
    }
}

/// Hauteur (m) qui correspond à 1 dans la table, pour une coque qui déplace `volume` m³ à
/// `speed` m/s : théorie linéaire, `V k₀² / π`.
#[must_use]
pub fn amplitude(volume: f32, speed: f32) -> f32 {
    let k = GRAVITY / (speed * speed).max(1e-3);
    volume * k * k / std::f32::consts::PI
}

/// Table du sillage : `LAYERS` couches de `ROWS` lignes de `COLUMNS` hauteurs, calculée une
/// fois par programme.
#[must_use]
pub fn table() -> Arc<[f32]> {
    static TABLE: OnceLock<Arc<[f32]>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let mut all = vec![0.0f32; COLUMNS * ROWS * LAYERS];
            std::thread::scope(|scope| {
                for (layer, out) in all.chunks_mut(COLUMNS * ROWS).enumerate() {
                    // Une page n'a qu'un fil.
                    if cfg!(target_arch = "wasm32") {
                        fill(out, layer);
                    } else {
                        scope.spawn(move || fill(out, layer));
                    }
                }
            });
            all.into()
        })
        .clone()
}

/// Écart entre deux points d'une couche.
fn pitch(layer: usize) -> Vec2 {
    EXTENT * zoom(layer) / Vec2::new((COLUMNS - 1) as f32, (ROWS - 1) as f32)
}

fn fill(out: &mut [f32], layer: usize) {
    let (size, pitch) = (layer_size(layer), pitch(layer));
    let (dx, dy) = (f64::from(pitch.x), f64::from(pitch.y));
    directions(size, 1000, &mut |k, cos, sin, weight| {
        // Rotation de phase d'une colonne à l'autre : une multiplication au lieu d'un sinus.
        let (turn_s, turn_c) = (k * cos * dx).sin_cos();
        for (row, line) in out.chunks_mut(COLUMNS).enumerate() {
            let (mut s, mut c) = (k * sin * row as f64 * dy).sin_cos();
            for h in line {
                *h += (weight * s) as f32;
                (s, c) = (s * turn_c + c * turn_s, c * turn_c - s * turn_s);
            }
        }
    });
}

impl Placement {
    /// Point du sillage (derrière, de côté ; m) sous `p` (X, Z du monde), le long de la
    /// route courbe du bateau.
    #[must_use]
    pub fn local(&self, p: Vec2) -> Vec2 {
        let d = p - self.at;
        let (behind, side) = (-d.dot(self.ahead), d.perp_dot(self.ahead));
        if self.curve.abs() < 1e-4 {
            return Vec2::new(behind, side);
        }
        // Cercle de la route : l'arc parcouru remplace la distance droite.
        let radius = 1.0 / self.curve;
        let from = Vec2::new(behind, (radius - side) * radius.signum());
        Vec2::new(
            from.x.atan2(from.y) * radius.abs(),
            radius - from.length() * radius.signum(),
        )
    }
}

/// Où commence un sillage et comment il tourne.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Étrave de la perturbation (X, Z).
    pub at: Vec2,
    /// Sens de la marche.
    pub ahead: Vec2,
    /// Courbure de la route (1/m), positive vers la gauche.
    pub curve: f32,
}

/// Met à jour le composant [`Wake`] des bateaux à flot. Mêmes règles au serveur et chez le
/// client : seule la position de l'image compte.
pub fn wake_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    update(world, dt);
}

/// [`wake_system`] pour un programme qui avance à son propre rythme, comme le client en ligne.
pub fn update(world: &mut World, dt: f32) {
    if dt <= 0.0 {
        return;
    }
    let boats: Vec<(Entity, Vec3, Quat, Vec3, f32, Option<Wake>)> = world
        .query::<(Entity, &Vehicle, &Transform3d, Option<&Wake>)>()
        .iter(world)
        .filter_map(|(entity, v, t, w)| {
            let (size, volume) = floating(&v.params)?;
            Some((entity, t.translation, t.quat(), size, volume, w.copied()))
        })
        .collect();
    for (entity, position, turn, size, volume, before) in boats {
        let ground = WorldGround::new(world, Some(entity));
        let level = ground.water_level(position.x, position.z);
        let afloat = level.is_some_and(|w| (position.y - w).abs() < size.y + 1.0);
        let ahead = turn * Vec3::NEG_Z;
        let mut wake = before.unwrap_or(Wake {
            position,
            ..Wake::default()
        });
        let moved = (position - wake.position) / dt;
        // Une apparition ou un retour sur l'eau n'est pas une vitesse.
        let moved = if moved.length() > 120.0 {
            Vec3::ZERO
        } else {
            moved
        };
        let smooth = (dt / 0.3).min(1.0);
        let heading = |v: Vec3| v.x.atan2(v.z);
        let turned = if moved.length() > SLOWEST && wake.velocity.length() > SLOWEST {
            crate::physics::wrap_angle(heading(moved) - heading(wake.velocity)) / 0.3
        } else {
            0.0
        };
        wake.turn += (turned.clamp(-2.0, 2.0) - wake.turn) * smooth;
        wake.velocity += (moved - wake.velocity) * smooth;
        wake.position = position;
        let speed = wake.velocity.dot(ahead).max(0.0);
        let depth = level.map_or(0.0, |w| w - position.y);
        wake.size = size.with_z(size.z * emerged(depth, size.y));
        wake.volume = volume * felt_above(depth.max(0.5 * size.y), speed);
        if afloat && speed > SLOWEST {
            // En eau profonde, l'énergie des vagues va deux fois moins vite qu'elles : le
            // sillage s'allonge à la moitié de la vitesse du bateau, puis s'efface au loin.
            wake.reach = (wake.reach + 0.5 * speed * dt).min(400.0);
        } else {
            wake.reach = (wake.reach - wake.reach * dt / 2.0 - dt).max(0.0);
        }
        world.entity_mut(entity).insert(wake);
    }
}

/// Dimensions à la flottaison (longueur, tirant d'eau et largeur) et volume déplacé.
/// Part de la largeur d'une coque qui coupe encore la surface : 1 à flot, 0 sous l'eau.
/// `depth` : profondeur du centre de la coque (m).
fn emerged(depth: f32, draft: f32) -> f32 {
    let half = 0.5 * draft.max(0.01);
    (1.0 - (depth - half) / half).clamp(0.0, 1.0)
}

/// Part du volume que la surface ressent quand il avance à `depth` mètres de profondeur : le
/// mouvement d'une vague s'éteint en `e^(−k z)`, et celles d'un bateau ont `k = g / V²`.
fn felt_above(depth: f32, speed: f32) -> f32 {
    (-GRAVITY / (speed * speed).max(1e-3) * depth).exp()
}

fn floating(params: &VehicleParams) -> Option<(Vec3, f32)> {
    match params {
        VehicleParams::Boat(p) => {
            let width = p.length * 0.35;
            let volume = p.length * width * p.draft * 0.5;
            Some((Vec3::new(p.length, p.draft, width), volume))
        }
        VehicleParams::Built(b) => {
            let Core::Machine(m) = &b.core else {
                return None;
            };
            let hydro = m.hydro.as_ref()?;
            let (low, high) = m.hull_bounds()?;
            Some((
                Vec3::new(high.z - low.z, hydro.draft, high.x - low.x),
                m.mass / WATER_DENSITY,
            ))
        }
        _ => None,
    }
}

/// Début du sillage de `wake` : à l'avant de la flottaison.
#[must_use]
pub fn placement(wake: &Wake) -> Placement {
    let flat = Vec2::new(wake.velocity.x, wake.velocity.z);
    let speed = flat.length().max(0.1);
    let ahead = flat / speed;
    Placement {
        at: Vec2::new(wake.position.x, wake.position.z) + ahead * (0.35 * wake.size.x),
        ahead,
        curve: wake.turn / speed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Amplitude (moyenne quadratique) du sillage sur le rayon d'angle `degrees`, entre deux
    /// distances en unités de V²/g.
    fn strength(size: f32, degrees: f32, (near, far): (f32, f32)) -> f32 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let n = 160;
        let sum: f32 = (0..n)
            .map(|i| {
                let r = near + (far - near) * i as f32 / n as f32;
                // Hauteur ramenée à la même distance : une vague s'étale en 1/√r.
                kelvin(Vec2::new(cos, sin) * r, size, 12_000).powi(2) * r
            })
            .sum();
        (sum / n as f32).sqrt()
    }

    #[test]
    fn a_dive_leaves_the_surface_flat() {
        // Petit sous-marin de 2 m de haut à 4 m/s : à flot, puis 8 m plus bas.
        assert!((emerged(0.8, 2.0) - 1.0).abs() < 1e-6);
        assert!(emerged(8.0, 2.0).abs() < 1e-6);
        assert!(felt_above(8.0, 4.0) < 0.01);
        // Vite et près de la surface, presque tout se voit.
        assert!(felt_above(0.15, 12.0) > 0.98);
    }

    #[test]
    fn the_wake_opens_at_19_and_a_half_degrees() {
        // Au bord du sillage, l'amplitude monte puis s'effondre : on mesure l'angle où elle
        // tombe au tiers de son maximum, de plus en plus près de l'angle limite au loin.
        let edge = |size: f32, span: (f32, f32)| {
            let levels: Vec<(f32, f32)> = (0..40)
                .map(|i| 17.0 + i as f32 * 0.15)
                .map(|a| (a, strength(size, a, span)))
                .collect();
            let (top, most) = levels
                .iter()
                .copied()
                .fold((0.0, 0.0), |m, l| if l.1 > m.1 { l } else { m });
            let edge = levels
                .iter()
                .find(|(a, l)| *a > top && *l < most / 3.0)
                .map_or(f32::NAN, |l| l.0);
            println!("taille {size}, {span:?} : maximum à {top:.1}°, bord à {edge:.1}°");
            edge
        };
        for size in [0.4, 0.8] {
            let far = edge(size, (500.0, 700.0));
            assert!((far - 19.5).abs() < 1.0, "bord à {far}°");
        }
    }

    #[test]
    fn the_table_is_the_law_and_waves_keep_their_length() {
        let table = table();
        let at = |layer: usize, column: usize, row: usize| {
            table[(layer * ROWS + row) * COLUMNS + column]
        };
        let mut worst = 0.0f32;
        for (layer, column, row) in [
            (1, 100, 0),
            (2, 200, 20),
            (3, 300, 60),
            (2, 380, 100),
            (5, 350, 90),
            (7, 300, 40),
        ] {
            let p = Vec2::new(column as f32, row as f32) * pitch(layer);
            let law = kelvin(p, layer_size(layer), 8000);
            // Écart rapporté à la hauteur des vagues de la couche.
            let row_of = |c: usize| at(layer, c, row).powi(2);
            let height = ((50..COLUMNS).map(row_of).sum::<f32>() / (COLUMNS - 50) as f32).sqrt();
            worst = worst.max((at(layer, column, row) - law).abs() / height.max(0.1));
        }
        assert!(worst < 0.02, "écart de {worst}");
        // Derrière la coque, les crêtes sont espacées de 2π V²/g.
        let mut crossings = Vec::new();
        for c in 100..380 {
            if at(1, c, 0) <= 0.0 && at(1, c + 1, 0) > 0.0 {
                crossings.push(c as f32 * pitch(1).x);
            }
        }
        let length = (crossings[crossings.len() - 1] - crossings[0]) / (crossings.len() - 1) as f32;
        assert!(
            (length / std::f32::consts::TAU - 1.0).abs() < 0.03,
            "{length}"
        );
    }

    #[test]
    fn a_turning_boat_bends_its_wake() {
        let straight = Placement {
            at: Vec2::ZERO,
            ahead: Vec2::NEG_Y,
            curve: 0.0,
        };
        let p = straight.local(Vec2::new(3.0, 10.0));
        assert!((p.x - 10.0).abs() < 1e-4 && (p.y.abs() - 3.0).abs() < 1e-4);
        // Route sur un cercle de 20 m de rayon : un quart de tour derrière, 31,4 m d'arc.
        for (curve, x) in [(0.05, -20.0), (-0.05, 20.0)] {
            let bent = Placement { curve, ..straight };
            let p = bent.local(Vec2::new(x, 20.0));
            assert!(
                (p.x - 31.4).abs() < 0.1 && p.y.abs() < 0.01,
                "{curve} : {p}"
            );
        }
    }
}
