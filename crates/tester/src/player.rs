//! Les cinq joueurs automatiques : mêmes boutons, mêmes règles, caractères différents.

use std::collections::VecDeque;
use std::sync::Arc;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::bearings::{Bearings, Drive};
use crate::game::{Game, place};
use crate::notes::{Notes, Zone};
use crate::press::{Dice, Held};
use crate::watch::Lens;
use se_ecs::{EntityId, Transform, Transform3d, peek_entity};

/// Caractère d'un joueur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Player {
    /// Va voir partout.
    Curious,
    /// Va droit au but, sans s'arrêter.
    Rushed,
    /// Se trompe de bouton, hésite, tombe.
    Clumsy,
    /// Pousse les murs, tient plusieurs boutons, cherche la faille.
    Breaker,
    /// Suit les objectifs dans l'ordre.
    Quest,
}

impl Player {
    /// Tous.
    pub const ALL: [Self; 5] = [
        Self::Curious,
        Self::Quest,
        Self::Breaker,
        Self::Rushed,
        Self::Clumsy,
    ];

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Curious => "le curieux",
            Self::Rushed => "le pressé",
            Self::Clumsy => "le maladroit",
            Self::Breaker => "le casseur",
            Self::Quest => "le suiveur de quêtes",
        }
    }

    /// Joueur par son nom, français ou anglais.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase();
        Self::ALL.into_iter().find(|p| {
            p.label().split_once(' ').is_some_and(|(_, l)| l == name)
                || format!("{p:?}").to_lowercase() == name
        })
    }
}

struct Goal {
    point: Vec3,
    about: Option<u64>,
    patience: u32,
}

/// Un joueur aux commandes.
pub struct Pilot {
    player: Player,
    dice: Dice,
    lens: Arc<Lens>,
    goal: Option<Goal>,
    /// Geste en cours et ticks restants.
    whim: (Held, u32),
    jump: (Held, u32),
    trail: VecDeque<Vec3>,
    reverse: u32,
    /// Objets qui ont déjà fait avancer cette partie.
    used: Vec<u64>,
}

/// Direction horizontale du monde vers un point, ou dans le plan pour un jeu vu de dessus.
fn toward(bearings: &Bearings, flat: bool, from: Vec3, to: Vec3) -> Vec3 {
    let gap = to - from;
    match (flat, bearings.gravity) {
        (true, true) => Vec3::new(gap.x, 0.0, 0.0),
        (true, false) => Vec3::new(gap.x, gap.y, 0.0),
        (false, _) => Vec3::new(gap.x, 0.0, gap.z),
    }
}

impl Pilot {
    /// Un joueur, avec sa propre suite de hasards.
    #[must_use]
    pub fn new(player: Player, lens: Arc<Lens>, seed: u64) -> Self {
        Self {
            player,
            dice: Dice::new(seed),
            lens,
            goal: None,
            whim: (0, 0),
            jump: (0, 0),
            trail: VecDeque::new(),
            reverse: 0,
            used: Vec::new(),
        }
    }

    /// Vise un objet précis, avec insistance.
    pub fn aim(&mut self, point: Vec3, about: Option<u64>) {
        self.goal = Some(Goal {
            point,
            about,
            patience: 600,
        });
    }

    /// Le joueur sait ce qui a déjà servi dans cette partie, dans l'ordre : il n'y retourne pas,
    /// et cherche ce qui vient après (la porte 4 après la porte 3).
    pub fn follow(&mut self, used: &[u64]) {
        if used.len() == self.used.len() {
            return;
        }
        self.used = used.to_vec();
        if self
            .goal
            .as_ref()
            .is_some_and(|g| g.about.is_some_and(|id| used.last() == Some(&id)))
        {
            self.goal = None;
        }
    }

    /// Objet qui suit le dernier utilisé dans une série numérotée ; après le dernier, le premier.
    fn next(&self) -> Option<u64> {
        let things = &self.lens.scenery;
        let last = things.thing(*self.used.last()?)?;
        let rank = last.rank()?;
        let family = last.family();
        let mut series: Vec<(i64, u64)> = things
            .things
            .iter()
            .filter(|t| t.family() == family)
            .filter_map(|t| t.rank().map(|r| (r, t.id)))
            .collect();
        series.sort_unstable();
        series
            .iter()
            .find(|(r, _)| *r > rank)
            .or(series.first())
            .map(|(_, id)| *id)
    }

