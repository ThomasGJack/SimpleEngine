//! Banc de sol (phase 188) : un essai de sable, de neige ou de boue calculé en vrais grains, avec
//! les forces du sol à chaque instant et l'écart avec ce qui est publié.
//!
//! Un essai demande plusieurs secondes de calcul. [`ask`] le lance à part, sur la moitié des cœurs,
//! et rend la main tout de suite ; le résultat est gardé pour toute la session et sert au banc
//! dessiné dans la scène ([`SoilBench`]), à l'éditeur, au MCP et aux scripts.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use glam::{IVec3, Quat, Vec3};
use se_command::{Command, EntityId, IdAllocator, entity_by_id};
use se_ecs::world::World;
use se_ecs::{SoilBench, SoilKind, SoilTrial, Transform3d};
use se_physics::CharacterController;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::authoring::{Plan, soil_of};
use crate::laws::{exact, layer, rank, tilted};
use crate::trials::{STEP_TIMES, WHEEL_LOAD, Walker, roll_seen, step_seen, underfoot};
use crate::{Grain, Heap, Matter, Shape, Solid};

/// Personne qui fait le pas, par défaut (kg).
pub const PERSON: f32 = 80.0;
/// Essais gardés en mémoire.
const KEPT: usize = 12;
/// Finesse des places enregistrées (m).
const FINE: f32 = 1e-4;
/// Points de la courbe d'un rapport, au plus.
const POINTS: usize = 80;

/// Essai demandé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoilTest {
    /// Essai.
    pub trial: SoilTrial,
    /// Matière.
    pub soil: SoilKind,
    /// Masse de la personne (kg) ou charge de la roue (N).
    pub load: f32,
    /// Pente (degrés).
    pub slope: f32,
}

impl SoilTest {
    /// Essai avec ses valeurs usuelles là où rien n'est demandé.
    ///
    /// # Errors
    /// Charge ou pente hors de ce qui se calcule.
    pub fn new(
        trial: SoilTrial,
        soil: SoilKind,
        load: Option<f32>,
        slope: Option<f32>,
    ) -> Result<Self, String> {
        let within = |name: &str, unit: &str, v: f32, low: f32, high: f32| {
            (low..=high)
                .contains(&v)
                .then_some(v)
                .ok_or_else(|| format!("« {name} » : {v} {unit}, attendu de {low} à {high} {unit}"))
        };
        // Ce qui ne sert pas à l'essai n'en change pas le résultat : deux demandes pareilles se
        // partagent un seul calcul.
        let load = match trial {
            SoilTrial::Step => within("load", "kg", load.unwrap_or(PERSON), 20.0, 250.0)?,
            SoilTrial::Wheel => within("load", "N", load.unwrap_or(WHEEL_LOAD), 200.0, 8000.0)?,
            SoilTrial::Cylinder | SoilTrial::Slope => 0.0,
        };
        let usual = match soil {
            SoilKind::Sand => 38.0,
            SoilKind::Snow => 45.0,
            SoilKind::Mud => 10.0,
        };
        let slope = match trial {
            SoilTrial::Slope => within("slope", "°", slope.unwrap_or(usual), 0.0, 60.0)?,
            _ => 0.0,
        };
        Ok(Self {
            trial,
            soil,
            load,
            slope,
        })
    }

    /// Essai de ce banc.
    ///
    /// # Errors
    /// Voir [`Self::new`].
    pub fn of(bench: &SoilBench) -> Result<Self, String> {
        Self::new(bench.trial, bench.soil, bench.load, bench.slope)
    }

    /// Durée de l'essai (s).
    #[must_use]
    pub fn seconds(&self) -> f32 {
        match (self.trial, self.soil) {
            (SoilTrial::Cylinder, _) => 0.9,
            (SoilTrial::Step, _) => STEP_TIMES[1] - STEP_TIMES[0],
            // Posée en 0,2 s, puis 70 cm à 1,2 m/s.
            (SoilTrial::Wheel, _) => 0.74,
            (SoilTrial::Slope, SoilKind::Mud) => 6.0,
            (SoilTrial::Slope, _) => 1.5,
        }
    }

    /// Longueur, profondeur de matière et largeur du bac (m).
    #[must_use]
    pub fn size(&self) -> Vec3 {
        match self.trial {
            SoilTrial::Cylinder => Vec3::new(1.0, 0.2, 1.0),
            SoilTrial::Step => Vec3::new(0.5, 0.1, 0.3),
            SoilTrial::Wheel => Vec3::new(1.3, 0.15, 0.51),
            SoilTrial::Slope => Vec3::new(
                COPIES[0] as f32 * 12.0 * self.cell(),
                if self.soil == SoilKind::Mud {
                    0.05
                } else {
                    0.08
                },
                COPIES[1] as f32 * 4.0 * self.cell(),
            ),
        }
    }

