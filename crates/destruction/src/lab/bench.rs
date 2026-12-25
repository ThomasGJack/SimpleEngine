//! De la matière choisie à l'essai : éprouvette habituelle, machine, courbe et valeur attendue.

use se_matter::{Library, Property};
use serde::{Deserialize, Serialize};

use super::fibre::{Behaviour, Ductile, Memory};
use super::section::Bar;
use super::trial::{Curve, Specimen, Struck, Trial};
use super::{dice, fatigue};
use crate::structure::law::{Law, REBAR_YIELD};

/// Allongement vrai où un acier doux se déchire : section réduite des deux tiers environ
/// (ordre de grandeur d'un acier de construction).
const TEARS: f64 = 1.0;
/// Énergie (J/m²) pour rompre du bois en travers de ses fibres, puis pour le fendre le long
/// d'elles : milieux des plages d'Ashby et Jones, « Engineering Materials 1 », tableau 13.1.
const WOOD_CRACK: (f64, f64) = (12_000.0, 1_000.0);
/// Rigidité du bois en travers, en part de celle le long des fibres (Wood Handbook, 5-1).
const WOOD_ACROSS: f64 = 0.07;
/// Longueur (m) sur laquelle une armature se décolle de part et d'autre d'une fissure.
const BOND: f64 = 0.10;
/// Points gardés d'une courbe.
const POINTS: usize = 160;

/// Matière telle que l'essai la voit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Matter {
    /// Matériau.
    pub material: String,
    /// Famille.
    pub family: String,
    /// Comportement.
    pub behaviour: Behaviour,
    /// Compression de surface d'un verre trempé (Pa).
    pub temper: f64,
    /// Verre feuilleté : un film retient les morceaux.
    pub laminated: bool,
    /// Coefficient de Poisson.
    pub poisson: f64,
    /// Densité (kg/m³).
    pub density: f64,
    /// Résistances de départ.
    pub law: Law,
    /// Valeurs prises faute de mesure.
    pub assumptions: Vec<String>,
}

/// Résistance entre le long et le travers des fibres (Hankinson, 1921).
fn hankinson(along: f64, across: f64, sine: f64, power: f64) -> f64 {
    let cosine = (1.0 - sine * sine).max(0.0).sqrt();
    along * across / (along * sine.powf(power) + across * cosine.powf(power))
}