    /// Le joueur pousse un bouton depuis assez longtemps pour avoir bougé, sans résultat.
    #[must_use]
    pub fn blocked(&self) -> bool {
        self.trail.len() >= 12
            && self
                .trail
                .front()
                .zip(self.trail.back())
                .is_some_and(|(a, b)| {
                    (*a - *b).length() < self.lens.bearings.speed * self.lens.bearings.step * 2.0
                })
    }

    /// Boutons à tenir à ce tick.
    pub fn decide(&mut self, game: &Game<'_>, notes: &Notes, at: Option<Vec3>) -> Held {
        let lens = self.lens.clone();
        let bearings = &lens.bearings;
        let Some(at) = at else {
            return self.fumble(bearings);
        };
        self.trail.push_back(at);
        if self.trail.len() > 12 {
            self.trail.pop_front();
        }
        if self.whim.1 > 0 {
            self.whim.1 -= 1;
            return self.whim.0 | self.leap();
        }
        let odds = match self.player {
            Player::Clumsy => 0.06,
            Player::Breaker => 0.03,
            Player::Curious => 0.01,
            Player::Rushed | Player::Quest => 0.004,
        };
        if self.dice.chance(odds) {
            return self.fumble(bearings);
        }
        self.choose(game, notes, at);
        let Some(goal) = &mut self.goal else {
            return self.fumble(bearings);
        };
        goal.patience = goal.patience.saturating_sub(1);
        // Une cible qui bouge se suit des yeux.
        if let Some(about) = goal.about
            && let Some(entity) = peek_entity(&game.engine.world, EntityId(about))
            && let Some(point) = place(&game.engine.world, entity)
        {
            goal.point = point;
        }
        let point = goal.point;
        let way = toward(bearings, lens.scenery.flat, at, point);
        let near = way.length() < bearings.speed * bearings.step * 1.5;
        let above = point.y - at.y;
        if near && (goal.about.is_none() || self.dice.chance(0.1)) {
            goal.patience = 0;
        }
        let mut held = match &bearings.drive {
            Drive::Direct => self.push(bearings, way),
            Drive::Steered { .. } => self.steer(game, bearings, way),
        };
        let blocked = self.blocked();
        if blocked && self.dice.chance(0.3) {
            // Contourner : un pas de côté, un peu plus long à chaque fois que le hasard le veut.
            let ticks = 4 + self.dice.below(16) as u32;
            if let Some((button, _)) = self.dice.pick(&bearings.movers).copied() {
                self.whim = (button, ticks);
                held = button;
            }
        }
        let eager = match self.player {
            Player::Rushed => 0.06,
            Player::Breaker => 0.05,
            _ => 0.025,
        };
        let climb = bearings.gravity && above > 0.4 && way.length() < 6.0;
        if self.jump.1 == 0
            && (self.dice.chance(eager)
                || (blocked && self.dice.chance(0.4))
                || (climb && self.dice.chance(0.12)))
            && let Some(button) = self.dice.pick(&bearings.jumps).copied()
        {
            self.jump = (button, 1 + self.dice.below(8) as u32);
        }
        held |= self.leap();
        let useful = if near { 0.12 } else { 0.01 };
        if self.dice.chance(useful)
            && let Some(button) = self.dice.pick(&bearings.others).copied()
        {
            held |= button;
        }
        if self.player == Player::Breaker
            && self.dice.chance(0.002)
            && let Some(restart) = bearings.restart
        {
            held |= restart;
        }
        held
    }

    /// Saut en cours.
    fn leap(&mut self) -> Held {
        if self.jump.1 == 0 {
            return 0;
        }
        self.jump.1 -= 1;
        self.jump.0
    }

