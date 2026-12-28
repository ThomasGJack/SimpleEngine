//! Coureur habillé de la fiche `14_tissu.md` (14b) : un t-shirt ample et un short sur un corps
//! qui court à 2,70 m/s, et les mesures que la fiche donne.
//!
//! Le corps, sa foulée et les patrons viennent de `tools/tissu/reference_course.py`.

use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use se_render::SkinVertex;

use super::{Body, Breeze, Cut, Fabric, Loom, Piece, Pose, STEP, Shape, Wear, bone_of, sheet};
use crate::ClothError;

/// Vitesse du coureur (m/s).
pub const PACE: f32 = 2.699_054;
/// Images par seconde des poses.
const POSES: f32 = 120.0;
/// Images par seconde du calcul.
const FRAMES: f32 = 60.0;

struct Garment {
    rest: Vec<Vec3>,
    faces: Vec<[u32; 3]>,
    cuts: Vec<[Vec2; 3]>,
    /// 1 : dos du t-shirt ; 2 : ceinture du short ; 4 : ourlet ou col, cousu double.
    marks: Vec<u8>,
    /// Ourlets du dos et de devant, bas du dos, ventre.
    points: [usize; 4],
}

/// Corps, foulée et patrons de l'essai.
pub struct Runner {
    /// Une foulée : matrice de chaque os.
    frames: Vec<Vec<Mat4>>,
    body: Arc<Body>,
    garments: Vec<Garment>,
    /// Peau du milieu du dos, de 0,92 à 1,04 m du sol en moyenne sur la foulée.
    waist: Vec<usize>,
}

/// D'où vient l'air que sent le coureur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Air {
    /// Il court sur place face au vent.
    Headwind,
    /// Il avance dans l'air calme.
    Calm,
}

/// Ce que l'essai mesure, moyennes sur les foulées gardées (m, m/s, s).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Measures {
    /// Ourlet du dos : hauteur moyenne, montée et descente par foulée.
    pub back_hem: [f32; 2],
    /// Battements de l'ourlet du dos par foulée.
    pub beats: f32,
    /// Ourlet de devant : hauteur moyenne, montée et descente.
    pub front_hem: [f32; 2],
    /// Retard de l'ourlet du dos sur la peau de la taille (s), et va-et-vient par rapport à elle.
    pub lag: [f32; 2],
    /// Écart moyen au corps : t-shirt, son dos, short.
    pub gaps: [f32; 3],
    /// Écart du bas du dos.
    pub low_back: f32,
    /// Écart du ventre.
    pub belly: f32,
    /// Écart du point le plus enfoncé dans le corps.
    pub deepest: f32,
    /// Même chose entre deux membres (aisselles, entrejambe), où les peaux se touchent.
    pub pinched: f32,
    /// Vitesse moyenne du t-shirt, dans le repère du coureur.
    pub speed: f32,
    /// Plus grande vitesse d'un point, en moyenne.
    pub fastest: f32,
    /// Allongement que 99 % du t-shirt ne dépasse pas.
    pub stretch: f32,
    /// Écart quadratique d'une foulée à la suivante.
    pub repeat: f32,
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, tail) = self.0.split_first_chunk::<N>()?;
        self.0 = tail;
        Some(*head)
    }
    fn count(&mut self) -> Option<usize> {
        self.take().map(|b| u32::from_le_bytes(b) as usize)
    }
    fn short(&mut self) -> Option<u32> {
        self.take().map(|b| u32::from(u16::from_le_bytes(b)))
    }
    fn number(&mut self) -> Option<f32> {
        self.take().map(f32::from_le_bytes)
    }
    fn point(&mut self) -> Option<Vec3> {
        Some(Vec3::new(self.number()?, self.number()?, self.number()?))
    }
    fn face(&mut self) -> Option<[u32; 3]> {
        Some([self.short()?, self.short()?, self.short()?])
    }
}

