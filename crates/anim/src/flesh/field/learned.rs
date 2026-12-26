//! Chair apprise (phase 213) : la nappe grossière donne le mouvement, un petit réseau rend, cellule
//! par cellule, la forme que donnerait la nappe la plus fine.
//!
//! Le réseau ne tient aucun état : la nappe grossière porte l'inertie et les appuis, donc rien ne
//! dérive, et revenir au calcul exact ne demande que d'affiner la nappe.

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use glam::{Mat4, Vec3, Vec3A, Vec4};
use rapier3d::prelude::PhysicsWorld;
use se_neural::{Examples, Learned, MlpWork};
use se_physics::QueryFilter3d;

use super::{BodySkin, BoneSkin, Build, FleshBody, LEVELS, Patch, Sheet, fade, sample};
use crate::skeleton::Skeleton;

/// Niveau que le réseau imite.
const FINE: usize = LEVELS.len() - 1;
const COLUMNS: usize = LEVELS[FINE][0];
const LINES: usize = LEVELS[FINE][1];
/// Cellules de la nappe que rend le réseau.
pub const FINE_CELLS: usize = COLUMNS * LINES;
/// Une situation étrangère garde le calcul exact pendant ce temps (s) après sa fin.
const CAUTIOUS: f32 = 2.0;
/// Personnages en mouvement à partir desquels le réseau est plus rapide que le calcul exact.
pub const LEARNED_FROM: usize = 8;
/// Niveau de nappe qui, complété par le réseau, vaut chaque niveau du calcul exact.
const ENOUGH: [usize; 4] = [0, 0, 1, 1];
/// Cellules voisines dont le réseau voit l'écart et l'enfoncement (lignes, colonnes).
const AROUND: [[i32; 2]; 20] = [
    [0, 1],
    [0, -1],
    [1, 0],
    [-1, 0],
    [0, 2],
    [0, -2],
    [2, 0],
    [-2, 0],
    [2, 2],
    [2, -2],
    [-2, 2],
    [-2, -2],
    [0, 4],
    [0, -4],
    [4, 0],
    [-4, 0],
    [0, 7],
    [0, -7],
    [7, 0],
    [-7, 0],
];
const OWN: usize = 11;
/// Valeurs vues par cellule.
pub const INPUTS: usize = OWN + 2 * AROUND.len();
/// Mesures d'ensemble d'une nappe, suivies sur processeur.
pub const WATCHED: usize = 7;
/// Écart rendu : le long de la normale, autour du membre, le long du membre.
pub const OUTPUTS: usize = 3;

/// Une nappe grossière lue sur la grille fine.
struct Seen {
    /// Écart lu par la surface lisse.
    rough: Vec<Vec3A>,
    /// Repère de chaque cellule : normale, autour, le long.
    frames: Vec<[Vec3A; 3]>,
    /// Entrées du réseau, cellule après cellule.
    x: Vec<f32>,
}

