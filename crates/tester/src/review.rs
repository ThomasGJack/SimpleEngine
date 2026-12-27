//! Ce qui ne se voit qu'en comparant beaucoup de parties : objectifs impossibles, pièges,
//! difficulté, boutons sans effet, partie mal recommencée.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use se_core::world_fingerprint;
use se_ui::UiFlow;

use crate::defect::{Kind, Suspect};
use crate::error::TesterError;
use crate::game::Game;
use crate::notes::{Notes, Zone};
use crate::player::{Pilot, Player};
use crate::press::{Held, Moves, Press};
use crate::progress::{Fact, Progress};
use crate::scenery::Thing;
use crate::watch::Lens;

/// Essais visant un objet avant de le dire hors d'atteinte.
pub const TRIES: u32 = 40;
/// Écart (m) en dessous duquel un objet a été presque atteint.
const ALMOST: f32 = 0.5;

fn suspect(
    kind: Kind,
    key: impl Into<String>,
    moves: Moves,
    what: String,
    cause: String,
) -> Suspect {
    Suspect {
        kind,
        key: key.into(),
        place: None,
        about: None,
        what,
        cause,
        moves,
        player: Player::Quest,
    }
}

/// Familles d'objets dont au moins un a servi, avec ceux qui n'ont jamais servi.
fn unsolved<'l>(lens: &'l Lens, notes: &Notes) -> Vec<(Vec<&'l Thing>, Vec<&'l Thing>)> {
    let mut families: BTreeMap<String, Vec<&Thing>> = BTreeMap::new();
    for thing in lens
        .scenery
        .things
        .iter()
        .filter(|t| t.invites() && Some(t.id) != lens.bearings.hero)
    {
        families.entry(thing.family()).or_default().push(thing);
    }
    families
        .into_values()
        .filter_map(|family| {
            let (done, left): (Vec<&Thing>, Vec<&Thing>) = family
                .into_iter()
                .partition(|t| notes.things.get(&t.id).is_some_and(|n| n.changed));
            // Un seul objet qui réagit peut être un hasard ; deux font une règle.
            (done.len() >= 2 && !left.is_empty()).then_some((done, left))
        })
        .collect()
}

/// Objets à essayer encore avant de conclure.
#[must_use]
pub fn doubts(lens: &Lens, notes: &Notes) -> Vec<u64> {
    let stuck_at = |family: &[&Thing]| {
        // Des objets à prendre dans l'ordre : seul le premier qui manque compte.
        let mut ranks: Vec<(i64, u64)> = family
            .iter()
            .filter_map(|t| t.rank().map(|r| (r, t.id)))
            .collect();
        ranks.sort_unstable();
        ranks.first().map(|(_, id)| *id)
    };
    let mut out = Vec::new();
    for (done, left) in unsolved(lens, notes) {
        if ordered(&done, &left) {
            out.extend(stuck_at(&left));
        } else {
            out.extend(left.iter().map(|t| t.id));
        }
    }
    out
}

/// Tous ceux qui ont servi portent un plus petit numéro que tous les autres.
fn ordered(done: &[&Thing], left: &[&Thing]) -> bool {
    let ranks =
        |things: &[&Thing]| -> Option<Vec<i64>> { things.iter().map(|t| t.rank()).collect() };
    match (ranks(done), ranks(left)) {
        (Some(done), Some(left)) if left.len() > 1 => done.iter().max() < left.iter().min(),
        _ => false,
    }
}

