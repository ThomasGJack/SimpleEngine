//! Repérage : quel objet le joueur dirige, et ce que fait chaque bouton. Comme une personne qui
//! prend la manette pour la première fois, le testeur essaie et regarde.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use glam::Vec3;
use se_core::scene_entities;
use se_ecs::{EntityId, Transform, Transform3d};
use se_input::{Binding, InputMap};
use se_script::ScriptActions;

use crate::error::TesterError;
use crate::game::{Game, place};
use crate::press::{Held, MAX_BUTTONS, Press};
use crate::progress::Progress;

/// Durée d'un essai de bouton (ticks).
const PROBE: u32 = 20;
/// Mouvement qui ne doit rien au hasard (m).
const MOVED: f32 = 0.05;
/// Premier frémissement, en mètres : il dit quel objet a répondu d'abord.
const STIRRED: f32 = 0.001;

/// Façon de se diriger.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Drive {
    /// Chaque bouton pousse dans une direction du monde.
    #[default]
    Direct,
    /// Comme une voiture : avancer, reculer, tourner.
    Steered {
        /// Avancer.
        forward: Held,
        /// Reculer ou freiner.
        back: Held,
        /// Tourner à gauche (cap qui augmente autour de Y, ou sens trigonométrique en 2D).
        left: Held,
        /// Tourner à droite.
        right: Held,
        /// Cap du départ : direction prise en avançant.
        heading: Vec3,
    },
}

/// Ce que le testeur a compris des commandes.
#[derive(Debug, Clone, Default)]
pub struct Bearings {
    /// Objet dirigé.
    pub hero: Option<u64>,
    /// Boutons qui poussent, avec le déplacement en une seconde.
    pub movers: Vec<(Held, Vec3)>,
    /// Boutons qui font sauter.
    pub jumps: Vec<Held>,
    /// Bouton qui recommence la partie.
    pub restart: Option<Held>,
    /// Boutons dont l'effet n'a pas encore été vu.
    pub others: Vec<Held>,
    /// Façon de se diriger.
    pub drive: Drive,
    /// Vitesse (m/s).
    pub speed: f32,
    /// Il y a une pesanteur : ce qui monte redescend.
    pub gravity: bool,
    /// Champs qui changent sans que le joueur fasse rien.
    pub clocks: BTreeSet<String>,
    /// Durée d'un tick (s).
    pub step: f32,
}

/// Boutons du jeu : actions d'`input.toml` de tous les contextes, touches lues par les scripts, et
/// points à viser si un script lit la souris.
///
/// # Errors
/// `input.toml` illisible.
pub fn buttons(assets: &Path, low: Vec3, high: Vec3) -> Result<Vec<Press>, TesterError> {
    let mut out = Vec::new();
    let file = assets.join("input.toml");
    if file.exists() {
        let map = InputMap::load(&file).map_err(|e| TesterError::Start(e.to_string()))?;
        let settings = map.settings();
        let names: BTreeSet<&str> = map.actions().collect();
        for name in names {
            let bindings: Vec<&Binding> = map
                .contexts()
                .map(|(c, _)| Some(c))
                .chain([None])
                .flat_map(|c| map.bindings_in(c, name))
                .collect();
            let looks = bindings
                .iter()
                .any(|b| matches!(b, Binding::MouseAxis { .. } | Binding::Wheel(_)));
            if looks {
                // Un quart de tour par seconde à 20 Hz : un regard, pas une toupie.
                let wheel = bindings.iter().any(|b| matches!(b, Binding::Wheel(_)));
                let amount = if wheel {
                    1.0
                } else {
                    settings.stick_speed / 40.0
                };
                out.push(Press::Look(name.to_owned(), amount));
            }
            if !looks || bindings.len() > 1 {
                out.push(Press::Action(name.to_owned()));
            }
        }
    }
    let mut mouse = false;
    let mut keys = BTreeSet::new();
    scan_scripts(&assets.join("scripts"), &mut keys, &mut mouse, 0);
    scan_scripts(&assets.join("resources"), &mut keys, &mut mouse, 0);
    out.extend(keys.into_iter().map(Press::Key));
    if mouse {
        for i in 0..9_u8 {
            let across = f32::from(i % 3) * 0.4 + 0.1;
            let up = f32::from(i / 3) * 0.4 + 0.1;
            out.push(Press::Point([
                low.x + (high.x - low.x) * across,
                low.y + (high.y - low.y) * up,
            ]));
        }
    }
    out.truncate(MAX_BUTTONS);
    Ok(out)
}