    /// Côté des cellules (m) : assez fin pour les écarts annoncés.
    #[must_use]
    pub fn cell(&self) -> f32 {
        match (self.trial, self.soil) {
            (SoilTrial::Cylinder | SoilTrial::Step, _) => 0.0125,
            (SoilTrial::Wheel, _) => 0.02,
            (SoilTrial::Slope, SoilKind::Mud) => 0.005,
            (SoilTrial::Slope, _) => 0.01,
        }
    }

    fn same(&self, other: &Self) -> bool {
        (self.trial, self.soil) == (other.trial, other.soil)
            && self.load.to_bits() == other.load.to_bits()
            && self.slope.to_bits() == other.slope.to_bits()
    }
}

/// Matière du calcul en grains qui correspond à un sol de la scène.
#[must_use]
pub fn matter_of(soil: SoilKind) -> Matter {
    match soil {
        SoilKind::Sand => Matter::sand(),
        SoilKind::Snow => Matter::snow(),
        SoilKind::Mud => Matter::mud(),
    }
}

/// Un instant de l'essai.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Frame {
    /// Grains en surface, en dixièmes de millimètre depuis le milieu du fond.
    pub grains: Vec<[i16; 3]>,
    /// Place et orientation de chaque solide.
    pub solids: Vec<(Vec3, Quat)>,
}

/// Une grandeur mesurée.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Measure {
    /// Nom court.
    pub key: &'static str,
    /// Nom affiché.
    pub name: &'static str,
    /// Valeur.
    pub value: f32,
    /// Unité.
    pub unit: &'static str,
    /// Valeur publiée ou exacte, quand il y en a une pour ces réglages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<f32>,
    /// Écart accepté, dans la même unité.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<f32>,
}

impl Measure {
    fn new(key: &'static str, name: &'static str, value: f32, unit: &'static str) -> Self {
        Self {
            key,
            name,
            value,
            unit,
            expected: None,
            tolerance: None,
        }
    }

    /// Avec sa valeur attendue et l'écart accepté, en part de celle-ci.
    fn near(mut self, expected: Option<f32>, share: f32) -> Self {
        self.expected = expected;
        self.tolerance = expected.map(|e| e * share);
        self
    }

    /// Faux si la valeur sort de l'écart accepté ; `None` sans valeur attendue.
    #[must_use]
    pub fn holds(&self) -> Option<bool> {
        let (expected, tolerance) = (self.expected?, self.tolerance?);
        Some((self.value - expected).abs() <= tolerance)
    }
}

/// Un essai entier : ce qu'on voit et ce qu'on mesure.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    /// Essai.
    pub test: SoilTest,
    /// Côté d'une cellule (m).
    pub cell: f32,
    /// Images, à intervalle régulier.
    pub frames: Vec<Frame>,
    /// Solides de l'essai, dans l'ordre des images.
    pub shapes: Vec<Shape>,
    /// La matière calculée est la moitié (Z), ou le quart (X et Z), de ce qu'on voit.
    pub mirror: [bool; 2],
    /// Longueur au bout de laquelle une couche sans fin se répète (m), 0 sinon.
    pub period: f32,
    /// Mesures.
    pub measures: Vec<Measure>,
    /// Colonnes de `curve`.
    pub columns: &'static [&'static str],
    /// Ce qui change au cours de l'essai.
    pub curve: Vec<Vec<f32>>,
    /// À savoir sur cet essai.
    pub note: Option<&'static str>,
}

/// Répétitions d'une couche sans fin à l'écran, en longueur et en largeur.
const COPIES: [i32; 2] = [5, 5];

impl Recording {
    /// Rang de l'image la plus proche de l'instant `time` (s).
    #[must_use]
    pub fn frame_index(&self, time: f32) -> usize {
        let last = self.frames.len().saturating_sub(1) as f32;
        ((time / self.test.seconds()).clamp(0.0, 1.0) * last).round() as usize
    }

