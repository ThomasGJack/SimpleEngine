//! Résistance d'un objet et force d'un choc, à partir des grandeurs réelles de la matière.
//!
//! - Plaque (mur, vitre, paroi de caisse) : contrainte et flèche sous une charge centrale,
//!   Roark, *Formulas for Stress and Strain*, table 11.4, cas 1b.
//! - Mur tenu par le bas : poutre encastrée.
//! - Bloc : fendage par compression diamétrale (essai brésilien).
//! - Choc : l'énergie se partage entre le contact (Hertz) et la flexion ; un projectile bref
//!   ne voit qu'une plaque infinie, dont l'impédance est `8·√(D·ρ·t)` (Olsson, 2000).
//! - Nombre de morceaux : surface de fissure payée par l'énergie du choc, `Gc = K²/E`.

use std::f64::consts::PI;

use glam::Vec3;
use se_matter::{Library, Material, Property};
use serde::Serialize;

use crate::components::{Anchors, Breakable, Grain, Rubble};
use crate::pattern::{half_extents, thinnest};

/// Part de l'énergie d'un choc qui ouvre des fissures ; le reste part en mouvement, en son et
/// en chaleur. Valeur estimée : elle ne règle que le nombre de morceaux.
const CRACK_SHARE: f64 = 0.05;
/// La même, pour ce qu'un choc écrase en traversant une paroi. Estimée aussi, plus faible :
/// l'essentiel part en poussière et en chaleur.
const CRUSH_SHARE: f64 = 0.01;
/// Gain de résistance le plus fort sous un choc : 1,5 à 2 mesuré à 100 /s.
const DYNAMIC: f64 = 2.0;
/// Résistance gardée par un objet déjà fissuré, morceaux encore coincés entre eux (estimée).
pub const CRACKED: f32 = 0.3;
/// Sous cette rigidité (Pa), une matière plie ou s'écrase au lieu de se briser.
const SOFT: f64 = 0.1e9;

/// Grandeurs utiles à la rupture, en unités SI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Brittle {
    /// Matériau.
    pub material: String,
    /// Famille du matériau : elle dit comment il se découpe.
    pub family: String,
    /// Résistance à la flexion (Pa).
    pub bending: f64,
    /// Résistance au cisaillement (Pa).
    pub shear: f64,
    /// Module d'Young (Pa).
    pub young: f64,
    /// Coefficient de Poisson.
    pub poisson: f64,
    /// Énergie pour ouvrir 1 m² de fissure (J/m²).
    pub crack_energy: f64,
    /// Densité (kg/m³).
    pub density: f64,
    /// Résistance à la compression (Pa).
    pub compression: f64,
    /// Compression de surface d'un verre trempé (Pa), comprise dans `bending` ; 0 ailleurs.
    pub temper: f64,
    /// Matière à grains (béton, pierre, brique) : ses fissures ne courent pas comme dans le verre.
    pub grainy: bool,
    /// Verre feuilleté : ses éclats restent collés à un film.
    pub laminated: bool,
    /// Bois : résistance à la traction en travers des fibres (Pa).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub across: Option<f64>,
    /// Valeurs jamais mesurées pour ce matériau, avec ce qui est pris à la place.
    pub assumptions: Vec<String>,
}

/// Valeur du matériau, sinon médiane de sa famille (signalée).
pub(crate) fn value(
    library: &Library,
    material: &Material,
    property: Property,
    notes: &mut Vec<String>,
) -> Option<f64> {
    if let Some(v) = material.value(property) {
        return Some(v);
    }
    let median = |family: &str| {
        let mut all: Vec<f64> = library
            .materials()
            .filter(|m| m.family == family)
            .filter_map(|m| m.value(property))
            .collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied()
    };
    // Carrelage, porcelaine et terre cuite n'ont rien des céramiques techniques (alumine…) qui
    // font la médiane de leur famille : leur pâte vitreuse casse comme du verre.
    if material.family == "ceramic" {
        let v = library.material("glass").ok()?.value(property)?;
        notes.push(format!(
            "{} : jamais mesurée pour « {} », valeur du verre ({v:.4} {})",
            property.label(),
            material.name_fr,
            property.unit()
        ));
        return Some(v);
    }
    // Une matière minérale sans mesure ressemble plus à du béton qu'à rien.
    let (v, from) = median(&material.family)
        .map(|v| (v, material.family.clone()))
        .or_else(|| {
            matches!(material.family.as_str(), "ice" | "soil" | "stone")
                .then(|| median("concrete").map(|v| (v, "concrete".to_owned())))?
        })?;
    notes.push(format!(
        "{} : jamais mesurée pour « {} », médiane de la famille « {from} » ({v:.4} {})",
        property.label(),
        material.name_fr,
        property.unit()
    ));
    Some(v)
}

