//! L'école : une créature apprend à marcher puis à se relever, et passe un examen sur des terrains
//! qu'elle n'a jamais vus. Tourne en arrière-plan ; le jeu relit ses cerveaux dès qu'ils progressent.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use se_brain::math::BrainRng;
use se_brain::{Network, TrainProgress, export_brain, train_custom};
use serde::Serialize;
use web_time::Instant;

use crate::gait::{ACTION_COUNT, Brains, brain_spec};
use crate::plan::CreaturePlan;
use crate::train::{Ground, Outcome, Trial, Yard, rise_time, tumble};

/// Essais de chaque épreuve de l'examen.
pub const TRIES: u32 = 10;
/// Longueur du parcours (m).
pub const COURSE: f32 = 20.0;
/// Choc de côté de l'examen, en part de √(g·L) : une bourrade qui déséquilibre un humain.
pub const SHOCK: f32 = 0.3;
/// Terrains de l'examen, jamais vus à l'entraînement.
const EXAM: u64 = 10_000;
/// Terrains des contrôles en cours d'entraînement.
const CHECK: u64 = 50_000;

/// Résultat d'un examen.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Report {
    /// Essais de chaque épreuve.
    pub tries: u32,
    /// Parcours de 20 m de bosses finis sans tomber.
    pub crossed: u32,
    /// Distance moyenne parcourue (m).
    pub distance: f32,
    /// Vitesse moyenne sur le parcours (m/s).
    pub speed: f32,
    /// Chocs de côté encaissés sans tomber.
    pub steady: u32,
    /// Chocs de côté après lesquels elle est debout, relevée ou jamais tombée.
    pub recovered: u32,
    /// Promenades finies sans tomber : attendre debout, partir en tournant, s'arrêter.
    pub strolls: u32,
    /// Relevés réussis, lâchée sur le dos ou sur le flanc.
    pub rises: u32,
    /// Temps de cerveau par tick de 50 ms (µs).
    pub brain_us: f32,
}

impl Report {
    /// Ce qu'une créature doit savoir faire : 9 parcours et 9 promenades sur 10, et debout après
    /// chaque choc.
    #[must_use]
    pub fn passed(&self) -> bool {
        10 * self.crossed.min(self.strolls) >= 9 * self.tries && self.recovered == self.tries
    }

    fn mark(&self) -> u32 {
        3 * self.crossed + 3 * self.strolls + 2 * self.recovered + self.rises
    }
}

/// Fait `work` pour chaque numéro de `0..count`, sur tous les cœurs.
fn share<T: Send>(count: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let crew: Vec<_> = (0..cores.min(count))
            .map(|_| {
                scope.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= count {
                            return out;
                        }
                        out.push((i, work(i)));
                    }
                })
            })
            .collect();
        crew.into_iter()
            .flat_map(|t| t.join().unwrap_or_default())
            .collect()
    });
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, t)| t).collect()
}

/// Examine une créature : parcours, chocs, promenades, relevés.
///
/// # Errors
/// Terrain refusé par la physique.
pub fn exam(plan: &Arc<CreaturePlan>, brains: &Brains) -> Result<Report, String> {
    sit(plan, brains, EXAM)
}