fn many<T>(n: usize, mut one: impl FnMut() -> Option<T>) -> Option<Vec<T>> {
    (0..n).map(|_| one()).collect()
}

/// Drapeau de 1,5 × 1 m de la fiche (14a), moyennes après 10 s (m, m/s).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Flag {
    /// Hauteur du bout au-dessus du bas de la hampe.
    pub height: f32,
    /// Distance du bout à la hampe, le long du vent.
    pub reach: f32,
    /// Balancement de côté, par seconde.
    pub swing: f32,
    /// Allongement : milieu, 99 %, au plus.
    pub stretch: [f32; 3],
    /// Vitesse moyenne du tissu.
    pub speed: f32,
}

/// Haut de la hampe du drapeau d'essai, dont le milieu est à 5,1 m du sol.
pub const HOIST: Vec3 = Vec3::new(0.0, 5.6, 0.0);

/// Fait voler le drapeau `seconds` secondes dans l'air `wind(instant, point)`, qui souffle vers
/// +X, à la finesse `level` (0 à 2).
///
/// # Errors
/// Patron refusé.
pub fn flag(
    seconds: f32,
    level: usize,
    wind: impl Fn(f32, &[Vec3; 8]) -> [Vec3; 8],
) -> Result<Flag, ClothError> {
    let (points, faces) = sheet([1.5, 1.0], [9, 6]);
    let shape = Arc::new(Shape::new(
        "drapeau",
        Fabric::named("polyester").unwrap_or_default(),
        &points,
        &faces,
        |_| (Cut::Along(Vec3::X), 1.0),
        2,
        |p| if p.x < 1e-4 { 1.0 } else { 0.0 },
    )?);
    let start: Vec<Vec3> = (shape.rest.iter())
        .map(|p| HOIST + *p + Vec3::Z * 0.03 * p.x * (7.0 * p.x + 5.0 * p.y).sin())
        .collect();
    let mut piece = Piece::new(Arc::clone(&shape), level, start);
    let mut air = Breeze::even(Vec3::ZERO);
    let [a, b] = [Vec3::new(0.0, -1.2, -0.6), Vec3::new(1.5, 0.2, 0.6)].map(|c| HOIST + c);
    air.corners = [a, b];
    air.flutter = 1.5;
    piece.air = Some(air);
    let corners = std::array::from_fn(|k| {
        let pick = |bit: usize, lo: f32, hi: f32| if k >> bit & 1 == 0 { lo } else { hi };
        Vec3::new(pick(0, a.x, b.x), pick(1, a.y, b.y), pick(2, a.z, b.z))
    });
    let mut loom = Loom::new(None);
    loom.add(piece);
    // Bout : milieu du bord libre.
    let middle = Vec3::new(1.5, -0.5, 0.0);
    let tip = (0..loom.pieces[0].x.len())
        .min_by(|a, b| {
            let d = |i: usize| shape.rest[i].distance(middle);
            d(*a).total_cmp(&d(*b))
        })
        .unwrap_or(0);
    let (mut out, mut mean, mut frames, mut windows) = (Flag::default(), Vec3::ZERO, 0, 0);
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for n in 0..(seconds * FRAMES) as u32 {
        let time = n as f32 / FRAMES;
        if let Some(air) = &mut loom.pieces[0].air {
            air.wind = wind(time, &corners);
        }
        loom.frame((1.0 / FRAMES / STEP).round() as u32, Pose::default());
        if time < 10.0 {
            continue;
        }
        let piece = &loom.pieces[0];
        let at = piece.x[tip] - HOIST;
        mean += at;
        frames += 1;
        (lo, hi) = (lo.min(at.z), hi.max(at.z));
        if frames % FRAMES as u32 == 0 {
            windows += 1;
            out.swing += hi - lo;
            (lo, hi) = (f32::MAX, f32::MIN);
            let mut all = piece.stretch();
            all.sort_by(f32::total_cmp);
            out.stretch[0] += all[all.len() / 2] - 1.0;
            out.stretch[1] += all[all.len() * 99 / 100] - 1.0;
            out.stretch[2] = out.stretch[2].max(all[all.len() - 1] - 1.0);
            out.speed += piece.v.iter().map(|v| v.length()).sum::<f32>() / piece.v.len() as f32;
        }
    }
    let mean = mean / frames.max(1) as f32;
    let windows = windows.max(1) as f32;
    Ok(Flag {
        height: mean.y + 1.0,
        reach: mean.x,
        swing: out.swing / windows,
        stretch: [
            out.stretch[0] / windows,
            out.stretch[1] / windows,
            out.stretch[2],
        ],
        speed: out.speed / windows,
    })
}