    /// Tous les grains à montrer d'une image, reflets et répétitions compris (m).
    #[must_use]
    pub fn places(&self, frame: &Frame) -> Vec<Vec3> {
        let half: Vec<Vec3> = frame
            .grains
            .iter()
            .map(|g| Vec3::from(g.map(f32::from)) * FINE)
            .collect();
        if self.period > 0.0 {
            let wide = 4.0 * self.cell;
            let count = COPIES;
            let mut out = Vec::with_capacity(half.len() * (count[0] * count[1]) as usize);
            for z in 0..count[1] {
                for x in 0..count[0] {
                    let from = Vec3::new(
                        (x as f32 - 0.5 * count[0] as f32) * self.period,
                        0.0,
                        (z as f32 - 0.5 * count[1] as f32) * wide,
                    );
                    out.extend(half.iter().map(|p| *p + from));
                }
            }
            return out;
        }
        let mut out = half;
        for (axis, on) in [(0, self.mirror[0]), (2, self.mirror[1])] {
            if on {
                for i in 0..out.len() {
                    let mut p = out[i];
                    p[axis] = -p[axis];
                    out.push(p);
                }
            }
        }
        out
    }

    /// Mesure de ce nom.
    #[must_use]
    pub fn measure(&self, key: &str) -> Option<&Measure> {
        self.measures.iter().find(|m| m.key == key)
    }

    /// L'essai en une phrase.
    #[must_use]
    pub fn verdict(&self) -> String {
        let of = |key: &str| self.measure(key).map_or(f32::NAN, |m| m.value);
        let soil = soil_name(self.test.soil);
        match self.test.trial {
            SoilTrial::Cylinder => format!(
                "le cylindre {soil} finit à {:.1} cm de haut et {:.1} cm de rayon",
                of("height"),
                of("radius")
            ),
            SoilTrial::Step => format!(
                "le sol {soil} pousse le pied de {:.0} N au talon et {:.0} N à la pointe ; il \
                 s'enfonce de {:.1} cm",
                of("heel"),
                of("toe"),
                of("sink")
            ),
            SoilTrial::Wheel => format!(
                "la roue s'enfonce de {:.1} cm et le sol {soil} la retient de {:.0} N",
                of("sink"),
                of("drag")
            ),
            SoilTrial::Slope if of("speed") < 0.01 => {
                format!("à {:.1}°, la couche {soil} ne coule pas", self.test.slope)
            }
            SoilTrial::Slope => format!(
                "à {:.1}°, la couche {soil} coule à {:.2} m/s en surface",
                self.test.slope,
                of("speed")
            ),
        }
    }

    /// Rapport pour une IA ou un script.
    #[must_use]
    pub fn report(&self) -> Value {
        let measures: Vec<Value> = self
            .measures
            .iter()
            .map(|m| {
                let mut out =
                    json!({ "name": m.name, "key": m.key, "value": tidy(m.value), "unit": m.unit });
                if let (Some(e), Some(t), Some(ok)) = (m.expected, m.tolerance, m.holds()) {
                    out["expected"] = tidy(e);
                    out["tolerance"] = tidy(t);
                    out["ok"] = json!(ok);
                }
                out
            })
            .collect();
        let every = self.curve.len().div_ceil(POINTS).max(1);
        let curve: Vec<Vec<Value>> = self
            .curve
            .iter()
            .step_by(every)
            .map(|row| row.iter().map(|v| tidy(*v)).collect())
            .collect();
        let mut out = json!({
            "trial": self.test.trial,
            "soil": self.test.soil,
            "seconds": tidy(self.test.seconds()),
            "verdict": self.verdict(),
            "measures": measures,
            "curve_columns": self.columns,
            "curve": curve,
        });
        match self.test.trial {
            SoilTrial::Step => out["person_kg"] = tidy(self.test.load),
            SoilTrial::Wheel => out["load_newtons"] = tidy(self.test.load),
            SoilTrial::Slope => out["slope_degrees"] = tidy(self.test.slope),
            SoilTrial::Cylinder => {}
        }
        if let Some(note) = self.note {
            out["note"] = json!(note);
        }
        out
    }
}

/// Un nombre lisible, sans fausse précision.
fn tidy(v: f32) -> Value {
    if v.is_finite() {
        json!((f64::from(v) * 1000.0).round() / 1000.0)
    } else {
        Value::Null
    }
}

/// « de sable », « de neige », « de boue ».
#[must_use]
pub fn soil_name(soil: SoilKind) -> &'static str {
    match soil {
        SoilKind::Sand => "de sable",
        SoilKind::Snow => "de neige",
        SoilKind::Mud => "de boue",
    }
}

/// Garde des images à intervalle régulier pendant un calcul.
struct Film<'a> {
    seconds: f32,
    from: f32,
    every: f32,
    frames: Vec<Frame>,
    /// Garde aussi les grains cachés : une couche répétée en montre les bords.
    whole: bool,
    trail: &'a Trail,
}