/// Objectifs que personne n'a remplis malgré beaucoup d'essais.
#[must_use]
pub fn impossible(lens: &Lens, notes: &Notes) -> Vec<Suspect> {
    let mut out = Vec::new();
    let doubts: BTreeSet<u64> = doubts(lens, notes).into_iter().collect();
    for (done, left) in unsolved(lens, notes) {
        // Distance à laquelle les autres ont réagi.
        let touch = done
            .iter()
            .filter_map(|t| notes.things.get(&t.id)?.nearest)
            .fold(0.0, f32::max);
        for thing in left.iter().filter(|t| doubts.contains(&t.id)) {
            let Some(tried) = notes.things.get(&thing.id).filter(|t| t.times >= TRIES) else {
                continue;
            };
            let nearest = tried.nearest.unwrap_or(f32::MAX);
            // Presque touché : c'est peut-être seulement difficile, il faut plus d'essais.
            let close = nearest > touch + 0.1 && nearest <= touch + ALMOST;
            if close && tried.times < TRIES * 3 {
                continue;
            }
            let (what, cause) = if nearest <= touch + 0.1 {
                (
                    format!(
                        "« {} » ne réagit pas : le joueur le touche, et rien ne se passe.",
                        thing.name
                    ),
                    format!(
                        "Ses réglages (script, Data) diffèrent de ceux de « {} », qui marche.",
                        done[0].name
                    ),
                )
            } else {
                (
                    format!(
                        "« {} » est hors d'atteinte : en {} essais, le joueur s'en approche au mieux à {nearest:.1} m.",
                        thing.name, tried.times
                    ),
                    "Il est trop haut, trop loin, ou enfermé dans le décor.".to_owned(),
                )
            };
            let mut found = suspect(
                Kind::Impossible,
                format!("objet {}", thing.name),
                tried.closest.clone(),
                what,
                cause,
            );
            found.about = Some(thing.id);
            found.place = Some(thing.place);
            out.push(found);
        }
    }
    if out.is_empty() && doubts.is_empty() {
        out.extend(unfinished(notes));
    }
    out
}

/// Tout a servi, mais il manque des objets pour finir le compte, ou la victoire ne vient jamais.
fn unfinished(notes: &Notes) -> Option<Suspect> {
    let full = notes.tallies.values().all(|b| b.done >= b.wanted);
    if !full {
        // Le total ne peut être atteint que si quelque chose a déjà fait avancer le compte.
        let (label, best) = notes
            .tallies
            .iter()
            .find(|(_, b)| b.done < b.wanted && b.done > 0)?;
        let solved = notes.things.values().filter(|t| t.changed).count();
        // Assez d'objets ont servi, même si ce n'est jamais dans la même partie : le compte est
        // faisable, il est seulement long.
        if (solved as i64) < best.done.max(2) || solved as i64 >= best.wanted {
            return None;
        }
        let mut found = suspect(
            Kind::Impossible,
            format!("compte {label}"),
            best.moves.clone(),
            format!(
                "L'objectif {} sur {} n'est jamais atteint : le compte s'arrête à {}.",
                best.wanted, best.wanted, best.done
            ),
            "Il n'y a pas assez d'objets dans la scène, ou l'un d'eux n'est pas compté.".to_owned(),
        );
        found.about = Some(*label);
        found.place = best.place;
        return Some(found);
    }
    let best = notes.tallies.values().max_by_key(|b| b.wanted)?;
    if notes.wins.is_empty() || notes.wins.values().any(|w| *w) {
        return None;
    }
    let (id, field) = notes.wins.keys().next()?;
    let mut found = suspect(
        Kind::Impossible,
        "victoire",
        best.moves.clone(),
        format!(
            "La partie ne se gagne jamais : tout est ramassé ({} sur {}), et rien ne se passe.",
            best.done, best.wanted
        ),
        format!("La condition de victoire (« {field} ») n'est jamais remplie."),
    );
    found.about = Some(*id);
    found.place = best.place;
    Some(found)
}