impl Runner {
    /// Le coureur de la fiche, livré avec le moteur.
    ///
    /// # Errors
    /// Jamais, sauf fichier abîmé.
    pub fn reference() -> Result<Self, ClothError> {
        Self::read(include_bytes!("../../tests/data/course.bin"))
    }

    /// Lit le fichier `course.bin`.
    ///
    /// # Errors
    /// Fichier coupé ou vide.
    pub fn read(data: &[u8]) -> Result<Self, ClothError> {
        Self::parse(&mut Reader(data)).ok_or_else(|| ClothError::Mesh {
            garment: "coureur de référence".into(),
            message:
                "fichier course.bin incomplet ; le refaire avec tools/tissu/reference_course.py"
                    .into(),
        })
    }

    fn parse(r: &mut Reader) -> Option<Self> {
        let [points, faces, frames, bones] = [r.count()?, r.count()?, r.count()?, r.count()?];
        let rest = many(points, || r.point())?;
        let held = many(points, || r.take::<4>())?;
        let weights = many(points, || {
            let w = [r.short()?, r.short()?, r.short()?, r.short()?].map(|w| w as f32);
            let all: f32 = w.iter().sum();
            Some(w.map(|w| w / all.max(1.0)))
        })?;
        let faces = many(faces, || r.face())?;
        let frames = many(frames, || {
            many(bones, || {
                let v = many(12, || r.number())?;
                let column = |k: usize| Vec3::new(v[k], v[k + 4], v[k + 8]);
                Some(Mat4::from_cols(
                    column(0).extend(0.0),
                    column(1).extend(0.0),
                    column(2).extend(0.0),
                    column(3).extend(1.0),
                ))
            })
        })?;
        let mut garments = Vec::new();
        for _ in 0..2 {
            let (count, tri) = (r.count()?, r.count()?);
            let points = [r.count()?, r.count()?, r.count()?, r.count()?];
            garments.push(Garment {
                points,
                rest: many(count, || r.point())?,
                faces: many(tri, || r.face())?,
                cuts: many(tri, || {
                    let c = many(3, || Some(Vec2::new(r.number()?, r.number()?)))?;
                    Some([c[0], c[1], c[2]])
                })?,
                marks: many(tri, || r.take::<1>().map(|b| b[0]))?,
            });
        }
        let skin: Vec<SkinVertex> = held
            .iter()
            .zip(&weights)
            .map(|(joints, weights)| SkinVertex {
                joints: joints.map(u32::from),
                weights: *weights,
            })
            .collect();
        let body = Arc::new(Body::new(&rest, &faces, &skin));
        let mut runner = Self {
            waist: Vec::new(),
            frames,
            body,
            garments,
        };
        let count = runner.frames.len();
        let mut mean = vec![Vec3::ZERO; runner.body.count];
        for n in 0..count {
            for (m, p) in mean.iter_mut().zip(runner.body.posed(runner.bones(n)).0) {
                *m += p / count as f32;
            }
        }
        runner.waist = (0..mean.len())
            .filter(|i| (mean[*i].y - 0.98).abs() < 0.06 && mean[*i].x.abs() < 0.03)
            .collect();
        let middle =
            runner.waist.iter().map(|i| mean[*i].z).sum::<f32>() / runner.waist.len().max(1) as f32;
        runner.waist.retain(|i| mean[*i].z < middle);
        Some(runner)
    }

