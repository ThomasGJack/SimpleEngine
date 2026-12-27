//! Plan d'un véhicule : ses pièces, et ce qu'on en calcule (masse, centre de gravité,
//! inertie, physique).

use std::sync::Arc;

use glam::{Mat3, Vec3};
use se_ecs::{GasShape, GasShell, GasVolume};
use se_matter::{Library, Property};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::land::{Towed, read_trailers};
use super::part::{Part, PartKind};
use crate::flight::{Air, Airframe, Balloon as HotAir, Parachute, Rotor as Blades, Section};
use crate::land::tracks::Track;
use crate::machine::hull::{HullForm, MAX_CELLS};
use crate::machine::ship::{Ship, Tank};
use crate::machine::{
    BLADE_TIP_SPEED, Balloon, Built, Canopy, Core, Element, Fitted, Hull, Machine, Propeller,
    Rotor, Sail, Thruster, WATER_DENSITY, Wheel, Wing, disc_thrust,
};
use crate::params::VehicleKind;
use crate::physics::GRAVITY;
use crate::real::RealCarParams;
use crate::real::engine::RPM;
use crate::real::params::AIR_DENSITY;
use crate::state::MAX_PARTS;

/// Un véhicule décrit par ses pièces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Design {
    /// Comment il se pilote.
    pub family: VehicleKind,
    /// Aide au pilotage : 1 = facile, 0 = les commandes agissent directement.
    #[serde(default = "one")]
    pub assist: f32,
    /// Vitesse d'usure des pièces : 1 = réelle, 0 = jamais, 100 = cent fois plus vite.
    #[serde(default = "one")]
    pub wear: f32,
    /// Aéronef : montrer les instruments de bord à son pilote.
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub instruments: bool,
    /// Couleur de la carrosserie (`#rrggbb`) ; vide : celle de la famille.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// Pièces.
    pub parts: Vec<Part>,
    /// Remorques ou wagons, dans l'ordre (phase 167).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trailers: Vec<Towed>,
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

/// Masse, centre de gravité et inertie d'un ensemble de pièces, réservoirs pleins.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MassReport {
    /// Masse totale, carburant compris (kg).
    pub mass: f32,
    /// Dont carburant (kg).
    pub fuel: f32,
    /// Centre de gravité (m).
    pub center: Vec3,
    /// Inertie autour de X, Y et Z au centre de gravité (kg·m²).
    pub inertia: Vec3,
    /// Produit d'inertie YZ (kg·m²).
    pub inertia_yz: f32,
}

fn library() -> Result<&'static Library, String> {
    Library::builtin().map_err(|e| e.to_string())
}

/// Une pièce réelle : les pièces symétriques en font deux.
pub(super) struct Piece<'a> {
    pub part: &'a Part,
    pub at: Vec3,
    /// −1 pour l'exemplaire symétrique.
    pub side: f32,
    pub mass: f32,
    pub fuel: f32,
}

impl Piece<'_> {
    pub fn quat(&self) -> glam::Quat {
        let q = self.part.quat();
        // Symétrie par rapport au plan X = 0.
        glam::Quat::from_xyzw(q.x, q.y * self.side, q.z * self.side, q.w)
    }

    pub fn radius(&self) -> f32 {
        self.part.dims().max_element() * 0.5
    }
}

fn label(p: &Piece) -> String {
    if !p.part.mirror {
        p.part.name.clone()
    } else if p.at.x < 0.0 {
        format!("{} (gauche)", p.part.name)
    } else {
        format!("{} (droite)", p.part.name)
    }
}

impl Design {
    /// Plan de la famille `family`, aide complète, usure réelle.
    #[must_use]
    pub fn new(family: VehicleKind, parts: Vec<Part>) -> Self {
        Self {
            family,
            assist: 1.0,
            wear: 1.0,
            instruments: true,
            color: String::new(),
            parts,
            trailers: Vec::new(),
        }
    }