/// Traction des fibres d'un bois. Une poutre s'écrase en haut avant de rompre en bas : cette
/// traction se déduit des deux résistances mesurées, flexion et compression (Buchanan, 1990).
fn fibres(law: &Law, drop: f64) -> f64 {
    const LAYERS: u32 = 60;
    let wood = Behaviour::Cracking {
        young: law.young,
        tension: f64::MAX,
        energy: 1.0,
        compression: law.compression,
        packs: Some(drop),
    };
    // Contrainte M/W d'une section dont le bord tendu atteint `tension`.
    let bending = |tension: f64| {
        let pulled = tension / law.young;
        let sum = |pushed: f64| {
            let (mut force, mut moment) = (0.0, 0.0);
            for i in 0..LAYERS {
                let t = (f64::from(i) + 0.5) / f64::from(LAYERS);
                let strain = pulled - (pulled + pushed) * t;
                let stress = wood.stress(strain, 1.0, &Memory::default()).0 / f64::from(LAYERS);
                force += stress;
                moment += stress * (0.5 - t);
            }
            (force, moment)
        };
        let (mut lo, mut hi) = (0.0, 40.0 * pulled);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            if sum(mid).0 > 0.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        6.0 * sum(lo).1
    };
    let (mut lo, mut hi) = (0.8 * law.bending, 4.0 * law.bending);
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if bending(mid) < law.bending {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

impl Matter {
    /// Matière `name`, tirée à `grain` degrés de ses fibres (bois ; sans effet ailleurs).
    ///
    /// # Errors
    /// Matériau inconnu ou trop souple pour une machine d'essai.
    pub fn of(library: &Library, name: &str, grain: f64) -> Result<Self, String> {
        let law = Law::of(library, name)?;
        let material = library.material(name).map_err(|e| e.to_string())?;
        let mut notes = law.assumptions.clone();
        let temper = material.value(Property::SurfaceCompression).unwrap_or(0.0) * 1e6;
        let tag = |t: &str| material.tags.iter().any(|x| x == t);
        let behaviour = if let Some((breaks, _)) = law.ductile {
            notes.push(format!(
                "section réduite de {:.0} % à la déchirure : ordre de grandeur d'un métal doux",
                100.0 * (1.0 - (-TEARS).exp())
            ));
            Behaviour::Ductile(Ductile::new(law.young, law.tension, breaks, TEARS))
        } else if let Some((pull, push)) = law.across {
            // Les résineux retombent au palier mesuré par Glos (1978) ; sans courbe publiée
            // des feuillus, ils gardent leur force.
            let drop = if tag("softwood") { 0.2 } else { 0.0 };
            let fibres = fibres(&law, drop);
            let sine = grain.to_radians().sin().abs();
            let share = sine * sine;
            Behaviour::Cracking {
                young: hankinson(law.young, WOOD_ACROSS * law.young, sine, 2.0),
                tension: hankinson(fibres, pull, sine, 1.75),
                energy: hankinson(WOOD_CRACK.0, WOOD_CRACK.1, sine, 1.75),
                compression: law.compression * (1.0 - share) + push * share,
                packs: Some(drop),
            }
        } else {
            let energy = if law.family == "concrete" {
                // CEB-FIP Model Code 1990, 2.1.3.3.2, granulats de 16 mm.
                30.0 * (law.compression / 1e7).powf(0.7)
            } else {
                let mut all = Vec::new();
                let k = crate::strength::value(
                    library,
                    material,
                    Property::FractureToughness,
                    &mut all,
                );
                notes.append(&mut all);
                (k.unwrap_or(1.0) * 1e6).powi(2) / law.young
            };
            Behaviour::Cracking {
                young: law.young,
                tension: law.bending,
                energy,
                compression: law.compression,
                packs: None,
            }
        };
        Ok(Self {
            material: material.id.clone(),
            family: law.family.clone(),
            behaviour,
            temper,
            laminated: tag("laminated_glass"),
            poisson: law.poisson,
            density: law.density,
            law,
            assumptions: notes,
        })
    }

    /// Éprouvette habituelle : longueur entre appuis, largeur, hauteur (m).
    #[must_use]
    pub fn usual(&self, trial: Trial) -> [f64; 3] {
        let bent = matches!(trial, Trial::Bending | Trial::Impact);
        match self.family.as_str() {
            // ASTM D143.
            "wood" if bent => [0.71, 0.05, 0.05],
            "wood" if trial == Trial::Tension => [0.1, 0.01, 0.01],
            "wood" => [0.2, 0.05, 0.05],
            // EN 1288-3 en flexion.
            "glass" if bent => [1.0, 0.36, 0.006],
            "glass" if trial == Trial::Tension => [0.1, 0.02, 0.006],
            "glass" => [0.012, 0.012, 0.012],
            // ISO 6892-1 : longueur 5,65·√S.
            "metal" if trial == Trial::Tension => [0.113, 0.02, 0.02],
            "metal" if trial == Trial::Compression => [0.015, 0.01, 0.01],
            "metal" => [0.2, 0.01, 0.01],
            // EN 12390.
            "concrete" if bent => [0.3, 0.1, 0.1],
            "concrete" => [0.3, 0.15, 0.15],
            _ if bent => [0.2, 0.05, 0.05],
            _ => [0.1, 0.05, 0.05],
        }
    }

    /// Éprouvette de cette matière.
    #[must_use]
    pub fn specimen(&self, [span, width, height]: [f64; 3], notch: f64, rebar: f64) -> Specimen {
        let bars = if rebar > 0.0 {
            // B500B (EN 10080) : Rm/Re d'au moins 1,08 ; allongement à la rupture d'environ
            // 14 % sur la longueur décollée.
            let steel = Ductile::new(200e9, REBAR_YIELD, 1.08 * REBAR_YIELD, 0.13);
            [-0.4, 0.4]
                .map(|at| Bar {
                    at: at * height,
                    area: 0.5 * rebar * width * height,
                    steel: steel.clone(),
                    bond: BOND,
                })
                .to_vec()
        } else {
            Vec::new()
        };
        Specimen {
            behaviour: self.behaviour.clone(),
            width,
            height,
            span,
            notch,
            temper: self.temper,
            bars,
            poisson: self.poisson,
        }
    }

    /// Contrainte de rupture attendue (Pa), et la règle qui la donne.
    fn known(&self, trial: Trial, grain: f64, height: f64) -> Option<(f64, &'static str)> {
        let straight = grain.abs() < 1.0;
        match trial {
            Trial::Tension => match &self.behaviour {
                Behaviour::Ductile(d) => Some((d.breaks, "résistance mesurée du métal")),
                Behaviour::Cracking { .. } if self.family == "wood" => None,
                Behaviour::Cracking { tension, .. } => {
                    Some((tension + self.temper, "résistance mesurée de la matière"))
                }
            },
            Trial::Compression => (straight && self.law.ductile.is_none())
                .then_some((self.law.compression, "résistance mesurée en compression")),
            Trial::Bending | Trial::Impact => {
                if !straight || self.law.ductile.is_some() {
                    return None;
                }
                match self.family.as_str() {
                    "wood" => Some((self.law.bending, "résistance mesurée en flexion")),
                    "concrete" => Some((
                        self.law.bending * (1.6 - height).max(1.0),
                        "EN 1992-1-1, 3.23 : une petite poutre résiste mieux qu'une grande",
                    )),
                    "glass" if self.temper > 0.0 => Some((
                        1.11 * self.temper + 60e6,
                        "Mognato et al. (2011) : σ = 1,11·trempe + 60 MPa",
                    )),
                    _ => Some((self.law.bending, "σ = M/W, formule de la phase 160")),
                }
            }
        }
    }
}

/// Essai demandé. Tout est facultatif sauf la matière.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TestRequest {
    /// Matière réelle, en français ou en anglais.
    pub material: String,
    /// Essai.
    pub trial: Trial,
    /// Longueur entre appuis, largeur, hauteur (m).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<[f64; 3]>,
    /// Entaille au milieu du côté tendu (m).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notch: Option<f64>,
    /// Armatures, en part de la section.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebar: Option<f64>,
    /// Angle entre l'effort et les fibres du bois (degrés).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grain: Option<f64>,
    /// Masse lancée (kg), essai de choc.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mass: Option<f64>,
    /// Sa vitesse (m/s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
}

/// Valeur attendue et écart.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Expected {
    /// Contrainte de rupture attendue (MPa).
    pub stress: f64,
    /// D'où elle vient.
    pub source: &'static str,
    /// Écart de l'essai (%).
    pub gap: f64,
}

