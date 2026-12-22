//! Du plan aux engins terrestres : deux-roues, remorques, trains, tourelle et bras.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::design::{Design, Piece};
use super::part::{Part, PartKind};
use crate::land::arm::{Arm, Link, MAX_LINKS};
use crate::land::bike::BikeParams;
use crate::land::dig::{Digger, ToolShape};
use crate::land::trailer::{MAX_TRAILERS, Tower, Trailer, critical_speed};
use crate::land::train::{MAX_CARS, RailCar, Train};
use crate::land::units::HEAP_MODEL;
use crate::land::{Land, Unit, UnitKind};
use crate::machine::{Core, Element, Machine};
use crate::params::VehicleKind;
use crate::physics::GRAVITY;

/// Raideur d'un attelage de train (N/m).
const COUPLER: f32 = 2.0e7;

/// Une ou plusieurs remorques (ou wagons) identiques.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Towed {
    /// Combien à la suite.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub count: u8,
    /// Plan de la remorque.
    pub design: Design,
}

fn one() -> u8 {
    1
}

fn is_one(n: &u8) -> bool {
    *n == 1
}

/// Demande de remorque : un exemple ou un plan, et des pièces changées.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TowWish {
    example: Option<String>,
    design: Option<Design>,
    count: Option<u8>,
    parts: Option<Value>,
}

/// Lit `trailers` : une liste où chaque élément est `{"example": "caravane", "count": 1,
/// "parts": {…}}`, `{"parts": {…}}` pour changer la remorque déjà là, ou un nom d'exemple.
/// `null` laisse la remorque comme elle est.
///
/// # Errors
/// Exemple ou pièce inconnus, liste mal formée.
pub(super) fn read_trailers(old: &[Towed], value: &Value) -> Result<Vec<Towed>, String> {
    let list: Vec<Value> = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(list) => list.clone(),
        one => vec![one.clone()],
    };
    let mut out = Vec::new();
    for (i, item) in list.into_iter().enumerate() {
        let place = i + 1;
        if item.is_null() {
            out.extend(old.get(i).cloned());
            continue;
        }
        let wish: TowWish = match item {
            Value::String(name) => TowWish {
                example: Some(name),
                ..TowWish::default()
            },
            item => serde_json::from_value(item).map_err(|e| {
                format!("remorque {place} : {e} (champs : example, design, count, parts)")
            })?,
        };
        let mut towed = if let Some(design) = wish.design {
            Towed { count: 1, design }
        } else if let Some(name) = wish.example {
            Towed {
                count: 1,
                design: trailer_plan(&name)?,
            }
        } else {
            old.get(i).cloned().ok_or_else(|| {
                format!(
                    "remorque {place} : donner `example` (ex. \"caravane\") ou `design` ; il n'y a que {} remorque(s) à modifier",
                    old.len()
                )
            })?
        };
        if let Some(count) = wish.count {
            towed.count = count;
        }
        if let Some(parts) = wish.parts {
            let patch = serde_json::Map::from_iter([("parts".to_owned(), parts)]);
            towed.design = towed.design.merged(&patch)?;
        }
        out.push(towed);
    }
    Ok(out)
}

