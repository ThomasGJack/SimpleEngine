//! Quand partir, par où sortir, qui aider.
//!
//! Chacun prend la sortie qui promet le moins d'attente parmi celles qu'il connaît : le temps
//! d'y marcher, ou celui que mettront à passer les gens déjà devant. Il apprend les sorties en
//! les voyant, d'un guide, ou en suivant les autres ; devant une porte bloquée, il fait
//! demi-tour et la nouvelle remonte la file.

use std::collections::BTreeMap;

use glam::{DVec2, Vec2, Vec3};
use se_ecs::prelude::Entity;

use super::balance::HARM_N_M;
use super::person::{ExitState, NavAlarm, NavExit, PressStance, PressState};
use super::place::{PressWorld, Spot, Way};
use super::step::Row;
use crate::Rng;

/// Débit attendu d'une ouverture (personnes par mètre et par seconde ; Seyfried et al., 2007).
const FLOW: f32 = 1.9;
/// Une personne revoit son choix toutes les secondes.
const RETHINK: u64 = 20;
/// Hauteur des yeux (m).
const EYES: f32 = 1.6;
/// Distance à laquelle un panneau de sortie se lit (m).
const SIGN_M: f32 = 30.0;
/// Distance à laquelle on entend un guide, et à laquelle on suit les autres (m).
const GUIDE_M: f32 = 8.0;
const FOLLOW_M: f32 = 4.0;
/// Distance à laquelle on voit qu'une porte est bloquée, et à laquelle on se le dit (m).
const DOOR_M: f32 = 2.0;
const NEWS_M: f32 = 2.5;
/// Gain de temps qui fait changer de sortie : une part et un minimum (s).
const SWITCH: (f32, f32) = (0.8, 2.0);
/// Temps à chercher avant de trouver la sortie la plus proche tout seul (s).
const LOST_S: f32 = 12.0;
/// Rayon dans lequel on aide quelqu'un, et distance où l'on se tient pour l'aider (m).
const HELP_M: f32 = 2.5;
const HAND_M: f32 = 0.75;
/// Au-delà de ces appuis (N), on ne peut plus s'arrêter pour aider.
const PRESSED_N: f32 = 250.0;
/// Vitesse d'une personne blessée et d'une personne qui cherche (part de la sienne).
const WOUNDED: f32 = 0.6;
const LOST: f32 = 0.6;
/// Dans la fumée : on ralentit sous 3 m de visibilité, jusqu'à avancer à tâtons à 0,2 m/s
/// (ordre de grandeur des mesures de marche dans la fumée ; la pente exacte est estimée).
const SMOKE_M: f32 = 3.0;
const BLIND: f32 = 0.2;
/// Arrivé à son but (m).
const ARRIVED_M: f32 = 0.6;
/// Rayon du rassemblement dehors (m).
const GATHER_M: f32 = 9.0;

/// Une sortie pendant le tick.
pub(super) struct Gate {
    pub entity: Entity,
    pub id: u64,
    pub spot: Spot,
    pub exit: NavExit,
    pub passed: u32,
    /// Gens qui la visent, par mètre de marche restant (cumulés).
    pub ahead: Vec<u32>,
}

impl Gate {
    /// Temps estimé (s) pour sortir par là depuis `distance` mètres, à `speed` m/s.
    fn time(&self, distance: f32, speed: f32) -> f32 {
        let walk = distance / speed.max(0.1);
        let near = (distance as usize).min(self.ahead.len().saturating_sub(1));
        let before = self.ahead.get(near).copied().unwrap_or(0) as f32;
        walk.max(before / (FLOW * self.exit.width.max(0.1)))
            // À attente égale, la plus proche.
            + walk * 0.1
    }
}

/// Tirage propre à une personne, stable d'un tick à l'autre.
fn chance(id: u64) -> f32 {
    Rng::new(id ^ 0x5EF1_203D).next_f32()
}

/// Temps de réaction d'une personne : la plupart partent autour de la moyenne, quelques-unes
/// traînent (loi log-normale, comme les temps relevés dans de vraies évacuations).
fn reaction(id: u64, mean: f32) -> f32 {
    let u = chance(id).clamp(0.002, 0.998);
    // Normale centrée réduite, à peu près (logistique ramenée au même écart-type).
    let n = (u / (1.0 - u)).ln() / 1.814;
    mean * (0.6 * n - 0.18).exp()
}

fn way_to(goal: Vec3) -> Way {
    Way::Place((goal * 2.0).round().as_ivec3().to_array())
}

/// Buts qui ont droit à une carte des distances : au-delà, ceux que peu de gens visent se
/// rejoignent chacun par son trajet. Une carte sert à tous ceux qui vont au même endroit.
const SHARED: usize = 12;
const MANY: usize = 8;