impl Film<'_> {
    fn see(&mut self, heap: &Heap, solids: &[Solid], time: f32) {
        let time = time - self.from;
        let share = (time / self.seconds).clamp(0.0, 1.0);
        self.trail
            .done
            .store((share * 1000.0) as u32, Ordering::Relaxed);
        if time + 1e-4 < self.frames.len() as f32 * self.every {
            return;
        }
        let pack = |g: &Grain| (g.at / FINE).to_array().map(|v| v.round() as i16);
        let grains = if self.whole {
            heap.grains.iter().map(pack).collect()
        } else {
            surface(heap).map(pack).collect()
        };
        let solids: Vec<_> = self.trail.push(solids);
        self.frames.push(Frame { grains, solids });
    }
}

/// Grains visibles : ceux d'une cellule dont une voisine est vide.
fn surface(heap: &Heap) -> impl Iterator<Item = &Grain> {
    let cell = heap.cell();
    let home = move |g: &Grain| (g.at / cell).floor().as_ivec3();
    let full: HashSet<IVec3> = heap.grains.iter().map(home).collect();
    let [x, z] = heap.mirror;
    let bare: HashSet<IVec3> = full
        .iter()
        .filter(|c| {
            [IVec3::X, IVec3::Y, IVec3::Z]
                .into_iter()
                .flat_map(|a| [**c + a, **c - a])
                .any(|n| {
                    let middle = (n.as_vec3() + 0.5) * cell;
                    let hidden = middle.y < 0.0 || middle.x < x[0] || middle.z < z[0];
                    !hidden && !full.contains(&n)
                })
        })
        .copied()
        .collect();
    heap.grains.iter().filter(move |g| bare.contains(&home(g)))
}

fn mean(values: impl Iterator<Item = f32>) -> f32 {
    let (sum, count) = values.fold((0.0, 0.0), |(s, n), v| (s + v, n + 1.0));
    sum / count
}

fn kept(before: f64, after: f64) -> Measure {
    let mut out = Measure::new(
        "kept",
        "Matière gardée",
        (100.0 * after / before) as f32,
        "%",
    );
    (out.expected, out.tolerance) = (Some(100.0), Some(0.1));
    out
}

/// Calcule un essai entier. `trail` se remplit en chemin.
#[must_use]
pub fn record(test: SoilTest, trail: &Trail) -> Recording {
    let seconds = test.seconds();
    let sheet = test.trial == SoilTrial::Slope;
    let mut film = Film {
        seconds,
        from: if test.trial == SoilTrial::Step {
            STEP_TIMES[0]
        } else {
            0.0
        },
        every: if sheet { seconds / 120.0 } else { BETWEEN },
        frames: Vec::new(),
        whole: sheet,
        trail,
    };
    let mut out = Recording {
        test,
        cell: test.cell(),
        frames: Vec::new(),
        shapes: Vec::new(),
        mirror: [false, true],
        period: 0.0,
        measures: Vec::new(),
        columns: &["time_s", "lift_newtons", "thrust_newtons", "sink_cm"],
        curve: Vec::new(),
        note: None,
    };
    match test.trial {
        SoilTrial::Cylinder => cylinder(&mut out, &mut film),
        SoilTrial::Slope => slope(&mut out, &mut film),
        SoilTrial::Step | SoilTrial::Wheel => pressed(&mut out, &mut film),
    }
    out.frames = film.frames;
    trail.done.store(1000, Ordering::Release);
    out
}

/// Quart d'un cylindre de 20 cm, lâché sur un sol dur.
fn cylinder(out: &mut Recording, film: &mut Film<'_>) {
    out.mirror = [true, true];
    out.columns = &["time_s", "radius_cm", "height_cm", "top_speed_m_s"];
    let mut heap = Heap::new(matter_of(out.test.soil), out.cell);
    heap.mirror = [[0.0, f32::INFINITY]; 2];
    heap.fill(Vec3::ZERO, Vec3::new(0.1, 0.2, 0.1), |p| {
        p.x.hypot(p.z) < 0.1
    });
    let before = heap.mass();
    let floor = |p: Vec3| p.y;
    let mut fastest = 0.0f32;
    let steps = (out.test.seconds() * 120.0).round() as u32;
    for k in 0..=steps {
        let time = k as f32 / 120.0;
        film.see(&heap, &[], time);
        let far = |g: &Grain| g.at.x.hypot(g.at.z);
        let radius = 100.0 * rank(heap.grains.iter().map(far).collect(), 0.995);
        let middle = heap.grains.iter().filter(|g| far(g) < 0.025);
        let height = 100.0 * rank(middle.map(|g| g.at.y).collect(), 0.98);
        let speed = rank(
            heap.grains.iter().map(|g| g.velocity.length()).collect(),
            0.98,
        );
        fastest = fastest.max(speed);
        out.curve.push(vec![time, radius, height, speed]);
        if k < steps {
            heap.advance(1.0 / 120.0, &floor, &mut []);
        }
    }
    let last = |i: usize| out.curve.last().map_or(f32::NAN, |row| row[i]);
    let (radius, height) = match out.test.soil {
        SoilKind::Sand => (Some(29.3), Some((8.5, 0.25))),
        SoilKind::Snow => (None, Some((20.0, 0.05))),
        SoilKind::Mud => (None, None),
    };
    let tall = Measure::new("height", "Hauteur finale", last(2), "cm");
    out.measures = vec![
        Measure::new("radius", "Rayon final", last(1), "cm").near(radius, 0.15),
        tall.near(height.map(|h| h.0), height.map_or(0.0, |h| h.1)),
        Measure::new("speed", "Plus grande vitesse", fastest, "m/s"),
        kept(before, heap.mass()),
    ];
}