/// Zones d'où l'on ne revient pas : petites, visitées longtemps, sans mort pour en sortir.
#[must_use]
pub fn traps(lens: &Lens, notes: &Notes, home: Zone) -> Vec<(Suspect, BTreeSet<Zone>)> {
    let seen: BTreeSet<Zone> = notes
        .zones
        .iter()
        .filter(|(_, t)| t.ticks > 0)
        .map(|(z, _)| *z)
        .collect();
    let mut back: BTreeMap<Zone, Vec<Zone>> = BTreeMap::new();
    let mut around: BTreeMap<Zone, Vec<Zone>> = BTreeMap::new();
    for (a, b) in &notes.ways {
        back.entry(*b).or_default().push(*a);
        around.entry(*a).or_default().push(*b);
        around.entry(*b).or_default().push(*a);
    }
    let reach = |from: Zone, links: &BTreeMap<Zone, Vec<Zone>>, within: Option<&BTreeSet<Zone>>| {
        let mut found = BTreeSet::from([from]);
        let mut queue = VecDeque::from([from]);
        while let Some(zone) = queue.pop_front() {
            for next in links.get(&zone).into_iter().flatten() {
                if within.is_none_or(|w| w.contains(next)) && found.insert(*next) {
                    queue.push_back(*next);
                }
            }
        }
        found
    };
    let home = reach(home, &back, None);
    let mut lost: BTreeSet<Zone> = seen.difference(&home).copied().collect();
    let second = (1.0 / lens.bearings.step) as u64;
    let mut out = Vec::new();
    while let Some(zone) = lost.first().copied() {
        let part = reach(zone, &around, Some(&lost));
        lost.retain(|z| !part.contains(z));
        let traffic: Vec<_> = part.iter().filter_map(|z| notes.zones.get(z)).collect();
        let ticks: u64 = traffic.iter().map(|t| t.ticks).sum();
        let deaths: u32 = traffic.iter().map(|t| t.deaths).sum();
        if ticks < second * 15 || deaths > 0 || part.len() * 4 > seen.len() {
            continue;
        }
        let Some((busiest, moves)) = part
            .iter()
            .max_by_key(|z| notes.visits(**z))
            .and_then(|z| Some((*z, notes.path_to(*z)?.clone())))
        else {
            continue;
        };
        let mut found = suspect(
            Kind::Trap,
            format!("{:?}", part.first().map(|z| z.cell)),
            moves,
            "Le joueur entre dans cet endroit et n'en ressort jamais.".to_owned(),
            "Les bords sont trop hauts pour sauter, et rien ne ramène le joueur au départ."
                .to_owned(),
        );
        found.place = Some(busiest.center(notes.zone_size));
        found.player = Player::Clumsy;
        out.push((found, part));
    }
    out
}

/// Niveau que tout le monde perd, alors que le précédent se passe bien.
#[must_use]
pub fn too_hard(notes: &Notes) -> Vec<Suspect> {
    let mut out = Vec::new();
    for ((id, field, number), stage) in &notes.stages {
        let before = notes.stages.get(&(*id, field.clone(), number - 1));
        let easy = before.is_some_and(|b| b.passed >= 4 && b.passed * 2 >= b.deaths);
        if easy && stage.deaths >= 10 && stage.passed == 0 {
            let mut found = suspect(
                Kind::TooHard,
                format!("{field} {number}"),
                stage.moves.clone(),
                format!(
                    "La difficulté monte trop vite : personne ne passe « {field} {number} » ({} échecs), alors que le précédent se réussit.",
                    stage.deaths
                ),
                "Un réglage change trop d'un coup entre ces deux niveaux (temps, vitesse, nombre d'ennemis).".to_owned(),
            );
            found.place = stage.place;
            out.push(found);
        }
    }
    out
}

/// Le nom apparaît-il dans un script ou un écran du jeu ?
fn mentioned(dir: &Path, word: &str, depth: u8) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .any(|path| {
            if path.is_dir() {
                return depth < 8 && mentioned(&path, word, depth + 1);
            }
            let text = path
                .extension()
                .is_some_and(|e| e == "luau" || e == "seui" || e == "sescene");
            text && std::fs::read_to_string(&path).is_ok_and(|t| t.contains(word))
        })
}

/// État du jeu après `moves`, puis `held` pendant trois ticks.
fn effect(game: &mut Game<'_>, moves: &Moves, held: Held) -> Result<(u64, usize), TesterError> {
    game.restart()?;
    game.repeat(moves, |_, _| {});
    let mut sounds = 0;
    for tick in 0..12 {
        sounds += game
            .play(if tick < 3 { held } else { 0 }, None)
            .sounds
            .len();
    }
    let screen = game
        .engine
        .world
        .get_non_send::<UiFlow>()
        .map_or(0, |f| f.stack().len());
    let print = world_fingerprint(&mut game.engine.world, &game.engine.registry)?;
    Ok((print.total, sounds + screen * 1000))
}

/// Bouton d'`input.toml` que rien ne lit et qui ne change rien, nulle part.
///
/// # Errors
/// Partie impossible à relancer.
pub fn dead_button(
    game: &mut Game<'_>,
    lens: &Lens,
    button: Held,
    places: &[Moves],
) -> Result<Option<Suspect>, TesterError> {
    let index = button.trailing_zeros() as usize;
    let Some(Press::Action(name)) = game.buttons().get(index).cloned() else {
        return Ok(None);
    };
    if mentioned(&lens.assets, &name, 0) {
        return Ok(None);
    }
    for moves in places {
        if effect(game, moves, button)? != effect(game, moves, 0)? {
            return Ok(None);
        }
    }
    let mut moves = places.last().cloned().unwrap_or_default();
    for _ in 0..3 {
        moves.push(button, None);
    }
    Ok(Some(suspect(
        Kind::DeadButton,
        name.clone(),
        moves,
        format!("Le bouton « {name} » est prévu dans les commandes, mais ne fait rien."),
        "Aucun script ne lit cette action : elle a peut-être changé de nom.".to_owned(),
    )))
}