    /// Os à l'image `n` de la foulée (reprise en boucle).
    #[must_use]
    pub fn bones(&self, n: usize) -> &[Mat4] {
        &self.frames[n % self.frames.len()]
    }

    /// Corps habillé.
    #[must_use]
    pub fn body(&self) -> &Arc<Body> {
        &self.body
    }

    /// Short puis t-shirt, taillés `splits` fois plus fin que le patron.
    ///
    /// # Errors
    /// Patron refusé.
    pub fn outfit(&self, splits: usize) -> Result<Vec<Wear>, ClothError> {
        let bones = self.bones(0);
        let (skin, _) = self.body.posed(bones);
        let mut out = Vec::new();
        for (name, garment) in [("short", &self.garments[1]), ("t-shirt", &self.garments[0])] {
            let fabric = if name == "short" {
                // Toile du short de la fiche.
                Fabric {
                    stretch: [1500.0, 1500.0],
                    coupling: 300.0,
                    shear: 45.0,
                    ..Fabric::named("polyester").unwrap_or_default()
                }
            } else {
                Fabric::named("jersey").unwrap_or_default()
            };
            let belt: Vec<Vec3> = garment
                .faces
                .iter()
                .zip(&garment.marks)
                .filter(|(_, m)| **m & 2 != 0)
                .flat_map(|(f, _)| f.map(|i| garment.rest[i as usize]))
                .collect();
            let mut shape = Shape::new(
                name,
                fabric,
                &garment.rest,
                &garment.faces,
                |k| {
                    let double = garment.marks[k] & 4 != 0;
                    let cut = Cut::Pattern(garment.cuts[k]);
                    (cut, if double { 2.0 } else { 1.0 })
                },
                splits,
                |p| f32::from(belt.iter().any(|q| q.distance(p) < 1e-5)),
            )?;
            // Le patron est posé sur la première image : retour au repos du corps.
            let lent: Vec<SkinVertex> = (shape.rest.iter())
                .map(|p| self.body.lend_in(&skin, *p))
                .collect();
            for (p, lent) in shape.rest.iter_mut().zip(&lent) {
                *p = bone_of(lent, bones).inverse().transform_point3(*p);
            }
            let under = out.len().checked_sub(1);
            out.push(Wear::new(
                Arc::new(shape),
                Some(&self.body),
                Some(lent),
                under,
            ));
        }
        Ok(out)
    }

    /// Air que sent le coureur, et sa vitesse.
    #[must_use]
    pub fn breeze(air: Air) -> Breeze {
        let (wind, pace) = match air {
            Air::Headwind => (Vec3::NEG_Z * PACE, Vec3::ZERO),
            Air::Calm => (Vec3::ZERO, Vec3::Z * PACE),
        };
        let mut wind = Breeze::even(wind);
        wind.carried = pace;
        wind
    }