/// Touches écrites en toutes lettres dans `input.key_down("…")`.
fn scan_scripts(dir: &Path, keys: &mut BTreeSet<String>, mouse: &mut bool, depth: u8) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|e| e.path()) {
        if path.is_dir() && depth < 6 {
            scan_scripts(&path, keys, mouse, depth + 1);
        }
        if path.extension().is_none_or(|e| e != "luau") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        *mouse |= text.contains("mouse_position");
        for part in text.split("key_down(").skip(1) {
            let mut quotes = part.splitn(3, ['"', '\'']);
            if quotes.next().is_some_and(|before| before.trim().is_empty())
                && let Some(key) = quotes.next()
            {
                keys.insert(key.to_lowercase());
            }
        }
    }
}

type Places = BTreeMap<u64, Vec3>;

fn places(game: &mut Game<'_>) -> Places {
    let engine = &mut game.engine;
    let entities = scene_entities(&mut engine.world, &engine.registry);
    entities
        .into_iter()
        .filter(|e| {
            // La caméra suit le joueur : elle n'est pas lui.
            !["Camera2d", "Camera3d", "UiLabel", "Parent"]
                .iter()
                .any(|c| engine.registry.has(&engine.world, *e, c))
        })
        .filter_map(|e| {
            let id = crate::game::first_id(&engine.world, *engine.world.get::<EntityId>(e)?);
            Some((id, place(&engine.world, e)?))
        })
        .collect()
}

/// Joue `held` pendant [`PROBE`] ticks depuis le départ, après `settle` ticks sans rien toucher,
/// puis relâche autant de temps. Rend les positions au départ de l'essai, à chaque tick.
fn probe(game: &mut Game<'_>, settle: u32, held: &[Held]) -> Result<Vec<Places>, TesterError> {
    game.restart()?;
    leave_menu(game);
    for _ in 0..settle {
        game.play(0, None);
    }
    let mut seen = vec![places(game)];
    for tick in 0..PROBE * 2 {
        let now = if tick < PROBE {
            held.iter().fold(0, |all, h| all | h)
        } else {
            0
        };
        game.play(now, None);
        seen.push(places(game));
    }
    Ok(seen)
}

/// Ferme le menu du départ en cliquant ses boutons dans l'ordre, comme un joueur pressé.
pub fn leave_menu(game: &mut Game<'_>) {
    for turn in 0..12_usize {
        let Some(menu) = game.menu() else {
            return;
        };
        let click = menu.get(turn / 2 % menu.len().max(1)).cloned();
        game.play(0, click);
        for _ in 0..4 {
            game.play(0, None);
        }
    }
}

/// Écart d'un objet entre un essai et la partie où personne ne touche à rien, tick par tick.
fn drift(trial: &[Places], still: &[Places], id: u64) -> Vec<Vec3> {
    trial
        .iter()
        .zip(still)
        .map(|(a, b)| match (a.get(&id), b.get(&id)) {
            (Some(a), Some(b)) => *a - *b,
            _ => Vec3::ZERO,
        })
        .collect()
}

fn active(game: &Game<'_>) -> usize {
    game.buttons().len()
}