/// Couche sans fin sur une pente, partie arrêtée.
fn slope(out: &mut Recording, film: &mut Film<'_>) {
    let matter = matter_of(out.test.soil);
    let deep = if out.test.soil == SoilKind::Mud {
        0.05
    } else {
        0.08
    };
    out.mirror = [false, false];
    out.period = 12.0 * out.cell;
    out.columns = &["time_s", "surface_speed_m_s"];
    let mut heap = layer(matter, out.cell, deep);
    let before = heap.mass();
    heap.gravity = tilted(out.test.slope);
    let floor = |p: Vec3| p.y;
    let cell = out.cell;
    let top = move |g: &&Grain| g.at.y > deep - 2.0 * cell;
    let every = out.test.seconds() / 120.0;
    for k in 0..=120 {
        let time = k as f32 * every;
        film.see(&heap, &[], time);
        let speed = mean(heap.grains.iter().filter(top).map(|g| g.velocity.x));
        out.curve.push(vec![time, speed]);
        if k < 120 {
            heap.advance(every, &floor, &mut []);
        }
    }
    let speed = out.curve.last().map_or(f32::NAN, |row| row[1]);
    let known = exact(&matter, out.test.slope, deep, deep);
    out.measures = vec![
        Measure::new("speed", "Vitesse en surface", speed, "m/s")
            .near((known > 0.01).then_some(known), 0.05),
        kept(before, heap.mass()),
    ];
}

/// Pied ou roue qui appuie sur une couche.
fn pressed(out: &mut Recording, film: &mut Film<'_>) {
    let SoilTest {
        trial, soil, load, ..
    } = out.test;
    let mut shapes = Vec::new();
    let mut watch = |heap: &Heap, solids: &[Solid], time: f32| {
        if shapes.is_empty() {
            shapes.extend(solids.iter().map(|s| s.shape));
        }
        film.see(heap, solids, time);
    };
    let matter = matter_of(soil);
    let foot = trial == SoilTrial::Step;
    let record = if foot {
        let who = Walker {
            weight: load,
            ..Walker::default()
        };
        step_seen(underfoot(matter), who, out.cell, &mut watch)
    } else {
        roll_seen(matter, load, out.cell, &mut watch)
    };
    out.shapes = shapes;
    let from = film.from;
    let started = record.moments.iter().filter(|m| m.time >= from);
    out.curve = started
        .map(|m| vec![m.time - from, m.lift, m.thrust, 100.0 * m.sink])
        .collect();
    let sink = 100.0 * record.most(0.0, 9.0, |m| m.sink);
    let sink = Measure::new("sink", "Enfoncement", sink, "cm");
    let whole = kept(record.mass_before, record.mass);
    if foot {
        let up = |m: &crate::trials::Moment| m.lift;
        let along = |m: &crate::trials::Moment| m.thrust;
        // Les valeurs de référence sont celles d'une personne de 80 kg.
        let known = match soil {
            _ if (load - PERSON).abs() > 0.5 => None,
            SoilKind::Sand => Some([819.0, 580.0, 651.0]),
            SoilKind::Snow => Some([770.0, 582.0, 675.0]),
            SoilKind::Mud => None,
        };
        let near = |key, name, value, i: usize| {
            Measure::new(key, name, value, "N").near(known.map(|k| k[i]), 0.15)
        };
        out.measures = vec![
            near(
                "heel",
                "Force à l'appui du talon",
                record.most(0.2, 0.42, up),
                0,
            ),
            near(
                "middle",
                "Force au milieu du pas",
                -record.most(0.4, 0.6, |m| -m.lift),
                1,
            ),
            near(
                "toe",
                "Force à la poussée de la pointe",
                record.most(0.58, 0.78, up),
                2,
            ),
            Measure::new(
                "brake",
                "Freinage du sol",
                record.most(0.0, 9.0, |m| -m.thrust),
                "N",
            ),
            Measure::new(
                "push",
                "Poussée du sol vers l'avant",
                record.most(0.0, 9.0, along),
                "N",
            ),
            sink,
            whole,
        ];
        if soil == SoilKind::Mud {
            out.note = Some("une boue ne porte pas un marcheur : le pied touche le fond du bac");
        }
    } else {
        let last = record.moments.last().map_or(0.0, |m| m.time);
        let steady =
            |f: &dyn Fn(&crate::trials::Moment) -> f32| record.mean(last - 0.35, last - 0.1, f);
        out.measures = vec![
            // Dans la boue, une part de la charge repose sur le fond.
            Measure::new("load", "Charge portée", steady(&|m| m.lift), "N")
                .near((soil != SoilKind::Mud).then_some(load), 0.05),
            Measure::new(
                "drag",
                "Résistance à l'avancement",
                steady(&|m| -m.thrust),
                "N",
            ),
            sink,
            whole,
        ];
        if soil == SoilKind::Mud {
            out.note = Some("une boue ne porte pas une roue : elle touche le fond du bac");
        }
    }
}

