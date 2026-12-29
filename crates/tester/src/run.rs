//! Un test complet : repérage, exploration à plusieurs, bilan, preuves, rapport.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::bearings::{self, buttons};
use crate::defect::{Kind, Suspect};
use crate::error::TesterError;
use crate::explore::{Explorer, Shared, fresh, idle};
use crate::fix;
use crate::game::{Game, Workshop};
use crate::notes::{Notes, Zone};
use crate::player::Player;
use crate::press::{Dice, Moves, Press};
use crate::proof::{Proof, prove, shows};
use crate::report::{Area, Defect, MAP_FILE, Report, State, gestures, moves};
use crate::review::{self, TRIES};
use crate::scenery::Scenery;
use crate::watch::Lens;

/// Réglages d'un test.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Temps de recherche au plus.
    pub budget: Duration,
    /// Joueurs qui participent (tous si la liste est vide).
    pub players: Vec<Player>,
    /// Parties côte à côte ; 0 : selon l'ordinateur.
    pub games: usize,
    /// Suite de hasards.
    pub seed: u64,
    /// S'arrête avant la fin du temps quand plus rien de nouveau n'apparaît.
    pub stop_when_quiet: bool,
}

impl Default for Options {
    /// Dix minutes au plus, tous les joueurs, l'ordinateur reste utilisable.
    fn default() -> Self {
        Self {
            budget: Duration::from_mins(10),
            players: Vec::new(),
            games: 0,
            seed: 1,
            stop_when_quiet: true,
        }
    }
}

impl Options {
    /// Parties côte à côte pour cet ordinateur : un cœur reste libre.
    #[must_use]
    pub fn side_by_side(&self) -> usize {
        let cores = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
        match self.games {
            0 => cores.saturating_sub(1).clamp(1, 8),
            n => n.clamp(1, 32),
        }
    }
}

/// Où en est un test.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Status {
    /// Étape en cours.
    pub stage: String,
    /// Avancement, de 0 à 1.
    pub fraction: f32,
    /// Durée de jeu simulée (s).
    pub played: f64,
    /// Parties jouées.
    pub games: u64,
    /// Zones visitées.
    pub zones: usize,
    /// Défauts soupçonnés, pas encore prouvés.
    pub suspects: usize,
    /// Défauts en cours de vérification : « Bouton sans effet : prend l'image ».
    pub doing: Vec<String>,
}

/// Ce que l'appelant donne au test : où écrire, à qui dire où l'on en est, quand s'arrêter.
pub struct Outside<'a> {
    /// Dossier du rapport.
    pub folder: &'a Path,
    /// Nom du jeu.
    pub game: &'a str,
    /// Reçoit l'avancement.
    pub progress: &'a (dyn Fn(Status) + Sync),
    /// Passe à vrai pour arrêter la recherche ; ce qui est déjà trouvé est gardé.
    pub stop: &'a AtomicBool,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Jeu repéré, prêt à être exploré.
pub struct Scouted {
    /// Boutons du jeu.
    pub buttons: Arc<[Press]>,
    /// Ce qui sert à surveiller les parties.
    pub lens: Arc<Lens>,
    /// Carnet de départ.
    pub notes: Notes,
}

/// Prend le jeu en main : boutons, objet dirigé, décor.
///
/// # Errors
/// Le jeu ne démarre pas.
pub fn scout(game: &mut Game<'_>, workshop: &dyn Workshop) -> Result<Scouted, TesterError> {
    let assets = workshop.assets();
    let scenery = Scenery::read(game.start().entities());
    let list: Arc<[Press]> = buttons(&assets, scenery.low, scenery.high)?.into();
    game.set_buttons(list.clone())?;
    let found = bearings::find(game)?;
    let zone_size = (found.speed * 0.25).clamp(1.0, 8.0);
    let mut notes = Notes::new(zone_size);
    notes.ignored = found.clocks.clone();
    let lens = Arc::new(Lens::new(&assets, found, scenery, workshop.builtin()));
    game.restart()?;
    fresh(game, &lens, &mut notes);
    Ok(Scouted {
        buttons: list,
        lens,
        notes,
    })
}