    /// Pièce `name`.
    ///
    /// # Errors
    /// Message qui liste les pièces.
    pub fn part(&self, name: &str) -> Result<usize, String> {
        self.parts
            .iter()
            .position(|p| p.name == name)
            .ok_or_else(|| {
                format!(
                    "pièce « {name} » introuvable ; pièces : {}",
                    self.parts
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
    }

    /// Fusionne un objet JSON : `assist`, `wear`, `instruments`, `color` (« rouge » ou
    /// `#rrggbb`), et `parts` = `{"nom de pièce": {…}}`. Dans une pièce, les réglages s'écrivent directement (`{"moteur": {"power_kw": 200}}`) ;
    /// `null` retire la pièce ; un nom nouveau avec `kind` et `size` l'ajoute.
    ///
    /// # Errors
    /// Champ, pièce ou réglage inconnu, avec la liste de ce qui existe.
    pub fn merged(&self, patch: &serde_json::Map<String, Value>) -> Result<Self, String> {
        let mut next = self.clone();
        for (key, value) in patch {
            let number = || {
                value
                    .as_f64()
                    .map(|v| v as f32)
                    .ok_or_else(|| format!("`{key}` : nombre attendu, reçu {value}"))
            };
            match key.as_str() {
                "assist" => next.assist = number()?,
                "wear" => next.wear = number()?,
                "trailers" => next.trailers = read_trailers(&self.trailers, value)?,
                "instruments" => {
                    next.instruments = value.as_bool().ok_or_else(|| {
                        format!("`instruments` : true ou false attendu, reçu {value}")
                    })?;
                }
                "color" => {
                    let text = value
                        .as_str()
                        .ok_or_else(|| format!("`color` : texte attendu, reçu {value}"))?;
                    next.color = if text.is_empty() {
                        String::new()
                    } else {
                        crate::paint::color_of(text)?
                    };
                }
                "parts" => {
                    let Some(parts) = value.as_object() else {
                        return Err(
                            "`parts` : objet attendu, ex. {\"moteur\": {\"power_kw\": 200}}".into(),
                        );
                    };
                    for (name, patch) in parts {
                        next.edit(name, patch)?;
                    }
                }
                _ => {
                    return Err(format!(
                        "champ « {key} » inconnu pour un véhicule assemblé ; champs : assist, wear, instruments, color, parts, trailers"
                    ));
                }
            }
        }
        Ok(next)
    }

    /// Change, ajoute ou retire (`null`) la pièce `name`.
    ///
    /// # Errors
    /// Pièce ou réglage inconnu, valeur invalide.
    pub fn edit(&mut self, name: &str, patch: &Value) -> Result<(), String> {
        if patch.is_null() {
            let i = self.part(name)?;
            self.parts.remove(i);
            return Ok(());
        }
        let Some(fields) = patch.as_object() else {
            return Err(format!(
                "pièce « {name} » : objet JSON attendu, reçu {patch}"
            ));
        };
        let known = self.part(name);
        let mut json = match &known {
            Ok(i) => serde_json::to_value(&self.parts[*i]).map_err(|e| e.to_string())?,
            // Une pièce nouvelle dit au moins ce qu'elle est et sa taille.
            Err(e) if !fields.contains_key("kind") => {
                return Err(format!(
                    "{e} ; pour l'ajouter, donner aussi `kind` ({}) et `size`",
                    PartKind::ALL.map(PartKind::name).join(", ")
                ));
            }
            Err(_) => serde_json::json!({ "name": name }),
        };
        for (key, value) in fields {
            const FIELDS: [&str; 10] = [
                "name", "kind", "position", "rotation", "size", "mirror", "mass", "material",
                "solid", "sections",
            ];
            if FIELDS.contains(&key.as_str()) {
                json[key] = value.clone();
                // Un nouveau matériau redonne la main au calcul de la masse.
                if matches!(key.as_str(), "material" | "solid")
                    && !fields.contains_key("mass")
                    && let Some(o) = json.as_object_mut()
                {
                    o.remove("mass");
                }
            } else if key == "settings" {
                for (k, v) in value.as_object().into_iter().flatten() {
                    json["settings"][k] = v.clone();
                }
            } else {
                json["settings"][key] = value.clone();
            }
        }
        let part: Part = serde_json::from_value(json)
            .map_err(|e| format!("pièce « {name} » : {e} (champs : name, kind, position, rotation, size, mirror, mass, material, solid, sections, et les réglages de la sorte)"))?;
        part.check()?;
        match known {
            Ok(i) => self.parts[i] = part,
            Err(_) => self.parts.push(part),
        }
        Ok(())
    }

    /// Même véhicule, `ratio` fois plus lourd : les longueurs suivent la racine cubique, la
    /// puissance garde les mêmes performances (loi de similitude de Froude : m^7/6).
    #[must_use]
    pub fn scaled(&self, ratio: f32) -> Self {
        self.stretched(ratio.cbrt(), ratio)
    }

    /// Longueurs × `length`, masses × `mass`, puissances et poussées en proportion.
    #[must_use]
    pub fn stretched(&self, length: f32, mass: f32) -> Self {
        let mut next = self.clone();
        for p in &mut next.parts {
            p.position = p.position.map(|v| v * length);
            p.size = p.size.map(|v| (v * length).clamp(0.001, 500.0));
            // Une masse calculée suit déjà le cube des longueurs.
            p.mass = p.mass.map(|m| m * mass);
            for (name, factor) in [
                ("power_kw", mass * length.sqrt()),
                ("thrust", mass),
                ("capacity", mass),
                ("antiroll", mass),
                ("travel", length.min(2.0)),
            ] {
                let Some(s) = p.kind.settings().iter().find(|s| s.name == name) else {
                    continue;
                };
                // Le `travel` d'une aile est un angle : une maquette braque comme l'original.
                if name == "travel" && p.kind == PartKind::Wing {
                    continue;
                }
                let value = (p.get(name) * factor).clamp(s.range.0, s.range.1);
                p.settings.insert(name.to_owned(), value);
            }
        }
        next
    }

    fn check(&self) -> Result<(), String> {
        if self.parts.is_empty() {
            return Err("aucune pièce : partir d'un exemple est le plus simple".into());
        }
        if !(0.0..=1.0).contains(&self.assist) {
            return Err(format!("`assist` vaut {}, 0 à 1 attendu", self.assist));
        }
        if !(0.0..=1.0e6).contains(&self.wear) {
            return Err(format!("`wear` vaut {}, 0 à 1 000 000 attendu", self.wear));
        }
        if let Some(t) = self.trailers.iter().find(|t| t.count == 0 || t.count > 64) {
            return Err(format!(
                "`count` d'une remorque vaut {}, 1 à 64 attendu",
                t.count
            ));
        }
        for (i, part) in self.parts.iter().enumerate() {
            part.check()?;
            if self.parts[..i].iter().any(|p| p.name == part.name) {
                return Err(format!("deux pièces s'appellent « {} »", part.name));
            }
        }
        let count: usize = self.parts.iter().map(|p| 1 + usize::from(p.mirror)).sum();
        if count > MAX_PARTS {
            return Err(format!(
                "{count} pièces (exemplaires symétriques compris), {MAX_PARTS} au plus"
            ));
        }
        Ok(())
    }

    fn pieces(&self, library: &Library) -> Result<Vec<Piece<'_>>, String> {
        let mut out = Vec::new();
        for part in &self.parts {
            let mass = part_mass(part, library)?;
            let fuel = if part.kind == PartKind::Tank {
                part.get("capacity") * part.get("density")
            } else {
                0.0
            };
            let at = Vec3::from_array(part.position);
            out.push(Piece {
                part,
                at,
                side: 1.0,
                mass,
                fuel,
            });
            if part.mirror {
                out.push(Piece {
                    part,
                    at: Vec3::new(-at.x, at.y, at.z),
                    side: -1.0,
                    mass,
                    fuel,
                });
            }
        }
        Ok(out)
    }

    /// Masse, centre de gravité et inertie.
    ///
    /// # Errors
    /// Pièce invalide ou matériau inconnu.
    pub fn masses(&self) -> Result<MassReport, String> {
        self.check()?;
        let report = weigh(&self.pieces(library()?)?);
        if report.mass < 1.0 {
            return Err(format!(
                "le véhicule pèse {:.2} kg, 1 kg au moins",
                report.mass
            ));
        }
        Ok(report)
    }

    /// Assemble les pièces : bilan des masses, puis physique.
    ///
    /// # Errors
    /// Pièce invalide, matériau inconnu, ou ensemble qui ne peut pas marcher.
    pub fn assemble(&self) -> Result<Built, String> {
        let masses = self.masses()?;
        let pieces = self.pieces(library()?)?;
        let mut warnings = Vec::new();
        if masses.center.x.abs() > 0.03 {
            warnings.push(format!(
                "le centre de gravité est à {:.2} m du milieu : le véhicule penchera ou tirera d'un côté",
                masses.center.x
            ));
        }
        let mut land_warnings = Vec::new();
        let (low, high) = bounds(&pieces);
        let core = if is_car(self.family, &pieces) {
            Core::Car(Box::new(car(self, &pieces, &masses, low, high)?))
        } else {
            Core::Machine(Box::new(machine(self, &pieces, &masses, &mut warnings)?))
        };
        let land = super::land::assemble(self, &core, &pieces, &mut land_warnings)?;
        warnings.extend(land_warnings);
        Ok(Built {
            design: self.clone(),
            masses,
            warnings,
            family: self.family,
            size: high - low,
            low,
            fitted: pieces
                .iter()
                .map(|p| Fitted {
                    name: label(p),
                    kind: p.part.kind,
                    at: p.at,
                })
                .collect(),
            core,
            land,
        })
    }

    /// Corps rigide et pièces d'une remorque : ni moteur ni famille à vérifier.
    pub(super) fn as_trailer(&self) -> Result<(Machine, Vec<Piece<'_>>), String> {
        let masses = self.masses()?;
        let pieces = self.pieces(library()?)?;
        let machine = rigid(self, &pieces, &masses)?;
        Ok((machine, pieces))
    }
}

/// Masse d'un exemplaire (kg).
fn part_mass(part: &Part, library: &Library) -> Result<f32, String> {
    if let Some(mass) = part.mass {
        return Ok(mass);
    }
    let (matter, solid) = part.kind.default_matter();
    let name = part.material.as_deref().unwrap_or(matter);
    let material = library
        .material(name)
        .map_err(|e| format!("pièce « {} » : {e}", part.name))?;
    let density = material.value(Property::Density).ok_or_else(|| {
        format!(
            "pièce « {} » : la densité de « {name} » est inconnue ; donner `mass`",
            part.name
        )
    })? as f32;
    let s = part.dims();
    let volume = match part.kind {
        // Cylindre couché : roue ; disque de pales : rotor et hélice.
        PartKind::Wheel | PartKind::Propeller | PartKind::Rotor => {
            std::f32::consts::FRAC_PI_4 * s.x * s.y * s.z
        }
        _ => s.x * s.y * s.z,
    };
    Ok(density * volume * part.solid.unwrap_or(solid))
}

fn weigh(pieces: &[Piece]) -> MassReport {
    let mut mass = 0.0;
    let mut fuel = 0.0;
    let mut center = Vec3::ZERO;
    for p in pieces {
        mass += p.mass + p.fuel;
        fuel += p.fuel;
        center += p.at * (p.mass + p.fuel);
    }
    let center = if mass > 0.0 {
        center / mass
    } else {
        Vec3::ZERO
    };
    let mut tensor = Mat3::ZERO;
    for p in pieces {
        let m = p.mass + p.fuel;
        let s = p.part.dims();
        // Boîte pleine pour la pièce, plus le transport au centre de gravité (Huygens).
        let own = Mat3::from_diagonal(
            Vec3::new(
                s.y * s.y + s.z * s.z,
                s.x * s.x + s.z * s.z,
                s.x * s.x + s.y * s.y,
            ) * (m / 12.0),
        );
        let r = Mat3::from_quat(p.quat());
        let d = p.at - center;
        let outer = Mat3::from_cols(d * d.x, d * d.y, d * d.z);
        tensor += r * own * r.transpose() + (Mat3::IDENTITY * d.length_squared() - outer) * m;
    }
    MassReport {
        mass,
        fuel,
        center,
        inertia: Vec3::new(tensor.x_axis.x, tensor.y_axis.y, tensor.z_axis.z),
        inertia_yz: tensor.y_axis.z,
    }
}

/// Boîte qui contient toutes les pièces.
pub(super) fn bounds(pieces: &[Piece]) -> (Vec3, Vec3) {
    let mut low = Vec3::splat(f32::MAX);
    let mut high = Vec3::splat(f32::MIN);
    for p in pieces {
        let h = p.part.dims() * 0.5;
        let r = Mat3::from_quat(p.quat());
        let reach = Vec3::new(
            r.row(0).abs().dot(h),
            r.row(1).abs().dot(h),
            r.row(2).abs().dot(h),
        );
        low = low.min(p.at - reach);
        high = high.max(p.at + reach);
    }
    (low, high)
}

fn of<'a>(pieces: &'a [Piece<'a>], kind: PartKind) -> impl Iterator<Item = &'a Piece<'a>> {
    pieces.iter().filter(move |p| p.part.kind == kind)
}

/// Quatre roues sur deux essieux et rien qui vole ou flotte : une voiture.
fn is_car(family: VehicleKind, pieces: &[Piece]) -> bool {
    let wheels: Vec<Vec3> = of(pieces, PartKind::Wheel).map(|p| p.at).collect();
    let other = [
        PartKind::Propeller,
        PartKind::Rotor,
        PartKind::Hull,
        PartKind::Ballast,
        PartKind::Sail,
        PartKind::Thruster,
        PartKind::Track,
        PartKind::Turret,
        PartKind::Arm,
        PartKind::Bogie,
    ];
    let front = wheels.iter().filter(|w| w.z < mid(&wheels)).count();
    family == VehicleKind::Car
        && wheels.len() == 4
        && front == 2
        && !pieces
            .iter()
            .any(|p| other.contains(&p.part.kind) || p.part.get("control") > 0.0)
}

fn mid(wheels: &[Vec3]) -> f32 {
    wheels.iter().map(|w| w.z).sum::<f32>() / wheels.len().max(1) as f32
}

/// Pièce de sorte `kind` la plus proche de `at`.
fn nearest<'a>(pieces: &'a [Piece<'a>], kind: PartKind, at: Vec3) -> Option<&'a Piece<'a>> {
    of(pieces, kind).min_by(|a, b| a.at.distance(at).total_cmp(&b.at.distance(at)))
}

/// Pièce `kind` qui sert la roue en `at` : à moins d'un diamètre et demi.
fn serving<'a>(
    pieces: &'a [Piece<'a>],
    kind: PartKind,
    at: Vec3,
    radius: f32,
) -> Option<&'a Piece<'a>> {
    nearest(pieces, kind, at).filter(|p| p.at.distance(at) < radius * 3.0)
}