/// Écart entre deux poses d'un pied ou d'une roue (s).
const BETWEEN: f32 = 1.0 / 120.0;

/// Place et orientation de chaque solide d'un essai à un instant.
pub type Pose = Vec<(Vec3, Quat)>;

/// Chemin du pied ou de la roue d'un essai, lisible pendant que l'essai se calcule encore.
#[derive(Debug, Default)]
pub struct Trail {
    /// Avancement, de 0 à 1000.
    done: AtomicU32,
    shapes: OnceLock<Vec<Shape>>,
    poses: Mutex<Vec<Pose>>,
}

impl Trail {
    fn push(&self, solids: &[Solid]) -> Pose {
        let _ = (self.shapes).get_or_init(|| solids.iter().map(|s| s.shape).collect());
        let pose: Pose = solids.iter().map(|s| (s.at, s.turn)).collect();
        let mut poses = self.poses.lock().unwrap_or_else(PoisonError::into_inner);
        poses.push(pose.clone());
        pose
    }

    /// Formes des solides ; vide tant qu'aucune pose n'est connue.
    #[must_use]
    pub fn shapes(&self) -> &[Shape] {
        self.shapes.get().map_or(&[], Vec::as_slice)
    }

    /// Vrai une fois l'essai entier calculé.
    #[must_use]
    pub fn whole(&self) -> bool {
        self.done.load(Ordering::Acquire) == 1000
    }

    /// Dernier instant (s) dont la suite immédiate est connue aussi.
    #[must_use]
    pub fn known(&self) -> f32 {
        if self.whole() {
            return f32::INFINITY;
        }
        let poses = self.poses.lock().unwrap_or_else(PoisonError::into_inner);
        poses.len().saturating_sub(2) as f32 * BETWEEN
    }

    /// Pose à l'instant `time` (s), et vitesse et rotation (rad/s) de chaque solide.
    #[must_use]
    pub fn at(&self, time: f32) -> Vec<((Vec3, Quat), (Vec3, Vec3))> {
        let poses = self.poses.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(last) = poses.len().checked_sub(1) else {
            return Vec::new();
        };
        let place = |time: f32, i: usize| {
            let at = (time / BETWEEN).clamp(0.0, last as f32);
            let (a, part) = (at as usize, at.fract());
            let from = poses.get(a)?.get(i)?;
            let to = poses.get((a + 1).min(last))?.get(i)?;
            Some((from.0.lerp(to.0, part), from.1.slerp(to.1, part)))
        };
        (0..self.shapes().len())
            .filter_map(|i| {
                let (now, next) = (place(time, i)?, place(time + BETWEEN, i)?);
                let spin = (next.1 * now.1.inverse()).to_scaled_axis();
                Some((now, ((next.0 - now.0) / BETWEEN, spin / BETWEEN)))
            })
            .collect()
    }
}

/// Où en est un essai.
#[derive(Debug, Clone)]
pub enum Asked {
    /// Fini.
    Ready(Arc<Recording>),
    /// En cours, de 0 à 1.
    Working(f32),
}

struct Slot {
    test: SoilTest,
    trail: Arc<Trail>,
    out: Arc<OnceLock<Arc<Recording>>>,
}

static SLOTS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
/// Essais calculés en même temps, au plus : les trois bacs d'une scène avancent ensemble.
#[cfg(not(target_arch = "wasm32"))]
const TOGETHER: usize = 3;
/// Essais en cours de calcul, et de quoi attendre son tour.
#[cfg(not(target_arch = "wasm32"))]
static RUNNING: (Mutex<usize>, std::sync::Condvar) = (Mutex::new(0), std::sync::Condvar::new());