/// Repère l'objet dirigé et le rôle de chaque bouton.
///
/// # Errors
/// Partie impossible à relancer.
pub fn find(game: &mut Game<'_>) -> Result<Bearings, TesterError> {
    let settle = 20;
    let step = game.engine.step().as_secs_f32();
    let mut found = Bearings {
        step,
        ..Bearings::default()
    };
    game.restart()?;
    leave_menu(game);
    let first = Progress::read(game);
    let still = probe(game, settle, &[])?;
    let last = Progress::read(game);
    found.clocks = first.differences(&last);
    let count = active(game);
    let bit = |i: usize| 1_u64 << i;
    let mut trials = Vec::with_capacity(count);
    for i in 0..count {
        trials.push(probe(game, settle, &[bit(i)])?);
    }
    // Celui qui répond au plus de boutons ; à égalité, celui qui répond le plus tôt (une étoile
    // attrapée par le panier ne bouge qu'après lui), puis celui qui bouge le plus.
    let ids: BTreeSet<u64> = still[0].keys().copied().collect();
    let score = |id: u64| {
        let reach: Vec<f32> = trials
            .iter()
            .map(|t| {
                drift(t, &still, id)
                    .into_iter()
                    .map(Vec3::length)
                    .fold(0.0, f32::max)
            })
            .collect();
        let answers = reach.iter().filter(|r| **r > MOVED).count();
        let delay: usize = trials
            .iter()
            .filter_map(|t| {
                drift(t, &still, id)
                    .iter()
                    .position(|gap| gap.length() > STIRRED)
            })
            .min()
            .unwrap_or(usize::MAX);
        (answers, delay, reach.iter().sum::<f32>())
    };
    let hero = ids
        .iter()
        .map(|id| (*id, score(*id)))
        .filter(|(_, (answers, _, _))| *answers > 0)
        .max_by(|(_, a), (_, b)| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.total_cmp(&b.2)))
        .map(|(id, _)| id);
    found.hero = hero;
    let Some(hero) = hero else {
        found.others = (0..count).map(bit).collect();
        return Ok(found);
    };
    let seconds = PROBE as f32 * step;
    let mut silent = Vec::new();
    for (i, trial) in trials.iter().enumerate() {
        let path = drift(trial, &still, hero);
        let end = path[PROBE as usize];
        let peak = path.iter().map(|p| p.y).fold(0.0, f32::max);
        let after = path.last().copied().unwrap_or_default();
        let sideways = Vec3::new(end.x, 0.0, end.z).length();
        if peak > 0.2 && sideways < peak * 0.5 && after.y < peak * 0.5 {
            found.jumps.push(bit(i));
            found.gravity = true;
        } else if end.length() > MOVED {
            found.movers.push((bit(i), end / seconds));
        } else {
            silent.push(bit(i));
        }
    }
    found.speed = found
        .movers
        .iter()
        .map(|(_, v)| v.length())
        .fold(0.0, f32::max)
        .max(1.0);
    steering(game, settle, hero, &mut found, &mut silent)?;
    fall(game, hero, &mut found);
    restart_button(game, settle, hero, &mut found, &mut silent)?;
    found.others = silent;
    Ok(found)
}

/// Boutons muets à l'arrêt mais qui font tourner en avançant : une voiture.
fn steering(
    game: &mut Game<'_>,
    settle: u32,
    hero: u64,
    found: &mut Bearings,
    silent: &mut Vec<Held>,
) -> Result<(), TesterError> {
    let Some((forward, push)) = found
        .movers
        .iter()
        .copied()
        .max_by(|a, b| a.1.length().total_cmp(&b.1.length()))
    else {
        return Ok(());
    };
    if silent.is_empty() {
        return Ok(());
    }
    let straight = probe(game, settle, &[forward])?;
    let flat = is_flat(game, hero);
    let mut turns = Vec::new();
    for other in silent.iter().copied() {
        let trial = probe(game, settle, &[forward, other])?;
        let gap = drift(&trial, &straight, hero);
        let end = gap[PROBE as usize];
        let aside = end - end.project_onto_normalized(push.normalize_or_zero());
        if aside.length() > MOVED * 0.4 {
            // Sens du virage : signe de la rotation de l'avant vers l'écart.
            let turn = if flat {
                push.x * aside.y - push.y * aside.x
            } else {
                push.z * aside.x - push.x * aside.z
            };
            turns.push((other, turn));
        }
    }
    let left = turns.iter().find(|(_, t)| *t > 0.0).map(|(b, _)| *b);
    let right = turns.iter().find(|(_, t)| *t < 0.0).map(|(b, _)| *b);
    if let (Some(left), Some(right)) = (left, right) {
        let back = found
            .movers
            .iter()
            .find(|(b, v)| *b != forward && v.dot(push) < 0.0)
            .map_or(0, |(b, _)| *b);
        found.drive = Drive::Steered {
            forward,
            back,
            left,
            right,
            heading: push.normalize_or_zero(),
        };
        silent.retain(|b| *b != left && *b != right);
        // À fond, une voiture va bien plus vite que pendant l'essai.
        for _ in 0..PROBE * 3 {
            game.play(forward, None);
        }
        let from = position(game, hero);
        for _ in 0..PROBE {
            game.play(forward, None);
        }
        if let (Some(a), Some(b)) = (from, position(game, hero)) {
            let speed = (b - a).length() / (PROBE as f32 * found.step);
            // Une sortie de terrain ramène au départ : ce n'est pas une vitesse.
            if speed < 200.0 {
                found.speed = found.speed.max(speed);
            }
        }
    }
    Ok(())
}