#[allow(clippy::too_many_lines)]
fn car(
    design: &Design,
    pieces: &[Piece],
    m: &MassReport,
    low: Vec3,
    high: Vec3,
) -> Result<RealCarParams, String> {
    let wheels: Vec<&Piece> = of(pieces, PartKind::Wheel).collect();
    let centre = wheels.iter().map(|w| w.at.z).sum::<f32>() / 4.0;
    if centre.abs() > 0.03 || wheels.iter().any(|w| w.at.x.abs() < 0.2) {
        return Err(format!(
            "une voiture a ses essieux à égale distance de l'avant et de l'arrière du repère (z = 0) et ses roues à 0,2 m au moins du milieu ; milieu des essieux à z = {centre:.2} : décaler toutes les pièces de {:.2} m",
            -centre
        ));
    }
    let front: Vec<&&Piece> = wheels.iter().filter(|w| w.at.z < 0.0).collect();
    let rear: Vec<&&Piece> = wheels.iter().filter(|w| w.at.z >= 0.0).collect();
    let mean = |l: &[&&Piece], f: &dyn Fn(&Piece) -> f32| {
        l.iter().map(|p| f(p)).sum::<f32>() / l.len().max(1) as f32
    };
    let all = |f: &dyn Fn(&Piece) -> f32| wheels.iter().map(|p| f(p)).sum::<f32>() / 4.0;
    let radius = all(&|w| w.radius());
    let axle_y = all(&|w| w.at.y);
    let ground = axle_y - radius;
    let wheelbase = mean(&rear, &|w| w.at.z) - mean(&front, &|w| w.at.z);
    let track = all(&|w| w.at.x.abs()) * 2.0;
    let served = |axle: &[&&Piece], kind: PartKind, name: &str, none: f32| {
        mean(axle, &|w| {
            serving(pieces, kind, w.at, w.radius()).map_or(none, |p| p.part.get(name))
        })
    };
    let brake_mass = |axle: &[&&Piece]| {
        mean(axle, &|w| {
            serving(pieces, PartKind::Brake, w.at, w.radius()).map_or(0.5, |p| p.mass)
        })
        .clamp(0.5, 200.0)
    };
    let force = |axle: &[&&Piece]| 2.0 * served(axle, PartKind::Brake, "force", 0.0);
    let brakes = force(&front) + force(&rear);
    let engines: Vec<&Piece> = of(pieces, PartKind::Engine).collect();
    let power: f32 = engines.iter().map(|e| e.part.get("power_kw")).sum();
    if power <= 0.0 {
        return Err("une voiture a besoin d'un moteur (pièce « engine »)".into());
    }
    let main = engines[0];
    let electric = main.part.get("electric").round();
    let redline = main.part.get("redline_rpm");
    let drives = |axle: &[&&Piece]| mean(axle, &|w| w.part.get("drive"));
    let (df, dr) = (drives(&front), drives(&rear));
    if df + dr <= 0.0 {
        return Err(
            "aucune roue motrice : régler `drive` à 1 sur les roues avant, arrière ou les quatre"
                .into(),
        );
    }
    if front
        .iter()
        .chain(&rear)
        .all(|w| w.part.get("steer") <= 0.0)
    {
        return Err(
            "aucune roue directrice : régler `steer` (ex. 35 degrés) sur les roues avant".into(),
        );
    }
    let (power_rpm, torque_rpm) = if electric > 0.5 {
        (redline * 0.45, redline * 0.3)
    } else {
        (redline * 0.85, redline * 0.5)
    };
    // Le couple culmine avant la puissance : +15 % sur le couple au régime de puissance.
    let boost = if electric > 0.5 { 1.0 } else { 1.15 };
    let torque = power * 1000.0 / (power_rpm / RPM) * boost;
    let (width, length) = (high.x - low.x, high.z - low.z);
    let wing = |sign: f32| -> f32 {
        of(pieces, PartKind::Wing)
            .filter(|w| w.at.z * sign > 0.0)
            .map(|w| {
                let s = w.part.dims();
                let lift = w.part.get("camber") + 4.0 * w.part.get("incidence").to_radians();
                -lift * s.x * s.z
            })
            .sum()
    };
    let wing_drag: f32 = of(pieces, PartKind::Wing)
        .map(|w| 0.05 * w.part.dims().x * w.part.dims().z)
        .sum();
    let bodies: f32 = of(pieces, PartKind::Body)
        .map(|b| b.part.get("drag") * b.part.dims().x * b.part.dims().y)
        .fold(0.0, f32::max);
    let drag_area = if bodies > 0.0 {
        bodies + wing_drag
    } else {
        0.45 * width * (high.y - ground) * 0.8 + wing_drag
    };
    let capacity: f32 = of(pieces, PartKind::Tank)
        .map(|t| t.part.get("capacity"))
        .sum();
    let weight = (m.mass - m.fuel).max(1.0);
    let base = RealCarParams::default();
    let heavy = weight > 6000.0;
    let pressure = all(&|w| w.part.get("pressure"));
    let mut p = RealCarParams {
        mass: weight,
        fuel_capacity: capacity.max(1.0),
        fuel_consumption: main.part.get("consumption"),
        length,
        width,
        height: high.y - ground,
        wheelbase,
        track,
        ride_height: -ground,
        cg_height: m.center.y - ground,
        front_weight: 0.5 - m.center.z / wheelbase,
        wheel_radius: radius,
        wheel_inertia: all(&|w| 0.75 * w.mass * w.radius() * w.radius()).max(0.05),
        inertia_pitch: m.inertia.x,
        inertia_yaw: m.inertia.y,
        inertia_roll: m.inertia.z,
        max_steer: mean(&front, &|w| w.part.get("steer"))
            .to_radians()
            .max(0.05),
        spring_front: served(&front, PartKind::Suspension, "frequency", 4.0),
        spring_rear: served(&rear, PartKind::Suspension, "frequency", 4.0),
        damper_bump: all(&|w| {
            serving(pieces, PartKind::Suspension, w.at, w.radius())
                .map_or(0.3, |s| s.part.get("bump"))
        }),
        damper_rebound: all(&|w| {
            serving(pieces, PartKind::Suspension, w.at, w.radius())
                .map_or(0.3, |s| s.part.get("rebound"))
        }),
        antiroll_front: served(&front, PartKind::Suspension, "antiroll", 0.0),
        antiroll_rear: served(&rear, PartKind::Suspension, "antiroll", 0.0),
        suspension_travel: all(&|w| {
            serving(pieces, PartKind::Suspension, w.at, w.radius())
                .map_or(0.02, |s| s.part.get("travel"))
        }),
        tyre_grip: all(&|w| w.part.get("grip")),
        tyre_softness: all(&|w| w.part.get("softness")),
        tyre_winter: all(&|w| w.part.get("winter")),
        tyre_pressure: pressure,
        tyre_best_pressure: if heavy { 7.5 } else { base.tyre_best_pressure },
        rolling_resistance: if heavy { 0.02 } else { base.rolling_resistance },
        brake_force: brakes.max(0.01),
        brake_bias: if brakes > 0.0 {
            force(&front) / brakes
        } else {
            0.5
        },
        disc_front: brake_mass(&front),
        disc_rear: brake_mass(&rear),
        brake_fade_temp: all(&|w| {
            serving(pieces, PartKind::Brake, w.at, w.radius())
                .map_or(base.brake_fade_temp, |b| b.part.get("fade_temp"))
        }),
        drum_rear: served(&rear, PartKind::Brake, "drum", 0.0).round(),
        abs: served(&front, PartKind::Brake, "abs", 0.0).round(),
        traction_control: f32::from(u8::from(design.assist >= 0.3)),
        stability_control: f32::from(u8::from(design.assist >= 0.3)),
        electric,
        power_kw: power,
        power_rpm,
        torque_nm: torque,
        torque_rpm,
        idle_rpm: if electric > 0.5 { 0.0 } else { redline * 0.13 },
        redline_rpm: redline,
        engine_inertia: 0.0016 * power * (6500.0 / redline).powi(2),
        engine_brake: torque * 0.2,
        clutch_torque: torque * 1.8,
        front_drive: df / (df + dr),
        drag_area,
        downforce_front: wing(-1.0),
        downforce_rear: wing(1.0),
        max_wade_depth: (m.center.y - ground).max(0.2),
        // L'aide complète garde une voiture réaliste, facile à tenir ; l'arcade se règle à part.
        arcade: 0.0,
        ..base
    };
    gear_for(&mut p, main.part.get("gears"), main.part.get("limit_kmh"));
    if let Some((name, value, expected)) = p.mistake() {
        let hint = match name {
            "front_weight" => {
                " : le centre de gravité est trop près d'un essieu, déplacer le moteur ou le réservoir"
            }
            "cg_height" => " : pièces lourdes trop hautes ou trop basses",
            _ => "",
        };
        return Err(format!(
            "`{name}` vaut {value:.3}, attendu {expected}{hint}"
        ));
    }
    Ok(p)
}