fn sit(plan: &Arc<CreaturePlan>, brains: &Brains, seeds: u64) -> Result<Report, String> {
    let leg = plan.leg_length();
    let time = (leg / 9.81).sqrt();
    let calm = 12.0 * time;
    let tries = TRIES as usize;
    let all = share(4 * tries, |i| -> Result<Outcome, String> {
        let (test, k) = (i / tries, (i % tries) as u64);
        let ground = Ground::bumpy(seeds + i as u64, leg);
        let side = if k % 2 == 0 {
            0.0
        } else {
            std::f32::consts::PI
        };
        let nothing = |_: &crate::Rig, _: &mut se_ecs::world::World| {};
        match test {
            0 => {
                let mut yard = Yard::new(Arc::clone(plan), ground, 3.0 * COURSE)?;
                Ok(yard.run(brains, &Trial::course(plan, COURSE), nothing))
            }
            1 => {
                let mut yard = Yard::new(Arc::clone(plan), ground, 3.0 * COURSE)?;
                let trial = Trial {
                    seconds: 2.0 * calm + rise_time(plan),
                    pace: 0.5,
                    shove: SHOCK,
                    shove_at: calm + 0.3 * k as f32 * time,
                    shove_from: side,
                    distance: 0.0,
                    again: true,
                    ..Trial::course(plan, COURSE)
                };
                Ok(yard.run(brains, &trial, nothing))
            }
            2 => {
                let mut yard = Yard::new(Arc::clone(plan), ground, 3.0 * COURSE)?;
                let trial = Trial {
                    seconds: 40.0 * time,
                    pace: 0.7,
                    turn: if k % 2 == 0 { 0.25 } else { -0.25 },
                    rest: 0.3,
                    distance: 0.0,
                    ..Trial::course(plan, COURSE)
                };
                Ok(yard.run(brains, &trial, nothing))
            }
            _ => {
                let mut yard = Yard::new(Arc::clone(plan), ground, COURSE)?;
                Ok(yard.rise(brains, tumble(seeds + i as u64), rise_time(plan), nothing))
            }
        }
    });
    let all = all.into_iter().collect::<Result<Vec<_>, _>>()?;
    let [walks, shocks, strolls, rises] = [0, 1, 2, 3].map(|t| &all[t * tries..(t + 1) * tries]);
    let count =
        |list: &[Outcome], ok: fn(&Outcome) -> bool| list.iter().filter(|o| ok(o)).count() as u32;
    let mean = |f: fn(&Outcome) -> f32| walks.iter().map(f).sum::<f32>() / tries as f32;
    Ok(Report {
        tries: TRIES,
        crossed: count(walks, |o| !o.fell && o.distance >= COURSE),
        distance: mean(|o| o.distance),
        speed: mean(|o| o.distance / o.seconds.max(0.1)),
        steady: count(shocks, |o| !o.tumbled),
        recovered: count(shocks, |o| !o.fell),
        strolls: count(strolls, |o| !o.fell),
        rises: count(rises, |o| !o.fell),
        brain_us: mean(|o| o.brain_us),
    })
}

/// Tirage en cloche, d'écart type 1.
fn bell(rng: &mut BrainRng) -> f32 {
    rng.signed() + rng.signed() + rng.signed()
}

/// Cherche le style de relevé qui va à ce corps : sept réglages, les biais de la dernière couche.
/// Peu de réglages et des essais nombreux : une chute est trop chaotique pour apprendre tout un
/// réseau d'un coup.
fn style(
    plan: &Arc<CreaturePlan>,
    brains: &Brains,
    net: &Network,
    out_of_time: &(impl Fn() -> bool + Sync),
    mut better: impl FnMut(&Network, f32),
) -> Result<(), String> {
    const CROWD: usize = 24;
    const ELITE: usize = 6;
    const FALLS: usize = 10;
    let leg = plan.leg_length();
    let base = net.params();
    let tail = base.len() - ACTION_COUNT;
    let with = |bias: &[f32]| {
        let mut params = base.clone();
        params[tail..].copy_from_slice(bias);
        let mut next = net.clone();
        next.set_params(&params);
        next
    };
    let mut centre = base[tail..].to_vec();
    let mut spread = [1.0_f32; ACTION_COUNT];
    let mut rng = BrainRng::new(77);
    let mut stood = false;
    for round in 0..40u64 {
        // Le centre se présente aussi : il ne se perd jamais.
        let crowd: Vec<Vec<f32>> = (0..CROWD)
            .map(|k| {
                let wide = if k == 0 { 0.0 } else { 1.0 };
                (0..ACTION_COUNT)
                    .map(|j| centre[j] + wide * spread[j] * bell(&mut rng))
                    .collect()
            })
            .collect();
        let marks = share(CROWD * FALLS, |i| -> Result<f32, String> {
            if out_of_time() {
                return Ok(0.0);
            }
            let fall = round * FALLS as u64 + (i % FALLS) as u64;
            let brains = Brains {
                walk: Arc::clone(&brains.walk),
                rise: Some(Arc::new(with(&crowd[i / FALLS]))),
            };
            let mut yard = Yard::new(Arc::clone(plan), Ground::bumpy(fall, leg), COURSE)?;
            let out = yard.rise(&brains, tumble(fall), rise_time(plan), |_, _| {});
            Ok(out.score + f32::from(u8::from(!out.fell)))
        });
        if out_of_time() {
            break;
        }
        let marks = marks.into_iter().collect::<Result<Vec<_>, _>>()?;
        // Pas un relevé en mille chutes : ce corps ne saura pas, le temps servira ailleurs.
        stood |= marks.iter().any(|m| *m >= 1.0);
        if round == 3 && !stood {
            break;
        }
        let mut order: Vec<(f32, usize)> = marks
            .chunks(FALLS)
            .enumerate()
            .map(|(k, m)| (m.iter().sum::<f32>() / FALLS as f32, k))
            .collect();
        // Le premier est le centre d'avant, sur des chutes qu'il n'a jamais vues : sa note est
        // honnête, celle des meilleurs du lot est flattée par leur choix.
        let honest = order[0].0;
        better(&with(&centre), honest);
        if honest > 1.9 {
            break;
        }
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        for j in 0..ACTION_COUNT {
            let values = order[..ELITE].iter().map(|(_, k)| crowd[*k][j]);
            let mean = values.clone().sum::<f32>() / ELITE as f32;
            let var = values.map(|v| (v - mean).powi(2)).sum::<f32>() / ELITE as f32;
            centre[j] = 0.3 * centre[j] + 0.7 * mean;
            spread[j] = 0.3 * spread[j] + 0.7 * var.sqrt() + 0.02;
        }
    }
    Ok(())
}