    /// Fait courir `strides` foulées et mesure à partir de la quatrième. `advance` avance le
    /// tissu d'une image de `u32` pas jusqu'à la pose donnée : [`Loom::follow`], ou un autre
    /// calcul qui rend son état au premier.
    ///
    /// # Errors
    /// Patron refusé.
    pub fn run(
        &self,
        air: Air,
        strides: usize,
        [splits, level]: [usize; 2],
        mut advance: impl FnMut(&mut Loom, &[Wear], u32, &[Mat4]),
    ) -> Result<Measures, ClothError> {
        let skip = (POSES / FRAMES) as usize;
        let around = self.frames.len() / skip;
        let breeze = Self::breeze(air);
        let ahead = |n: usize| breeze.carried * (n as f32 / FRAMES);
        let bones = |n: usize| -> Vec<Mat4> {
            let ahead = Mat4::from_translation(ahead(n));
            self.bones(n * skip).iter().map(|m| ahead * *m).collect()
        };
        let wears = self.outfit(splits)?;
        let mut loom = Loom::dressed(&self.body, &wears, level, &bones(0));
        for piece in &mut loom.pieces {
            piece.air = Some(breeze);
        }
        let mut back = vec![false; loom.pieces[1].x.len()];
        let shirt = &self.garments[0];
        for (f, m) in shirt.faces.iter().zip(&shirt.marks) {
            for i in f {
                back[*i as usize] |= m & 1 != 0;
            }
        }
        let added = loom.pieces[1].shape.middles[..level].iter().flatten();
        for (k, [a, b]) in added.enumerate() {
            back[shirt.rest.len() + k] = back[*a as usize] && back[*b as usize];
        }
        let mut book = Book::default();
        for n in 1..=strides.max(5) * around {
            let bones = bones(n);
            advance(
                &mut loom,
                &wears,
                (1.0 / FRAMES / STEP).round() as u32,
                &bones,
            );
            if n > 3 * around {
                let (skin, _) = self.body.posed(&bones);
                book.note(self, &loom, &skin, &back, ahead(n), breeze.carried);
            }
        }
        Ok(book.close(around))
    }
}

/// Relevés de chaque image.
#[derive(Default)]
struct Book {
    hems: [Vec<f32>; 2],
    waist: Vec<f32>,
    gaps: Vec<[f32; 3]>,
    spots: Vec<[f32; 2]>,
    deepest: f32,
    pinched: f32,
    speed: Vec<f32>,
    fastest: Vec<f32>,
    stretch: Vec<f32>,
    shirts: Vec<Vec<Vec3>>,
}

impl Book {
    fn note(
        &mut self,
        runner: &Runner,
        loom: &Loom,
        skin: &[Vec3],
        back: &[bool],
        ahead: Vec3,
        pace: Vec3,
    ) {
        let [short, shirt] = &loom.pieces[..] else {
            return;
        };
        let body = &runner.body;
        let away = |piece: &Piece, i: usize| piece.gap(body, skin, i);
        let all =
            |piece: &Piece| -> Vec<f32> { (0..piece.x.len()).map(|i| away(piece, i)).collect() };
        let (shirts, shorts) = (all(shirt), all(short));
        let mean = |v: &mut dyn Iterator<Item = f32>| {
            let (sum, n) = v.fold((0.0, 0), |(s, n), x| (s + x, n + 1));
            sum / n.max(1) as f32
        };
        self.gaps.push([
            mean(&mut shirts.iter().copied()),
            mean(
                &mut shirts
                    .iter()
                    .zip(back)
                    .filter(|(_, b)| **b)
                    .map(|(g, _)| *g),
            ),
            mean(&mut shorts.iter().copied()),
        ]);
        let points = runner.garments[0].points;
        self.spots.push([shirts[points[2]], shirts[points[3]]]);
        for (piece, gaps) in [(shirt, &shirts), (short, &shorts)] {
            for (i, gap) in gaps.iter().enumerate() {
                if *gap < 0.0 && piece.between(body, skin, i) {
                    self.pinched = self.pinched.min(*gap);
                } else {
                    self.deepest = self.deepest.min(*gap);
                }
            }
        }
        for (hem, i) in self.hems.iter_mut().zip(points) {
            hem.push(shirt.x[i].y);
        }
        self.waist
            .push(mean(&mut runner.waist.iter().map(|i| skin[*i].y)));
        let speeds: Vec<f32> = shirt.v.iter().map(|v| (*v - pace).length()).collect();
        self.speed
            .push(mean(&mut speeds.iter().map(|v| v * v)).sqrt());
        self.fastest.push(
            speeds
                .iter()
                .copied()
                .chain(short.v.iter().map(|v| (*v - pace).length()))
                .fold(0.0, f32::max),
        );
        let mut stretch = shirt.stretch();
        stretch.sort_by(f32::total_cmp);
        self.stretch.push(stretch[stretch.len() * 99 / 100] - 1.0);
        self.shirts
            .push(shirt.x.iter().map(|x| *x - ahead).collect());
    }