/// Étage la boîte : premier rapport à la limite d'adhérence, dernier à la vitesse maximale,
/// ou au bout du régime à la vitesse bridée `limit_kmh`.
fn gear_for(p: &mut RealCarParams, gears: f32, limit_kmh: f32) {
    // Vitesse où la puissance égale la traînée et le roulement.
    let power = p.power_kw * 1000.0 * p.driveline_efficiency;
    let mut top = 5.0;
    while top < 150.0
        && (0.5 * AIR_DENSITY * p.drag_area * top * top + p.rolling_resistance * p.mass * GRAVITY)
            * top
            < power
    {
        top += 0.5;
    }
    let limited = limit_kmh > 0.0 && limit_kmh / 3.6 < top;
    if limited {
        top = (limit_kmh / 3.6).max(1.0);
    }
    let wheel_at_top = top / p.wheel_radius * RPM;
    // Un seul rapport : le moteur électrique va presque au bout de son régime.
    let at_top = if limited {
        p.redline_rpm
    } else if p.electric > 0.5 {
        p.redline_rpm * 0.95
    } else {
        p.power_rpm * 1.05
    };
    let last = at_top / wheel_at_top;
    let push = 1.1 * p.tyre_grip * 0.6 * p.mass * GRAVITY;
    let first = (push * p.wheel_radius / (p.torque_nm * p.driveline_efficiency)).max(last);
    let count = if p.electric > 0.5 {
        1
    } else {
        gears.round().clamp(1.0, 8.0) as usize
    };
    p.final_drive = last / 0.85;
    let mut ratios = [0.0f32; 8];
    for (i, r) in ratios.iter_mut().take(count).enumerate() {
        let k = if count == 1 {
            1.0
        } else {
            i as f32 / (count - 1) as f32
        };
        // Écarts de plus en plus serrés vers le haut.
        let k = 1.0 - (1.0 - k).powf(1.25);
        *r = 0.85 * (first / last).clamp(1.0, 12.0).powf(1.0 - k);
    }
    [
        p.gear_1, p.gear_2, p.gear_3, p.gear_4, p.gear_5, p.gear_6, p.gear_7, p.gear_8,
    ] = ratios;
    p.reverse_gear = (p.gear_1 * 0.95).max(0.1);
}