/// Où en est une leçon.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Progress {
    /// Ce qu'elle fait : « marche », « relevé », « examen », « finie », « arrêtée », « échec ».
    pub step: &'static str,
    /// Temps écoulé (s).
    pub elapsed_s: f32,
    /// Temps accordé (s).
    pub allowed_s: f32,
    /// Notes successives à la marche : secondes, part des essais sans chute.
    pub walk: Vec<(f32, f32)>,
    /// Notes successives au relevé.
    pub rise: Vec<(f32, f32)>,
    /// Examen avant d'apprendre.
    pub before: Option<Report>,
    /// Dernier examen.
    pub report: Option<Report>,
    /// Ce qui a échoué.
    pub error: Option<String>,
}

struct Board {
    progress: Mutex<Progress>,
    stop: AtomicBool,
    /// Change quand les cerveaux écrits ne sont plus les mêmes.
    version: AtomicU64,
    desk: Desk,
    /// Ce que la leçon a laissé sur le disque ; `None` : elle n'a plus rien à y écrire.
    pages: Mutex<Option<Vec<Page>>>,
}

/// Une leçon en cours ou finie.
#[derive(Clone)]
pub struct Lesson {
    board: Arc<Board>,
    /// Les deux cerveaux écrits (marche, relevé), relatifs à la racine des assets.
    pub files: [String; 2],
}

/// Un fichier de cerveau : son chemin complet et son contenu.
pub type Page = (PathBuf, Vec<u8>);

/// Où écrire ce qu'elle apprend.
#[derive(Debug, Clone)]
pub struct Desk {
    /// Racine des assets.
    pub root: PathBuf,
    /// Cerveau de marche (`.sebrain`).
    pub walk: String,
    /// Cerveau de relevé (`.sebrain`).
    pub rise: String,
}

impl Desk {
    /// Les fichiers des deux cerveaux, sans rien écrire : à l'appelant de les créer avant la
    /// leçon, par une commande annulable s'il le peut.
    ///
    /// # Errors
    /// Cerveau d'une autre forme que celui d'une créature.
    pub fn pages(&self, brains: &Brains) -> Result<Vec<Page>, String> {
        let mut pages = Vec::with_capacity(4);
        let mut add = |file: &str, net: &Network| {
            let name = Path::new(file)
                .file_stem()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let mut spec = brain_spec(&name);
            let (text, weights) = export_brain(&mut spec, net, file).map_err(|e| e.to_string())?;
            let path = self.root.join(file);
            let beside = path.with_file_name(&spec.weights);
            pages.extend([(path, text.into_bytes()), (beside, weights)]);
            Ok::<(), String>(())
        };
        add(&self.walk, &brains.walk)?;
        if let Some(net) = &brains.rise {
            add(&self.rise, net)?;
        }
        Ok(pages)
    }

    /// Écrit les deux cerveaux.
    ///
    /// # Errors
    /// Disque plein ou dossier interdit.
    pub fn write(&self, brains: &Brains) -> Result<(), String> {
        write(&self.pages(brains)?)
    }
}