/// Buts partagés, triés.
fn shared_goals(rows: &[Row]) -> Vec<Way> {
    let mut count: BTreeMap<Way, usize> = BTreeMap::new();
    for goal in rows.iter().filter_map(|r| r.press.goal) {
        *count.entry(way_to(goal)).or_default() += 1;
    }
    let few = count.len() <= SHARED;
    let kept = count.into_iter().filter(|(_, n)| few || *n >= MANY);
    kept.map(|(way, _)| way).collect()
}

/// Choisit pour chacun où il va et à quelle allure.
pub(super) fn decide(
    place: &mut PressWorld,
    rows: &mut [Row],
    gates: &mut [Gate],
    mut alarm: Option<&mut NavAlarm>,
    origin: DVec2,
    tick: u64,
    dt: f32,
) {
    let ringing = alarm.as_ref().is_some_and(|a| a.active);
    if let Some(a) = alarm.as_mut().filter(|a| a.active) {
        if a.elapsed <= 0.0 {
            a.people = rows
                .iter()
                .filter(|r| r.press.state != PressState::Out)
                .count() as u32;
        }
        if a.out < a.people {
            a.elapsed += dt;
        }
    }
    for g in gates.iter() {
        place.ask(Way::Exit(g.id), g.spot);
    }
    if ringing {
        crowd_ahead(place, rows, gates);
    }
    let alarm = alarm.filter(|a| a.active).map(|a| &*a);
    let shared = shared_goals(rows);
    place.renew_walks(tick);
    for i in 0..rows.len() {
        rows[i].pace = 0.0;
        if rows[i].press.stance != PressStance::Standing {
            rows[i].press.helping = 0;
            continue;
        }
        if let Some(alarm) = alarm
            && rows[i].press.state != PressState::Out
        {
            flee(place, rows, gates, alarm, i, tick, dt);
        } else {
            stroll(place, &mut rows[i], &shared, origin, tick);
        }
        let r = &mut rows[i];
        if r.press.harm > 0.3 {
            r.pace *= WOUNDED;
        }
        let view = place.visibility(r.pos, r.y);
        if view < SMOKE_M {
            r.pace = r.pace.min((r.pace * view / SMOKE_M).max(BLIND));
        }
    }
    help(place, rows, tick);
}

/// Sans alarme, ou dehors : vers son but.
fn stroll(place: &mut PressWorld, r: &mut Row, shared: &[Way], origin: DVec2, tick: u64) {
    let p = &mut r.press;
    p.exit = 0;
    p.helping = 0;
    let Some(goal) = p.goal else {
        if p.state != PressState::Out {
            p.state = PressState::Still;
        }
        return;
    };
    let at = (DVec2::new(f64::from(goal.x), f64::from(goal.z)) - origin).as_vec2();
    let way = way_to(goal);
    if shared.binary_search(&way).is_ok() {
        place.ask(
            way,
            Spot {
                center: at,
                y: goal.y,
                axis: Vec2::X,
                half: Vec2::splat(0.3),
            },
        );
        r.way = Some(way);
    }
    let outside = p.state == PressState::Out;
    // Dehors, chacun a sa place autour du point de rassemblement au lieu de s'y empiler.
    let own = Vec2::from_angle(chance(r.id.rotate_left(29)) * std::f32::consts::TAU)
        * GATHER_M
        * chance(r.id).sqrt();
    let to = if outside { at + own } else { at };
    if to.distance(r.pos) < ARRIVED_M {
        if !outside {
            p.goal = None;
            p.state = PressState::Still;
        }
        return;
    }
    if outside && at.distance(r.pos) < GATHER_M + 1.0 {
        r.aim = Some(to);
    } else if r.way.is_none() {
        r.aim = place.walk_to(r.id, (r.pos, r.y), (at, goal), tick);
    }
    r.pace = p.speed;
    if !outside {
        p.state = PressState::Walking;
    }
}

/// Compte, pour chaque sortie, les gens qui la visent d'après ce qu'il leur reste à marcher.
fn crowd_ahead(place: &PressWorld, rows: &[Row], gates: &mut [Gate]) {
    for g in gates.iter_mut() {
        g.ahead.clear();
        let Some(field) = place.field(Way::Exit(g.id)) else {
            continue;
        };
        for r in rows.iter().filter(|r| r.press.exit == g.id) {
            if let Some(d) = r.cell.and_then(|c| field.distance(c)) {
                let d = d as usize;
                if g.ahead.len() <= d {
                    g.ahead.resize(d + 1, 0);
                }
                g.ahead[d] += 1;
            }
        }
        let mut sum = 0;
        for n in &mut g.ahead {
            sum += *n;
            *n = sum;
        }
    }
}

