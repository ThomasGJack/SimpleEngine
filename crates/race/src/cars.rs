//! Carrosseries : une par allure, dans la couleur demandée. L'avant regarde vers −Z et
//! l'origine est celle de la physique (centre de caisse, à `ride_height` du sol).

use std::f32::consts::{FRAC_PI_2, TAU};

use se_gen::{Material, Mesh, Model, shapes};
use se_vehicle::VehicleParams;

use crate::RaceError;
use crate::mesh::{glowing, material};
use crate::rides::ride_model;
use crate::settings::{CarSpec, CarStyle};
use crate::sim::craft_of;

/// Section d'une forme galbée : place en longueur, demi-largeur, bas et haut (m du sol).
type Station = (f32, f32, f32, f32);

/// Forme galbée à travers des sections arrondies ; `power` règle la rondeur (2 : ellipse).
pub(crate) fn loft(stations: &[Station], power: f32) -> Mesh {
    const SIDES: usize = 24;
    let mut m = Mesh::default();
    // Sections intermédiaires : une courbe douce entre celles données.
    let mut rings: Vec<Station> = Vec::new();
    for w in 0..stations.len() - 1 {
        let get = |i: isize| stations[i.clamp(0, stations.len() as isize - 1) as usize];
        let w = w as isize;
        let (p0, p1, p2, p3) = (get(w - 1), get(w), get(w + 1), get(w + 2));
        for k in 0..4 {
            let t = k as f32 / 4.0;
            let curve = |a: f32, b: f32, c: f32, d: f32| {
                let value = 0.5
                    * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (3.0 * b - a - 3.0 * c + d) * t * t * t);
                value.clamp(b.min(c), b.max(c))
            };
            rings.push((
                p1.0 + (p2.0 - p1.0) * t,
                curve(p0.1, p1.1, p2.1, p3.1),
                curve(p0.2, p1.2, p2.2, p3.2),
                curve(p0.3, p1.3, p2.3, p3.3),
            ));
        }
    }
    rings.extend(stations.last().copied());
    for (z, half, low, high) in &rings {
        for i in 0..SIDES {
            let a = (i as f32 + 0.5) / SIDES as f32 * TAU;
            let round = |v: f32| v.signum() * v.abs().powf(2.0 / power);
            m.positions.push([
                half * round(a.cos()),
                (low + high) * 0.5 + (high - low) * 0.5 * round(a.sin()),
                *z,
            ]);
        }
    }
    let n = SIDES as u32;
    for r in 0..rings.len() as u32 - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (a, b) = (r * n + i, r * n + j);
            let (c, d) = (a + n, b + n);
            m.indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    // Bouchons avant et arrière.
    for (r, front) in [(0u32, true), (rings.len() as u32 - 1, false)] {
        let (z, _, low, high) = rings[r as usize];
        let center = m.positions.len() as u32;
        m.positions.push([0.0, (low + high) * 0.5, z]);
        for i in 0..n {
            let (a, b) = (r * n + i, r * n + (i + 1) % n);
            if front {
                m.indices.extend_from_slice(&[center, b, a]);
            } else {
                m.indices.extend_from_slice(&[center, a, b]);
            }
        }
    }
    m.smooth_normals();
    m
}

fn boxed(size: [f32; 3], x: f32, y: f32, z: f32) -> Mesh {
    shapes::cuboid(size).placed([x, y, z], [1.0; 3], 0.0)
}

/// Proportions d'une allure, en part de la longueur, de la largeur, et en mètres de haut.
struct Shape {
    /// Hauteur totale.
    height: f32,
    /// Haut de la caisse (bas des vitres).
    belt: f32,
    /// Haut du capot à l'avant.
    nose: f32,
    /// Haut du coffre.
    tail: f32,
    /// Bas du pare-brise, haut du pare-brise, haut de la lunette, bas de la lunette (0 : avant).
    cabin: [f32; 4],
    /// Rayon des roues.
    wheel: f32,
    /// Garde au sol.
    clearance: f32,
}

fn shape(style: CarStyle) -> Shape {
    let s = |height, belt, nose, tail, cabin, wheel, clearance| Shape {
        height,
        belt,
        nose,
        tail,
        cabin,
        wheel,
        clearance,
    };
    match style {
        CarStyle::Sport => s(1.26, 0.86, 0.62, 0.9, [0.33, 0.47, 0.66, 0.88], 0.32, 0.15),
        CarStyle::Gt => s(1.18, 0.84, 0.58, 0.88, [0.3, 0.45, 0.6, 0.86], 0.34, 0.12),
        CarStyle::Rally => s(1.44, 0.95, 0.74, 1.0, [0.3, 0.42, 0.84, 0.97], 0.33, 0.2),
        CarStyle::City => s(1.5, 0.95, 0.78, 0.98, [0.24, 0.38, 0.86, 0.98], 0.3, 0.18),
        CarStyle::Muscle => s(1.34, 0.95, 0.84, 0.98, [0.38, 0.49, 0.68, 0.86], 0.35, 0.16),
        _ => s(1.46, 0.95, 0.8, 0.98, [0.3, 0.42, 0.7, 0.86], 0.34, 0.17),
    }
}