/// Champs qui gardent un record exprès.
fn kept_on_purpose(field: &str) -> bool {
    let field = field.to_lowercase();
    [
        "best", "record", "meilleur", "high", "unlock", "option", "start",
    ]
    .iter()
    .any(|w| field.contains(w))
}

/// Après avoir avancé puis recommencé, ce qui n'est pas revenu comme au départ.
///
/// # Errors
/// Partie impossible à relancer.
pub fn bad_restart(
    game: &mut Game<'_>,
    lens: &Lens,
    moves: &Moves,
) -> Result<Option<Suspect>, TesterError> {
    let Some(restart) = lens.bearings.restart else {
        return Ok(None);
    };
    game.restart()?;
    crate::bearings::leave_menu(game);
    for _ in 0..20 {
        game.play(0, None);
    }
    let fresh = Progress::read(game);
    game.restart()?;
    game.repeat(moves, |_, _| {});
    let before = Progress::read(game);
    for tick in 0..20 {
        game.play(if tick < 2 { restart } else { 0 }, None);
    }
    let after = Progress::read(game);
    let name = |game: &mut Game<'_>, id: u64| {
        se_ecs::find_entity(&mut game.engine.world, se_ecs::EntityId(id)).map_or_else(
            || format!("objet {id}"),
            |e| crate::game::name_of(&game.engine.world, e),
        )
    };
    // Ce que la partie avait changé, et que « recommencer » n'a pas remis.
    let mut left = Vec::new();
    for ((id, field), fact) in &before.facts {
        let first = fresh.facts.get(&(*id, field.clone()));
        let now = after.facts.get(&(*id, field.clone()));
        let step = matches!(fact, Fact::Flag(_) | Fact::Count(_) | Fact::Word(_));
        if step
            && first.is_some()
            && first != Some(fact)
            && now == Some(fact)
            && !kept_on_purpose(field)
            && !lens.bearings.clocks.contains(&format!("{id}.{field}"))
        {
            left.push((*id, field.clone()));
        }
    }
    let gone: Vec<u64> = lens
        .scenery
        .things
        .iter()
        .filter(|t| t.invites())
        .map(|t| t.id)
        .filter(|id| se_ecs::find_entity(&mut game.engine.world, se_ecs::EntityId(*id)).is_none())
        .collect();
    if left.is_empty() && gone.is_empty() {
        return Ok(None);
    }
    let mut names: Vec<String> = Vec::new();
    for id in left.iter().map(|(id, _)| *id).chain(gone.iter().copied()) {
        let n = lens
            .scenery
            .thing(id)
            .map_or_else(|| name(game, id), |t| t.name.clone());
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let shown = names
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join("», « ");
    let fields: BTreeSet<&str> = left.iter().map(|(_, f)| f.as_str()).collect();
    let cause = if fields.is_empty() {
        "Ces objets ont été supprimés, et rien ne les recrée.".to_owned()
    } else {
        format!(
            "Le script qui recommence la partie ne remet pas {}.",
            fields.into_iter().collect::<Vec<_>>().join(", ")
        )
    };
    let mut full = moves.clone();
    for tick in 0..20 {
        full.push(if tick < 2 { restart } else { 0 }, None);
    }
    let mut found = suspect(
        Kind::BadRestart,
        "recommencer",
        full,
        format!(
            "Recommencer la partie ne remet pas tout au départ : « {shown} » reste comme avant."
        ),
        cause,
    );
    found.about = left.first().map(|(id, _)| *id).or(gone.first().copied());
    Ok(Some(found))
}