fn flee(
    place: &PressWorld,
    rows: &mut [Row],
    gates: &[Gate],
    alarm: &NavAlarm,
    i: usize,
    tick: u64,
    dt: f32,
) {
    let id = rows[i].id;
    if matches!(rows[i].press.state, PressState::Still | PressState::Walking)
        && rows[i].press.exit == 0
    {
        let p = &mut rows[i].press;
        p.delay = if p.guide {
            0.0
        } else {
            reaction(id, alarm.reaction)
        };
        p.hurry = if p.guide {
            0.0
        } else {
            (alarm.hurry * (0.7 + 0.6 * chance(id.rotate_left(17)))).min(1.0)
        };
        p.state = PressState::Reacting;
    }
    if rows[i].press.state == PressState::Reacting {
        rows[i].press.delay -= dt;
        if rows[i].press.delay > 0.0 {
            return;
        }
        rows[i].press.state = PressState::Searching;
        rows[i].press.delay = 0.0;
    }
    // Guide : il attend que les gens autour de lui soient partis.
    if rows[i].press.exit == 0 || (tick + id).is_multiple_of(RETHINK) {
        choose(place, rows, gates, i);
    }
    let r = &mut rows[i];
    let speed = r.press.speed * (1.0 + 0.4 * r.press.hurry);
    if r.press.exit != 0 {
        r.press.state = PressState::Walking;
        r.press.delay = 0.0;
        r.way = Some(Way::Exit(r.press.exit));
        r.pace = speed;
    } else {
        r.press.state = PressState::Searching;
        r.press.delay -= dt;
        r.pace = speed * LOST;
    }
}

/// Voit-il la sortie, ou le panneau qui la montre ?
fn sees(place: &PressWorld, r: &Row, g: &Gate) -> bool {
    (g.spot.y - r.y).abs() < 2.0
        && g.spot.center.distance(r.pos) < SIGN_M
        && place.sees(r.pos, g.spot.center, r.y, EYES)
}