/// Corps rigide et pièces actives, sans se demander si l'ensemble peut avancer.
#[allow(clippy::too_many_lines)]
fn rigid(design: &Design, pieces: &[Piece], m: &MassReport) -> Result<Machine, String> {
    let cg = m.center;
    let power: f32 = of(pieces, PartKind::Engine)
        .map(|e| e.part.get("power_kw") * 1000.0)
        .sum();
    // Le moteur se partage entre hélices, rotors et roues motrices, les rotors selon leur
    // rayon : un rotor de queue reçoit environ un dixième du total.
    let share = |p: &Piece| match p.part.kind {
        PartKind::Propeller => 1.0,
        PartKind::Rotor => p.radius(),
        PartKind::Wheel | PartKind::Track | PartKind::Bogie => p.part.get("drive"),
        _ => 0.0,
    };
    let shares: f32 = pieces.iter().map(share).sum();
    let bare = design.family == VehicleKind::Train;
    if shares > 0.0 && power <= 0.0 && !bare {
        return Err(
            "hélices, rotors, chenilles et roues motrices ont besoin d'un moteur (pièce « engine »)".into(),
        );
    }
    let part_power = |p: &Piece| {
        if shares > 0.0 {
            power * share(p) / shares
        } else {
            0.0
        }
    };
    let mut elements = Vec::new();
    let measured = of(pieces, PartKind::Body).any(|p| p.part.get("tunnel") > 0.0);
    let mut spin = 1.0;
    let mut cells = 0;
    for (index, p) in pieces.iter().enumerate() {
        let s = p.part.dims();
        let q = p.quat();
        let at = p.at - cg;
        let element = match p.part.kind {
            PartKind::Body if p.part.get("tunnel") > 0.0 => Element::Airframe {
                tables: Airframe::numbered(p.part.get("tunnel"))?,
                engine: false,
            },
            // Déjà comptées dans les mesures de l'avion entier.
            PartKind::Wing if measured => continue,
            PartKind::Body | PartKind::Chassis => {
                let (front, side) = if p.part.kind == PartKind::Body {
                    (p.part.get("drag"), p.part.get("drag_side"))
                } else if of(pieces, PartKind::Body).next().is_none()
                    && of(pieces, PartKind::Hull).next().is_none()
                {
                    (0.9, 1.1)
                } else {
                    continue;
                };
                Element::Drag {
                    area: Vec3::new(s.y * s.z * side, s.x * s.z * side, s.x * s.y * front),
                    // Même moment d'ordre deux qu'une longueur continue.
                    reach: s.z / 12f32.sqrt(),
                }
            }
            PartKind::Wing => {
                let (span, chord) = (s.x, s.z);
                Element::Wing(Wing {
                    area: span * chord,
                    aspect: span / chord,
                    // Une aile et son exemplaire symétrique forment une seule voilure.
                    pair: if p.part.mirror { 2.0 } else { 1.0 },
                    along: q * Vec3::NEG_Z,
                    normal: q * Vec3::Y,
                    incidence: p.part.get("incidence").to_radians(),
                    camber: p.part.get("camber"),
                    control: p.part.get("control"),
                    flap: p.part.get("flap"),
                    stall: p.part.get("stall").to_radians(),
                    section: Section::of_code(p.part.get("profile")),
                    travel: p.part.get("travel").to_radians(),
                    // Quatre bandes où le roulis et les volets comptent, deux ailleurs, une seule
                    // pour un safran ou une barre de plongée.
                    strips: match design.family {
                        VehicleKind::Boat | VehicleKind::Submarine => 1,
                        _ if s.x > 2.0 => 4,
                        _ => 2,
                    },
                })
            }
            PartKind::Propeller => Element::Propeller(Propeller {
                axis: q * Vec3::NEG_Z,
                radius: p.radius(),
                power: part_power(p),
                efficiency: p.part.get("efficiency"),
                steer: p.part.get("steer").to_radians(),
                reverse: p.part.get("reverse"),
            }),
            PartKind::Rotor => {
                let axis = q * Vec3::Y;
                let lifts = axis.y.abs() > 0.5;
                if lifts {
                    spin = -spin;
                }
                let (radius, power) = (p.radius(), part_power(p));
                let efficiency = p.part.get("efficiency");
                let thrust = disc_thrust(power * efficiency, AIR_DENSITY, radius, 0.0);
                let tip = match p.part.get("tip_speed") {
                    // Un petit rotor tourne moins vite au bout, pour le bruit.
                    0.0 if radius < 1.0 => 110.0,
                    0.0 => BLADE_TIP_SPEED,
                    set => set.max(20.0),
                };
                Element::Rotor(Rotor {
                    axis,
                    radius,
                    power,
                    efficiency,
                    blades: Blades::sized(radius, thrust.max(0.01), efficiency, tip, p.mass),
                    tilt: p.part.get("tilt").to_radians(),
                    spin: if lifts { spin } else { 0.0 },
                })
            }
            PartKind::Hull => {
                let tube = design.family == VehicleKind::Submarine;
                let wanted = p.part.get("compartments").round() as usize;
                // Chaque coque garde au moins un compartiment.
                let room = MAX_CELLS.saturating_sub(cells).max(1);
                let form = p.part.hull(tube, wanted.clamp(1, room), q);
                let first = cells;
                cells += form.cells.len();
                Element::Hull(Hull {
                    drag: p.part.get("drag"),
                    drag_side: p.part.get("drag_side"),
                    first,
                    foam: p.part.get("foam"),
                    open: p.part.get("deck") < 0.5,
                    pump: p.part.get("pump") / 60_000.0,
                    crush: if tube { Some(crush(p, &form)?) } else { None },
                    form: Arc::new(form),
                })
            }
            PartKind::Ballast => Element::Ballast {
                volume: s.x * s.y * s.z,
                fill_time: p.part.get("fill_time"),
                air: p.part.get("air"),
            },
            PartKind::Thruster => {
                let axis = q * Vec3::NEG_Z;
                Element::Thruster(Thruster {
                    axis,
                    thrust: p.part.get("thrust"),
                    gimbal: p.part.get("gimbal").to_radians(),
                    breathes: p.part.get("jet") >= 0.5,
                })
            }
            PartKind::Track => Element::Track(Track {
                length: s.z,
                width: s.x,
                radius: s.y * 0.5,
                frequency: p.part.get("frequency"),
                top: p.part.get("top_kmh") / 3.6,
                power: part_power(p),
                grip: p.part.get("grip"),
                load: 0.0,
            }),
            PartKind::Bogie => Element::Wheel(Wheel {
                retracts: false,
                radius: s.y * 0.5,
                frequency: 2.0,
                bump: 0.4,
                rebound: 0.6,
                travel: 0.05,
                steer: 0.0,
                power: part_power(p),
                brake: p.part.get("brake"),
                abs: true,
                grip: 0.3,
                winter: 0.0,
                load: 0.0,
            }),
            PartKind::Wheel => {
                let radius = p.radius();
                let spring = serving(pieces, PartKind::Suspension, p.at, radius);
                let brake = serving(pieces, PartKind::Brake, p.at, radius);
                let get =
                    |x: Option<&Piece>, name: &str, none: f32| x.map_or(none, |x| x.part.get(name));
                Element::Wheel(Wheel {
                    radius,
                    frequency: get(spring, "frequency", 3.0),
                    bump: get(spring, "bump", 0.4),
                    rebound: get(spring, "rebound", 0.6),
                    travel: get(spring, "travel", 0.08),
                    steer: p.part.get("steer").to_radians(),
                    power: part_power(p),
                    brake: get(brake, "force", 0.0),
                    abs: get(brake, "abs", 0.0) >= 0.5,
                    grip: p.part.get("grip"),
                    winter: p.part.get("winter"),
                    load: 0.0,
                    retracts: p.part.get("retract") >= 0.5,
                })
            }
            PartKind::Parachute => Element::Canopy(Canopy {
                sail: Parachute {
                    area: std::f32::consts::FRAC_PI_4 * s.x * s.z,
                    drag: p.part.get("drag"),
                },
                glide: p.part.get("glide"),
            }),
            PartKind::Balloon => {
                let drag = p.part.get("drag") * std::f32::consts::FRAC_PI_4;
                let volume = std::f32::consts::PI / 6.0 * s.x * s.y * s.z;
                // Toile : 4 W par m² et par degré, rayonnement compris.
                let skin =
                    std::f32::consts::PI * (volume * 6.0 / std::f32::consts::PI).powf(2.0 / 3.0);
                Element::Balloon(Balloon {
                    hot: HotAir {
                        volume,
                        burner: p.part.get("burner_kw") * 1000.0,
                        loss: 4.0 * skin,
                        limit: p.part.get("max_temperature") + 273.15,
                    },
                    area: Vec3::new(s.y * s.z, s.x * s.z, s.x * s.y) * drag,
                })
            }
            PartKind::Sail => Element::Sail(Sail {
                area: s.z * s.y,
                // Le bas de la toile longe la coque, qui lui sert de miroir.
                aspect: 1.6 * s.y / s.z,
                camber: p.part.get("camber"),
                stall: p.part.get("stall").to_radians(),
            }),
            _ => continue,
        };
        elements.push((at, index as u8, element));
    }
    share_load(&mut elements);
    let wheels: Vec<Vec3> = of(pieces, PartKind::Wheel).map(|p| p.at).collect();
    let balance = !wheels.is_empty() && wheels.iter().all(|w| w.x.abs() < 0.12);
    let base = wheels.iter().map(|w| w.z).fold(f32::MIN, f32::max)
        - wheels.iter().map(|w| w.z).fold(f32::MAX, f32::min);
    let engines = |name: &str| -> f32 {
        of(pieces, PartKind::Engine)
            .map(|e| e.part.get(name) * e.part.get("power_kw"))
            .sum()
    };
    // kg/s à fond : g/kWh × kW = g/h.
    let burn = (engines("consumption") - {
        of(pieces, PartKind::Engine)
            .filter(|e| e.part.get("electric") >= 0.5)
            .map(|e| e.part.get("consumption") * e.part.get("power_kw"))
            .sum::<f32>()
    }) / 3.6e6
        + of(pieces, PartKind::Thruster)
            .map(|t| t.part.get("thrust") / (t.part.get("isp") * GRAVITY))
            .sum::<f32>();
    let battery: f32 = of(pieces, PartKind::Tank)
        .filter(|t| t.part.get("density") <= 0.0)
        .map(|t| t.part.get("capacity") * 3.6e6)
        .sum();
    let endurance = if m.fuel > 0.0 && burn > 0.0 {
        m.fuel / burn
    } else if battery > 0.0 && power > 0.0 {
        battery / power
    } else {
        0.0
    };
    // La structure seule touche le sol : ni roues, ni ailes, ni rotors.
    let structure = |p: &&Piece| {
        matches!(
            p.part.kind,
            PartKind::Chassis | PartKind::Body | PartKind::Hull
        )
    };
    let solid: Vec<Piece> = pieces
        .iter()
        .filter(structure)
        .map(|p| Piece { part: p.part, ..*p })
        .collect();
    let (low, high) = bounds(if solid.is_empty() { pieces } else { &solid });
    let mut machine = Machine {
        mass: m.mass,
        fuel: m.fuel,
        cg,
        inertia: m.inertia.max(Vec3::splat(1e-3)),
        inertia_yz: m.inertia_yz,
        low: low - cg,
        high: high - cg,
        assist: design.assist,
        balance,
        wheelbase: if wheels.len() > 1 { base.max(0.1) } else { 0.0 },
        power,
        engines: pieces
            .iter()
            .enumerate()
            .filter(|(_, p)| p.part.kind == PartKind::Engine)
            .map(|(i, p)| (i as u8, p.part.get("power_kw") * 1000.0))
            .collect(),
        endurance,
        elements,
        hydro: None,
        ship: None,
    };
    machine.hydro = machine.hydrostatics();
    if design.family == VehicleKind::Boat {
        let tank = of(pieces, PartKind::Hull).find_map(|p| Tank::numbered(p.part.get("tank")));
        machine.ship = Ship::of(&machine, tank);
    }
    Ok(machine)
}