impl Brittle {
    /// Énergie (J/m²) d'une fissure lancée. Dans le verre, elle court à plus d'un kilomètre par
    /// seconde et se divise dès que sa ténacité apparente atteint environ deux fois celle du
    /// départ (Döll, 1975 : 2 à 4) : elle coûte alors quatre fois plus.
    #[must_use]
    pub fn running(&self) -> f64 {
        let glassy = !self.grainy && matches!(self.family.as_str(), "glass" | "ceramic" | "ice");
        self.crack_energy * if glassy { 4.0 } else { 1.0 }
    }

    /// Vitesse du son dans la matière (m/s).
    fn sound(&self) -> f64 {
        (self.young / self.density.max(1.0)).sqrt()
    }

    /// Grandeurs de `name`.
    ///
    /// # Errors
    /// Matériau inconnu, ou matière qui plie au lieu de se briser.
    pub fn of(library: &Library, name: &str) -> Result<Self, String> {
        let material = library.material(name).map_err(|e| e.to_string())?;
        let bends = matches!(
            material.family.as_str(),
            "metal" | "rubber" | "textile" | "leather" | "tissue" | "liquid" | "gas" | "paper"
        ) || material
            .value(Property::YoungModulus)
            .is_some_and(|e| e * 1e9 < SOFT);
        if bends {
            return Err(format!(
                "« {} » plie ou s'étire au lieu de se briser. Matières cassables : verre, béton, \
                 brique, pierre, plâtre, céramique, bois, glace, plastique dur. Pour une matière \
                 souple (caoutchouc, mousse, gel), utiliser un corps mou (SoftBody)",
                material.name_fr
            ));
        }
        let mut notes = Vec::new();
        let missing = |p: Property| format!("« {} » : {} inconnue", material.name_fr, p.label());
        let young = value(library, material, Property::YoungModulus, &mut notes)
            .ok_or_else(|| missing(Property::YoungModulus))?
            * 1e9;
        let bending = material
            .value(Property::BendingStrength)
            .or_else(|| material.value(Property::TensileStrength))
            .or_else(|| {
                // Bois et panneaux : flexion ; le reste : traction.
                let first = if material.family == "wood" {
                    Property::BendingStrength
                } else {
                    Property::TensileStrength
                };
                value(library, material, first, &mut notes)
            })
            .ok_or_else(|| missing(Property::TensileStrength))?
            * 1e6;
        let shear = material
            .value(Property::ShearStrength)
            .map_or(bending, |v| v * 1e6);
        let toughness = value(library, material, Property::FractureToughness, &mut notes)
            .unwrap_or_else(|| {
                notes.push("ténacité inconnue, 1 MPa·√m pris".to_owned());
                1.0
            })
            * 1e6;
        let density = library.physics(material, false).density.value;
        // Une trempe ferme les rayures de la surface : il faut d'abord la vaincre.
        let temper = material
            .value(Property::SurfaceCompression)
            .map_or(0.0, |v| v * 1e6);
        let across = (material.family == "wood")
            .then(|| {
                value(
                    library,
                    material,
                    Property::TensileStrengthPerpendicular,
                    &mut notes,
                )
            })
            .flatten()
            .map(|v| v * 1e6);
        Ok(Self {
            material: material.id.clone(),
            family: material.family.clone(),
            bending: bending + temper,
            shear: shear + temper,
            temper,
            grainy: matches!(material.family.as_str(), "concrete" | "stone")
                || material
                    .tags
                    .iter()
                    .any(|t| t == "brick" || t == "concrete"),
            laminated: material.tags.iter().any(|t| t == "laminated_glass"),
            across,
            young,
            poisson: material.value(Property::PoissonRatio).unwrap_or(0.25),
            crack_energy: toughness * toughness / young,
            density,
            compression: material
                .value(Property::CompressiveStrength)
                .map_or(10.0 * bending, |v| v * 1e6),
            assumptions: notes,
        })
    }
}

impl Brittle {
    /// Même matière armée d'acier (`rebar` : part de la section) : les barres reprennent la
    /// flexion et le cisaillement, et il faut les étirer pour ouvrir une fissure.
    #[must_use]
    pub fn reinforced(mut self, rebar: f32) -> Self {
        let steel = f64::from(rebar.max(0.0)) * crate::structure::law::REBAR_YIELD;
        // M = ½·As·fy·0,8·h, rapporté au module b·h²/6 de la section pleine.
        self.bending = self.bending.max(2.4 * steel);
        self.shear = self.shear.max(0.25 * steel);
        // Une barre s'étire d'environ 1 cm sur sa longueur décollée avant de rompre.
        self.crack_energy += steel * 0.01;
        self
    }
}