/// Attend son tour, puis calcule l'essai sur sa part des cœurs.
#[cfg(not(target_arch = "wasm32"))]
fn record_aside(test: SoilTest, trail: &Trail) -> Recording {
    let (count, freed) = &RUNNING;
    // Les bacs d'une même scène se demandent dans la même image : savoir combien ils sont.
    std::thread::sleep(Duration::from_millis(30));
    let running = count.lock().unwrap_or_else(PoisonError::into_inner);
    let mut running =
        (freed.wait_while(running, |n| *n >= TOGETHER)).unwrap_or_else(PoisonError::into_inner);
    *running += 1;
    drop(running);
    let asked = {
        let slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
        slots.iter().filter(|s| s.out.get().is_none()).count()
    };
    let out = se_core::par_aside(asked.clamp(1, TOGETHER), || record(test, trail));
    *count.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
    freed.notify_one();
    out
}

/// Rend l'essai s'il est prêt, sinon le lance à part et dit où il en est. Dans un navigateur, sans
/// fil à part, il ne se calcule pas.
#[must_use]
pub fn ask(test: SoilTest) -> Asked {
    let mut slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = slots.iter().position(|s| s.test.same(&test)) {
        // Le plus récemment demandé en dernier : le plus vieux s'oublie d'abord.
        let slot = slots.remove(i);
        let state = slot.out.get().map_or_else(
            || Asked::Working(slot.trail.done.load(Ordering::Relaxed) as f32 * 1e-3),
            |r| Asked::Ready(Arc::clone(r)),
        );
        slots.push(slot);
        return state;
    }
    if slots.len() >= KEPT
        && let Some(old) = slots.iter().position(|s| s.out.get().is_some())
    {
        slots.remove(old);
    }
    let slot = Slot {
        test,
        trail: Arc::default(),
        out: Arc::default(),
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (trail, out) = (Arc::clone(&slot.trail), Arc::clone(&slot.out));
        let work = move || {
            let _ = out.set(Arc::new(record_aside(test, &trail)));
        };
        let started = std::thread::Builder::new().name("se-soil-bench".to_owned());
        if let Err(e) = started.spawn(work) {
            eprintln!("banc de sol : {e}");
            return Asked::Working(0.0);
        }
    }
    slots.push(slot);
    Asked::Working(0.0)
}

/// Chemin du pied ou de la roue de l'essai, qui se remplit pendant qu'il se calcule. Lance le calcul
/// au besoin.
#[must_use]
pub fn trail(test: SoilTest) -> Arc<Trail> {
    let _ = ask(test);
    let slots = SLOTS.lock().unwrap_or_else(PoisonError::into_inner);
    let slot = slots.iter().find(|s| s.test.same(&test));
    slot.map(|s| Arc::clone(&s.trail)).unwrap_or_default()
}

/// Comme [`ask`], en attendant `patience` au plus.
#[must_use]
pub fn wait(test: SoilTest, patience: Duration) -> Asked {
    let mut left = patience;
    loop {
        let state = ask(test);
        if matches!(state, Asked::Ready(_)) || left.is_zero() {
            return state;
        }
        let nap = left.min(Duration::from_millis(20));
        std::thread::sleep(nap);
        left -= nap;
    }
}

/// Instant montré par un banc, `clock` secondes après le départ commun : tous les bancs de même
/// durée partent ensemble, et restent une seconde sur la fin.
#[must_use]
pub fn shown_time(bench: &SoilBench, test: &SoilTest, clock: f64) -> f32 {
    let whole = test.seconds();
    if let Some(at) = bench.at {
        return at.clamp(0.0, whole);
    }
    let speed = f64::from(bench.speed.clamp(0.01, 10.0));
    let lap = f64::from(whole) / speed + 1.0;
    (((clock % lap) * speed) as f32).min(whole)
}

/// Essai demandé par un outil, un script ou l'éditeur.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BenchRequest {
    /// Banc existant à changer.
    pub id: Option<EntityId>,
    /// Personnage dont la masse sert au pas.
    pub of: Option<EntityId>,
    /// Nom affiché.
    pub name: Option<String>,
    /// Milieu du dessous (m).
    pub position: Option<[f64; 3]>,
    /// Rotation autour de la verticale (degrés).
    pub yaw: Option<f32>,
    /// `cylinder`, `step`, `wheel` ou `slope`.
    pub trial: Option<SoilTrial>,
    /// `sand`, `snow` ou `mud`, ou leur nom français.
    pub soil: Option<String>,
    /// Masse de la personne (kg) ou charge de la roue (N).
    pub load: Option<f32>,
    /// Pente (degrés).
    pub slope: Option<f32>,
    /// Vitesse de lecture.
    pub speed: Option<f32>,
    /// Instant montré (s) ; négatif : relance.
    pub at: Option<f32>,
}

