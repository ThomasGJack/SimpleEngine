//! Anciens véhicules (phases 30 et 118) traduits en pièces, sans perdre leur allure : mêmes
//! dimensions, même masse, vitesse de pointe et freinage proches.

use super::design::Design;
use super::examples::{CarSpec, car, example};
use super::part::PartKind;
use crate::params::{VehicleKind, VehicleParams};
use crate::real::RealCarParams;

/// Plan équivalent à `params`.
///
/// # Errors
/// Un cheval ne se construit pas ; un plan trop loin de l'usuel ne s'assemble pas.
pub fn convert(params: &VehicleParams) -> Result<Design, String> {
    match params {
        VehicleParams::Built(b) => Ok(b.design.clone()),
        VehicleParams::RealCar(p) => real_car(p),
        VehicleParams::Car(p) => {
            let mass = 1400.0 * p.length * p.width / (4.4 * 1.8);
            let mut design = car(&CarSpec {
                size: [p.length, p.width, 1.45],
                mass,
                power_kw: 110.0,
                grip: (p.max_lateral_accel / 9.0).clamp(0.3, 2.5),
                ..CarSpec::named("berline").ok_or("exemple « berline » absent")?
            });
            tune_speed(&mut design, p.max_speed)?;
            Ok(design)
        }
        VehicleParams::Moto(p) => fit("moto", p.length / 2.1, p.max_speed),
        VehicleParams::Boat(p) => fit("bateau", p.length / 6.0, p.max_speed),
        VehicleParams::Plane(p) => fit("avion", p.wingspan / 10.6, p.max_speed),
        VehicleParams::Horse(_) => {
            Err("un cheval ne se construit pas : il garde son ancien format".into())
        }
    }
}

/// Exemple `name`, longueurs × `ratio`, réglé pour atteindre `speed` m/s.
fn fit(name: &str, ratio: f32, speed: f32) -> Result<Design, String> {
    let ratio = ratio.clamp(0.2, 8.0);
    let mut design = example(name)?.scaled(ratio.powi(3));
    tune_speed(&mut design, speed)?;
    Ok(design)
}

/// Règle la puissance pour que la vitesse de pointe soit `speed` (dichotomie).
pub(super) fn tune_speed(design: &mut Design, speed: f32) -> Result<(), String> {
    let start = design.clone();
    let mut wanted = speed;
    for i in 0..=5 {
        *design = start.clone();
        // Une hélice marine trop petite se noie dans ses bulles : plus grande, elle pousse encore.
        if design.family == VehicleKind::Boat {
            for p in &mut design.parts {
                if p.kind == PartKind::Propeller {
                    p.size = p.size.map(|v| v * 1.15f32.powi(i));
                }
            }
        }
        tune_power(design, wanted)?;
        let reached = design.assemble()?.top_speed();
        if reached >= wanted || design.family != VehicleKind::Boat {
            break;
        }
        // Hors d'atteinte : la puissance de trop ne ferait que vider le réservoir.
        if i == 4 {
            wanted = reached * 0.97;
        }
    }
    Ok(())
}

/// Règle la puissance seule.
fn tune_power(design: &mut Design, speed: f32) -> Result<(), String> {
    let base: Vec<f32> = design
        .parts
        .iter()
        .map(|p| match p.kind {
            PartKind::Thruster => p.get("thrust"),
            _ => p.get("power_kw"),
        })
        .collect();
    let mut set = |factor: f32| -> Result<f32, String> {
        for (p, value) in design.parts.iter_mut().zip(&base) {
            let (name, range) = match p.kind {
                PartKind::Engine => ("power_kw", (0.05, 60_000.0)),
                PartKind::Thruster => ("thrust", (0.1, 5.0e7)),
                _ => continue,
            };
            let value = (value * factor).clamp(range.0, range.1);
            p.settings.insert(name.to_owned(), value);
        }
        Ok(design.assemble()?.top_speed())
    };
    let (mut low, mut high) = (0.02f32.ln(), 60f32.ln());
    for _ in 0..14 {
        let middle = (low + high) * 0.5;
        if set(middle.exp())? < speed {
            low = middle;
        } else {
            high = middle;
        }
    }
    set(high.exp())?;
    Ok(())
}

