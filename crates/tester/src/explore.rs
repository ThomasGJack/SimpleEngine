//! Une partie d'un joueur : revenir à un endroit connu en refaisant les gestes, continuer de là,
//! et rapporter ce qui a été vu.

use std::sync::{Arc, Mutex, PoisonError};

use glam::Vec3;

use crate::bearings::leave_menu;
use crate::defect::{Kind, Suspect};
use crate::error::TesterError;
use crate::game::Game;
use crate::notes::{Notes, Zone, state_of};
use crate::player::{Pilot, Player};
use crate::press::{Dice, Held, Moves};
use crate::progress::{Progress, Restless};
use crate::watch::{Fate, Lens, Watch};

/// Partie libre après le retour (s).
const FREE_PLAY: (f32, f32) = (12.0, 40.0);
/// Sans avancer pendant ce temps (s), le joueur se débat.
const STALLED: f32 = 5.0;
/// Morts après lesquelles une partie s'arrête.
const LIVES: u32 = 4;

/// Notes communes à tous les joueurs.
pub type Shared = Mutex<Notes>;

fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, Notes> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Un joueur et sa partie.
pub struct Explorer<'a> {
    /// Partie.
    pub game: Game<'a>,
    lens: Arc<Lens>,
    shared: &'a Shared,
    dice: Dice,
    restless: Restless,
}

/// Suivi d'une partie, tick par tick.
struct Trip {
    watch: Watch,
    zone: Option<Zone>,
    signature: Option<u64>,
    rank: u32,
    stage: Option<(u64, String, i64)>,
    still: u32,
    anchor: Vec3,
    deaths: u32,
    /// La partie dit elle-même qu'elle est perdue.
    lost: bool,
    /// Le retour est fini : ce qui arrive maintenant est nouveau.
    free: bool,
    /// Objets qui ont fait avancer cette partie, dans l'ordre.
    used: Vec<u64>,
    /// Numéro du dernier tick où un texte ou un état a changé.
    news: u32,
}

impl<'a> Explorer<'a> {
    /// Un joueur prêt à jouer.
    #[must_use]
    pub fn new(game: Game<'a>, lens: Arc<Lens>, shared: &'a Shared, seed: u64) -> Self {
        let restless = Restless::new(&lens.bearings.clocks);
        Self {
            game,
            lens,
            shared,
            dice: Dice::new(seed),
            restless,
        }
    }

    fn trip(&self, player: Player) -> Trip {
        let watch = Watch::new(self.lens.clone(), player, &self.game);
        Trip {
            anchor: watch.hero.unwrap_or_default(),
            watch,
            zone: None,
            signature: None,
            rank: 0,
            stage: None,
            still: 0,
            deaths: 0,
            lost: false,
            free: true,
            used: Vec::new(),
            news: 0,
        }
    }