fn write(pages: &[Page]) -> Result<(), String> {
    for (path, bytes) in pages {
        let fail = |e: std::io::Error| format!("écriture de « {} » : {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        se_core::write_atomic(path, bytes).map_err(fail)?;
    }
    Ok(())
}

impl Lesson {
    /// Lance une leçon de `minutes` au plus, à partir de ce que `brains` sait déjà.
    ///
    /// Les fichiers de `desk` contiennent déjà `brains` ([`Desk::pages`]). S'ils disparaissent ou
    /// changent (création annulée, projet nettoyé), la leçon s'arrête sans rien réécrire.
    ///
    /// # Errors
    /// Corps ou cerveaux impossibles, ou plus de fil disponible.
    pub fn start(
        plan: Arc<CreaturePlan>,
        brains: Brains,
        minutes: f32,
        desk: Desk,
    ) -> Result<Self, String> {
        plan.validate().map_err(|e| e.to_string())?;
        let pages = desk.pages(&brains)?;
        let lesson = Self {
            files: [desk.walk.clone(), desk.rise.clone()],
            board: Arc::new(Board {
                progress: Mutex::new(Progress {
                    step: "examen",
                    allowed_s: minutes * 60.0,
                    ..Progress::default()
                }),
                stop: AtomicBool::new(false),
                version: AtomicU64::new(1),
                desk,
                pages: Mutex::new(Some(pages)),
            }),
        };
        let board = Arc::clone(&lesson.board);
        std::thread::Builder::new()
            .name("lecon-creature".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let done = board.teach(&plan, brains, minutes * 60.0, started);
                let mut p = board.progress();
                p.elapsed_s = started.elapsed().as_secs_f32();
                p.step = match done {
                    Err(e) => {
                        p.error = Some(e);
                        "échec"
                    }
                    Ok(()) if board.stop.load(Ordering::Relaxed) => "arrêtée",
                    Ok(()) => "finie",
                };
            })
            .map_err(|e| format!("leçon impossible à lancer : {e}"))?;
        Ok(lesson)
    }

    /// Où elle en est.
    #[must_use]
    pub fn progress(&self) -> Progress {
        self.board.progress().clone()
    }

    /// Finie, arrêtée ou échouée.
    #[must_use]
    pub fn over(&self) -> bool {
        matches!(self.board.progress().step, "finie" | "arrêtée" | "échec")
    }

    /// Demande l'arrêt : les meilleurs cerveaux trouvés restent écrits.
    pub fn stop(&self) {
        self.board.stop.store(true, Ordering::Relaxed);
    }

    /// L'arrête sans qu'elle écrive plus rien : une autre leçon prend ses fichiers.
    pub fn abandon(&self) {
        *self.board.pages() = None;
        self.stop();
    }

    /// Change à chaque écriture de cerveaux meilleurs.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.board.version.load(Ordering::Acquire)
    }
}

impl Board {
    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pages(&self) -> MutexGuard<'_, Option<Vec<Page>>> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `true` si les fichiers sont tels que la leçon les a laissés ; sinon elle s'arrête.
    fn in_place(&self) -> bool {
        self.untouched(self.pages().as_deref())
    }

    fn untouched(&self, pages: Option<&[Page]>) -> bool {
        let same = pages.is_some_and(|pages| {
            pages
                .iter()
                .all(|(path, bytes)| std::fs::read(path).is_ok_and(|now| now == *bytes))
        });
        if !same && !self.stop.swap(true, Ordering::Relaxed) {
            // Le jeu relit ce qui a remplacé ses cerveaux.
            self.version.fetch_add(1, Ordering::Release);
        }
        same
    }

    /// Écrit de meilleurs cerveaux, sauf si leurs fichiers ne sont plus ceux de la leçon.
    fn publish(&self, brains: &Brains) -> Result<bool, String> {
        let new = self.desk.pages(brains)?;
        let mut pages = self.pages();
        if !self.untouched(pages.as_deref()) {
            return Ok(false);
        }
        write(&new)?;
        *pages = Some(new);
        self.version.fetch_add(1, Ordering::Release);
        Ok(true)
    }