    /// Un geste au hasard, tenu un moment.
    fn fumble(&mut self, bearings: &Bearings) -> Held {
        let mut held = 0;
        let count = match self.player {
            Player::Breaker => 1 + self.dice.below(3),
            _ => self.dice.below(3),
        };
        let all: Vec<Held> = bearings
            .movers
            .iter()
            .map(|(b, _)| *b)
            .chain(bearings.jumps.iter().copied())
            .chain(bearings.others.iter().copied())
            .collect();
        for _ in 0..count {
            held |= self.dice.pick(&all).copied().unwrap_or(0);
        }
        self.whim = (held, 2 + self.dice.below(24) as u32);
        held
    }

    /// Boutons dont la poussée va le mieux vers `way`.
    fn push(&self, bearings: &Bearings, way: Vec3) -> Held {
        let Some(way) = way.try_normalize() else {
            return 0;
        };
        let mut best = (0.3, 0);
        for (i, (a, va)) in bearings.movers.iter().enumerate() {
            let alone = va.normalize_or_zero().dot(way);
            if alone > best.0 {
                best = (alone, *a);
            }
            for (b, vb) in &bearings.movers[i + 1..] {
                // Deux boutons ensemble seulement si le cap est nettement meilleur.
                let both = (*va + *vb).normalize_or_zero().dot(way) - 0.02;
                if both > best.0 {
                    best = (both, a | b);
                }
            }
        }
        best.1
    }

    /// Comme au volant : tourner vers la cible en avançant, reculer si l'on est bloqué.
    fn steer(&mut self, game: &Game<'_>, bearings: &Bearings, way: Vec3) -> Held {
        let Drive::Steered {
            forward,
            back,
            left,
            right,
            heading,
        } = &bearings.drive
        else {
            return 0;
        };
        if self.reverse > 0 {
            self.reverse -= 1;
            return back
                | if self.reverse % 40 < 20 {
                    *left
                } else {
                    *right
                };
        }
        if self.blocked() && self.dice.chance(0.2) {
            self.reverse = 25;
        }
        let world = &game.engine.world;
        let nose = bearings
            .hero
            .and_then(|h| peek_entity(world, EntityId(h)))
            .map_or(*heading, |entity| {
                if let Some(t) = world.get::<Transform3d>(entity) {
                    glam::Quat::from_rotation_y(t.rotation.y.to_radians()) * *heading
                } else if let Some(t) = world.get::<Transform>(entity) {
                    glam::Quat::from_rotation_z(t.rotation) * *heading
                } else {
                    *heading
                }
            });
        let turn = if self.lens.scenery.flat {
            (nose.x * way.y - nose.y * way.x).atan2(nose.dot(way))
        } else {
            (nose.z * way.x - nose.x * way.z).atan2(nose.dot(way))
        };
        let mut held = *forward;
        if turn > 0.08 {
            held |= left;
        } else if turn < -0.08 {
            held |= right;
        }
        // Virage serré : lever le pied, sauf le pressé.
        if turn.abs() > 0.9 && self.player != Player::Rushed && self.dice.chance(0.5) {
            held &= !forward;
        }
        held
    }

    /// Choisit un but si le précédent est atteint ou abandonné.
    fn choose(&mut self, game: &Game<'_>, notes: &Notes, at: Vec3) {
        if self.goal.as_ref().is_some_and(|g| g.patience > 0) {
            return;
        }
        let lens = self.lens.clone();
        let toward_things = match self.player {
            Player::Quest => 0.9,
            Player::Rushed => 0.7,
            Player::Breaker => 0.5,
            Player::Curious => 0.25,
            Player::Clumsy => 0.3,
        };
        let patience = (4.0 / lens.bearings.step) as u32;
        if self.dice.chance(toward_things)
            && let Some((id, point)) = self.thing(game, notes, at)
        {
            let far = (point - at).length() / lens.bearings.speed.max(0.5);
            self.goal = Some(Goal {
                point,
                about: Some(id),
                patience: patience + (far * 1.5 / lens.bearings.step) as u32,
            });
            return;
        }
        let point = if self.player == Player::Breaker && self.dice.chance(0.2) {
            self.beyond(at)
        } else {
            self.elsewhere(notes, at)
        };
        let far = (point - at).length() / lens.bearings.speed.max(0.5);
        self.goal = Some(Goal {
            point,
            about: None,
            patience: patience + (far * 1.5 / lens.bearings.step) as u32,
        });
    }