fn machine(
    design: &Design,
    pieces: &[Piece],
    m: &MassReport,
    warnings: &mut Vec<String>,
) -> Result<Machine, String> {
    let machine = rigid(design, pieces, m)?;
    let wheels: Vec<Vec3> = of(pieces, PartKind::Wheel).map(|p| p.at).collect();
    let balance = machine.balance;
    let count = |k: PartKind| of(pieces, k).count();
    // Ce que chaque famille doit avoir, dit avant le premier essai.
    let missing = |what: &str, fix: &str| Err(format!("{what} : {fix}"));
    match design.family {
        VehicleKind::Moto if !balance => {
            return missing(
                "une moto a ses deux roues dans l'axe",
                "placer les roues à x = 0",
            );
        }
        VehicleKind::Car if wheels.len() < 3 && count(PartKind::Track) == 0 => {
            return missing(
                "il faut trois roues au moins, ou des chenilles",
                "ajouter des pièces « wheel » ou « track »",
            );
        }
        VehicleKind::Boat if count(PartKind::Hull) == 0 => {
            return missing(
                "un bateau a besoin d'une coque",
                "ajouter une pièce « hull »",
            );
        }
        VehicleKind::Submarine if count(PartKind::Ballast) == 0 || count(PartKind::Hull) == 0 => {
            return missing(
                "un sous-marin a besoin d'une coque et d'un ballast",
                "ajouter une pièce « hull » et une pièce « ballast »",
            );
        }
        VehicleKind::Plane if count(PartKind::Wing) == 0 => {
            return missing(
                "un avion a besoin d'ailes",
                "ajouter une pièce « wing » avec `mirror`",
            );
        }
        VehicleKind::Helicopter if machine.hover_margin() <= 0.0 => {
            return missing(
                "un hélicoptère a besoin d'un rotor",
                "ajouter une pièce « rotor »",
            );
        }
        VehicleKind::Train if count(PartKind::Bogie) < 2 => {
            return missing(
                "un train roule sur deux bogies au moins",
                "ajouter des pièces « bogie »",
            );
        }
        VehicleKind::Aerostat if count(PartKind::Balloon) + count(PartKind::Parachute) == 0 => {
            return missing(
                "un aérostat a besoin d'un ballon ou d'une toile",
                "ajouter une pièce « balloon » ou « parachute »",
            );
        }
        VehicleKind::Aerostat if balloon_overloaded(&machine) => {
            return missing(
                "le ballon ne porte pas cette masse sans brûler sa toile",
                "agrandir l'enveloppe ou alléger",
            );
        }
        VehicleKind::Horse => {
            return missing("un cheval ne se construit pas", "choisir une autre famille");
        }
        _ => {}
    }
    warnings.extend(machine.advice(design.family));
    Ok(machine)
}