/// Corps qui frappe.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Impact {
    /// Point touché (monde).
    pub point: Vec3,
    /// Sens du choc (monde, normé).
    pub direction: Vec3,
    /// Vitesse d'approche (m/s).
    pub speed: f32,
    /// Masse du corps qui frappe (kg).
    pub mass: f32,
    /// Rayon de courbure de ce qui touche (m).
    pub radius: f32,
    /// Module d'Young du corps qui frappe (Pa).
    pub young: f32,
}

/// Onde de choc d'une explosion à la surface d'un objet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Blow {
    /// Point visé (monde).
    pub point: Vec3,
    /// Sens de l'onde (monde, normé).
    pub direction: Vec3,
    /// Surpression de l'onde qui passe (Pa).
    pub pressure: f32,
    /// Surpression sur une surface qui lui fait face (Pa).
    pub reflected: f32,
    /// Durée d'un choc constant de même poussée (s).
    pub duration: f32,
}

/// Rigidité prise pour un corps dont la matière n'est pas donnée (bois dur, pierre tendre).
pub const DEFAULT_YOUNG: f32 = 1e10;

/// Forme utile au calcul.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Form {
    /// Petit côté, grand côté, épaisseur (m).
    Plate { short: f64, long: f64, thick: f64 },
    /// Hauteur et largeur du bloc (m).
    Block { height: f64, depth: f64 },
}

/// Résistance d'un objet précis.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resistance {
    matter: Brittle,
    form: Form,
    /// Contrainte de rupture en flexion, réglages compris (Pa).
    pub limit: f64,
    shear: f64,
    /// Mur tenu par le bas : hauteur du choc au-dessus du pied et largeur (m).
    cantilever: Option<(f64, f64)>,
    volume: f64,
}

/// Comment un objet cède.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Failure {
    /// Force atteinte (N).
    pub force: f32,
    /// Rayon de la zone qui se détache (m).
    pub radius: f32,
    /// Énergie disponible pour les fissures (J).
    pub energy: f32,
    /// Énergie prise au corps qui frappe avant la rupture (J).
    pub absorbed: f32,
    /// Énergie (J) qui écrase la matière sous un choc trop violent pour la faire fléchir. Elle
    /// ne règle que le nombre de morceaux.
    pub crushed: f32,
}