    /// Un tick joué et noté dans `local`.
    fn tick(&mut self, trip: &mut Trip, held: Held, click: Option<Arc<str>>, local: &mut Notes) {
        let heard = self.game.play(held, click);
        let fate = trip.watch.look(&mut self.game, held, heard);
        local.ticks += 1;
        let at = trip.watch.hero;
        let zone = at
            .filter(|p| self.lens.scenery.contains(*p))
            .map(|p| Zone::of(p, local.zone_size, local.scene));
        if let Fate::Died(place) = fate {
            trip.deaths += 1;
            let there = Zone::of(place, local.zone_size, local.scene);
            if trip.free {
                local.deaths += 1;
                local.zones.entry(there).or_default().deaths += 1;
            }
            if let Some(stage) = trip.stage.as_ref().filter(|_| trip.free) {
                let seen = local.stages.entry(stage.clone()).or_default();
                seen.deaths += 1;
                seen.moves = self.game.moves.clone();
                seen.place = Some(place);
            }
        }
        if let Some(zone) = zone {
            local.zones.entry(zone).or_default().ticks += 1;
            let restarted = self.lens.bearings.restart.is_some_and(|r| held & r != 0);
            if let Some(before) = trip.zone
                && before != zone
                && fate == Fate::Alive
                && !restarted
            {
                local.ways.insert((before, zone));
            }
        }
        let progress = Progress::read(&mut self.game);
        local.learn(&progress, &mut self.restless, &self.game.moves, at);
        // « Perdu » écrit par le jeu, sans que le héros ne disparaisse ni ne reparte.
        let lost = progress.lost();
        if lost && !trip.lost && trip.free && fate == Fate::Alive {
            local.deaths += 1;
            if let Some(zone) = zone {
                local.zones.entry(zone).or_default().deaths += 1;
            }
        }
        trip.lost = lost;
        let signature = progress.signature(&self.restless.ignored);
        let changed = trip.signature.is_some_and(|s| s != signature);
        if changed {
            trip.rank += 1;
            trip.news = self.game.moves.ticks();
            if fate == Fate::Alive {
                trip.used.extend(self.credit(at, local));
            }
        }
        if let Some((key, now)) = progress
            .stages()
            .into_iter()
            .find(|(k, _)| !self.restless.ignored.contains(&format!("{}.{}", k.0, k.1)))
        {
            let stage = (key.0, key.1.clone(), now);
            if trip.stage.as_ref() != Some(&stage) {
                if let Some(old) = &trip.stage
                    && old.2 < now
                    && trip.free
                {
                    local.stages.entry(old.clone()).or_default().passed += 1;
                }
                if trip.free {
                    local.stages.entry(stage.clone()).or_default().entered += 1;
                }
                trip.stage = Some(stage);
            }
        }
        if let Some(zone) = zone
            && (trip.zone != Some(zone) || changed || trip.signature.is_none())
        {
            local.keep(zone, signature, &self.game.moves, trip.rank);
        }
        trip.zone = zone;
        trip.signature = Some(signature);
    }