/// Résultat d'un essai.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Matériau.
    pub material: String,
    /// Famille du matériau.
    pub family: String,
    /// Densité (kg/m³).
    pub density: f64,
    /// Verre feuilleté : ses éclats restent collés à un film.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub laminated: bool,
    /// Essai.
    pub trial: Trial,
    /// Longueur entre appuis, largeur, hauteur (m).
    pub size: [f64; 3],
    /// Force maximale (N).
    pub force: f64,
    /// Contrainte à cette force (MPa) : force sur section, ou M/W en flexion.
    pub stress: f64,
    /// Course à cette force (mm).
    pub travel: f64,
    /// Force où la première fissure s'ouvre (N).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_crack: Option<f64>,
    /// Travail total de la machine (J).
    pub energy: f64,
    /// L'éprouvette a cassé.
    pub broken: bool,
    /// Ce qu'on voit.
    pub verdict: String,
    /// Valeur attendue et écart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<Expected>,
    /// Morceaux d'un verre trempé dans un carré de 50 mm.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pieces_per_square: Option<f64>,
    /// Essai de choc.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blow: Option<Struck>,
    /// Fois où la moitié et les trois quarts de cette charge seraient supportés.
    pub repeats: [Option<f64>; 2],
    /// Courbe : course (mm), force (N), part fissurée.
    pub curve: Vec<[f64; 3]>,
    /// Valeurs prises faute de mesure.
    pub assumptions: Vec<String>,
}