/// L'objet dirigé retombe-t-il quand plus rien ne le tient ?
fn fall(game: &Game<'_>, hero: u64, found: &mut Bearings) {
    let world = &game.engine.world;
    let Some(entity) = crate::game::entity(world, hero) else {
        return;
    };
    let registry = &game.engine.registry;
    found.gravity |= registry.has(world, entity, "CharacterController");
    if let Ok(Some(body)) = registry.get(world, entity, "RigidBody") {
        found.gravity |= body
            .get("gravity_scale")
            .and_then(serde_json::Value::as_f64)
            != Some(0.0)
            && found
                .movers
                .iter()
                .all(|(_, v)| v.y.abs() < v.length() * 0.5);
    }
}

/// Bouton qui remet au départ après avoir bougé.
fn restart_button(
    game: &mut Game<'_>,
    settle: u32,
    hero: u64,
    found: &mut Bearings,
    silent: &mut Vec<Held>,
) -> Result<(), TesterError> {
    let Some((mover, _)) = found.movers.first().copied() else {
        return Ok(());
    };
    for button in silent.clone() {
        probe(game, settle, &[])?;
        let home = position(game, hero);
        for _ in 0..PROBE * 2 {
            game.play(mover, None);
        }
        let away = position(game, hero);
        for held in [button, 0, 0, 0] {
            game.play(held, None);
        }
        let back = position(game, hero);
        if let (Some(home), Some(away), Some(back)) = (home, away, back)
            && (away - home).length() > 0.5
            && (back - home).length() < (away - home).length() * 0.3
        {
            found.restart = Some(button);
            silent.retain(|b| *b != button);
            return Ok(());
        }
    }
    Ok(())
}

/// Position de l'objet dirigé.
#[must_use]
pub fn position(game: &Game<'_>, hero: u64) -> Option<Vec3> {
    let world = &game.engine.world;
    place(world, crate::game::entity(world, hero)?)
}

fn is_flat(game: &Game<'_>, hero: u64) -> bool {
    let world = &game.engine.world;
    crate::game::entity(world, hero).is_some_and(|e| {
        world.get::<Transform>(e).is_some() && world.get::<Transform3d>(e).is_none()
    })
}

/// Contexte d'entrées du joueur (« à pied », « en voiture »…).
#[must_use]
pub fn context(game: &Game<'_>) -> Option<String> {
    game.engine
        .world
        .get_resource::<ScriptActions>()?
        .player(1)
        .ok()?
        .context
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_written_in_scripts_become_buttons() {
        let dir = std::env::temp_dir().join(format!("se_tester_keys_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scripts/a")).unwrap();
        std::fs::write(
            dir.join("scripts/a/x.luau"),
            "if input.key_down(\"d\") or input.key_down('Space') then end\ninput.key_down(name)",
        )
        .unwrap();
        std::fs::write(
            dir.join("input.toml"),
            "version = 1\n[actions]\njump = [\"Key:Space\"]\nlook = [\"MouseAxis:X+\"]\n",
        )
        .unwrap();
        let found = buttons(&dir, Vec3::ZERO, Vec3::ONE).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(found.contains(&Press::Action("jump".to_owned())));
        assert!(
            found
                .iter()
                .any(|b| matches!(b, Press::Look(n, _) if n == "look"))
        );
        assert!(found.contains(&Press::Key("d".to_owned())));
        assert!(found.contains(&Press::Key("space".to_owned())));
        assert_eq!(found.len(), 4);
    }
}