/// Profondeur de rupture (m) d'une coque de sous-marin, d'après sa tôle et ses couples.
fn crush(p: &Piece, form: &HullForm) -> Result<f32, String> {
    let (matter, _) = p.part.kind.default_matter();
    let name = p.part.material.as_deref().unwrap_or(matter);
    let material = library()?
        .material(name)
        .map_err(|e| format!("pièce « {} » : {e}", p.part.name))?;
    let value = |property: Property, none: f64| material.value(property).unwrap_or(none) as f32;
    let thickness = match p.part.get("thickness") {
        t if t > 0.0 => t,
        _ => p.mass / (value(Property::Density, 2700.0) * form.area),
    };
    let s = p.part.dims();
    // Entre deux couples, la tôle est un tube court.
    let tube = GasVolume {
        shell: Some(GasShell {
            material: name.to_owned(),
            thickness,
            temperature: None,
        }),
        ..GasVolume::new(GasShape::Cylinder, [s.x, p.part.get("frames"), s.y])
    };
    let pressure = se_gas::collapse_pressure(&tube, library()?)
        .map_err(|e| format!("pièce « {} » : {e}", p.part.name))?
        .unwrap_or(f64::MAX);
    // Comprimée, la tôle se plisse dès sa limite élastique, bien avant de se déchirer.
    let yields = f64::from(value(Property::YieldStrength, 200.0) * 2.0e6 * thickness)
        / f64::from(s.x.max(s.y));
    let pressure = pressure.min(yields);
    Ok((pressure / f64::from(WATER_DENSITY * GRAVITY)) as f32)
}