impl Patch {
    fn look(&self, fine: &Sheet) -> Seen {
        let length = self.length();
        let grid = LEVELS[self.level];
        let depth = self.feel.depth.max(1e-4);
        let rough: Vec<Vec3A> = (fine.at.iter())
            .map(|p| sample(&self.shift, grid, length, *p))
            .collect();
        let frames: Vec<[Vec3A; 3]> = (fine.normal.iter())
            .map(|n| {
                let around = Vec3A::Z.cross(*n).normalize_or(Vec3A::Y);
                [*n, around, n.cross(around)]
            })
            .collect();
        // Enfoncement qu'aurait la peau au repos dans chaque surface, la plus profonde d'abord.
        let into: Vec<[f32; 3]> = (fine.at.iter())
            .map(|p| {
                let mut out = [0, 1, 2].map(|j| {
                    let (n, o) = self.pressed[j];
                    let along = fade(j, p.z / length).max(self.wide[j]);
                    let deep = if n == Vec3A::ZERO || along <= 0.0 {
                        -1.0
                    } else {
                        (o.min(n.z * p.z) - n.dot(*p)) * along - (1.0 - along)
                    };
                    (deep / depth).clamp(-4.0, 3.0)
                });
                out.sort_unstable_by(|a, b| b.total_cmp(a));
                out
            })
            .collect();
        let mut x = Vec::with_capacity(rough.len() * INPUTS);
        for line in 0..LINES {
            for column in 0..COLUMNS {
                let i = line * COLUMNS + column;
                x.extend(frames[i].map(|a| a.dot(rough[i]) / depth));
                x.extend(into[i]);
                x.extend([
                    fine.radius[i] * 10.0,
                    depth * 25.0,
                    fine.normal[i].z,
                    2.0 * line as f32 / (LINES - 1) as f32 - 1.0,
                    self.level as f32,
                ]);
                for [down, right] in AROUND {
                    let l = (line as i32 + down).clamp(0, LINES as i32 - 1) as usize;
                    let c = (column as i32 + right).rem_euclid(COLUMNS as i32) as usize;
                    let k = l * COLUMNS + c;
                    x.extend([frames[k][0].dot(rough[k]) / depth, into[k][0]]);
                }
            }
        }
        Seen { rough, frames, x }
    }
}

/// Le réseau livré avec le moteur ; `None` si son fichier est abîmé.
#[must_use]
pub fn network() -> Option<Arc<Learned>> {
    static KEPT: OnceLock<Option<Arc<Learned>>> = OnceLock::new();
    KEPT.get_or_init(|| {
        let card = include_str!("chair.selearned");
        let numbers = include_bytes!("chair.selearned.bin");
        let read = Learned::from_files("chair.selearned", card, numbers).ok()?;
        let sizes = read.net.sizes();
        let fits = sizes.first() == Some(&INPUTS)
            && sizes.last() == Some(&OUTPUTS)
            && (read.guard.low.is_empty() || read.guard.low.len() == WATCHED);
        fits.then(|| Arc::new(read))
    })
    .clone()
}

/// Constantes que `flesh_learned.wgsl` partage avec ce module.
#[must_use]
pub fn shader_constants() -> String {
    let around = AROUND.map(|[l, c]| format!("vec2<i32>({l}, {c})"));
    format!(
        "const INPUT_QUADS: u32 = {}u;
const AROUND_COUNT: i32 = {};
const AROUND: array<vec2<i32>, {}> = array<vec2<i32>, {}>({});
",
        INPUTS.div_ceil(4),
        AROUND.len(),
        AROUND.len(),
        AROUND.len(),
        around.join(", ")
    )
}

/// Nappes éveillées de `coarse` qui ont une nappe fine en face.
fn pairs<'a>(
    coarse: &'a FleshBody,
    fine: &'a FleshBody,
) -> impl Iterator<Item = (usize, &'a Patch, &'a Patch)> {
    (coarse.patches.iter().zip(&fine.patches).enumerate())
        .filter(|(_, (a, b))| a.awake && b.awake && a.level < FINE && b.level == FINE)
        .map(|(i, (a, b))| (i, a, b))
}

/// Ajoute à `out` une cellule sur `every` de `coarse`, et ce qui lui manque pour égaler `fine`,
/// en part de l'épaisseur de chair. Les deux corps suivent le même mouvement.
pub fn teach(coarse: &FleshBody, fine: &FleshBody, every: usize, start: usize, out: &mut Examples) {
    for (n, a, b) in pairs(coarse, fine) {
        let seen = a.look(&b.sheet);
        let k = 1.0 / a.feel.depth.max(1e-4);
        for i in ((start + n) % every..seen.rough.len()).step_by(every) {
            let missing = b.shift[i] - seen.rough[i];
            let y = seen.frames[i].map(|a| a.dot(missing) * k);
            out.push(&seen.x[i * INPUTS..(i + 1) * INPUTS], &y);
        }
    }
}