    fn close(self, around: usize) -> Measures {
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
        let swing = |v: &[f32]| {
            let spans: Vec<f32> = v
                .chunks_exact(around)
                .map(|c| {
                    let (lo, hi) = c
                        .iter()
                        .fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(*x), hi.max(*x)));
                    hi - lo
                })
                .collect();
            mean(&spans)
        };
        // Foulée moyenne, puis le décalage qui colle le mieux.
        let cycle = |v: &[f32]| -> Vec<f32> {
            let turns = v.len() / around;
            (0..around)
                .map(|k| (0..turns).map(|t| v[t * around + k]).sum::<f32>() / turns.max(1) as f32)
                .collect()
        };
        let (hem, waist) = (cycle(&self.hems[0]), cycle(&self.waist));
        let look = |v: &[f32], at: f32| {
            let at = at.rem_euclid(around as f32);
            let k = at as usize % around;
            v[k] + (v[(k + 1) % around] - v[k]) * at.fract()
        };
        let (mid_hem, mid_waist) = (mean(&hem), mean(&waist));
        let fit = |shift: f32| -> f32 {
            (0..around * 4)
                .map(|k| {
                    let at = k as f32 / 4.0;
                    (look(&hem, at) - mid_hem) * (look(&waist, at - shift) - mid_waist)
                })
                .sum()
        };
        let lag = (-60..=60)
            .map(|k| k as f32 / 10.0)
            .max_by(|a, b| fit(*a).total_cmp(&fit(*b)))
            .unwrap_or(0.0);
        let apart: Vec<f32> = self.hems[0]
            .iter()
            .zip(&self.waist)
            .map(|(h, w)| h - w)
            .collect();
        // Raie la plus haute de l'ourlet, en battements par foulée.
        let beats = (1..8)
            .max_by(|a, b| {
                let power = |n: i32| {
                    let (mut c, mut s) = (0.0, 0.0);
                    for (k, y) in hem.iter().enumerate() {
                        let turn = std::f32::consts::TAU * n as f32 * k as f32 / around as f32;
                        c += (y - mid_hem) * turn.cos();
                        s += (y - mid_hem) * turn.sin();
                    }
                    c * c + s * s
                };
                power(*a).total_cmp(&power(*b))
            })
            .unwrap_or(0) as f32;
        let repeat = {
            let (mut sum, mut n) = (0.0, 0);
            for k in around..self.shirts.len() {
                for (a, b) in self.shirts[k].iter().zip(&self.shirts[k - around]) {
                    sum += a.distance_squared(*b);
                    n += 1;
                }
            }
            (sum / n.max(1) as f32).sqrt()
        };
        let pick =
            |f: &dyn Fn(&[f32; 3]) -> f32| mean(&self.gaps.iter().map(f).collect::<Vec<_>>());
        Measures {
            back_hem: [mean(&self.hems[0]), swing(&self.hems[0])],
            beats,
            front_hem: [mean(&self.hems[1]), swing(&self.hems[1])],
            lag: [lag / FRAMES, swing(&apart)],
            gaps: [pick(&|g| g[0]), pick(&|g| g[1]), pick(&|g| g[2])],
            low_back: mean(&self.spots.iter().map(|s| s[0]).collect::<Vec<_>>()),
            belly: mean(&self.spots.iter().map(|s| s[1]).collect::<Vec<_>>()),
            deepest: self.deepest,
            pinched: self.pinched,
            speed: mean(&self.speed),
            fastest: mean(&self.fastest),
            stretch: mean(&self.stretch),
            repeat,
        }
    }
}