/// Ce qui a bougé depuis la dernière fois : zones, objets, soupçons.
fn novelty(notes: &Notes) -> (usize, usize, usize, i64) {
    (
        notes.seen(),
        notes.things.values().filter(|t| t.changed).count(),
        notes.suspects.len(),
        notes.tallies.values().map(|b| b.done).sum(),
    )
}

/// Explore jusqu'à `enough`, à la fin du temps ou à l'arrêt demandé.
fn explore(
    workshop: &dyn Workshop,
    scouted: &Scouted,
    shared: &Shared,
    options: &Options,
    outside: &Outside<'_>,
    enough: &(dyn Fn(&Notes) -> bool + Sync),
) -> Result<(), TesterError> {
    let started = Instant::now();
    let players = if options.players.is_empty() {
        Player::ALL.to_vec()
    } else {
        options.players.clone()
    };
    let calm = Mutex::new((novelty(&lock(shared)), Instant::now()));
    let error = Mutex::new(None);
    let turn = AtomicUsize::new(0);
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for worker in 0..options.side_by_side() {
            let (players, calm, error, turn, done) = (&players, &calm, &error, &turn, &done);
            scope.spawn(move || {
                let mut dice = Dice::new(options.seed.wrapping_mul(7919) + worker as u64);
                let ready = || Game::new(workshop, scouted.buttons.clone());
                let mut explorer = match ready() {
                    Ok(game) => Explorer::new(game, scouted.lens.clone(), shared, dice.roll()),
                    Err(e) => {
                        *lock(error) = Some(e);
                        done.store(true, Ordering::Relaxed);
                        return;
                    }
                };
                while !done.load(Ordering::Relaxed) && !outside.stop.load(Ordering::Relaxed) {
                    let elapsed = started.elapsed();
                    if elapsed >= options.budget {
                        break;
                    }
                    let index = turn.fetch_add(1, Ordering::Relaxed);
                    let player = players[index % players.len()];
                    let aim = target(shared, scouted, &mut dice, elapsed, options);
                    let played = catch_unwind(AssertUnwindSafe(|| explorer.play(player, aim)));
                    match played {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            *lock(error) = Some(e);
                            done.store(true, Ordering::Relaxed);
                        }
                        Err(cause) => {
                            lock(shared).suspect(panicked(&explorer, player, cause.as_ref()));
                            // Le moteur n'est plus sûr après une panique : on en monte un neuf.
                            match ready() {
                                Ok(game) => {
                                    explorer = Explorer::new(
                                        game,
                                        scouted.lens.clone(),
                                        shared,
                                        dice.roll(),
                                    );
                                }
                                Err(e) => {
                                    *lock(error) = Some(e);
                                    done.store(true, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                    let notes = lock(shared);
                    let now = novelty(&notes);
                    let mut calm = lock(calm);
                    if calm.0 != now {
                        *calm = (now, Instant::now());
                    }
                    let quiet = calm.1.elapsed();
                    let patience = Duration::from_secs(15).max(elapsed.mul_f32(0.35));
                    let settled = options.stop_when_quiet
                        && quiet > patience
                        && open_doubts(scouted, &notes).is_empty();
                    if settled || enough(&notes) {
                        done.store(true, Ordering::Relaxed);
                    }
                    let fraction = elapsed.as_secs_f32() / options.budget.as_secs_f32().max(0.1);
                    (outside.progress)(status(
                        "Les joueurs explorent le jeu",
                        fraction,
                        scouted,
                        &notes,
                    ));
                }
            });
        }
    });
    error
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .map_or(Ok(()), Err)
}

fn status(stage: &str, fraction: f32, scouted: &Scouted, notes: &Notes) -> Status {
    Status {
        stage: stage.to_owned(),
        fraction: fraction.clamp(0.0, 1.0),
        played: notes.ticks as f64 * f64::from(scouted.lens.bearings.step),
        games: notes.games,
        zones: notes.seen(),
        suspects: notes.suspects.len(),
        doing: Vec::new(),
    }
}

/// Objets jamais utilisés, essayés trop peu de fois pour conclure.
fn open_doubts(scouted: &Scouted, notes: &Notes) -> Vec<u64> {
    review::doubts(&scouted.lens, notes)
        .into_iter()
        .filter(|id| notes.tries(*id) < TRIES)
        .collect()
}

/// Objet à viser pour cette partie : ceux qui résistent, une fois le jeu un peu connu.
fn target(
    shared: &Shared,
    scouted: &Scouted,
    dice: &mut Dice,
    elapsed: Duration,
    options: &Options,
) -> Option<u64> {
    if elapsed < options.budget.mul_f32(0.05) || !dice.chance(0.6) {
        return None;
    }
    let doubts = open_doubts(scouted, &lock(shared));
    dice.pick(&doubts).copied()
}

fn panicked(
    explorer: &Explorer<'_>,
    player: Player,
    cause: &(dyn std::any::Any + Send),
) -> Suspect {
    let message = cause
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| cause.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_else(|| "raison inconnue".to_owned());
    Suspect {
        kind: Kind::Crash,
        key: format!("panique {message}"),
        place: None,
        about: None,
        what: format!("Le jeu s'arrête d'un coup : {message}"),
        cause: "Le moteur a rencontré une situation qu'il ne prévoit pas.".to_owned(),
        moves: explorer.game.moves.clone(),
        player,
    }
}

/// Bilan : défauts qui ne se voient qu'en comparant les parties.
fn examine(
    game: &mut Game<'_>,
    scouted: &Scouted,
    shared: &Shared,
    late: &dyn Fn() -> bool,
) -> Result<(), TesterError> {
    let lens = &scouted.lens;
    let notes = lock(shared).clone();
    let mut found = review::impossible(lens, &notes);
    found.extend(review::too_hard(&notes));
    let mut places = notes.samples(5);
    places.push(Moves::default());
    for button in &lens.bearings.others {
        if late() {
            break;
        }
        found.extend(review::dead_button(game, lens, *button, &places)?);
    }
    for moves in &places {
        if late() {
            break;
        }
        if let Some(bad) = review::bad_restart(game, lens, moves)? {
            found.push(bad);
            break;
        }
    }
    // Le plus long pour finir.
    game.restart()?;
    if let Some(home) = lens
        .bearings
        .hero
        .and_then(|h| bearings::position(game, h))
        .map(|p| Zone::of(p, notes.zone_size, 0))
    {
        for (trap, part) in review::traps(lens, &notes, home) {
            if !late() && review::no_way_out(game, lens, &trap.moves, &part, notes.zone_size)? {
                found.push(trap);
            }
        }
    }
    let mut notes = lock(shared);
    for suspect in found {
        notes.suspect(suspect);
    }
    Ok(())
}

/// Teste un jeu et écrit le rapport, les parties, les images et la carte dans le dossier donné.
///
/// # Errors
/// Le jeu ne démarre pas, ou le dossier ne s'écrit pas.
pub fn test(
    workshop: &dyn Workshop,
    options: &Options,
    outside: &Outside<'_>,
) -> Result<Report, TesterError> {
    let started = Instant::now();
    let tell = |stage: &str, fraction: f32| {
        (outside.progress)(Status {
            stage: stage.to_owned(),
            fraction,
            ..Status::default()
        });
    };
    tell("Le testeur prend le jeu en main", 0.0);
    let mut game = Game::new(workshop, Arc::from([]))?;
    let scouted = scout(&mut game, workshop)?;
    let shared = Mutex::new(scouted.notes.clone());
    let mut limits = Vec::new();
    if scouted.lens.bearings.hero.is_none() {
        limits.push("Aucun bouton ne fait bouger un objet : le testeur a seulement regardé le jeu et ses menus.".to_owned());
    }
    let mut idler = Explorer::new(game, scouted.lens.clone(), &shared, options.seed);
    let (deaths, first) = idle(&mut idler, 20.0)?;
    let step = scouted.lens.bearings.step;
    if deaths > 0 && first.ticks() as f32 * step < 3.0 {
        lock(&shared).suspect(Suspect {
            kind: Kind::TooHard,
            key: "départ".to_owned(),
            place: scouted
                .lens
                .bearings
                .hero
                .and_then(|h| scouted.lens.scenery.thing(h))
                .map(|t| t.place),
            about: None,
            what: "Le joueur perd avant d'avoir pu jouer : moins de trois secondes après le départ, sans rien toucher.".to_owned(),
            cause: "Un danger touche le point de départ.".to_owned(),
            moves: first,
            player: Player::Clumsy,
        });
    }
    let mut game = idler.game;
    let search = Options {
        // Le bilan et les preuves tiennent dans le reste du temps.
        budget: options.budget.mul_f32(0.8),
        ..options.clone()
    };
    explore(workshop, &scouted, &shared, &search, outside, &|_| false)?;
    tell("Le testeur compare les parties", 0.82);
    let late = || {
        outside.stop.load(Ordering::Relaxed)
            || started.elapsed() > options.budget.mul_f32(0.9) + Duration::from_secs(5)
    };
    examine(&mut game, &scouted, &shared, &late)?;
    drop(game);
    let notes = shared.into_inner().unwrap_or_else(PoisonError::into_inner);
    let mut suspects: Vec<Suspect> = notes.suspects.values().cloned().collect();
    // Les plus graves d'abord, puis les plus vite rejoués, au cas où le temps manque.
    suspects.sort_by_key(|s| (s.kind.severity(), s.moves.ticks()));
    tell(CHECKING, 0.88);
    // Sur un ordinateur chargé, l'étape d'avant déborde : la vérification garde toujours sa part,
    // sinon le rapport serait vide malgré les défauts vus.
    let share = options.budget.mul_f32(0.2) + Duration::from_secs(20);
    let end = (started + options.budget.mul_f32(0.9) + share).max(Instant::now() + share);
    let (proofs, checked) = confirm(workshop, &scouted, options, &suspects, end, outside)?;
    let dropped = checked - proofs.len();
    if checked < suspects.len() {
        limits.push(format!(
            "{} soupçons n'ont pas pu être vérifiés, faute de temps : relancer le test plus longtemps.",
            suspects.len() - checked
        ));
    }
    let mut report = write(&scouted, &notes, proofs, outside)?;
    report.dropped = dropped;
    report.scene = workshop.scene();
    report.limits = limits;
    report.players = if options.players.is_empty() {
        Player::ALL.to_vec()
    } else {
        options.players.clone()
    };
    report.side_by_side = options.side_by_side();
    report.seconds = started.elapsed().as_secs_f64();
    report.save(outside.folder)?;
    Ok(report)
}

type Proven = (Suspect, Proof);

const CHECKING: &str = "Le testeur vérifie chaque défaut en rejouant la partie";

/// Prouve les soupçons jusqu'à `end`, plusieurs à la fois ; les temps de calcul se mesurent
/// seuls. Rend aussi le nombre de soupçons examinés.
fn confirm(
    workshop: &dyn Workshop,
    scouted: &Scouted,
    options: &Options,
    suspects: &[Suspect],
    end: Instant,
    outside: &Outside<'_>,
) -> Result<(Vec<Proven>, usize), TesterError> {
    let alone = |s: &Suspect| s.kind == Kind::Slow && s.key == "calcul";
    let out = Mutex::new(Vec::new());
    let error = Mutex::new(None);
    let next = AtomicUsize::new(0);
    let checked = AtomicUsize::new(0);
    // Un essai figé se reconnaît à la dernière étape dite.
    let doing = Mutex::new(BTreeMap::new());
    let tell = |suspect: &Suspect, step: Option<&str>| {
        let mut doing = lock(&doing);
        let key = (suspect.kind, suspect.key.clone());
        match step {
            Some(step) => doing.insert(key, format!("{} : {step}", suspect.kind.label())),
            None => doing.remove(&key),
        };
        (outside.progress)(Status {
            stage: CHECKING.to_owned(),
            fraction: 0.88,
            doing: doing.values().cloned().collect(),
            ..Status::default()
        });
    };
    let work = |queue: &[&Suspect]| {
        let run = || -> Result<(), TesterError> {
            let mut game = Game::new(workshop, scouted.buttons.clone())?;
            let mut painter = workshop.painter();
            while Instant::now() < end
                && let Some(suspect) = queue.get(next.fetch_add(1, Ordering::Relaxed))
            {
                checked.fetch_add(1, Ordering::Relaxed);
                let proof = catch_unwind(AssertUnwindSafe(|| {
                    let step = |name| tell(suspect, Some(name));
                    prove(&mut game, &scouted.lens, suspect, &mut painter, &step)
                }));
                tell(suspect, None);
                match proof {
                    Ok(proof) => {
                        if let Some(proof) = proof? {
                            lock(&out).push(((*suspect).clone(), proof));
                        }
                    }
                    // Une panique hors d'un système emporte la partie : on repart d'un jeu neuf.
                    Err(_) => game = Game::new(workshop, scouted.buttons.clone())?,
                }
            }
            Ok(())
        };
        if let Err(e) = run() {
            *lock(&error) = Some(e);
        }
    };
    let many: Vec<&Suspect> = suspects.iter().filter(|s| !alone(s)).collect();
    std::thread::scope(|scope| {
        for _ in 0..options.side_by_side().min(many.len()) {
            scope.spawn(|| work(&many));
        }
    });
    next.store(0, Ordering::Relaxed);
    let single: Vec<&Suspect> = suspects.iter().filter(|s| alone(s)).collect();
    if !single.is_empty() {
        work(&single);
    }
    if let Some(e) = lock(&error).take() {
        return Err(e);
    }
    let out = out.into_inner().unwrap_or_else(PoisonError::into_inner);
    Ok((out, checked.into_inner()))
}

/// Exemples montrés d'un même reproche.
const EXAMPLES: usize = 3;

/// Le même reproche à cinquante endroits tient en trois exemples, les plus rapides à revoir ; le
/// dernier dit combien il en reste.
fn few(proofs: Vec<Proven>) -> Vec<Proven> {
    let said: Vec<(Kind, &str, u32)> = proofs
        .iter()
        .map(|(s, _)| (s.kind, s.what.as_str(), s.moves.ticks()))
        .collect();
    let left = repeats(&said);
    proofs
        .into_iter()
        .zip(left)
        .filter_map(|((mut suspect, proof), left)| {
            let more = left?;
            if more > 0 {
                let places = if more == 1 {
                    "autre endroit"
                } else {
                    "autres endroits"
                };
                suspect.what = format!("{} Pareil à {more} {places}.", suspect.what);
            }
            Some((suspect, proof))
        })
        .collect()
}

/// Pour chaque reproche (sorte, texte, durée) : `None` s'il répète un autre, sinon le nombre de
/// répétitions dont il parle.
fn repeats(said: &[(Kind, &str, u32)]) -> Vec<Option<usize>> {
    let mut groups: BTreeMap<(Kind, &str), Vec<(u32, usize)>> = BTreeMap::new();
    for (i, (kind, what, ticks)) in said.iter().enumerate() {
        groups.entry((*kind, what)).or_default().push((*ticks, i));
    }
    let mut left = vec![Some(0); said.len()];
    for group in groups.values_mut().filter(|g| g.len() > EXAMPLES) {
        group.sort_unstable();
        for (_, i) in &group[EXAMPLES..] {
            left[*i] = None;
        }
        left[group[EXAMPLES - 1].1] = Some(group.len() - EXAMPLES);
    }
    left
}

/// Écrit les preuves et prépare le rapport.
fn write(
    scouted: &Scouted,
    notes: &Notes,
    mut proofs: Vec<Proven>,
    outside: &Outside<'_>,
) -> Result<Report, TesterError> {
    let lens = &scouted.lens;
    let folder = outside.folder;
    let file_error = |path: &Path, e: &dyn std::fmt::Display| TesterError::File {
        path: path.display().to_string(),
        reason: e.to_string(),
    };
    clear(folder);
    std::fs::create_dir_all(folder).map_err(|e| file_error(folder, &e))?;
    proofs.sort_by(|(a, _), (b, _)| {
        (a.kind.severity(), a.kind, &a.key).cmp(&(b.kind.severity(), b.kind, &b.key))
    });
    let mut defects = Vec::new();
    for (i, (suspect, proof)) in few(proofs).into_iter().enumerate() {
        let number = i + 1;
        let session = format!("defaut-{number:02}.{}", se_core::SESSION_EXTENSION);
        let path = folder.join(&session);
        std::fs::write(&path, proof.session.to_json()?).map_err(|e| file_error(&path, &e))?;
        let picture = proof
            .picture
            .map(|png| {
                let name = format!("defaut-{number:02}.png");
                let path = folder.join(&name);
                std::fs::write(&path, png)
                    .map(|()| name)
                    .map_err(|e| file_error(&path, &e))
            })
            .transpose()?;
        let name = suspect
            .about
            .and_then(|id| proof.session.entities.iter().find(|e| e.id == id))
            .and_then(|e| e.components.get("Name"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        defects.push(Defect {
            number,
            kind: suspect.kind,
            severity: suspect.kind.severity(),
            title: suspect.kind.label().to_owned(),
            place: suspect.place.map(|p| p.to_array()),
            entity: suspect.about,
            player: suspect.player,
            at: suspect.moves.ticks() as f32 * lens.bearings.step,
            replays: proof.replays,
            picture,
            gestures: gestures(&suspect.moves, &scouted.buttons),
            fix: fix::propose(&suspect, lens, notes, &proof.session.entities),
            request: fix::request(&suspect, name.as_deref(), &session),
            entity_name: name,
            session,
            state: State::Open,
            what: suspect.what,
            cause: suspect.cause,
            key: suspect.key,
        });
    }
    let report = Report {
        version: 1,
        game: outside.game.to_owned(),
        defects,
        played: notes.ticks as f64 * f64::from(lens.bearings.step),
        games: notes.games,
        deaths: notes.deaths,
        zone_size: notes.zone_size,
        zones: notes
            .zones
            .iter()
            .filter(|(z, t)| t.ticks > 0 && z.scene == 0)
            .map(|(z, t)| Area {
                cell: z.cell,
                traffic: *t,
            })
            .collect(),
        ..Report::default()
    };
    let map = crate::map::draw(&report, &lens.scenery).map_err(TesterError::Refused)?;
    let path = folder.join(MAP_FILE);
    std::fs::write(&path, map).map_err(|e| file_error(&path, &e))?;
    Ok(report)
}

/// Retire les fichiers du test précédent, et eux seulement.
fn clear(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|e| e.path()) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        if name.is_some_and(|n| n.starts_with("defaut-") || n == MAP_FILE) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Rejoue la partie d'un défaut dans le jeu tel qu'il est maintenant. Rend `Fixed` ou `Still`.
///
/// # Errors
/// Le jeu ne démarre pas.
pub fn check(
    workshop: &dyn Workshop,
    defect: &Defect,
    options: &Options,
    outside: &Outside<'_>,
) -> Result<State, TesterError> {
    let mut game = Game::new(workshop, Arc::from([]))?;
    let scouted = scout(&mut game, workshop)?;
    let lens = &scouted.lens;
    let path = moves(&defect.gestures, &scouted.buttons);
    let suspect = Suspect {
        kind: defect.kind,
        key: defect.key.clone(),
        place: defect.place.map(glam::Vec3::from_array),
        about: defect.entity,
        what: defect.what.clone(),
        cause: defect.cause.clone(),
        moves: path.clone(),
        player: defect.player,
    };
    let state = |still: bool| if still { State::Still } else { State::Fixed };
    match defect.kind {
        Kind::Impossible | Kind::TooHard if defect.key != "départ" => {
            // Un objectif devient possible quand un joueur le remplit : la même partie, puis
            // d'autres essais.
            if defect.kind == Kind::Impossible && !shows(&mut game, lens, &suspect, &path, false)? {
                return Ok(State::Fixed);
            }
            let mut notes = scouted.notes.clone();
            if let Some(id) = defect.entity {
                notes.things.entry(id).or_default().closest = path.clone();
                notes.things.entry(id).or_default().nearest = Some(f32::MAX);
            }
            let shared = Mutex::new(notes);
            let solved = |notes: &Notes| solved(defect, notes);
            explore(workshop, &scouted, &shared, options, outside, &solved)?;
            Ok(state(!self::solved(defect, &lock(&shared))))
        }
        Kind::Trap => {
            game.restart()?;
            game.repeat(&path, |_, _| {});
            let size = scouted.notes.zone_size;
            let Some(at) = lens
                .bearings
                .hero
                .and_then(|h| bearings::position(&game, h))
            else {
                return Ok(State::Fixed);
            };
            let part = BTreeSet::from([Zone::of(at, size, 0)]);
            review::no_way_out(&mut game, lens, &path, &part, size).map(state)
        }
        Kind::DeadButton => {
            let button = scouted
                .buttons
                .iter()
                .position(|b| matches!(b, Press::Action(n) if *n == defect.key));
            let Some(button) = button else {
                return Ok(State::Fixed);
            };
            let places = [Moves::default(), path];
            Ok(state(
                review::dead_button(&mut game, lens, 1 << button, &places)?.is_some(),
            ))
        }
        Kind::BadRestart => {
            // Les vingt derniers ticks sont l'appui sur « recommencer » lui-même.
            let before = path.first(path.ticks().saturating_sub(20));
            Ok(state(
                review::bad_restart(&mut game, lens, &before)?.is_some(),
            ))
        }
        _ => shows(&mut game, lens, &suspect, &path, false).map(state),
    }
}

fn solved(defect: &Defect, notes: &Notes) -> bool {
    if defect.kind == Kind::TooHard {
        return notes
            .stages
            .iter()
            .any(|((_, f, n), s)| format!("{f} {n}") == defect.key && s.passed > 0);
    }
    if defect.key.starts_with("objet ") {
        return defect
            .entity
            .and_then(|id| notes.things.get(&id))
            .is_some_and(|t| t.changed);
    }
    if defect.key == "victoire" {
        return notes.wins.values().any(|w| *w);
    }
    notes.tallies.values().any(|b| b.done >= b.wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_times_the_same_reproach_becomes_three_examples() {
        let mut said = vec![(Kind::Stuck, "coincé", 900); 50];
        said[7].2 = 10;
        said[20].2 = 30;
        said[30].2 = 20;
        said.push((Kind::OffMap, "sorti", 5));
        let left = repeats(&said);
        let shown: Vec<(usize, usize)> = left
            .iter()
            .enumerate()
            .filter_map(|(i, l)| Some((i, (*l)?)))
            .collect();
        assert_eq!(shown, [(7, 0), (20, 47), (30, 0), (50, 0)]);
        assert_eq!(repeats(&said[..3]), [Some(0); 3]);
    }
}