/// Ajoute à `out` les mesures d'ensemble de chaque nappe éveillée de `body`.
pub fn watched(body: &FleshBody, out: &mut Examples) {
    for p in body.patches.iter().filter(|p| p.awake && p.level < FINE) {
        out.push(&p.watched(), &[]);
    }
}

impl Patch {
    /// Ce qui dit vite si la situation ressemble à celles de l'apprentissage : enfoncement et
    /// écart les plus grands, vitesse, épaisseur, grosseur et longueur du membre, part appuyée.
    fn watched(&self) -> [f32; WATCHED] {
        let depth = self.feel.depth.max(1e-4);
        let length = self.length();
        let mut deepest = 0.0f32;
        for (k, (n, o)) in self.pressed.iter().enumerate() {
            if *n == Vec3A::ZERO {
                continue;
            }
            for p in &self.sheet.at {
                if fade(k, p.z / length).max(self.wide[k]) > 0.0 {
                    deepest = deepest.max(o.min(n.z * p.z) - n.dot(*p));
                }
            }
        }
        let fastest = self.speed.iter().map(|v| v.length_squared());
        [
            deepest / depth,
            self.reach / depth,
            fastest.fold(0.0, f32::max).sqrt(),
            depth * 25.0,
            self.mean_radius() * 10.0,
            length * 2.0,
            self.touch.iter().sum::<f32>() / self.touch.len().max(1) as f32,
        ]
    }

    /// Les deux matrices que `flesh_learned.wgsl` lit : surfaces du décor dans le repère du
    /// relevé, puis réglages. `start` : première matrice des cellules ; `rank` : place de la
    /// nappe dans le corps.
    pub(super) fn help(&self, start: usize, rank: usize) -> [Mat4; 2] {
        let plane = |k: usize| {
            let (n, o) = self.pressed[k];
            n.extend(o)
        };
        let [columns, lines] = LEVELS[self.level];
        [
            Mat4::from_cols(
                plane(0),
                plane(1),
                plane(2),
                Vec4::new(
                    self.feel.depth.max(1e-4),
                    self.length(),
                    start as f32,
                    rank as f32,
                ),
            ),
            Mat4::from_cols(
                glam::Vec3::from(self.wide).extend(1.0),
                Vec4::new(columns as f32, lines as f32, self.level as f32, 0.0),
                Vec4::ZERO,
                Vec4::ZERO,
            ),
        ]
    }

    /// `true` si le réseau a quelque chose à ajouter à cette nappe.
    fn completes(&self) -> bool {
        self.shows() && self.level < FINE && self.reach > 0.0 && self.feel.depth > 0.0
    }

    /// Passe à la grille la plus fine en partant de la forme que montrait `learned`. Renvoie le
    /// nombre de cellules connues.
    fn hand_back(&mut self, bone: &BoneSkin, learned: &Learned) -> usize {
        let (shape, known) = self.completed(&Sheet::of(bone, FINE), learned);
        self.refine(bone, FINE);
        self.shift = shape;
        known
    }

    /// Forme fine que rend `learned`, et nombre de cellules connues.
    fn completed(&self, fine: &Sheet, learned: &Learned) -> (Vec<Vec3A>, usize) {
        let seen = self.look(fine);
        let (mut work, mut scaled) = (MlpWork::default(), Vec::new());
        let mut x = Vec::with_capacity(seen.x.len());
        for row in seen.x.as_chunks::<INPUTS>().0 {
            learned.scaling.apply(row, &mut scaled);
            x.extend_from_slice(&scaled);
        }
        let y = learned.net.run(&x, seen.rough.len(), &mut work);
        let mut known = 0;
        let results = y.as_chunks::<OUTPUTS>().0;
        let rows = x.as_chunks::<INPUTS>().0.iter().zip(results);
        let cells = rows.zip(&seen.frames).zip(&seen.rough);
        let out = cells
            .map(|(((x, y), frame), rough)| {
                // Comme `trust` dans le code de la carte graphique.
                let strange = learned.domain.strangeness(x) / learned.domain.limit;
                known += usize::from(strange <= 1.0);
                let trust = (2.0 - strange).clamp(0.0, 1.0);
                let parts = frame.iter().zip(y);
                let d: Vec3A = parts.map(|(axis, y)| *axis * *y).sum();
                *rough + d * (self.feel.depth * trust)
            })
            .collect();
        (out, known)
    }
}