fn choose(place: &PressWorld, rows: &mut [Row], gates: &[Gate], i: usize) {
    let me = &rows[i];
    let mut knows = me.press.knows.clone();
    let mut blocked = me.press.blocked.clone();
    // Les autres : guides, nouvelles, sortie que prend la majorité.
    let mut votes: Vec<(u64, u32)> = Vec::new();
    let mut lead: Option<(f32, Vec2)> = None;
    place.grid.for_each(me.pos, GUIDE_M, |j| {
        let Some(o) = rows.get(j as usize) else {
            return;
        };
        let d = o.pos.distance(me.pos);
        if j as usize == i || (o.y - me.y).abs() > 2.0 {
            return;
        }
        if o.press.guide && d < GUIDE_M {
            knows.extend(gates.iter().map(|g| g.id));
        }
        if d < NEWS_M {
            blocked.extend(&o.press.blocked);
        }
        if d < FOLLOW_M && o.press.exit != 0 {
            match votes.iter_mut().find(|v| v.0 == o.press.exit) {
                Some(v) => v.1 += 1,
                None => votes.push((o.press.exit, 1)),
            }
        }
        if o.press.exit != 0 && d < GUIDE_M && lead.is_none_or(|l| d < l.0) {
            lead = Some((d, o.pos));
        }
    });
    // Devant la porte : ce qu'il voit.
    if let Some(g) = gates.iter().find(|g| g.id == me.press.exit)
        && g.exit.state == ExitState::Blocked
        && g.spot.holds(me.pos, me.y, DOOR_M)
    {
        blocked.push(g.id);
    }
    for list in [&mut knows, &mut blocked] {
        list.sort_unstable();
        list.dedup();
    }
    let speed = me.press.speed;
    let time = |g: &Gate| {
        let d = place.field(Way::Exit(g.id))?.distance(me.cell?)?;
        Some(g.time(d, speed))
    };
    let usable = |g: &&Gate| g.exit.state != ExitState::Closed && !blocked.contains(&g.id);
    let mut best: Option<(f32, u64)> = None;
    for g in gates.iter().filter(usable) {
        let known = g.exit.main || me.press.guide || knows.contains(&g.id) || {
            let seen = sees(place, me, g);
            if seen {
                knows.push(g.id);
            }
            seen
        };
        if known
            && let Some(t) = time(g)
            && best.is_none_or(|b| t < b.0)
        {
            best = Some((t, g.id));
        }
    }
    // Aucune connue : celle des autres, puis la plus proche après avoir cherché.
    if best.is_none() {
        let majority = votes
            .iter()
            .filter(|v| gates.iter().any(|g| g.id == v.0 && usable(&g)))
            .max_by_key(|v| (v.1, std::cmp::Reverse(v.0)))
            .map(|v| (0.0, v.0));
        let nearest = || {
            gates
                .iter()
                .filter(usable)
                .filter_map(|g| Some((time(g)?, g.id)))
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        best = majority.or_else(|| {
            (me.press.delay < -LOST_S || me.press.exit != 0)
                .then(nearest)
                .flatten()
        });
    }
    // Garder sa sortie, sauf si l'autre fait gagner assez de temps.
    let current = gates
        .iter()
        .filter(usable)
        .find(|g| g.id == me.press.exit)
        .and_then(time);
    let aim = lead.map(|l| l.1);
    let r = &mut rows[i];
    r.press.exit = match (best, current) {
        (Some((t, id)), Some(now)) if t < now * SWITCH.0 - SWITCH.1 => id,
        (_, Some(_)) => r.press.exit,
        (Some((_, id)), None) => id,
        (None, None) => 0,
    };
    r.aim = if r.press.exit == 0 { aim } else { None };
    r.press.knows = knows;
    r.press.blocked = blocked;
}

/// Envoie quelqu'un auprès de chaque personne au sol, si l'on peut encore s'arrêter.
fn help(place: &PressWorld, rows: &mut [Row], tick: u64) {
    let down: Vec<usize> = (0..rows.len())
        .filter(|i| {
            matches!(
                rows[*i].press.stance,
                PressStance::Down | PressStance::Rising
            )
        })
        .collect();
    if down.is_empty() {
        for r in rows.iter_mut() {
            r.press.helping = 0;
        }
        return;
    }
    let ids: Vec<u64> = down.iter().map(|i| rows[*i].id).collect();
    for r in rows.iter_mut() {
        let busy = r.press.state == PressState::Out
            || r.press.force > PRESSED_N
            || r.press.squeeze > HARM_N_M * 0.5;
        if busy || ids.binary_search(&r.press.helping).is_err() {
            r.press.helping = 0;
        }
    }
    let mut taken: Vec<u64> = rows
        .iter()
        .map(|r| r.press.helping)
        .filter(|h| *h != 0)
        .collect();
    taken.sort_unstable();
    for &d in &down {
        if taken.binary_search(&rows[d].id).is_err() && (tick + rows[d].id).is_multiple_of(5) {
            let (at, y) = (rows[d].pos, rows[d].y);
            let mut best: Option<(f32, usize)> = None;
            place.grid.for_each(at, HELP_M, |j| {
                let Some(o) = rows.get(j as usize) else {
                    return;
                };
                let p = &o.press;
                let far = o.pos.distance(at);
                if p.stance == PressStance::Standing
                    // Dehors, on ne retourne pas à l'intérieur.
                    && p.state != PressState::Out
                    && p.helpful
                    && !p.guide
                    && p.helping == 0
                    && p.hurry < 0.9
                    && p.force < PRESSED_N
                    && p.harm < 0.3
                    && far < HELP_M
                    && (o.y - y).abs() < 1.0
                    && best.is_none_or(|b| (far, j as usize) < b)
                {
                    best = Some((far, j as usize));
                }
            });
            if let Some((_, j)) = best {
                rows[j].press.helping = rows[d].id;
            }
        }
    }
    for i in 0..rows.len() {
        let who = rows[i].press.helping;
        if let Ok(k) = ids.binary_search(&who) {
            let at = rows[down[k]].pos;
            let r = &mut rows[i];
            r.press.state = PressState::Helping;
            let near = r.pos.distance(at) < HAND_M;
            r.aim = (!near).then_some(at);
            r.pace = if near { 0.0 } else { r.press.speed };
        }
    }
}

/// Compte ceux qui passent une sortie.
pub(super) fn leave(rows: &mut [Row], gates: &mut [Gate], alarm: Option<&mut NavAlarm>) {
    let Some(alarm) = alarm.filter(|a| a.active) else {
        return;
    };
    for r in rows.iter_mut() {
        if r.press.exit == 0 || r.press.stance != PressStance::Standing {
            continue;
        }
        let Some(g) = gates.iter_mut().find(|g| g.id == r.press.exit) else {
            continue;
        };
        if g.exit.state == ExitState::Open && g.spot.holds(r.pos, r.y, 0.1) {
            g.passed += 1;
            alarm.out += 1;
            let p = &mut r.press;
            p.state = PressState::Out;
            p.exit = 0;
            p.goal = g.exit.rally;
        }
    }
    for (time, share) in alarm.times.iter_mut().zip([0.5, 0.95, 1.0]) {
        if *time == 0.0 && alarm.people > 0 && alarm.out as f32 >= alarm.people as f32 * share {
            *time = alarm.elapsed;
        }
    }
}