fn check(name: &str, value: f64, lo: f64, hi: f64) -> Result<f64, String> {
    if value.is_finite() && (lo..=hi).contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "« {name} » : nombre de {lo} à {hi} attendu, reçu {value}"
        ))
    }
}

impl TestRequest {
    /// Matière et éprouvette demandées.
    ///
    /// # Errors
    /// Matière inconnue ou dimension impossible, avec le remède.
    pub fn prepare(&self, library: &Library) -> Result<(Matter, Specimen), String> {
        if self.material.trim().is_empty() {
            return Err(
                "« material » manque : donner une matière, par exemple « béton », « pin », \
                 « verre trempé » ou « acier »"
                    .to_owned(),
            );
        }
        let grain = check("grain", self.grain.unwrap_or(0.0), 0.0, 90.0)?;
        let matter = Matter::of(library, &self.material, grain)?;
        let size = self.size.unwrap_or_else(|| matter.usual(self.trial));
        for v in size {
            check("size", v, 0.0005, 50.0)?;
        }
        let bent = matches!(self.trial, Trial::Bending | Trial::Impact);
        if bent && size[0] < 2.0 * size[2] {
            return Err(format!(
                "« size » : pour plier, la longueur ({} m) doit valoir au moins deux fois la \
                 hauteur ({} m)",
                size[0], size[2]
            ));
        }
        let notch = check("notch", self.notch.unwrap_or(0.0), 0.0, 0.9 * size[2])?;
        let rebar = check("rebar", self.rebar.unwrap_or(0.0), 0.0, 0.1)?;
        if rebar > 0.0 && matter.family != "concrete" {
            return Err(format!(
                "« rebar » : seul le béton s'arme, pas « {} »",
                matter.material
            ));
        }
        let specimen = matter.specimen(size, notch, rebar);
        Ok((matter, specimen))
    }
}

impl Specimen {
    /// Contrainte (Pa) sous une force : M/W de la section entaillée en flexion.
    #[must_use]
    pub fn stress(&self, trial: Trial, force: f64) -> f64 {
        let height = self.height - self.notch;
        match trial {
            Trial::Bending | Trial::Impact => {
                1.5 * force * self.span / (self.width * height * height)
            }
            Trial::Tension | Trial::Compression => force / (self.width * height),
        }
    }
}