impl FleshBody {
    /// Donne au corps le réseau qui complète ses nappes légères, ou le lui retire (calcul exact
    /// seul) : chaque nappe repart alors, sur la grille la plus fine, de la forme montrée. La
    /// carte graphique s'en sert ; ce que [`Self::displace`] rend ne change pas.
    pub fn aid(&mut self, body: &BodySkin, learned: Option<Arc<Learned>>) {
        let before = std::mem::replace(&mut self.learned, learned);
        if let (Some(before), None) = (before, &self.learned) {
            for patch in &mut self.patches {
                patch.foreign = 0.0;
                if patch.completes() {
                    patch.hand_back(&body.bones[patch.skin], &before);
                    patch.swell(&self.drawn);
                }
            }
        }
    }

    /// Réseau qui complète ce corps ; `None` : calcul exact seul.
    #[must_use]
    pub fn aide(&self) -> Option<&Arc<Learned>> {
        self.learned.as_ref()
    }

    /// Finesse que prendra la nappe `i` quand le détail variable demande `detail` : le réseau
    /// rend un détail avec une nappe plus légère, et une situation étrangère garde la plus fine.
    #[must_use]
    pub fn wanted(&self, i: usize, detail: usize) -> usize {
        match (&self.learned, detail) {
            (None, _) | (_, 0) => detail,
            _ if self.foreign(i) => LEVELS.len(),
            _ => ENOUGH[(detail - 1).min(FINE)] + 1,
        }
    }

    /// `true` si la nappe `i` est rendue au calcul exact parce que le réseau ne connaît pas sa
    /// situation.
    #[must_use]
    pub fn foreign(&self, i: usize) -> bool {
        self.patches[i].foreign > 0.0
    }