impl BenchRequest {
    /// Banc demandé, à partir de `from`.
    ///
    /// # Errors
    /// Matière ou entité inconnue, valeur hors limites, personnage sans masse.
    pub fn bench(&self, world: &mut World, from: SoilBench) -> Result<SoilBench, String> {
        let mut bench = from;
        if let Some(trial) = self.trial {
            if trial != bench.trial {
                (bench.load, bench.at) = (None, None);
            }
            bench.trial = trial;
        }
        if let Some(soil) = &self.soil {
            bench.soil = soil_of(soil)?;
        }
        if let Some(id) = self.of {
            if bench.trial != SoilTrial::Step {
                return Err(
                    "« of » donne la masse d'un marcheur : seulement avec `trial` = step"
                        .to_owned(),
                );
            }
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let who = world.get::<CharacterController>(entity).ok_or_else(|| {
                format!(
                    "l'entité {} n'est pas un personnage (`CharacterController`)",
                    id.0
                )
            })?;
            bench.load = Some(who.config.mass);
        }
        bench.load = self.load.or(bench.load);
        bench.slope = self.slope.or(bench.slope);
        if let Some(speed) = self.speed {
            if !(0.01..=10.0).contains(&speed) {
                return Err(format!("« speed » : {speed}, attendu de 0,01 à 10"));
            }
            bench.speed = speed;
        }
        if let Some(at) = self.at {
            bench.at = (at >= 0.0).then_some(at);
        }
        SoilTest::of(&bench)?;
        Ok(bench)
    }
}

/// Prépare la pose d'un banc de sol, ou le changement d'un banc existant.
///
/// # Errors
/// Voir [`BenchRequest::bench`].
pub fn bench_command(
    world: &mut World,
    request: &BenchRequest,
) -> Result<(Plan, SoilBench), String> {
    let known = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let bench = world.get::<SoilBench>(entity).copied().ok_or_else(|| {
                format!("l'entité {} n'est pas un banc de sol (`soil_bench`)", id.0)
            })?;
            Some((id, entity, bench))
        }
        None => None,
    };
    // Une personne à peser : c'est un pas qu'on veut.
    let mut from = known.map_or_else(SoilBench::default, |k| k.2);
    if known.is_none() && request.of.is_some() {
        from.trial = SoilTrial::Step;
    }
    let bench = request.bench(world, from)?;
    let mut place = known
        .and_then(|k| world.get::<Transform3d>(k.1).copied())
        .unwrap_or_default();
    if let Some(at) = request.position {
        if !at.iter().all(|v| v.is_finite()) {
            return Err("« position » : trois nombres attendus".to_owned());
        }
        place.set_position(at.into());
    }
    if let Some(yaw) = request.yaw {
        place.rotation.y = yaw;
    }
    let value = |v: Result<Value, serde_json::Error>| v.map_err(|e| e.to_string());
    let (shown, moved) = (
        value(serde_json::to_value(bench))?,
        value(serde_json::to_value(place))?,
    );
    let what = match bench.trial {
        SoilTrial::Cylinder => "cylindre",
        SoilTrial::Step => "pas",
        SoilTrial::Wheel => "roue",
        SoilTrial::Slope => "coulée",
    };
    let soil = soil_name(bench.soil);
    let summary = format!("banc de sol : {what}, bac {soil}");
    let (id, command) = if let Some((id, ..)) = known {
        let set = |name: &str, value| Command::SetComponent {
            id,
            name: name.to_owned(),
            value,
        };
        let mut commands = vec![set("SoilBench", shown)];
        if request.position.is_some() || request.yaw.is_some() {
            commands.push(set("Transform3d", moved));
        }
        if let Some(name) = &request.name {
            commands.push(set("Name", json!(name)));
        }
        let label = summary.clone();
        (id, Command::Batch { label, commands })
    } else {
        let id = world
            .get_resource_or_insert_with(IdAllocator::default)
            .allocate();
        let name = request.name.as_deref().unwrap_or("Banc de sol");
        let components = [
            ("Name".to_owned(), json!(name)),
            ("Transform3d".to_owned(), moved),
            ("SoilBench".to_owned(), shown),
        ];
        let create = Command::CreateEntity {
            id: Some(id),
            components: components.into_iter().collect(),
            scene_order: None,
        };
        (id, create)
    };
    Ok((
        Plan {
            command,
            id,
            summary,
        },
        bench,
    ))
}