/// Lance un essai.
///
/// # Errors
/// Matière inconnue ou dimension impossible, avec le remède.
pub fn run(library: &Library, request: &TestRequest) -> Result<Report, String> {
    let (matter, specimen) = request.prepare(library)?;
    let trial = request.trial;
    let curve = match trial {
        Trial::Tension => specimen.pull(),
        Trial::Compression => specimen.squash(),
        Trial::Bending | Trial::Impact => specimen.bend(),
    };
    let blow = if trial == Trial::Impact {
        let mass = check("mass", request.mass.unwrap_or(5.0), 1e-4, 1e6)?;
        let speed = check("speed", request.speed.unwrap_or(5.0), 0.01, 5000.0)?;
        Some(specimen.strike(mass, speed))
    } else {
        None
    };
    let peak = curve.peak();
    let stress = specimen.stress(trial, peak.force);
    let expected = matter
        .known(trial, request.grain.unwrap_or(0.0), specimen.height)
        .filter(|_| specimen.bars.is_empty() && specimen.notch <= 0.0)
        .map(|(known, source)| Expected {
            stress: known / 1e6,
            source,
            gap: 100.0 * (stress / known - 1.0),
        });
    let repeats = [0.5, 0.75].map(|share| {
        let n = fatigue::cycles(&matter.family, share);
        n.is_finite().then_some(n.round())
    });
    let pieces = (matter.temper > 0.0)
        .then(|| dice::counted(matter.temper, matter.behaviour.young(), matter.poisson));
    Ok(Report {
        verdict: verdict(&matter, &specimen, trial, &curve, blow.as_ref()),
        family: matter.family,
        density: matter.density,
        laminated: matter.laminated,
        material: matter.material,
        trial,
        size: [specimen.span, specimen.width, specimen.height],
        force: peak.force,
        stress: stress / 1e6,
        travel: peak.travel * 1e3,
        first_crack: curve.first_crack().map(|p| p.force),
        energy: curve.work(),
        broken: blow.as_ref().map_or(curve.broken, |b| b.breaks),
        expected,
        pieces_per_square: pieces.map(f64::round),
        blow,
        repeats,
        curve: thin(&curve),
        assumptions: matter.assumptions,
    })
}

/// Courbe telle que la machine l'enregistre, allégée : le pic et les coudes restent.
///
/// Sa traverse n'avance que dans un sens. Quand la matière rend son énergie plus vite que cela,
/// la force tombe d'un coup, sans course.
fn thin(curve: &Curve) -> Vec<[f64; 3]> {
    let points = &curve.points;
    let top = curve.peak().force;
    let step = points.len().div_ceil(POINTS).max(1);
    let mut out: Vec<[f64; 3]> = Vec::new();
    let (mut far, mut back) = (f64::NEG_INFINITY, false);
    for (i, p) in points.iter().enumerate() {
        if p.travel < far {
            if !back && let Some(from) = i.checked_sub(1).map(|k| points[k]) {
                out.push([from.travel * 1e3, from.force, from.crack]);
            }
            back = true;
            continue;
        }
        if back {
            out.push([far * 1e3, p.force, p.crack]);
            back = false;
        } else if i % step == 0 || p.force >= top || i + 1 == points.len() {
            out.push([p.travel * 1e3, p.force, p.crack]);
        }
        far = p.travel;
    }
    if back {
        out.push([far * 1e3, 0.0, 1.0]);
    }
    out.dedup();
    out
}

