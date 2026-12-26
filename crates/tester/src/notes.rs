//! Ce que tous les joueurs ont appris ensemble : zones vues, chemins, objectifs, soupçons.
//!
//! L'exploration garde une archive d'endroits atteints et y revient en refaisant les gestes
//! depuis le départ, puis continue de là (principe de Go-Explore, Ecoffet et al., 2021) : aucun
//! joueur n'est déplacé par magie.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;
use se_ecs::EntityId;
use se_script::Data;
use serde::{Deserialize, Serialize};

use crate::defect::{Kind, Suspect};
use crate::game::Game;
use crate::player::Player;
use crate::press::{Dice, Moves};
use crate::progress::{Progress, Restless};

/// Une case du monde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Zone {
    /// Scène (0 : celle du départ).
    pub scene: u32,
    /// Case, en nombre de zones depuis l'origine.
    pub cell: [i32; 3],
}

impl Zone {
    /// Zone d'un point.
    #[must_use]
    pub fn of(point: Vec3, size: f32, scene: u32) -> Self {
        let cell = (point / size).floor();
        Self {
            scene,
            cell: [cell.x as i32, cell.y as i32, cell.z as i32],
        }
    }

    /// Centre de la zone.
    #[must_use]
    pub fn center(self, size: f32) -> Vec3 {
        let [x, y, z] = self.cell.map(|c| (c as f32 + 0.5) * size);
        Vec3::new(x, y, z)
    }
}

/// Ce qui s'est passé dans une zone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Traffic {
    /// Ticks passés là.
    pub ticks: u64,
    /// Morts et retours au départ.
    pub deaths: u32,
    /// Parties abandonnées là.
    pub quits: u32,
    /// Fois où un joueur a voulu y aller sans y arriver.
    pub wishes: u32,
}

/// Ce qu'on sait d'un objet.
#[derive(Debug, Clone, Default)]
pub struct Tried {
    /// Fois où un joueur est allé vers lui.
    pub times: u32,
    /// Plus petite distance atteinte (m).
    pub nearest: Option<f32>,
    /// Son état a changé grâce à un joueur.
    pub changed: bool,
    /// Gestes de l'essai le plus proche.
    pub closest: Moves,
    /// Où était le joueur à ce moment.
    pub place: Option<Vec3>,
}

/// Meilleur compte vu pour un compteur affiché.
#[derive(Debug, Clone)]
pub struct Best {
    /// Le plus grand nombre fait.
    pub done: i64,
    /// Ce qu'il faut.
    pub wanted: i64,
    /// Gestes pour y arriver.
    pub moves: Moves,
    /// Où était le joueur.
    pub place: Option<Vec3>,
}

/// Un niveau, une vague ou un tour.
#[derive(Debug, Clone, Default)]
pub struct Stage {
    /// Parties qui y sont entrées.
    pub entered: u32,
    /// Morts pendant ce niveau.
    pub deaths: u32,
    /// Parties qui en sont sorties par le haut.
    pub passed: u32,
    /// Gestes jusqu'à la dernière mort.
    pub moves: Moves,
    /// Où.
    pub place: Option<Vec3>,
}

/// Endroit atteint, d'où l'on peut repartir.
#[derive(Debug, Clone)]
struct Spot {
    moves: Moves,
    chosen: u32,
    /// Étapes franchies pour y arriver.
    rank: u32,
}

/// Endroits gardés au plus.
const MOST_SPOTS: usize = 6000;
/// Longueur d'un chemin gardé (ticks) : trois minutes à 20 Hz.
const LONGEST: u32 = 3600;

/// Notes partagées.
#[derive(Debug, Clone, Default)]
pub struct Notes {
    /// Côté d'une zone (m).
    pub zone_size: f32,
    /// Scène en cours pour ce joueur.
    pub scene: u32,
    /// Trafic par zone.
    pub zones: BTreeMap<Zone, Traffic>,
    /// Passages d'une zone à l'autre, à pied.
    pub ways: BTreeSet<(Zone, Zone)>,
    spots: BTreeMap<(Zone, u64), Spot>,
    /// Objets essayés.
    pub things: BTreeMap<u64, Tried>,
    /// Compteurs.
    pub tallies: BTreeMap<u64, Best>,
    /// Victoires : (objet, champ) → vue au moins une fois.
    pub wins: BTreeMap<(u64, String), bool>,
    /// Niveaux : (objet, champ, numéro).
    pub stages: BTreeMap<(u64, String, i64), Stage>,
    /// Soupçons, le plus court chemin pour chacun.
    pub suspects: BTreeMap<(Kind, String), Suspect>,
    /// Champs écartés de l'avancement.
    pub ignored: BTreeSet<String>,
    /// État des objets au départ.
    pub fresh: BTreeMap<u64, String>,
    /// Ticks joués.
    pub ticks: u64,
    /// Parties jouées.
    pub games: u64,
    /// Morts.
    pub deaths: u64,
    /// Morts sans avoir touché un bouton.
    pub idle_deaths: u32,
}