fn trailer_plan(name: &str) -> Result<Design, String> {
    super::trailer(name).ok_or_else(|| {
        format!(
            "remorque « {name} » inconnue ; remorques : {}",
            super::TRAILERS
                .iter()
                .map(|(n, _)| *n)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

fn size_z(p: &Piece) -> f32 {
    p.part.dims().z * 0.5
}

fn of<'a>(pieces: &'a [Piece<'a>], kind: PartKind) -> impl Iterator<Item = &'a Piece<'a>> {
    pieces.iter().filter(move |p| p.part.kind == kind)
}

fn is_moving(kind: PartKind) -> bool {
    matches!(kind, PartKind::Turret | PartKind::Arm)
}

/// Pièces à dessiner dans le modèle de `design` : la tourelle et le bras ont le leur, sauf si
/// le plan ne contient qu'eux.
pub(super) fn drawn(design: &Design) -> impl Iterator<Item = &Part> {
    let only = design.parts.iter().all(|p| is_moving(p.kind));
    design
        .parts
        .iter()
        .filter(move |p| only || !is_moving(p.kind))
}

/// Coins de ce qui est solide : ni roues, ni attelages.
fn shell(pieces: &[Piece]) -> (Vec3, Vec3) {
    let solid: Vec<Piece> = pieces
        .iter()
        .filter(|p| {
            matches!(
                p.part.kind,
                PartKind::Chassis
                    | PartKind::Body
                    | PartKind::Load
                    | PartKind::Hull
                    | PartKind::Turret
                    | PartKind::Arm
            )
        })
        .map(|p| Piece { part: p.part, ..*p })
        .collect();
    super::design::bounds(if solid.is_empty() { pieces } else { &solid })
}

/// Outil du dernier segment, d'après ses dimensions.
fn digger(p: &Piece) -> Option<Digger> {
    let size = p.part.dims();
    let (shape, area) = match p.part.get("tool").round() as i32 {
        1 => {
            let back = (p.quat() * Vec3::NEG_Z).z > 0.0;
            let shape = if back {
                ToolShape::Back
            } else {
                ToolShape::Front
            };
            // Coque sous la ligne qui va de l'axe aux dents, ou fond plat et dossier.
            let round = if back { 0.6 } else { 0.62 };
            (shape, round * size.z * size.y)
        }
        // Tas au talus naturel devant la lame.
        2 => (ToolShape::Blade, 0.8 * size.y * size.y),
        _ => return None,
    };
    Some(Digger {
        shape,
        width: size.x,
        height: size.y,
        capacity: area * size.x,
    })
}

/// Bras hydraulique du plan.
fn arm(pieces: &[Piece]) -> Result<Option<Arm>, String> {
    let links: Vec<Link> = of(pieces, PartKind::Arm)
        .map(|p| {
            let get = |name: &str| p.part.get(name);
            let along = p.quat() * Vec3::Z * size_z(p);
            let radius = get("bore") * 0.0005;
            let mut tip = p.at - along;
            if get("tool").round() == 2.0 {
                // Une lame travaille par son bord bas.
                tip -= p.quat() * Vec3::Y * (p.part.dims().y * 0.5);
            }
            Link {
                pivot: p.at + along,
                tip,
                cg: p.at,
                mass: p.mass,
                range: [get("low").to_radians(), get("high").to_radians()],
                area: std::f32::consts::PI * radius * radius * get("cylinders").round(),
                lever: get("lever"),
                pressure: get("pressure") * 1e5,
                flow: get("flow") / 60_000.0,
            }
        })
        .collect();
    let cab: Vec<&Piece> = of(pieces, PartKind::Turret).collect();
    if links.is_empty() && cab.is_empty() {
        return Ok(None);
    }
    if links.len() > MAX_LINKS {
        return Err(format!(
            "{} segments de bras, {MAX_LINKS} au plus",
            links.len()
        ));
    }
    let mass: f32 = cab.iter().map(|p| p.mass).sum();
    let centre = cab.iter().map(|p| p.at * p.mass).sum::<Vec3>() / mass.max(1e-3);
    Ok(Some(Arm {
        turret: cab
            .first()
            .map(|p| (p.at, p.part.get("speed").to_radians())),
        cab: (mass, centre),
        links,
        digger: of(pieces, PartKind::Arm).last().and_then(digger),
    }))
}

/// Moto ou vélo : deux roues dans l'axe.
fn bike(m: &Machine, pieces: &[Piece]) -> Option<(BikeParams, Vec3)> {
    let mut wheels: Vec<_> = m
        .elements
        .iter()
        .filter_map(|(at, _, e)| match e {
            Element::Wheel(w) => Some((*at + m.cg, *w)),
            _ => None,
        })
        .collect();
    wheels.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
    let [(front, f), (rear, r)] = wheels[..] else {
        return None;
    };
    let ground = (front.y - f.radius).min(rear.y - r.radius);
    let foot = Vec3::new(0.0, ground, 0.5 * (front.z + rear.z));
    let base = rear.z - front.z;
    let rubber: Vec<&Piece> = of(pieces, PartKind::Wheel).collect();
    let mean = |g: &dyn Fn(&Piece) -> f32| {
        rubber.iter().map(|p| g(p)).sum::<f32>() / rubber.len().max(1) as f32
    };
    let rider: f32 = of(pieces, PartKind::Seat).map(|p| p.mass).sum();
    let weight = m.mass * GRAVITY;
    let height = m.cg.y - ground;
    // Garde au sol du cadre : ce qui touche en premier limite l'inclinaison.
    let low = of(pieces, PartKind::Chassis)
        .chain(of(pieces, PartKind::Engine))
        .map(|p| {
            let s = p.part.dims() * 0.5;
            (p.at.y - s.y - ground).max(0.02).atan2(s.x.max(0.02))
        })
        .fold(f32::MAX, f32::min);
    Some((
        BikeParams {
            mass: (m.mass - rider).max(1.0),
            rider_mass: rider.min(m.mass - 1.0).max(0.0),
            wheelbase: base,
            cg_height: height,
            front_weight: ((rear.z - m.cg.z) / base).clamp(0.05, 0.95),
            wheel_radius: 0.5 * (f.radius + r.radius),
            tyre_section: 0.45 * mean(&|p| p.part.dims().min_element()),
            wheel_inertia: mean(&|p| 0.75 * p.mass * p.radius() * p.radius()).max(0.02),
            gyration: (m.inertia / m.mass).to_array().map(|v| v.max(1e-3).sqrt()),
            suspension: [f.frequency, r.frequency],
            damping: 0.5 * (f.rebound + r.rebound),
            travel: 0.5 * (f.travel + r.travel),
            power: m.power * 0.92,
            thrust: (m.power * 0.5).min(0.95 * weight),
            brakes: [f.brake * weight, r.brake * weight],
            abs: f.abs,
            wheelie_control: m.assist >= 0.3,
            grip: 0.5 * (f.grip + r.grip),
            winter: 0.5 * (f.winter + r.winter),
            rolling: 0.015,
            drag_area: m.drag_area(),
            max_steer: f.steer.max(0.2),
            max_lean: low.clamp(0.6, 1.0),
            // Sur une machine légère, le pilote penche avec elle ; sur une lourde, il se déhanche.
            hang_off: 0.2 * (1.0 - rider / m.mass).clamp(0.0, 1.0),
            ..BikeParams::default()
        },
        foot,
    ))
}

/// Attelages d'une remorque : (tiré, tire). Sans pièce « hitch », les deux bouts du châssis.
fn hitches(pieces: &[Piece], hub: f32) -> (Vec3, Vec3, Option<Part>) {
    let (low, high) = super::design::bounds(pieces);
    let mut list: Vec<&Piece> = of(pieces, PartKind::Hitch).collect();
    list.sort_by(|a, b| a.at.z.total_cmp(&b.at.z));
    let front = list.iter().find(|p| p.at.z < 0.0);
    let back = list.iter().rev().find(|p| p.at.z >= 0.0);
    (
        front.map_or(Vec3::new(0.0, hub, low.z), |p| p.at),
        back.map_or(Vec3::new(0.0, hub, high.z), |p| p.at),
        front.or(back).map(|p| p.part.clone()),
    )
}

/// Bas et hauteur des moyeux des roues, chenilles ou bogies.
fn standing(m: &Machine) -> f32 {
    -m.rest()
}

fn trailer(design: &Design, m: &Machine, pieces: &[Piece]) -> Result<Trailer, String> {
    let wheels: Vec<_> = m
        .elements
        .iter()
        .filter_map(|(at, _, e)| match e {
            Element::Wheel(w) => Some((*at + m.cg, *w)),
            _ => None,
        })
        .collect();
    if wheels.is_empty() {
        return Err("une remorque a besoin de roues (pièces « wheel »)".into());
    }
    let hub = wheels.iter().map(|(at, _)| at.y).sum::<f32>() / wheels.len() as f32;
    let (coupling, hook, hitch) = hitches(pieces, hub);
    let (low, high) = shell(pieces);
    let drag = m
        .elements
        .iter()
        .filter_map(|(_, _, e)| match e {
            Element::Drag { area, .. } => Some(*area),
            _ => None,
        })
        .fold(Vec3::ZERO, Vec3::max);
    let get = |name: &str| hitch.as_ref().map_or(0.0, |h| h.get(name));
    let mut t = Trailer {
        mass: m.mass,
        inertia: m.inertia,
        cg: m.cg,
        coupling,
        hook,
        wheels,
        // Abritée derrière le véhicule, elle traîne à peu près moitié moins.
        drag: drag * Vec3::new(1.0, 1.0, 0.5),
        low,
        high,
        saddle: get("saddle") >= 0.5,
        press: 0.5 * (low + high),
        damping: get("damping"),
    };
    if t.drawbar() < 0.3 {
        return Err(format!(
            "les roues d'une remorque sont derrière son attelage : attelage à z = {:.2}, roues à {:.2} m derrière ; reculer les roues ou avancer la pièce « hitch »",
            coupling.z,
            t.drawbar()
        ));
    }
    t.share_load();
    let _ = design;
    Ok(t)
}

fn rail_car(m: &Machine, pieces: &[Piece]) -> Result<RailCar, String> {
    let mut bogies: Vec<&Piece> = of(pieces, PartKind::Bogie).collect();
    bogies.sort_by(|a, b| a.at.z.total_cmp(&b.at.z));
    let (Some(first), Some(last)) = (bogies.first(), bogies.last()) else {
        return Err("un véhicule de train a deux bogies (pièces « bogie »)".into());
    };
    if last.at.z - first.at.z < 0.5 {
        return Err("un véhicule de train a deux bogies, à 0,5 m au moins l'un de l'autre".into());
    }
    let ground = first.at.y - 0.5 * first.part.dims().y;
    let (low, high) = super::design::bounds(pieces);
    let (front, back, _) = hitches(pieces, ground + 1.0);
    let has = of(pieces, PartKind::Hitch).next().is_some();
    let driven: f32 = bogies.iter().map(|b| b.part.get("drive")).sum();
    Ok(RailCar {
        mass: m.mass,
        ends: if has {
            [front.z, back.z]
        } else {
            // Tampons un peu en avant de la caisse.
            [low.z - 0.3, high.z + 0.3]
        },
        bogies: [first.at.z, last.at.z],
        ground,
        cg_height: (m.cg.y - ground).max(0.3),
        power: if driven > 0.0 { m.power * 0.9 } else { 0.0 },
        driven: driven / bogies.len() as f32,
        brake: bogies.iter().map(|b| b.part.get("brake")).sum::<f32>() / bogies.len() as f32
            * m.mass
            * GRAVITY,
        drag: m.drag_area(),
        side: m
            .elements
            .iter()
            .filter_map(|(_, _, e)| match e {
                Element::Drag { area, .. } => Some(area.x),
                _ => None,
            })
            .fold(0.0, f32::max),
        press: 0.5 * (low.y + high.y) - ground,
    })
}

/// Tout ce qui est propre aux engins terrestres. `core` : physique du véhicule principal.
///
/// # Errors
/// Remorque ou bras impossibles : le message dit quoi changer.
pub(super) fn assemble(
    design: &Design,
    core: &Core,
    pieces: &[Piece],
    warnings: &mut Vec<String>,
) -> Result<Land, String> {
    let mut land = Land {
        arm: arm(pieces)?,
        limit: of(pieces, PartKind::Engine)
            .map(|p| p.part.get("limit_kmh") / 3.6)
            .filter(|v| *v > 0.0)
            .fold(0.0, |a: f32, b| if a > 0.0 { a.min(b) } else { b }),
        ..Land::default()
    };
    let rest = match core {
        Core::Car(p) => -p.ride_height,
        Core::Machine(m) => standing(m),
    };
    let hub = match core {
        Core::Car(p) => p.wheel_radius - p.ride_height,
        Core::Machine(_) => rest + 0.45,
    };
    land.hook = hitches(pieces, hub).1;
    if let Core::Machine(m) = core
        && design.family == VehicleKind::Moto
        && let Some((p, foot)) = bike(m, pieces)
    {
        if p.max_lean < 0.65 {
            warnings.push(format!(
                "le cadre touche le sol dès {:.0}° d'inclinaison : relever ou affiner le châssis et le moteur",
                p.max_lean.to_degrees()
            ));
        }
        land.bike = Some(p);
        land.foot = foot;
    }
    let moving = |kind: PartKind, rank: Option<usize>| -> Design {
        let parts = design
            .parts
            .iter()
            .filter(|p| p.kind == kind)
            .enumerate()
            .filter(|(i, _)| rank.is_none_or(|r| r == *i))
            .map(|(_, p)| p.clone())
            .collect();
        Design {
            parts,
            trailers: Vec::new(),
            ..design.clone()
        }
    };
    let mut add = |kind: UnitKind, design: &Design, pieces: &[Piece]| {
        let (low, high) = shell(pieces);
        land.units.push(Unit {
            kind,
            model: if kind == UnitKind::Soil {
                HEAP_MODEL.into()
            } else {
                super::model_path(design)
            },
            low,
            high,
        });
    };
    if let Some(arm) = &land.arm {
        let own = |kind: PartKind, rank: Option<usize>| -> Vec<Piece> {
            of(pieces, kind)
                .enumerate()
                .filter(|(i, _)| rank.is_none_or(|r| r == *i))
                .map(|(_, p)| Piece { part: p.part, ..*p })
                .collect()
        };
        if arm.turret.is_some() {
            let kind = PartKind::Turret;
            add(UnitKind::Turret, &moving(kind, None), &own(kind, None));
        }
        for i in 0..arm.links.len() {
            let kind = PartKind::Arm;
            add(
                UnitKind::Link(i),
                &moving(kind, Some(i)),
                &own(kind, Some(i)),
            );
        }
        if arm.digger.is_some() {
            add(
                UnitKind::Soil,
                &moving(PartKind::Seat, Some(usize::MAX)),
                &[],
            );
        }
    }

    let is_train = design.family == VehicleKind::Train;
    let count: usize = design.trailers.iter().map(|t| usize::from(t.count)).sum();
    let most = if is_train { MAX_CARS - 1 } else { MAX_TRAILERS };
    if count > most {
        return Err(format!(
            "{count} {} derrière le véhicule, {most} au plus",
            if is_train { "wagons" } else { "remorques" }
        ));
    }
    let mut cars = Vec::new();
    if is_train && let Core::Machine(m) = core {
        cars.push(rail_car(m, pieces)?);
        if m.power > 0.0 && cars[0].power <= 0.0 {
            return Err(
                "aucun bogie moteur : régler `drive` à 1 sur les bogies de la locomotive".into(),
            );
        }
    }
    let mut rank = 0;
    for (i, towed) in design.trailers.iter().enumerate() {
        let place = i + 1;
        if !towed.design.trailers.is_empty() {
            return Err(format!(
                "la remorque {place} a ses propres remorques : les mettre à la suite dans la liste du véhicule"
            ));
        }
        let named = |e: String| format!("remorque {place} : {e}");
        // Une remorque suit la famille du véhicule, et se passe de moteur.
        let own = Design {
            family: if is_train {
                VehicleKind::Train
            } else {
                VehicleKind::Car
            },
            ..towed.design.clone()
        };
        let (m, own_pieces) = own.as_trailer().map_err(named)?;
        for _ in 0..towed.count {
            if is_train {
                rank += 1;
                cars.push(rail_car(&m, &own_pieces).map_err(named)?);
                add(UnitKind::Car(rank), &own, &own_pieces);
            } else {
                let mut t = trailer(&own, &m, &own_pieces).map_err(named)?;
                // À plat : l'attelage de la remorque est à la hauteur de celui qui la tire.
                let before = land.trailers.last().map_or(land.hook.y - rest, |f| {
                    f.hook.y
                        - f.wheels
                            .iter()
                            .map(|(at, w)| at.y - w.radius)
                            .fold(f32::MAX, f32::min)
                });
                t.coupling.y = before + standing(&m);
                add(UnitKind::Trailer(rank), &own, &own_pieces);
                rank += 1;
                let nose = t.nose_weight();
                if !t.saddle && !(0.02..=0.25).contains(&nose) {
                    warnings.push(format!(
                        "remorque {place} : {:.0} % de son poids sur l'attelage, 5 à 15 % attendus ; {}",
                        nose * 100.0,
                        if nose < 0.02 {
                            "chargée trop à l'arrière, elle oscillera : avancer la charge ou reculer les roues"
                        } else {
                            "avancer les roues ou reculer la charge"
                        }
                    ));
                }
                land.trailers.push(t);
            }
        }
    }
    if let (Core::Car(p), Some(t)) = (core, land.trailers.first())
        && let Some(v) = critical_speed(&Tower::of_car(p, land.hook), t, 60.0)
        && v * 3.6 < 130.0
    {
        warnings.push(format!(
            "la remorque oscille de plus en plus fort au-delà de {:.0} km/h",
            v * 3.6
        ));
    }
    if is_train {
        let get = |kind: PartKind, name: &str, none: f32| {
            of(pieces, kind).next().map_or(none, |p| p.part.get(name))
        };
        land.train = Some(Train {
            cars,
            slack: get(PartKind::Hitch, "slack", 0.04),
            stiffness: COUPLER,
            fill_time: get(PartKind::Bogie, "fill_time", 5.0),
        });
    }
    Ok(land)
}