fn verdict(
    matter: &Matter,
    specimen: &Specimen,
    trial: Trial,
    curve: &Curve,
    blow: Option<&Struck>,
) -> String {
    if let Some(b) = blow.filter(|b| !b.breaks) {
        return format!("tient : elle absorbe les {:.0} J du choc", b.energy);
    }
    let text = match (matter.family.as_str(), trial) {
        ("glass", _) if matter.temper > 0.0 => "éclate d'un coup en petits morceaux",
        ("glass", _) if matter.laminated => {
            "se fissure en étoile et reste en place, tenue par son film"
        }
        ("glass", _) => "casse net en longs éclats",
        ("wood", Trial::Compression) => "les fibres se plissent et se tassent",
        ("wood", Trial::Tension) => "les fibres rompent en échardes",
        ("wood", _) => "s'écrase un peu en haut, puis se déchire en échardes en bas",
        ("metal", Trial::Tension) => "s'allonge, s'amincit en un point puis se déchire",
        ("metal", _) if !curve.broken => "plie sans casser",
        ("metal", _) => "plie puis se déchire",
        (_, Trial::Compression) => "se fissure en long puis s'effrite",
        _ if !specimen.bars.is_empty() => {
            "se fissure, puis les armatures la retiennent en s'étirant"
        }
        _ => "se fissure, faiblit puis cède",
    };
    text.to_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn test(material: &str, trial: Trial) -> Report {
        let request = TestRequest {
            material: material.to_owned(),
            trial,
            ..TestRequest::default()
        };
        run(Library::builtin().unwrap(), &request).unwrap()
    }

    #[test]
    fn every_classic_test_finds_the_known_strength() {
        for material in [
            "pine",
            "wood_pine_loblolly",
            "concrete",
            "glass",
            "brick",
            "steel",
        ] {
            for trial in [Trial::Tension, Trial::Compression, Trial::Bending] {
                let r = test(material, trial);
                if let Some(e) = &r.expected {
                    // Le béton des petites poutres suit une règle à 15 % près.
                    let limit = if material == "concrete" { 15.0 } else { 10.0 };
                    assert!(e.gap.abs() < limit, "{material} {trial:?} : {e:?}");
                }
            }
        }
        let r = test("glass_tempered", Trial::Bending);
        let e = r.expected.unwrap();
        // 41 MPa de verre et 100 MPa de trempe ; la règle mesurée donne 171 MPa.
        assert!(e.gap.abs() < 20.0, "{e:?}");
        assert!(r.pieces_per_square.unwrap() >= 40.0);
    }

    #[test]
    fn wood_takes_the_measured_work_before_its_peak() {
        // Wood Handbook, tableau 5-3a, 12 % d'humidité : travail à la charge maximale (kJ/m³).
        // Cette mesure varie de 34 % d'un arbre à l'autre (tableau 5-6).
        let library = Library::builtin().unwrap();
        for (id, known) in [
            ("wood_pine_loblolly", 72.0),
            ("wood_pine_longleaf", 81.0),
            ("wood_pine_ponderosa", 49.0),
            ("wood_pine_eastern_white", 47.0),
            ("wood_oak_red_northern", 100.0),
            ("wood_spruce_sitka", 65.0),
        ] {
            let matter = Matter::of(library, id, 0.0).unwrap();
            let bar = matter.specimen(matter.usual(Trial::Bending), 0.0, 0.0);
            let curve = bar.bend();
            let found = curve.work_to_peak() / (0.05 * 0.05 * 0.71) / 1e3;
            assert!(
                (found / known - 1.0).abs() < 0.34,
                "{id} : {found:.0} / {known} kJ/m³"
            );
        }
    }

    #[test]
    fn steel_bars_hold_the_cracked_beam() {
        let library = Library::builtin().unwrap();
        let mut request = TestRequest {
            material: "concrete".to_owned(),
            size: Some([2.0, 0.2, 0.2]),
            ..TestRequest::default()
        };
        let plain = run(library, &request).unwrap();
        request.rebar = Some(0.01);
        let held = run(library, &request).unwrap();
        // M ≈ As·fy·0,8·h (nappe basse), au moins.
        let steel = 0.5 * 0.01 * 0.04 * 500e6 * 0.8 * 0.2 * 4.0 / 2.0;
        assert!(held.force > 2.0 * plain.force);
        assert!((held.force / steel - 1.0).abs() < 0.25);
        assert!(held.energy > 50.0 * plain.energy);
    }

    #[test]
    fn wood_splits_across_its_grain() {
        let library = Library::builtin().unwrap();
        let force = |grain: f64| {
            let request = TestRequest {
                material: "pine".to_owned(),
                grain: Some(grain),
                ..TestRequest::default()
            };
            run(library, &request).unwrap().force
        };
        assert!(force(0.0) > 1.5 * force(20.0));
        assert!(force(0.0) > 12.0 * force(90.0));
    }

    #[test]
    fn impossible_tests_say_why() {
        let library = Library::builtin().unwrap();
        for (request, word) in [
            (TestRequest::default(), "material"),
            (
                TestRequest {
                    material: "pine".into(),
                    rebar: Some(0.01),
                    ..TestRequest::default()
                },
                "béton",
            ),
            (
                TestRequest {
                    material: "pine".into(),
                    size: Some([0.1, 0.1, 0.1]),
                    ..TestRequest::default()
                },
                "longueur",
            ),
        ] {
            let e = run(library, &request).unwrap_err();
            assert!(e.contains(word), "{e}");
        }
    }
}