/// Modèle `.glb` d'un véhicule de la grille. Une moto et un bateau se dessinent d'après leurs
/// pièces ([`ride_model`]) : ce que l'on voit est ce que la physique simule.
///
/// # Errors
/// Couleur illisible.
pub fn car_glb(spec: &CarSpec, params: &VehicleParams) -> Result<Vec<u8>, RaceError> {
    if let VehicleParams::Built(built) = params {
        return Ok(se_gen::write_glb(&ride_model(spec, built)?));
    }
    Ok(se_gen::write_glb(&car_model(spec)?))
}

/// Carrosserie de la voiture `spec`.
///
/// # Errors
/// Couleur illisible.
pub fn car_model(spec: &CarSpec) -> Result<Model, RaceError> {
    let rgb = spec.rgb()?;
    let params = spec.params();
    let car = craft_of(&params).map(|c| c.body).unwrap_or_default();
    let (length, width) = (car.length, car.width);
    let shape = shape(spec.style);
    let paint = Material {
        // Vernis : couleur nette, reflets doux.
        roughness: 0.24,
        metallic: 0.12,
        ..material("carrosserie", rgb, 0.24, 0.12)
    };
    let glass = material("vitres", [20, 24, 29], 0.06, 0.0);
    let black = material("plastique", [26, 27, 29], 0.6, 0.0);
    let tyre = material("pneu", [22, 22, 24], 0.92, 0.0);
    let rim = material("jante", [186, 190, 196], 0.28, 0.9);
    let light = glowing("phare", [246, 246, 238], 0.8);
    let tail = glowing("feu", [176, 14, 18], 0.6);
    let accent = material("bandes", [240, 240, 238], 0.35, 0.0);

    let mut model = Model {
        name: format!("voiture_{}", spec.style.name()),
        ..Model::default()
    };
    let half = width * 0.5;
    let z = |f: f32| (f - 0.5) * length;
    let base = shape.clearance;

    // Caisse.
    let body = [
        (z(0.0), half * 0.72, base + 0.1, shape.nose - 0.14),
        (z(0.02), half * 0.86, base + 0.04, shape.nose - 0.05),
        (z(0.1), half * 0.97, base, shape.nose + 0.02),
        (z(shape.cabin[0]), half, base, shape.belt),
        (z(0.55), half, base, shape.belt + 0.02),
        (z(0.85), half, base, shape.tail),
        (z(0.97), half * 0.92, base + 0.06, shape.tail - 0.02),
        (z(1.0), half * 0.82, base + 0.16, shape.tail - 0.1),
    ];
    model.add(&paint, &loft(&body, 4.6));
    // Habitacle vitré, puis toit peint par-dessus.
    let [a, b, c, d] = shape.cabin;
    let top = shape.height;
    let cabin = [
        (z(a), half * 0.78, shape.belt - 0.25, shape.belt - 0.03),
        (z(b), half * 0.74, shape.belt - 0.25, top - 0.075),
        (z((b + c) * 0.5), half * 0.76, shape.belt - 0.25, top - 0.06),
        (z(c), half * 0.73, shape.belt - 0.25, top - 0.085),
        (z(d), half * 0.76, shape.belt - 0.25, shape.tail - 0.02),
    ];
    model.add(&glass, &loft(&cabin, 3.4));
    let roof = [
        (z(b - 0.012), half * 0.6, top - 0.12, top - 0.035),
        (z((b + c) * 0.5), half * 0.67, top - 0.12, top),
        (z(c + 0.012), half * 0.6, top - 0.13, top - 0.045),
    ];
    model.add(&paint, &loft(&roof, 3.0));

    // Bas de caisse, pare-chocs, calandre.
    model.add(
        &black,
        &boxed([width * 0.9, 0.12, length * 0.88], 0.0, base + 0.04, 0.0),
    );
    model.add(
        &black,
        &boxed([width * 0.5, 0.14, 0.1], 0.0, base + 0.2, z(0.0) + 0.02),
    );
    model.add(
        &black,
        &boxed([width * 0.62, 0.14, 0.12], 0.0, base + 0.18, z(1.0) - 0.05),
    );
    for side in [-1.0, 1.0] {
        // Phares, feux, rétroviseurs.
        model.add(
            &light,
            &boxed(
                [width * 0.19, 0.09, 0.16],
                side * half * 0.6,
                shape.nose - 0.12,
                z(0.015) + 0.03,
            ),
        );
        model.add(
            &tail,
            &boxed(
                [width * 0.24, 0.09, 0.12],
                side * half * 0.56,
                shape.tail - 0.17,
                z(1.0) - 0.035,
            ),
        );
        model.add(
            &paint,
            &boxed(
                [0.16, 0.11, 0.1],
                side * (half * 0.9),
                shape.belt + 0.07,
                z(a + 0.07),
            ),
        );
    }

    // Roues : aux essieux de la physique.
    let axle = car.wheelbase * 0.5;
    for x in [-1.0f32, 1.0] {
        for front in [-1.0f32, 1.0] {
            let (wx, wz) = (x * (half - 0.1), front * axle);
            let wheel_at = |r: f32, w: f32, sides: u32, y: f32| {
                shapes::cylinder(r, w, sides)
                    .placed([0.0, -w * 0.5, 0.0], [1.0; 3], 0.0)
                    .rotated(2, FRAC_PI_2)
                    .placed([wx, y, wz], [1.0; 3], 0.0)
            };
            let wheel = |r: f32, w: f32, sides: u32| wheel_at(r, w, sides, shape.wheel);
            // Passage de roue sombre, pneu, jante et moyeu.
            model.add(
                &black,
                &wheel_at(shape.wheel + 0.05, 0.2, 24, shape.wheel + 0.06),
            );
            model.add(&tyre, &wheel(shape.wheel, 0.25, 24));
            model.add(&rim, &wheel(shape.wheel * 0.66, 0.262, 20));
            model.add(&black, &wheel(shape.wheel * 0.5, 0.266, 5));
            model.add(&rim, &wheel(shape.wheel * 0.2, 0.272, 10));
        }
    }
    extras(
        &mut model,
        spec.style,
        &shape,
        (length, width),
        [&paint, &black, &light, &accent],
    );

    for part in &mut model.parts {
        for p in &mut part.mesh.positions {
            p[1] -= car.ride_height;
        }
    }
    Ok(model)
}