    /// L'objet le plus proche a fait avancer la partie.
    fn credit(&self, at: Option<Vec3>, local: &mut Notes) -> Option<u64> {
        let at = at?;
        let reach = (self.lens.bearings.speed * self.lens.bearings.step * 4.0).max(3.0);
        let (id, _) = self
            .lens
            .scenery
            .things
            .iter()
            .filter(|t| t.invites() && Some(t.id) != self.lens.bearings.hero)
            .map(|t| (t.id, t.half.map_or(0.0, |h| h.max_element()), t.place))
            .map(|(id, half, place)| (id, (place - at).length() - half))
            .filter(|(_, gap)| *gap < reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        local.things.entry(id).or_default().changed = true;
        Some(id)
    }

    /// Joue une partie. `aim` : objet à atteindre à tout prix, sinon le joueur suit son humeur.
    ///
    /// # Errors
    /// Partie impossible à relancer.
    pub fn play(&mut self, player: Player, aim: Option<u64>) -> Result<(), TesterError> {
        let (path, known) = {
            let mut notes = lock(self.shared);
            let path = match aim.and_then(|id| notes.things.get(&id)) {
                Some(tried) if self.dice.chance(0.5) && tried.nearest.is_some() => {
                    // Reprendre l'essai le plus proche, un peu avant sa fin.
                    let ticks = tried.closest.ticks();
                    tried
                        .closest
                        .first(ticks.saturating_sub(self.dice.below(60) as u32))
                }
                _ => notes.depart(player, &mut self.dice),
            };
            (path, notes.digest())
        };
        self.game.restart()?;
        let mut local = Notes::new(known.zone_size);
        local.games = 1;
        let mut trip = self.trip(player);
        trip.free = false;
        for (held, click) in path.iter() {
            self.tick(&mut trip, held, click, &mut local);
        }
        if path.ticks() == 0 {
            leave_menu(&mut self.game);
            trip.watch.hero = self
                .lens
                .bearings
                .hero
                .and_then(|h| crate::bearings::position(&self.game, h));
        }
        trip.deaths = 0;
        trip.free = true;
        if let Some(stage) = &trip.stage {
            local.stages.entry(stage.clone()).or_default().entered += 1;
        }
        let mut pilot = Pilot::new(player, self.lens.clone(), self.dice.roll());
        if let Some(id) = aim {
            self.aim(&mut pilot, id);
        }
        let step = self.lens.bearings.step;
        let seconds = self.dice.between(FREE_PLAY.0, FREE_PLAY.1);
        let mut goal = None;
        for _ in 0..(seconds / step) as u32 {
            if let Some(menu) = self.game.menu() {
                let click = self.dice.pick(&menu).cloned();
                self.tick(&mut trip, 0, click, &mut local);
                for _ in 0..6 {
                    self.tick(&mut trip, 0, None, &mut local);
                }
                continue;
            }
            pilot.follow(&trip.used);
            let held = pilot.decide(&self.game, &known, trip.watch.hero);
            self.tick(&mut trip, held, None, &mut local);
            self.approach(&pilot, &mut goal, &trip, &mut local, &known);
            if let Some(id) = aim
                && pilot.goal().is_none_or(|(about, _)| about != Some(id))
            {
                self.aim(&mut pilot, id);
            }
            if trip.deaths >= LIVES || trip.watch.over {
                break;
            }
            if self.stalled(&mut trip, held) && !self.struggle(&mut trip, &mut local) {
                self.give_up(&mut trip, &mut local);
                break;
            }
        }
        for suspect in std::mem::take(&mut trip.watch.suspects) {
            local.suspect(suspect);
        }
        lock(self.shared).merge(local);
        Ok(())
    }

    fn aim(&self, pilot: &mut Pilot, id: u64) {
        let world = &self.game.engine.world;
        let point = crate::game::entity(world, id)
            .and_then(|e| crate::game::place(world, e))
            .or_else(|| self.lens.scenery.thing(id).map(|t| t.place));
        if let Some(point) = point {
            pilot.aim(point, Some(id));
        }
    }

    /// Note ce que donnent les efforts vers un objet ou un endroit.
    fn approach(
        &self,
        pilot: &Pilot,
        goal: &mut Option<(Option<u64>, Vec3)>,
        trip: &Trip,
        local: &mut Notes,
        known: &Notes,
    ) {
        let now = pilot.goal();
        let same = match (&*goal, &now) {
            (Some((Some(a), _)), Some((Some(b), _))) => a == b,
            (Some((None, a)), Some((None, b))) => a == b,
            (None, None) => true,
            _ => false,
        };
        if !same {
            match now {
                Some((Some(id), _)) => local.things.entry(id).or_default().times += 1,
                Some((None, point)) => {
                    let zone = Zone::of(point, local.zone_size, local.scene);
                    local.zones.entry(zone).or_default().wishes += 1;
                }
                None => {}
            }
            *goal = now;
        }
        // Chaque objet frôlé compte, visé ou non.
        let Some(at) = trip.watch.hero else {
            return;
        };
        for thing in self.lens.scenery.things.iter().filter(|t| t.invites()) {
            let gap = (thing.place - at).length();
            if thing.loose || Some(thing.id) == self.lens.bearings.hero || gap > 12.0 {
                continue;
            }
            let best = known
                .things
                .get(&thing.id)
                .and_then(|t| t.nearest)
                .unwrap_or(f32::MAX);
            let tried = local.things.entry(thing.id).or_default();
            if gap + 0.05 < best.min(tried.nearest.unwrap_or(f32::MAX)) {
                tried.nearest = Some(gap);
                tried.closest = self.game.moves.clone();
                tried.place = Some(at);
            }
        }
    }

    /// Le joueur pousse, mais n'avance plus depuis un moment.
    fn stalled(&self, trip: &mut Trip, held: Held) -> bool {
        let Some(at) = trip.watch.hero else {
            return false;
        };
        let pushing = self.lens.bearings.movers.iter().any(|(b, _)| held & b != 0);
        if (at - trip.anchor).length() > 0.3 {
            trip.anchor = at;
            trip.still = 0;
        } else if pushing && self.game.menu().is_none() {
            trip.still += 1;
        }
        trip.still as f32 * self.lens.bearings.step > STALLED
    }

    /// Essaie tous les boutons. Vrai si le joueur a pu bouger, ou si la partie est simplement
    /// finie.
    fn struggle(&mut self, trip: &mut Trip, local: &mut Notes) -> bool {
        trip.still = 0;
        let since = self.game.moves.ticks().saturating_sub(trip.news);
        if free(&mut self.game, &self.lens, |game, held| {
            let heard = game.play(held, None);
            let _ = trip.watch.look(game, held, heard);
        }) {
            return true;
        }
        let progress = Progress::read(&mut self.game);
        if progress.wins().iter().any(|(_, on)| *on) {
            return true;
        }
        let restart = self.lens.bearings.restart;
        if restart.is_some() && progress.lost() {
            // Perdu : seul le bouton « recommencer » répond, et c'est voulu.
            return true;
        }
        // La partie s'est arrêtée sur un changement d'état (« perdu, R pour recommencer »).
        let ended = restart.is_some() && since as f32 * self.lens.bearings.step < STALLED * 3.0;
        if ended {
            return true;
        }
        let moves = self.game.moves.clone();
        local.suspect(Suspect {
            kind: Kind::Stuck,
            key: trip.zone.map_or(String::new(), |z| format!("{:?}", z.cell)),
            place: trip.watch.hero,
            about: None,
            what: "Le joueur est coincé : plus aucun bouton ne le fait bouger.".to_owned(),
            cause: "Il est entré dans un espace trop étroit, ou un script bloque ses commandes."
                .to_owned(),
            moves,
            player: Player::Breaker,
        });
        false
    }

    fn give_up(&self, trip: &mut Trip, local: &mut Notes) {
        if let Some(zone) = trip.zone {
            local.zones.entry(zone).or_default().quits += 1;
        }
    }
}

/// Le joueur peut-il encore bouger d'ici ? Chaque direction, avec et sans saut.
pub fn free(game: &mut Game<'_>, lens: &Lens, mut play: impl FnMut(&mut Game<'_>, Held)) -> bool {
    let Some(hero) = lens.bearings.hero else {
        return true;
    };
    let Some(from) = crate::bearings::position(game, hero) else {
        return true;
    };
    let jump = lens.bearings.jumps.first().copied().unwrap_or(0);
    for (mover, _) in &lens.bearings.movers {
        for leap in [0, jump] {
            for tick in 0..12_u32 {
                play(game, mover | if tick % 6 < 3 { leap } else { 0 });
                let moved =
                    crate::bearings::position(game, hero).is_none_or(|p| (p - from).length() > 0.3);
                if moved {
                    return true;
                }
            }
        }
    }
    false
}