    /// Peau au repos de chaque nappe sur la grille la plus fine : normale et rayon.
    #[must_use]
    pub fn sheets(&self, body: &BodySkin) -> Vec<[f32; 4]> {
        let sheets = (self.patches.iter()).map(|p| Sheet::of(&body.bones[p.skin], FINE));
        sheets
            .flat_map(|s| {
                let cells = s.normal.into_iter().zip(s.radius);
                cells
                    .map(|(n, r)| n.extend(r).to_array())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Pour chaque nappe, son rang parmi celles que le réseau complète, à partir de 1 ; 0 : aucune
    /// aide.
    pub(super) fn aided(&self) -> Vec<f32> {
        let mut count = 0.0;
        let helped = |p: &Patch| self.learned.is_some() && p.completes();
        (self.patches.iter())
            .map(|p| {
                if helped(p) {
                    count += 1.0;
                    count
                } else {
                    0.0
                }
            })
            .collect()
    }

    /// Rend la nappe `i` au calcul exact si le réseau ne connaît pas sa situation. Elle part de la
    /// forme montrée : rien ne saute.
    pub(super) fn watch_out(&mut self, body: &BodySkin, i: usize, dt: f32) {
        let Some(learned) = &self.learned else {
            return;
        };
        let patch = &mut self.patches[i];
        if !patch.awake {
            patch.foreign = (patch.foreign - dt).max(0.0);
            return;
        }
        if learned.guard.low.is_empty() {
            return;
        }
        if learned.guard.knows(&patch.watched()) {
            patch.foreign = (patch.foreign - dt).max(0.0);
            return;
        }
        patch.foreign = CAUTIOUS;
        if patch.level < FINE {
            patch.hand_back(&body.bones[patch.skin], learned);
            patch.swell(&self.drawn);
        }
    }
}

/// `coarse` sur la grille la plus fine, avec la forme que `learned` lui rend : ce que montre la
/// carte graphique. Renvoie aussi la part de cellules connues.
#[must_use]
pub fn refined(coarse: &FleshBody, body: &BodySkin, learned: &Learned) -> (FleshBody, f32) {
    let mut out = coarse.clone();
    let (mut known, mut all) = (0, 0);
    for patch in &mut out.patches {
        let bone = &body.bones[patch.skin];
        if patch.completes() {
            known += patch.hand_back(bone, learned);
            all += FINE_CELLS;
        } else if patch.level < FINE {
            patch.refine(bone, FINE);
        }
        patch.swell(&out.drawn);
    }
    let share = if all == 0 {
        1.0
    } else {
        known as f32 / all as f32
    };
    (out, share)
}

/// Un sommet de la peau au repos : place, os et poids.
pub type SkinPoint = (Vec3, [u32; 4], [f32; 4]);

/// Chair exacte et chair apprise d'un même corps, dans la même pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compared {
    /// Écart de la peau affichée (mm) : ce que 95 % puis 99 % des sommets ne dépassent pas.
    pub gap_mm: [f32; 2],
    /// Temps de processeur d'une image (µs) : calcul exact, puis nappe légère que le réseau
    /// complète.
    pub spent_us: [f32; 2],
    /// Part de la chair que le réseau connaît.
    pub known: f32,
    /// Nappes rendues au calcul exact parce que leur situation est étrangère.
    pub foreign: usize,
}

/// Images laissées aux deux corps pour se tasser.
const SETTLE: usize = 45;

/// Pose deux fois le même corps à la place `root`, calcul exact d'un côté et réseau `learned` de
/// l'autre, et mesure ce qui les sépare aux sommets `points`. `None` sans corps humain.
#[must_use]
pub fn compare(
    skeleton: &Skeleton,
    build: Build,
    (root, pose): (&Mat4, &[Mat4]),
    (world, filter): (&PhysicsWorld, &QueryFilter3d),
    points: impl Iterator<Item = SkinPoint>,
    learned: &Arc<Learned>,
) -> Option<Compared> {
    let body = skeleton.body.as_deref()?;
    let mut exact = FleshBody::new(skeleton, build)?;
    let mut light = exact.clone();
    light.aid(body, Some(Arc::clone(learned)));
    for i in 0..exact.len() {
        exact.set_detail(body, i, LEVELS.len());
        light.set_detail(body, i, light.wanted(i, LEVELS.len()));
    }
    let mut spent_us = [0.0; 2];
    let run = |flesh: &mut FleshBody, spent: &mut f32| {
        for k in 0..SETTLE {
            flesh.look_around(body, world, filter, root, pose);
            let start = Instant::now();
            flesh.step(body, root, pose, 1.0 / 60.0);
            // Les premières images coûtent le même prix que pendant un mouvement ; ensuite, la
            // chair s'endort.
            if k < 10 {
                *spent += start.elapsed().as_secs_f32() * 1e5;
            }
        }
    };
    let [a, b] = &mut spent_us;
    run(&mut exact, a);
    run(&mut light, b);
    let (shown, known) = refined(&light, body, learned);
    let mut gaps: Vec<f32> = points
        .map(|(at, ids, weights)| {
            let place = |f: &FleshBody| f.displace(at, ids, weights, pose);
            place(&shown).distance(place(&exact)) * 1e3
        })
        .collect();
    gaps.sort_unstable_by(f32::total_cmp);
    let under = |part: f32| {
        let last = gaps.len().saturating_sub(1);
        gaps.get((last as f32 * part) as usize).copied()
    };
    Some(Compared {
        gap_mm: [0.95, 0.99].map(|p| under(p).unwrap_or(0.0)),
        spent_us,
        known,
        foreign: (0..light.len()).filter(|i| light.foreign(*i)).count(),
    })
}