impl Notes {
    /// Carnet vide.
    #[must_use]
    pub fn new(zone_size: f32) -> Self {
        Self {
            zone_size,
            ..Self::default()
        }
    }

    /// Copie de ce qu'un joueur consulte en jouant : ni les chemins gardés, ni les soupçons.
    #[must_use]
    pub fn digest(&self) -> Self {
        Self {
            zone_size: self.zone_size,
            scene: self.scene,
            zones: self.zones.clone(),
            things: self
                .things
                .iter()
                .map(|(id, t)| {
                    let seen = Tried {
                        times: t.times,
                        nearest: t.nearest,
                        changed: t.changed,
                        ..Tried::default()
                    };
                    (*id, seen)
                })
                .collect(),
            fresh: self.fresh.clone(),
            ..Self::default()
        }
    }

    /// Ajoute ce qu'une partie a appris.
    pub fn merge(&mut self, other: Self) {
        for (zone, t) in other.zones {
            let mine = self.zones.entry(zone).or_default();
            mine.ticks += t.ticks;
            mine.deaths += t.deaths;
            mine.quits += t.quits;
            mine.wishes += t.wishes;
        }
        self.ways.extend(other.ways);
        for ((zone, signature), spot) in other.spots {
            self.keep(zone, signature, &spot.moves, spot.rank);
        }
        for (id, t) in other.things {
            let mine = self.things.entry(id).or_default();
            mine.times += t.times;
            mine.changed |= t.changed;
            if t.nearest
                .is_some_and(|n| mine.nearest.is_none_or(|known| n < known))
            {
                mine.nearest = t.nearest;
                mine.closest = t.closest;
                mine.place = t.place;
            }
        }
        for (label, best) in other.tallies {
            if self
                .tallies
                .get(&label)
                .is_none_or(|known| best.done > known.done)
            {
                self.tallies.insert(label, best);
            }
        }
        for (key, on) in other.wins {
            *self.wins.entry(key).or_default() |= on;
        }
        for (key, s) in other.stages {
            let mine = self.stages.entry(key).or_default();
            mine.entered += s.entered;
            mine.deaths += s.deaths;
            mine.passed += s.passed;
            if s.deaths > 0 {
                mine.moves = s.moves;
                mine.place = s.place;
            }
        }
        for suspect in other.suspects.into_values() {
            self.suspect(suspect);
        }
        self.ignored.extend(other.ignored);
        self.ticks += other.ticks;
        self.games += other.games;
        self.deaths += other.deaths;
        self.idle_deaths += other.idle_deaths;
    }

    /// Fois où un objet a été visé.
    #[must_use]
    pub fn tries(&self, id: u64) -> u32 {
        self.things.get(&id).map_or(0, |t| t.times)
    }

    /// Ticks passés dans une zone.
    #[must_use]
    pub fn visits(&self, zone: Zone) -> u64 {
        self.zones.get(&zone).map_or(0, |z| z.ticks)
    }

    /// Essais manqués vers une zone.
    #[must_use]
    pub fn wishes(&self, zone: Zone) -> u32 {
        self.zones.get(&zone).map_or(0, |z| z.wishes)
    }

    /// L'objet a déjà changé d'état dans cette partie (pièce prise, porte ouverte).
    #[must_use]
    pub fn spent(&self, game: &Game<'_>, id: u64) -> bool {
        self.fresh
            .get(&id)
            .is_some_and(|fresh| state_of(game, id).is_some_and(|now| now != *fresh))
    }

    /// Zones où un joueur est vraiment allé.
    #[must_use]
    pub fn seen(&self) -> usize {
        self.zones.values().filter(|z| z.ticks > 0).count()
    }

    /// Garde un endroit, s'il est nouveau ou si le chemin est plus court.
    pub fn keep(&mut self, zone: Zone, signature: u64, moves: &Moves, rank: u32) {
        if moves.ticks() > LONGEST {
            return;
        }
        let key = (zone, signature);
        let room = self.spots.len() < MOST_SPOTS;
        match self.spots.get_mut(&key) {
            Some(spot) if spot.moves.ticks() > moves.ticks() + 10 => {
                spot.moves = moves.clone();
                spot.rank = rank;
            }
            Some(_) => {}
            None if room => {
                self.spots.insert(
                    key,
                    Spot {
                        moves: moves.clone(),
                        chosen: 0,
                        rank,
                    },
                );
            }
            None => {}
        }
    }