/// L'air le plus chaud que la toile supporte ne porte pas le ballon.
fn balloon_overloaded(m: &Machine) -> bool {
    m.elements.iter().any(|(_, _, e)| {
        matches!(e, Element::Balloon(b)
            if b.hot.temperature_for(m.mass, &Air::standard(0.0)).is_none())
    })
}

/// Répartit le poids sur les roues : chaque ressort est réglé pour sa charge.
fn share_load(elements: &mut [(Vec3, u8, Element)]) {
    let wheels: Vec<f32> = elements
        .iter()
        .filter(|(_, _, e)| matches!(e, Element::Wheel(_) | Element::Track(_)))
        .map(|(at, _, _)| at.z)
        .collect();
    if wheels.is_empty() {
        return;
    }
    let n = wheels.len() as f32;
    let mean = wheels.iter().sum::<f32>() / n;
    let spread = wheels.iter().map(|z| (z - mean).powi(2)).sum::<f32>();
    for (at, _, e) in elements {
        if let Element::Wheel(Wheel { load, .. }) | Element::Track(Track { load, .. }) = e {
            // Droite des moindres carrés : exacte pour deux essieux.
            let tilt = if spread > 1e-3 {
                -mean * (at.z - mean) / spread
            } else {
                0.0
            };
            *load = (1.0 / n + tilt).max(0.02);
        }
    }
}