    /// Un objet qui invite, celui essayé le moins souvent d'abord.
    fn thing(&mut self, game: &Game<'_>, notes: &Notes, at: Vec3) -> Option<(u64, Vec3)> {
        let lens = self.lens.clone();
        let world = &game.engine.world;
        let hero = lens.bearings.hero;
        let solid = self.player == Player::Breaker;
        let next = self.next();
        // Un objet sans forme solide, au milieu de ses semblables, mérite qu'on aille voir.
        let odd = |id: u64| lens.hollow.contains_key(&id) && notes.tries(id) < 6;
        let mut best: Option<(f32, u64, Vec3)> = None;
        for thing in &lens.scenery.things {
            if Some(thing.id) == hero
                || thing.look.is_empty()
                || !(solid || odd(thing.id) || thing.invites())
            {
                continue;
            }
            let Some(point) = peek_entity(world, EntityId(thing.id)).and_then(|e| place(world, e))
            else {
                continue;
            };
            let tries = notes.tries(thing.id) as f32;
            let far = (point - at).length() / lens.scenery.size().max(1.0);
            let taste = match self.player {
                Player::Rushed => far * 6.0,
                Player::Quest => far * 3.0,
                _ => far,
            };
            // Déjà pris dans cette partie : il n'y a plus rien à y faire.
            let done = if Some(thing.id) == next {
                -6.0
            } else if notes.spent(game, thing.id) || self.used.contains(&thing.id) {
                8.0
            } else {
                0.0
            };
            let score = tries * 0.2 + taste + done + self.dice.between(0.0, 1.5);
            if best.is_none_or(|(s, _, _)| score < s) {
                best = Some((score, thing.id, point));
            }
        }
        best.map(|(_, id, point)| (id, point))
    }

    /// Droit vers le bord le plus proche, et plus loin.
    fn beyond(&self, at: Vec3) -> Vec3 {
        let scenery = &self.lens.scenery;
        let past = scenery.size() * 0.2 + 15.0;
        let across = if scenery.flat { 1 } else { 2 };
        let mut ways = vec![(0, scenery.low.x - at.x), (0, scenery.high.x - at.x)];
        if !(scenery.flat && self.lens.bearings.gravity) {
            ways.push((across, scenery.low[across] - at[across]));
            ways.push((across, scenery.high[across] - at[across]));
        }
        let mut point = at;
        if let Some((axis, gap)) = ways
            .into_iter()
            .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        {
            point[axis] += gap + past * gap.signum();
        }
        point
    }

    /// Un endroit pas encore vu, plutôt proche.
    fn elsewhere(&mut self, notes: &Notes, at: Vec3) -> Vec3 {
        let lens = self.lens.clone();
        let size = notes.zone_size;
        let (low, high) = (lens.scenery.low, lens.scenery.high);
        let mut best = (f32::MAX, at);
        for _ in 0..24 {
            let reach = size * self.dice.between(1.0, 8.0);
            let angle = self.dice.between(0.0, std::f32::consts::TAU);
            let (sin, cos) = angle.sin_cos();
            let step = if lens.scenery.flat {
                Vec3::new(cos, sin, 0.0)
            } else {
                Vec3::new(cos, 0.0, sin)
            };
            // Parfois à l'autre bout du monde.
            let point = if self.dice.chance(0.1) {
                Vec3::new(
                    self.dice.between(low.x, high.x),
                    if lens.scenery.flat {
                        self.dice.between(low.y, high.y)
                    } else {
                        at.y
                    },
                    self.dice.between(low.z, high.z),
                )
            } else {
                at + step * reach
            };
            let point = point.clamp(low, high.max(low));
            let zone = Zone::of(point, size, notes.scene);
            let score = notes.visits(zone) as f32 * 0.05
                + notes.wishes(zone) as f32
                + (point - at).length() / size * 0.05
                + self.dice.between(0.0, 1.0);
            if score < best.0 {
                best = (score, point);
            }
        }
        best.1
    }

    /// But actuel : objet visé et point.
    #[must_use]
    pub fn goal(&self) -> Option<(Option<u64>, Vec3)> {
        self.goal.as_ref().map(|g| (g.about, g.point))
    }
}