    fn teach(
        &self,
        plan: &Arc<CreaturePlan>,
        mut brains: Brains,
        allowed: f32,
        started: Instant,
    ) -> Result<(), String> {
        let spent = || started.elapsed().as_secs_f32();
        let stopped = || self.stop.load(Ordering::Relaxed);
        let mut report = sit(plan, &brains, CHECK)?;
        {
            let mut p = self.progress();
            (p.before, p.report) = (Some(report), Some(report));
        }
        // La marche d'abord : un relevé finit debout, et se juge en marchant.
        let mut round = 0;
        // Un corps qui n'arrive à rien après une leçon entière apprend plutôt à ne pas tomber.
        let mut hopeless = false;
        while spent() < 0.9 * allowed && !stopped() && self.in_place() {
            round += 1;
            let steady =
                report.crossed.min(report.strolls) == TRIES && 10 * report.steady >= 9 * TRIES;
            let up = hopeless || 10 * report.rises >= 9 * TRIES;
            // Sans bien savoir se relever, elle ne doit jamais tomber : elle s'exerce encore.
            let sure = !hopeless && 10 * report.rises >= 9 * TRIES;
            let steady = steady && (sure || report.steady == TRIES);
            if steady && up && report.passed() {
                break;
            }
            // Le plus en retard des deux, à tour de rôle s'ils sont à égalité.
            let walking = !steady && (up || round % 2 == 1);
            let part = if walking { 0.2 } else { 0.4 };
            let until = spent() + (part * allowed).min(0.95 * allowed - spent());
            self.progress().step = if walking { "marche" } else { "relevé" };
            let next = if walking {
                self.walk(plan, &brains, round, started, until)?
            } else {
                self.rise(plan, &brains, started, until)?
            };
            let marks = sit(plan, &next, CHECK)?;
            hopeless |= !walking && marks.rises == 0;
            if marks.mark() >= report.mark() && self.publish(&next)? {
                (brains, report) = (next, marks);
                self.progress().report = Some(marks);
            }
            self.progress().elapsed_s = spent();
        }
        // L'examen se passe sur des terrains neufs : les contrôles ont servi à choisir.
        self.progress().step = "examen";
        let last = exam(plan, &brains)?;
        self.progress().report = Some(last);
        Ok(())
    }

    fn walk(
        &self,
        plan: &Arc<CreaturePlan>,
        brains: &Brains,
        round: u32,
        started: Instant,
        until: f32,
    ) -> Result<Brains, String> {
        let mut spec = brain_spec("marche");
        let begun = started.elapsed().as_secs_f32();
        if let Some(t) = spec.training.as_mut() {
            t.generations = 100_000;
            t.population = 48;
            t.episodes = 2;
            t.maps = 16;
            t.seed = u64::from(round);
            t.sigma = 0.05;
            t.learning_rate = 0.01;
            t.max_minutes = (until - begun).max(1.0) / 60.0;
        }
        let leg = plan.leg_length();
        let make = |map: u64| {
            self.in_place();
            let mut ground = Ground::bumpy(1 + map + 100 * u64::from(round), leg);
            // Du plat aux bosses de l'examen, et un peu plus.
            ground.bumps *= (map % 4) as f32 / 2.7;
            Yard::new(Arc::clone(plan), ground, 40.0_f32.max(60.0 * leg))
        };
        let progress = Mutex::new(TrainProgress::default());
        let net = train_custom(&spec, &brains.walk, &make, &progress, &self.stop)?;
        let curve = progress
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .curve;
        self.progress()
            .walk
            .extend(curve.iter().map(|c| (begun + c.elapsed_s, c.success_rate)));
        Ok(Brains {
            walk: Arc::new(net.quantize()),
            rise: brains.rise.clone(),
        })
    }

    fn rise(
        &self,
        plan: &Arc<CreaturePlan>,
        brains: &Brains,
        started: Instant,
        until: f32,
    ) -> Result<Brains, String> {
        let Some(old) = brains.rise.clone() else {
            return Ok(brains.clone());
        };
        let mut best = (f32::MIN, old.as_ref().clone());
        let over = || {
            started.elapsed().as_secs_f32() > until
                || !self.in_place()
                || self.stop.load(Ordering::Relaxed)
        };
        style(plan, brains, &old, &over, |net, mark| {
            let mut p = self.progress();
            p.elapsed_s = started.elapsed().as_secs_f32();
            let at = p.elapsed_s;
            p.rise.push((at, 0.5 * mark));
            if mark >= best.0 {
                best = (mark, net.clone());
            }
        })?;
        Ok(Brains {
            walk: Arc::clone(&brains.walk),
            rise: Some(Arc::new(best.1.quantize())),
        })
    }
}