/// Coefficients β (contrainte) et α (flèche) de Roark selon grand côté / petit côté.
fn roark(ratio: f64) -> (f64, f64) {
    const TABLE: [(f64, f64, f64); 7] = [
        (1.0, 0.435, 0.1267),
        (1.2, 0.650, 0.1478),
        (1.4, 0.789, 0.1621),
        (1.6, 0.875, 0.1715),
        (1.8, 0.927, 0.1770),
        (2.0, 0.958, 0.1805),
        (4.0, 1.000, 0.1851),
    ];
    let r = ratio.max(1.0);
    for w in TABLE.windows(2) {
        let (a, b) = (w[0], w[1]);
        if r <= b.0 {
            let t = (r - a.0) / (b.0 - a.0);
            return (a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        }
    }
    (1.0, 0.1851)
}

/// Rayon équivalent d'une charge plus petite que l'épaisseur (Westergaard).
fn equivalent_radius(r0: f64, thick: f64) -> f64 {
    if r0 < 0.5 * thick {
        (1.6 * r0 * r0 + thick * thick).sqrt() - 0.675 * thick
    } else {
        r0
    }
}

/// Énergie (J) emmagasinée sous une force `f` : flexion et écrasement du contact (Hertz).
fn absorbed(f: f64, (stiffness, contact): (f64, f64)) -> f64 {
    f * f / (2.0 * stiffness) + 0.4 * f.powf(5.0 / 3.0) / contact.powf(2.0 / 3.0)
}

impl Resistance {
    fn build(
        matter: Brittle,
        half: Vec3,
        shell: Option<f32>,
        anchors: Anchors,
        strength: f32,
        joint: Option<f32>,
    ) -> Self {
        let axis = thinnest(half);
        let size = [
            f64::from(half.x) * 2.0,
            f64::from(half.y) * 2.0,
            f64::from(half.z) * 2.0,
        ];
        let (u, v) = (size[(axis + 1) % 3], size[(axis + 2) % 3]);
        let (short, long) = (u.min(v), u.max(v));
        let thick = shell.map_or(size[axis], f64::from);
        let form = if thick < 0.35 * short {
            Form::Plate { short, long, thick }
        } else {
            Form::Block {
                height: size[1],
                depth: short.min(size[axis]),
            }
        };
        let strength = f64::from(strength.max(0.0));
        let limit = joint.map_or(matter.bending, |j| f64::from(j) * 1e6) * strength;
        let shear = joint.map_or(matter.shear, |j| f64::from(j) * 1e6) * strength;
        let upright = axis != 1 && shell.is_none() && anchors == Anchors::Bottom;
        let cantilever = upright.then_some((size[1], if axis == 0 { size[2] } else { size[0] }));
        Self {
            volume: size[0] * size[1] * size[2],
            matter,
            form,
            limit,
            shear,
            cantilever,
        }
    }

    /// Résistance d'un objet intact.
    #[must_use]
    pub fn whole(matter: Brittle, half: Vec3, breakable: &Breakable) -> Self {
        Self::build(
            matter,
            half,
            breakable.shell,
            breakable.anchors,
            breakable.strength,
            breakable.joint,
        )
        .along(half, breakable.grain)
    }

    /// Résistance de ce qui tient encore d'un objet fissuré.
    #[must_use]
    pub fn cracked(matter: Brittle, rubble: &Rubble) -> Self {
        Self::build(
            matter,
            half_extents(&rubble.shape),
            rubble.shell,
            Anchors::Edges,
            rubble.strength * CRACKED,
            rubble.joint,
        )
        .along(half_extents(&rubble.shape), rubble.grain)
    }

    /// Bois taillé en travers : ses fibres ne vont pas d'un appui à l'autre, et il se fend
    /// entre elles.
    fn along(mut self, half: Vec3, grain: Option<Grain>) -> Self {
        if let (Some(grain), Some(across)) = (grain, self.matter.across)
            && half[grain as usize] < 0.7 * half.max_element()
        {
            let share = (across / self.matter.bending).min(1.0);
            self.limit *= share;
            self.shear = self.shear.min(self.limit);
        }
        self
    }

    /// Matière.
    #[must_use]
    pub fn matter(&self) -> &Brittle {
        &self.matter
    }

    /// Contrainte de flexion (Pa) sous une charge `force` posée sur un rond de rayon `r0`.
    #[must_use]
    pub fn stress(&self, force: f64, r0: f64) -> f64 {
        match self.form {
            Form::Plate { short, long, thick } => {
                let (beta, _) = roark(long / short);
                let r = equivalent_radius(r0, thick).min(0.5 * short);
                let nu = self.matter.poisson;
                3.0 * force / (2.0 * PI * thick * thick)
                    * ((1.0 + nu) * (2.0 * short / (PI * r)).ln() + beta).max(0.2)
            }
            // Le bois se fend dans le sens des fibres, bien avant de rompre en flexion.
            // Une charge ponctuelle ne fend qu'une longueur proche de l'épaisseur (essai de
            // charge ponctuelle, ISRM 1985 : P ≈ 1,25 à 1,6·σ·D²).
            Form::Block { height, depth } => {
                2.0 * force / (PI * height.min(depth) * depth)
                    * (self.limit / self.shear.max(1.0)).max(1.0)
            }
        }
    }

    /// Charge qui casse l'objet, posée sur un rond de rayon `r0` à la hauteur `height` (m)
    /// au-dessus de son pied.
    #[must_use]
    pub fn breaking_force(&self, r0: f64, height: f64) -> f64 {
        let bending = self.limit / self.stress(1.0, r0);
        let Form::Plate { thick, .. } = self.form else {
            return bending;
        };
        // Poinçonnement : un bouchon conique est chassé de la plaque.
        let punch = self.shear * 2.0 * PI * (r0 + thick / 2.0) * thick;
        let toppling = self.cantilever.map_or(f64::MAX, |(_, width)| {
            let h = height.max(thick);
            // L'effort s'étale à 45° jusqu'au pied.
            let width = width.min(2.0 * h + 2.0 * r0);
            self.limit * width * thick * thick / (6.0 * h)
        });
        bending.min(punch).min(toppling)
    }

    /// La même matière prise par la tranche : une plaque ne plie pas dans son plan, elle se
    /// fend.
    #[must_use]
    pub fn edgewise(&self) -> Self {
        let mut out = self.clone();
        if let Form::Plate { short, thick, .. } = self.form {
            out.form = Form::Block {
                height: short,
                depth: thick,
            };
            out.cantilever = None;
        }
        out
    }

    /// Axe de flexion : `true` pour une plaque (mur, vitre), qui ne casse pas pareil de face
    /// et par la tranche.
    #[must_use]
    pub fn is_plate(&self) -> bool {
        matches!(self.form, Form::Plate { .. })
    }

    /// Mur debout, tenu par son seul pied.
    #[must_use]
    pub fn stands_on_foot(&self) -> bool {
        self.cantilever.is_some()
    }

    /// Force maximale (N) d'un choc, et rayon du contact (m).
    #[must_use]
    pub fn impact_force(&self, impact: &Impact) -> (f64, f64) {
        let (force, patch, _) = self.impact_details(impact);
        (force, patch)
    }

    /// Force maximale, rayon du contact, et raideurs (flexion, contact).
    fn impact_details(&self, impact: &Impact) -> (f64, f64, (f64, f64)) {
        let m = f64::from(impact.mass.max(0.0));
        let v = f64::from(impact.speed.max(0.0));
        let radius = f64::from(impact.radius.max(1e-4));
        let own = (1.0 - self.matter.poisson.powi(2)) / self.matter.young;
        let modulus = 1.0 / (own + 0.91 / f64::from(impact.young.max(1e3)));
        let contact = 4.0 / 3.0 * modulus * radius.sqrt();
        let (stiffness, wave) = match self.form {
            Form::Plate { short, long, thick } => {
                let (_, alpha) = roark(long / short);
                let k = self.matter.young * thick.powi(3) / (alpha * short * short);
                let d = self.matter.young * thick.powi(3)
                    / (12.0 * (1.0 - self.matter.poisson.powi(2)));
                let impedance = 8.0 * (d * self.matter.density * thick).sqrt();
                (k, impedance * v)
            }
            Form::Block { .. } => (f64::MAX, f64::MAX),
        };
        let energy = 0.5 * m * v * v;
        let absorbed = |f: f64| absorbed(f, (stiffness, contact));
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        while absorbed(hi) < energy && hi < 1e15 {
            hi *= 2.0;
        }
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if absorbed(mid) < energy {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        // Olsson (2000) : sous 1/5 de la masse de la plaque, le choc est fini avant le retour
        // des ondes ; au-delà de 2 fois, la plaque suit comme un ressort.
        let force = if hi <= wave {
            hi
        } else {
            let plate = self.matter.density * self.volume;
            let slow = ((m / plate / 0.2).ln() / 10.0_f64.ln()).clamp(0.0, 1.0);
            wave * (hi / wave).powf(slow)
        };
        // Sous une pointe rapide (balle), la matière s'écrase au lieu de pousser plus fort :
        // pression d'indentation, 3 fois la résistance en compression, elle-même proche de
        // 10 fois celle en traction pour ces matières.
        let force = force.min(30.0 * self.limit * PI * radius * radius);
        let patch = (0.75 * force * radius / modulus).cbrt().min(radius);
        (force, patch, (stiffness, contact))
    }

    fn failure(&self, force: f64, r0: f64, energy: f64, absorbed: f64) -> Failure {
        let radius = match self.form {
            Form::Block { .. } => f64::MAX,
            Form::Plate { short, thick, .. } => {
                // Là où la contrainte radiale dépasse encore la résistance.
                let nu = self.matter.poisson;
                let reach = 2.0 * short / PI
                    * (-self.limit * 2.0 * PI * thick * thick / (3.0 * force * (1.0 + nu))).exp();
                reach.max(r0 + thick)
            }
        };
        Failure {
            force: force as f32,
            radius: radius.min(1e6) as f32,
            energy: energy as f32,
            absorbed: absorbed as f32,
            crushed: 0.0,
        }
    }

    /// Ce que fait un choc à la hauteur `height` au-dessus du pied : `None` si l'objet tient.
    #[must_use]
    pub fn hit(&self, impact: &Impact, height: f32) -> Option<Failure> {
        let (force, r0, stiffness) = self.impact_details(impact);
        let energy = 0.5 * f64::from(impact.mass) * f64::from(impact.speed).powi(2);
        let limit = self.breaking_force(r0, f64::from(height));
        if force < limit || force <= 0.0 {
            return None;
        }
        // La fissure met du temps à courir : sous un choc vif, la charge monte encore pendant ce
        // temps, au plus au double (résistance dynamique du verre et du béton).
        let taken = absorbed(force.min(DYNAMIC * limit), stiffness).min(energy);
        let mut failure = self.failure(force, r0, energy, taken);
        // Au-delà, la matière cède avant d'avoir fléchi autant que le choc le demande : ce qui
        // frappe s'ouvre un passage en l'écrasant.
        let beyond = 1.0 - (taken / absorbed(force, stiffness)).min(1.0);
        failure.crushed = (beyond * self.piercing(impact).min(energy)) as f32;
        // Une force brève ne suffit pas : il faut aussi l'énergie d'ouvrir la première fissure
        // traversante (Griffith).
        (energy >= self.crack_energy(f64::from(failure.radius))).then_some(failure)
    }

    /// Énergie (J) qu'il faut à un corps pour traverser une paroi de béton, de pierre ou de
    /// brique ; 0 pour le reste. Loi CEA-EDF (Berriaud, 1978), mesurée sur du béton armé de 20 à
    /// 200 m/s : `V = 1,3·ρ^⅙·√fc·(d·e²/m)^⅔`. Prolongée ici à la brique et à la pierre.
    fn piercing(&self, impact: &Impact) -> f64 {
        let Form::Plate { thick, .. } = self.form else {
            return 0.0;
        };
        if !self.matter.grainy {
            return 0.0;
        }
        let mass = f64::from(impact.mass.max(1e-6));
        let width = 2.0 * f64::from(impact.radius.max(1e-4));
        let speed = 1.3
            * self.matter.density.powf(1.0 / 6.0)
            * self.matter.compression.sqrt()
            * (width * thick * thick / mass).powf(2.0 / 3.0);
        0.5 * mass * speed * speed
    }

    /// Part de la charge de rupture atteinte par un choc (1 : il casse).
    #[must_use]
    pub fn strain_of(&self, impact: &Impact, height: f32) -> f64 {
        let (force, r0) = self.impact_force(impact);
        force / self.breaking_force(r0, f64::from(height)).max(1e-9)
    }

    /// Rupture d'un objet usé par des chocs trop faibles pour le casser d'un coup.
    #[must_use]
    pub fn worn_out(&self, impact: &Impact) -> Failure {
        let (force, r0) = self.impact_force(impact);
        let energy = 0.5 * f64::from(impact.mass) * f64::from(impact.speed).powi(2);
        self.failure(force, r0, energy, energy)
    }

    /// Énergie (J) que prend le film d'un verre feuilleté avant qu'un corps de rayon `radius`
    /// (m) le traverse. EN 356, classe P2A (deux feuilles de 0,38 mm) : une bille de 10 cm et
    /// 4,11 kg lâchée de 3 m, trois fois de suite, ne passe pas.
    #[must_use]
    pub fn film(radius: f32) -> f32 {
        3.0 * 4.11 * 9.81 * 3.0 * radius.min(0.5) / 0.05
    }

    /// Épaisseur de la plaque ou de la paroi (m), ou profondeur du bloc.
    #[must_use]
    pub fn thickness(&self) -> f64 {
        match self.form {
            Form::Plate { thick, .. } => thick,
            Form::Block { depth, .. } => depth,
        }
    }

    /// Ce que fait une onde de choc de surpression `pressure` (Pa) et d'impulsion `impulse`
    /// (Pa.s) sur toute la face : `None` si l'objet tient.
    ///
    /// L'objet répond comme un ressort : une onde longue compte double, une onde plus brève que
    /// son oscillation ne compte que par son impulsion (diagramme pression-impulsion).
    #[must_use]
    pub fn blast(&self, pressure: f64, impulse: f64) -> Option<Failure> {
        let steady = |pulse: f64| (2.0 * pressure).min(pulse * impulse);
        let (area, depth, radius, broken) = match self.form {
            Form::Plate { short, long, thick } => {
                let rigidity = self.matter.young * thick.powi(3)
                    / (12.0 * (1.0 - self.matter.poisson.powi(2)));
                let wave = (rigidity / (self.matter.density * thick)).sqrt();
                let area = short * long;
                // Plaque appuyée sur ses bords, même effet de la charge répartie que `crumbles`.
                let pulse = PI * PI * (short.powi(-2) + long.powi(-2)) * wave;
                let mut broken =
                    self.stress(0.15 * steady(pulse) * area, 0.25 * short) > self.limit;
                if let Some((height, _)) = self.cantilever {
                    // Mur tenu par son pied : premier mode d'une poutre encastrée.
                    let load = steady(3.516 / (height * height) * wave);
                    broken |= 3.0 * load * height * height / (thick * thick) > self.limit;
                }
                (area, thick, short, broken)
            }
            // Dans un bloc, l'onde se réfléchit au dos et revient en traction.
            Form::Block { height, depth } => (
                self.volume / depth,
                depth,
                height,
                pressure.min(impulse * self.matter.sound() / depth) > self.limit,
            ),
        };
        let energy = impulse * impulse / (2.0 * self.matter.density * depth) * area;
        (broken && energy >= self.crack_energy(radius)).then_some(Failure {
            force: (pressure * area) as f32,
            radius: radius as f32,
            energy: energy as f32,
            absorbed: 0.0,
            crushed: 0.0,
        })
    }

    /// Vitesse (m/s) que l'impulsion d'une onde (Pa.s) donne aux morceaux.
    #[must_use]
    pub fn thrown(&self, impulse: f64) -> f64 {
        let depth = match self.form {
            Form::Plate { thick, .. } => thick,
            Form::Block { depth, .. } => depth,
        };
        impulse / (self.matter.density * depth)
    }

    /// Énergie (J) de la première fissure traversante, autour d'une zone de rayon `radius`.
    fn crack_energy(&self, radius: f64) -> f64 {
        let area = match self.form {
            Form::Plate { thick, .. } => 2.0 * PI * radius.min(thick) * thick,
            Form::Block { .. } => self.volume.powf(2.0 / 3.0),
        };
        self.matter.crack_energy * area
    }

    /// Ce que fait une charge posée (N) sur un rond de rayon `r0` : `None` si l'objet tient.
    #[must_use]
    pub fn load(&self, force: f32, r0: f32, height: f32) -> Option<Failure> {
        let (force, r0) = (f64::from(force), f64::from(r0));
        let limit = self.breaking_force(r0, f64::from(height));
        (force >= limit && force > 0.0).then(|| {
            // Énergie de flexion rendue par la rupture.
            let energy = match self.form {
                Form::Plate { short, long, thick } => {
                    let (_, alpha) = roark(long / short);
                    force * force * alpha * short * short
                        / (2.0 * self.matter.young * thick.powi(3))
                }
                Form::Block { .. } => 0.0,
            };
            let mut failure = self.failure(force, r0, energy, 0.0);
            if let Form::Plate { short, .. } = self.form {
                // La charge reste là : fissurée, la plaque ne porte plus rien autour d'elle.
                failure.radius = failure.radius.max(short as f32);
            }
            failure
        })
    }

    /// `true` si l'objet ne tient plus sous son propre poids (`facing` : part du poids qui
    /// plie une plaque, 1 pour une dalle à plat).
    #[must_use]
    pub fn crumbles(&self, gravity: f32, facing: f32) -> bool {
        let g = f64::from(gravity);
        match self.form {
            // Dalle sous charge répartie, Roark table 11.4 cas 1a : 0,15 fois l'effet du même
            // poids au centre. Mur debout : son pied porte toute la hauteur, et ces matières
            // tiennent environ dix fois mieux en compression.
            Form::Plate { short, .. } => {
                let weight = self.matter.density * self.volume * g * f64::from(facing);
                self.stress(0.15 * weight, 0.25 * short) > self.limit
                    || self.matter.density * g * short > 10.0 * self.limit
            }
            Form::Block { height, .. } => self.matter.density * g * height > 10.0 * self.limit,
        }
    }

    /// Vitesse (m/s) à laquelle ce corps commence à casser l'objet, `None` au-delà de 1 km/s.
    #[must_use]
    pub fn breaking_speed(&self, impact: &Impact, height: f32) -> Option<f32> {
        let breaks = |speed: f32| self.hit(&Impact { speed, ..*impact }, height).is_some();
        let (mut lo, mut hi) = (0.0_f32, 1000.0_f32);
        if !breaks(hi) {
            return None;
        }
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if breaks(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Some(hi)
    }

    /// Énergie élastique (J) rendue par `volume` m³ de matière qui casse en pliant : σ²/2E au
    /// plus tendu, et un neuvième de cela en moyenne (barre chargée en son milieu : un tiers
    /// dans l'épaisseur, un tiers le long).
    #[must_use]
    pub fn released(&self, volume: f32) -> f32 {
        (self.limit * self.limit / (18.0 * self.matter.young) * f64::from(volume)) as f32
    }

    /// Nombre de morceaux d'une rupture : toute l'énergie prise à ce qui frappe avant de céder
    /// ouvre des fissures. L'écrasement, une onde de choc ou une charge posée n'en donnent
    /// qu'une part.
    #[must_use]
    pub fn shards(&self, failure: &Failure, max: u16) -> u16 {
        if failure.absorbed > 0.0 {
            let crushing = CRUSH_SHARE * f64::from(failure.crushed);
            self.paid(f64::from(failure.absorbed) + crushing, max)
        } else {
            self.pieces(failure.energy, max)
        }
    }

    /// Nombre de morceaux que l'énergie d'une onde ou d'une charge peut payer.
    #[must_use]
    pub fn pieces(&self, energy: f32, max: u16) -> u16 {
        self.paid(CRACK_SHARE * f64::from(energy), max)
    }

    /// Morceaux dont les fissures coûtent `energy` joules.
    fn paid(&self, energy: f64, max: u16) -> u16 {
        let area = energy / self.matter.running();
        let (length, least) = match self.matter.family.as_str() {
            // En étoile, les petits éclats se serrent autour du choc.
            "glass" => (1.3, 12),
            // Une planche se rompt en quelques longues échardes.
            "wood" => (3.0, 4),
            _ => (1.45, 12),
        };
        let count = match self.form {
            // Longueur des fissures de N cellules sur une aire S : `length`·√(N·S), mesurée sur
            // nos découpes.
            Form::Plate { short, long, thick } => {
                (area / (length * thick)).powi(2) / (short * long)
            }
            // Fissures entre N blocs dans un volume V : 3·N^⅓·V^⅔.
            Form::Block { .. } => (area / (3.0 * self.volume.powf(2.0 / 3.0))).powi(3),
        };
        (count.min(1e6) as u32).clamp(least, u32::from(max.max(12))) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glass(thick: f32) -> Resistance {
        let matter = Brittle::of(Library::builtin().unwrap(), "glass").unwrap();
        let half = Vec3::new(0.5, 0.5, thick / 2.0);
        let b = Breakable {
            anchors: Anchors::Edges,
            ..Breakable::default()
        };
        Resistance::whole(matter, half, &b)
    }

    fn ball(mass: f32, radius: f32, speed: f32) -> Impact {
        Impact {
            point: Vec3::ZERO,
            direction: Vec3::NEG_Z,
            speed,
            mass,
            radius,
            young: 2.1e11,
        }
    }

    #[test]
    fn the_plate_formula_matches_a_worked_example() {
        // Vitre de 1 m × 1 m × 10 mm, 1 kN sur un rond de 5 cm de rayon :
        // 3·1000/(2π·1e-4)·(1,24·ln(2/(π·0,05)) + 0,435) = 17,14 MPa.
        let s = glass(0.010).stress(1000.0, 0.05) / 1e6;
        assert!((s - 17.14).abs() < 0.03, "{s}");
    }

    #[test]
    fn impact_force_has_the_two_known_limits() {
        // Bille légère sur dalle très raide : loi de Hertz seule, F = k^⅖·(5/4·m·v²)^⅗.
        let thick = Resistance::whole(
            Brittle::of(Library::builtin().unwrap(), "glass").unwrap(),
            Vec3::splat(0.5),
            &Breakable::default(),
        );
        let hit = ball(0.05, 0.01, 1.0);
        let e = 1.0
            / ((1.0 - thick.matter.poisson.powi(2)) / thick.matter.young
                + 0.91 / f64::from(hit.young));
        let k = 4.0 / 3.0 * e * 0.01_f64.sqrt();
        let hertz = k.powf(0.4) * (1.25 * 0.05_f64).powf(0.6);
        let f = thick.impact_force(&hit).0;
        assert!((f / hertz - 1.0).abs() < 1e-3, "{f} contre {hertz}");
        // Masse lourde et lente sur une vitre souple : ressort, F = v·√(k·m).
        let pane = glass(0.004);
        let k = pane.matter.young * 0.004_f64.powi(3) / 0.1267;
        let f = pane.impact_force(&ball(50.0, 0.1, 0.1)).0;
        assert!((f / (0.1 * (k * 50.0).sqrt()) - 1.0).abs() < 0.02, "{f}");
    }

    #[test]
    fn everyday_cases_are_right() {
        // Une bille d'acier de 1 kg casse une vitre de 4 mm bien avant 5 m/s, pas à 0,3 m/s.
        let v = glass(0.004)
            .breaking_speed(&ball(1.0, 0.03, 1.0), 0.5)
            .unwrap();
        assert!((0.3..5.0).contains(&v), "{v}");
        // Plus épais, plus résistant.
        let thick = glass(0.012)
            .breaking_speed(&ball(1.0, 0.03, 1.0), 0.5)
            .unwrap();
        assert!(thick > 1.5 * v, "{thick} contre {v}");
        // Plus d'énergie, plus de morceaux.
        let g = glass(0.004);
        assert!(g.pieces(200.0, 500) > g.pieces(20.0, 500));
    }

    #[test]
    fn steel_and_rubber_are_refused_with_advice() {
        let library = Library::builtin().unwrap();
        for name in ["steel", "rubber", "flexible_foam"] {
            let e = Brittle::of(library, name).unwrap_err();
            assert!(e.contains("Matières cassables"), "{e}");
        }
        for name in ["concrete", "brick", "plaster", "ice", "marble", "plywood"] {
            Brittle::of(library, name).unwrap();
        }
    }
}