/// Depuis `moves`, douze joueurs essaient de sortir de `part`. Vrai si aucun n'y arrive.
///
/// # Errors
/// Partie impossible à relancer.
pub fn no_way_out(
    game: &mut Game<'_>,
    lens: &std::sync::Arc<Lens>,
    moves: &Moves,
    part: &BTreeSet<Zone>,
    size: f32,
) -> Result<bool, TesterError> {
    let Some(hero) = lens.bearings.hero else {
        return Ok(false);
    };
    let home = lens
        .scenery
        .thing(hero)
        .map(|t| t.place)
        .unwrap_or_default();
    let notes = Notes::new(size);
    for turn in 0..12_u64 {
        game.restart()?;
        game.repeat(moves, |_, _| {});
        let who = Player::ALL[turn as usize % Player::ALL.len()];
        let mut pilot = Pilot::new(who, lens.clone(), 1000 + turn);
        for tick in 0..(15.0 / lens.bearings.step) as u32 {
            let Some(at) = crate::bearings::position(game, hero) else {
                return Ok(false);
            };
            if tick % 100 == 0 && turn % 2 == 0 {
                pilot.aim(home, None);
            }
            // Un pas dehors ne suffit pas : on peut y sauter et retomber dedans.
            let zone = Zone::of(at, size, 0);
            let far = part
                .iter()
                .all(|z| (0..3).map(|i| (z.cell[i] - zone.cell[i]).abs()).max() > Some(2));
            if far {
                return Ok(false);
            }
            let mut held = pilot.decide(game, &notes, Some(at));
            if let Some(restart) = lens.bearings.restart {
                held &= !restart;
            }
            game.play(held, None);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bearings::Bearings;
    use crate::notes::Tried;
    use crate::scenery::Scenery;
    use glam::Vec3;

    fn lens(count: u64) -> Lens {
        let things = (1..=count)
            .map(|id| Thing {
                id,
                name: format!("pièce {id}"),
                place: Vec3::new(id as f32, 0.0, 0.0),
                half: Some(Vec3::ONE),
                core: None,
                look: "p.png".to_owned(),
                solid: None,
                sensor: false,
                loose: false,
                script: Some("piece.luau".to_owned()),
                data: true,
            })
            .collect();
        let scenery = Scenery {
            things,
            flat: true,
            ..Scenery::default()
        };
        let bearings = Bearings {
            step: 0.05,
            ..Bearings::default()
        };
        Lens::new(Path::new("rien"), bearings, scenery, |_| true)
    }

    fn tried(changed: bool, nearest: f32) -> Tried {
        Tried {
            times: TRIES,
            nearest: Some(nearest),
            changed,
            ..Tried::default()
        }
    }

    #[test]
    fn only_the_first_missing_step_of_a_sequence_is_blamed() {
        let lens = lens(5);
        let mut notes = Notes::new(1.0);
        for id in 1..=5 {
            notes.things.insert(id, tried(id <= 2, 0.5));
        }
        let found = impossible(&lens, &notes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].about, Some(3));
        // Dans le désordre, chaque objet hors d'atteinte est un défaut.
        notes.things.insert(5, tried(true, 0.5));
        notes.things.insert(4, tried(false, 3.0));
        assert_eq!(impossible(&lens, &notes).len(), 2);
    }

    #[test]
    fn a_pit_is_a_trap_but_the_way_forward_is_not() {
        let lens = lens(1);
        let mut notes = Notes::new(1.0);
        let zone = |x: i32| Zone {
            scene: 0,
            cell: [x, 0, 0],
        };
        let mut moves = Moves::default();
        moves.push(1, None);
        for x in 0..12 {
            notes.zones.entry(zone(x)).or_default().ticks = 400;
            notes.keep(zone(x), 0, &moves, 0);
            if x > 0 {
                notes.ways.insert((zone(x - 1), zone(x)));
                if x < 11 {
                    notes.ways.insert((zone(x), zone(x - 1)));
                }
            }
        }
        let found = traps(&lens, &notes, zone(0));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, BTreeSet::from([zone(11)]));
        // On en meurt et on revient : ce n'est pas un piège.
        notes.zones.entry(zone(11)).or_default().deaths = 1;
        assert!(traps(&lens, &notes, zone(0)).is_empty());
    }

    #[test]
    fn a_wall_after_an_easy_level_is_too_hard() {
        let mut notes = Notes::new(1.0);
        let stage = |deaths, passed| crate::notes::Stage {
            entered: deaths + passed,
            deaths,
            passed,
            ..Default::default()
        };
        let key = |n| (1, "tour".to_owned(), n);
        notes.stages.insert(key(1), stage(4, 12));
        notes.stages.insert(key(2), stage(12, 0));
        assert_eq!(too_hard(&notes).len(), 1);
        notes.stages.insert(key(2), stage(12, 1));
        assert!(too_hard(&notes).is_empty());
    }
}