    /// Endroit d'où repartir, au goût du joueur.
    pub fn depart(&mut self, player: Player, dice: &mut Dice) -> Moves {
        if self.spots.is_empty() || dice.chance(0.08) {
            return Moves::default();
        }
        let top = self
            .spots
            .values()
            .map(|s| s.rank)
            .max()
            .unwrap_or(0)
            .max(1);
        // Quelques endroits au hasard, puis le meilleur d'entre eux : assez pour ne pas toujours
        // repartir du même.
        let count = self.spots.len();
        let mut best: Option<(f32, (Zone, u64))> = None;
        let picks: BTreeSet<usize> = (0..32).map(|_| dice.below(count)).collect();
        for (_, (key, spot)) in self
            .spots
            .iter()
            .enumerate()
            .filter(|(i, _)| picks.contains(i))
        {
            let traffic = self.zones.get(&key.0).copied().unwrap_or_default();
            let ahead = spot.rank as f32 / top as f32;
            let rare = 1.0 / (1.0 + spot.chosen as f32) + 1.0 / (1.0 + traffic.ticks as f32 * 0.02);
            let score = match player {
                Player::Quest | Player::Rushed => ahead * 2.5 + rare,
                Player::Curious => rare * 2.0,
                Player::Clumsy | Player::Breaker => rare + ahead * 0.5,
            } - spot.moves.ticks() as f32 / LONGEST as f32
                + dice.between(0.0, 0.3);
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, *key));
            }
        }
        best.and_then(|(_, key)| self.spots.get_mut(&key))
            .map_or_else(Moves::default, |spot| {
                spot.chosen += 1;
                spot.moves.clone()
            })
    }

    /// Chemin le plus court vers une zone.
    #[must_use]
    pub fn path_to(&self, zone: Zone) -> Option<&Moves> {
        self.spots
            .range((zone, 0)..=(zone, u64::MAX))
            .map(|(_, s)| &s.moves)
            .min_by_key(|m| m.ticks())
    }

    /// Des endroits variés, les plus avancés d'abord.
    #[must_use]
    pub fn samples(&self, count: usize) -> Vec<Moves> {
        let mut spots: Vec<&Spot> = self.spots.values().collect();
        spots.sort_by_key(|s| (std::cmp::Reverse(s.rank), s.moves.ticks()));
        let step = (spots.len() / count.max(1)).max(1);
        spots
            .into_iter()
            .step_by(step)
            .take(count)
            .map(|s| s.moves.clone())
            .collect()
    }

    /// Garde un soupçon, avec le chemin le plus court.
    pub fn suspect(&mut self, suspect: Suspect) {
        let key = (suspect.kind, suspect.key.clone());
        match self.suspects.get(&key) {
            Some(known) if known.moves.ticks() <= suspect.moves.ticks() => {}
            _ => {
                self.suspects.insert(key, suspect);
            }
        }
    }

    /// Retient ce qu'un instant apprend des objectifs. `moves` : gestes jusqu'ici.
    pub fn learn(
        &mut self,
        progress: &Progress,
        restless: &mut Restless,
        moves: &Moves,
        at: Option<Vec3>,
    ) {
        if restless.learn(progress) {
            self.ignored.extend(restless.ignored.iter().cloned());
        }
        for tally in &progress.tallies {
            let known = self.tallies.get(&tally.label).map_or(i64::MIN, |b| b.done);
            if tally.done > known {
                self.tallies.insert(
                    tally.label,
                    Best {
                        done: tally.done,
                        wanted: tally.wanted,
                        moves: moves.clone(),
                        place: at,
                    },
                );
            }
        }
        for (key, on) in progress.wins() {
            match self.wins.get_mut(key) {
                Some(known) => *known |= on,
                None => {
                    self.wins.insert(key.clone(), on);
                }
            }
        }
    }
}

/// État d'un objet, tel qu'un script le retient.
#[must_use]
pub fn state_of(game: &Game<'_>, id: u64) -> Option<String> {
    let world = &game.engine.world;
    let entity = se_ecs::peek_entity(world, EntityId(id));
    match entity {
        // Retiré du jeu : ramassé, détruit.
        None => Some("absent".to_owned()),
        Some(entity) => world
            .get::<Data>(entity)
            .and_then(|d| serde_json::to_string(&d.0).ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(ticks: u32) -> Moves {
        let mut moves = Moves::default();
        for _ in 0..ticks {
            moves.push(1, None);
        }
        moves
    }

    #[test]
    fn the_shortest_path_to_a_place_is_kept() {
        let mut notes = Notes::new(2.0);
        let zone = Zone::of(Vec3::new(-0.5, 3.0, 0.0), 2.0, 0);
        assert_eq!(zone.cell, [-1, 1, 0]);
        notes.keep(zone, 1, &walk(100), 0);
        notes.keep(zone, 1, &walk(40), 0);
        notes.keep(zone, 1, &walk(60), 0);
        notes.keep(zone, 2, &walk(200), 3);
        assert_eq!(notes.path_to(zone).unwrap().ticks(), 40);
        assert_eq!(notes.samples(1)[0].ticks(), 200);
        // Un chemin trop long n'est pas gardé.
        notes.keep(zone, 3, &walk(LONGEST + 1), 9);
        assert_eq!(notes.samples(9).len(), 2);
    }
}