/// Ce qui distingue chaque allure : aileron, bandes, feux de toit, gyrophare.
fn extras(
    model: &mut Model,
    style: CarStyle,
    shape: &Shape,
    (length, width): (f32, f32),
    [paint, black, light, accent]: [&Material; 4],
) {
    let z = |f: f32| (f - 0.5) * length;
    let half = width * 0.5;
    let wing = |model: &mut Model, height: f32, depth: f32| {
        model.add(
            paint,
            &boxed(
                [width * 0.92, 0.04, depth],
                0.0,
                shape.tail + height,
                z(0.95),
            ),
        );
        for x in [-0.6, 0.6] {
            model.add(
                black,
                &boxed(
                    [0.05, height, depth * 0.6],
                    x * half,
                    shape.tail + height * 0.5 - 0.03,
                    z(0.94),
                ),
            );
        }
    };
    match style {
        CarStyle::Sport => wing(model, 0.1, 0.22),
        CarStyle::Gt => wing(model, 0.24, 0.32),
        CarStyle::Rally => {
            wing(model, 0.42, 0.3);
            for i in 0..4 {
                let x = (i as f32 - 1.5) * 0.24;
                let lamp = shapes::cylinder(0.09, 0.06, 16)
                    .rotated(0, -FRAC_PI_2)
                    .placed([x, shape.nose + 0.1, z(0.03)], [1.0; 3], 0.0);
                model.add(light, &lamp);
            }
        }
        CarStyle::Muscle => {
            // Deux bandes sur le toit et le coffre, prise d'air sur le capot.
            model.add(
                black,
                &boxed([0.5, 0.1, 0.6], 0.0, shape.belt - 0.02, z(0.24)),
            );
            for x in [-0.2, 0.2] {
                model.add(
                    accent,
                    &boxed([0.16, 0.02, length * 0.14], x, shape.height, z(0.585)),
                );
            }
        }
        CarStyle::Police => {
            let blue = material("gyrophare_bleu", [24, 70, 220], 0.2, 0.0);
            let y = shape.height + 0.05;
            let at = z(0.54);
            model.add(&blue, &boxed([0.42, 0.1, 0.18], -0.28, y, at));
            model.add(
                &material("gyrophare_rouge", [214, 22, 26], 0.2, 0.0),
                &boxed([0.42, 0.1, 0.18], 0.28, y, at),
            );
            for side in [-1.0f32, 1.0] {
                model.add(
                    accent,
                    &boxed(
                        [0.02, 0.24, length * 0.34],
                        side * (half + 0.002),
                        shape.belt - 0.3,
                        z(0.53),
                    ),
                );
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Family;

    #[test]
    fn cars_match_their_physics_box() {
        for style in CarStyle::ALL {
            let spec = CarSpec {
                style: *style,
                ..CarSpec::default()
            };
            let params = spec.params();
            let bytes = car_glb(&spec, &params).unwrap();
            assert!(
                bytes.len() < 1_500_000,
                "{style:?} : {} octets",
                bytes.len()
            );
            if style.family() != Family::Car {
                continue;
            }
            let car = craft_of(&params).unwrap().body;
            let model = car_model(&spec).unwrap();
            let (lo, hi) = model.bounds().unwrap();
            assert!((lo[1] + car.ride_height).abs() < 0.03, "{style:?} {lo:?}");
            assert!((hi[2] - lo[2] - car.length).abs() < 0.35, "{style:?}");
            assert!((hi[0] - lo[0] - car.width).abs() < 0.2, "{style:?}");
            assert!(model.triangle_count() < 12_000);
        }
    }
}