/// État de départ des objets, pour savoir ce qui a déjà servi.
pub fn fresh(game: &Game<'_>, lens: &Lens, notes: &mut Notes) {
    for thing in lens.scenery.things.iter().filter(|t| t.data) {
        if let Some(state) = state_of(game, thing.id) {
            notes.fresh.insert(thing.id, state);
        }
    }
}

/// Une partie sans toucher à rien : ce qui arrive à un joueur qui regarde ailleurs. Rend les morts.
///
/// # Errors
/// Partie impossible à relancer.
pub fn idle(explorer: &mut Explorer<'_>, seconds: f32) -> Result<(u32, Moves), TesterError> {
    explorer.game.restart()?;
    let mut local = Notes::new(lock(explorer.shared).zone_size);
    let mut trip = explorer.trip(Player::Clumsy);
    let mut first = Moves::default();
    for _ in 0..(seconds / explorer.lens.bearings.step) as u32 {
        explorer.tick(&mut trip, 0, None, &mut local);
        if trip.deaths == 1 && first.ticks() == 0 {
            first = explorer.game.moves.clone();
        }
    }
    for suspect in std::mem::take(&mut trip.watch.suspects) {
        local.suspect(suspect);
    }
    let deaths = trip.deaths;
    lock(explorer.shared).merge(local);
    Ok((deaths, first))
}