/// Voiture réaliste : chaque réglage retrouve sa pièce.
fn real_car(p: &RealCarParams) -> Result<Design, String> {
    let mut design = car(&CarSpec {
        size: [p.length, p.width, p.height],
        mass: p.mass + p.fuel_capacity * 0.745,
        power_kw: p.power_kw,
        redline: p.redline_rpm,
        electric: p.electric > 0.5,
        drive: (p.front_drive > 0.0, p.front_drive < 1.0),
        wheel: p.wheel_radius * 2.0,
        clearance: (p.wheel_radius * 0.5).min(p.height * 0.2),
        drag: p.drag_area / (p.width * (p.height - p.wheel_radius * 0.5)),
        grip: p.tyre_grip,
        engine_at: ((0.5 - p.front_weight) * 5.0).clamp(-1.0, 1.0),
        wing: false,
    });
    // Tout est placé dans le repère de l'ancien véhicule.
    let axle = p.wheel_radius - p.ride_height;
    let shift = axle
        - design
            .parts
            .iter()
            .find(|q| q.kind == PartKind::Wheel)
            .map_or(axle, |q| q.position[1]);
    for q in &mut design.parts {
        q.position[1] += shift;
        let front = q.position[2] < 0.0;
        let settings: &[(&str, f32)] = match q.kind {
            PartKind::Wheel => {
                q.position[0] = p.track * 0.5;
                &[
                    ("steer", if front { p.max_steer.to_degrees() } else { 0.0 }),
                    (
                        "drive",
                        if front {
                            p.front_drive
                        } else {
                            1.0 - p.front_drive
                        },
                    ),
                    ("softness", p.tyre_softness),
                    ("winter", p.tyre_winter),
                    ("pressure", p.tyre_pressure),
                ]
            }
            PartKind::Suspension => &[
                (
                    "frequency",
                    if front { p.spring_front } else { p.spring_rear },
                ),
                ("bump", p.damper_bump),
                ("rebound", p.damper_rebound),
                ("travel", p.suspension_travel),
                (
                    "antiroll",
                    if front {
                        p.antiroll_front
                    } else {
                        p.antiroll_rear
                    },
                ),
            ],
            PartKind::Brake => {
                q.mass = Some(if front { p.disc_front } else { p.disc_rear });
                let share = if front {
                    p.brake_bias
                } else {
                    1.0 - p.brake_bias
                };
                &[
                    ("force", p.brake_force * share * 0.5),
                    ("drum", if front { 0.0 } else { p.drum_rear }),
                    ("fade_temp", p.brake_fade_temp),
                    ("abs", p.abs),
                ]
            }
            PartKind::Engine => &[("consumption", p.fuel_consumption)],
            PartKind::Tank => {
                q.mass = Some(p.mass * 0.01);
                &[(
                    "capacity",
                    if p.electric > 0.5 {
                        p.fuel_capacity
                    } else {
                        p.fuel_capacity.max(1.0)
                    },
                )]
            }
            _ => &[],
        };
        for (name, value) in settings {
            let Some(s) = q.kind.settings().iter().find(|s| s.name == *name) else {
                continue;
            };
            q.settings
                .insert((*name).to_owned(), value.clamp(s.range.0, s.range.1));
        }
        if matches!(
            q.kind,
            PartKind::Wheel | PartKind::Suspension | PartKind::Brake
        ) {
            q.position[2] = p.wheelbase * if front { -0.5 } else { 0.5 };
        }
    }
    balance(&mut design, p)?;
    // Une boîte courte ou un régime bas bridait l'ancienne voiture : elle le reste.
    let old = p.top_speed();
    if design.assemble()?.top_speed() > old * 1.03 {
        for q in design
            .parts
            .iter_mut()
            .filter(|q| q.kind == PartKind::Engine)
        {
            q.settings.insert("limit_kmh".to_owned(), old * 3.6);
        }
    }
    Ok(design)
}

/// Châssis et carrosserie complètent la masse et ramènent le centre de gravité.
fn balance(design: &mut Design, p: &RealCarParams) -> Result<(), String> {
    let masses = design.masses()?;
    let aim_mass = p.mass + masses.fuel;
    let heavy: Vec<usize> = design
        .parts
        .iter()
        .enumerate()
        .filter(|(_, q)| matches!(q.kind, PartKind::Chassis | PartKind::Body))
        .map(|(i, _)| i)
        .collect();
    let held: f32 = heavy
        .iter()
        .map(|i| design.parts[*i].mass.unwrap_or(0.0))
        .sum();
    let wanted = (held + aim_mass - masses.mass).max(0.1 * held);
    for i in &heavy {
        let q = &mut design.parts[*i];
        q.mass = q.mass.map(|m| m * wanted / held.max(1.0));
    }
    let now = design.masses()?;
    let aim_z = (0.5 - p.front_weight) * p.wheelbase;
    let aim_y = p.cg_height - p.ride_height;
    // Seul le châssis bouge : la carrosserie reste centrée sur ses roues.
    let chassis = &mut design.parts[heavy[0]];
    let share = chassis.mass.unwrap_or(1.0) / now.mass;
    chassis.position[2] += (aim_z - now.center.z) / share;
    chassis.position[1] += (aim_y - now.center.y) / share;
    Ok(())
}
