//! Textes de l'affichage en jeu, tenus à jour à chaque tick dans [`RaceHud`].

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use crate::settings::{RaceGame, RaceMode};
use crate::sim::lap_length;
use crate::state::{Phase, RaceHud, RaceState};
use crate::systems::Row;
use crate::track::Track;

/// Lignes du classement affichées.
pub const STANDING_LINES: usize = 8;

/// `m:ss.cc`.
#[must_use]
pub fn clock_text(seconds: f32) -> String {
    let hundredths = (seconds.max(0.0) * 100.0).round() as u64;
    format!(
        "{}:{:02}.{:02}",
        hundredths / 6000,
        hundredths / 100 % 60,
        hundredths % 100
    )
}

/// Règle du jeu en une ligne, pour le menu.
#[must_use]
pub fn rules_text(game: &RaceGame) -> String {
    let laps = |n: u32| format!("{n} tour{}", if n > 1 { "s" } else { "" });
    let distance = if game.closed {
        laps(game.laps)
    } else {
        "d'un bout à l'autre".to_owned()
    };
    let cars = game.cars.len();
    match game.mode {
        RaceMode::Race if cars > 1 => format!("Course · {distance} · {cars} voitures"),
        RaceMode::Race => format!("Course · {distance}"),
        RaceMode::TimeTrial => format!("Contre la montre · {distance}"),
        RaceMode::Drift => format!("Dérapage · {distance} · le plus de points gagne"),
        RaceMode::Pursuit => format!(
            "Poursuite · échapper à la police pendant {} s",
            game.duration.round()
        ),
        RaceMode::FreeRoam => "Conduite libre".to_owned(),
    }
}

/// Remplit l'affichage de la voiture du joueur local (place 0 de la grille).
pub(crate) fn update_hud(
    world: &mut World,
    entity: Entity,
    game: &RaceGame,
    state: &RaceState,
    track: &Track,
    rows: &[Row],
    go: f32,
) {
    let hud = hud_for(game, state, track, rows, 0, go);
    if world.get::<RaceHud>(entity) != Some(&hud) {
        world.entity_mut(entity).insert(hud);
    }
}

/// Affichage vu par la voiture de la place `slot`.
pub(crate) fn hud_for(
    game: &RaceGame,
    state: &RaceState,
    track: &Track,
    rows: &[Row],
    slot: u32,
    go: f32,
) -> RaceHud {
    let mut hud = RaceHud {
        title: game.title.clone(),
        subtitle: rules_text(game),
        standings: vec![String::new(); STANDING_LINES],
        ..RaceHud::default()
    };
    let Some(me) = rows.iter().find(|r| r.slot == slot) else {
        return hud;
    };
    let p = &me.progress;
    let kmh = (me.speed.abs() * 3.6).round();
    hud.speed = kmh as u32;
    hud.speed_percent = (me.speed.abs() / me.top_speed.max(1.0) * 100.0).clamp(0.0, 100.0);
    hud.speed_max = me.board.speed_max;
    hud.rpm = me.board.rpm;
    hud.rpm_max = me.board.rpm_max;
    hud.rpm_red = me.board.rpm_red;
    hud.gear.clone_from(&me.board.gear);
    let clock = if matches!(state.phase, Phase::Racing | Phase::Finished) {
        // À l'arrivée, le chronomètre du joueur s'arrête sur son temps.
        if p.finish > 0.0 {
            p.finish
        } else if state.phase == Phase::Racing {
            state.clock
        } else {
            0.0
        }
    } else {
        0.0
    };
    hud.time = clock_text(clock);
    let ranked = game.ranked();
    if ranked {
        hud.position = p.rank.to_string();
        hud.of = format!("/ {}", rows.len());
    }
    let laps = game.lap_count();
    let lap_text = if game.closed {
        format!("Tour {} / {laps}", (p.laps + 1).min(laps))
    } else {
        let done = (p.travelled / lap_length(track) * 100.0).clamp(0.0, 100.0);
        format!("Parcours {done:.0} %")
    };
    hud.lap = match game.mode {
        RaceMode::Race | RaceMode::TimeTrial => lap_text,
        RaceMode::Drift => format!("{} points", p.score.round()),
        RaceMode::Pursuit => {
            let left = if state.phase == Phase::Racing {
                game.duration - state.clock
            } else {
                game.duration
            };
            format!("Tenir encore {} s", left.max(0.0).ceil())
        }
        RaceMode::FreeRoam => format!("{:.1} km", p.travelled.max(0.0) / 1000.0),
    };
    if p.best_lap > 0.0 && game.closed {
        hud.best = format!("Meilleur tour {}", clock_text(p.best_lap));
    }
    if ranked {
        let leader = rows.first().map(|r| r.progress.clone());
        for (line, row) in hud.standings.iter_mut().zip(rows) {
            let r = &row.progress;
            let detail = if game.mode == RaceMode::Drift {
                format!("{} pts", r.score.round())
            } else if r.finish > 0.0 {
                clock_text(r.finish)
            } else {
                match &leader {
                    Some(l) if r.rank > 1 && l.finish == 0.0 && state.phase == Phase::Racing => {
                        format!("+{:.0} m", (l.travelled - r.travelled).max(0.0))
                    }
                    _ => String::new(),
                }
            };
            let mark = if row.slot == slot { "›" } else { " " };
            *line = format!("{mark} {}  {}  {detail}", r.rank, row.name)
                .trim_end()
                .to_owned();
        }
    }
    hud.message = match state.phase {
        Phase::Countdown => format!("{:.0}", (game.countdown - state.clock).ceil().max(1.0)),
        Phase::Racing if state.clock < go && game.mode != RaceMode::FreeRoam => {
            "Partez !".to_owned()
        }
        Phase::Racing if !me.down.is_empty() => me.down.to_owned(),
        Phase::Racing if p.wrong > 1.5 => "Contresens".to_owned(),
        Phase::Racing if state.caught > 0.5 => "Dégagez-vous !".to_owned(),
        _ => String::new(),
    };
    if state.phase == Phase::Finished {
        (hud.result, hud.result_detail) = result(game, state, me, rows.len());
    }
    hud
}

fn result(game: &RaceGame, state: &RaceState, me: &Row, count: usize) -> (String, String) {
    let p = &me.progress;
    let best = if p.best_lap > 0.0 && game.closed {
        format!(" · meilleur tour {}", clock_text(p.best_lap))
    } else {
        String::new()
    };
    match game.mode {
        RaceMode::Pursuit if state.escaped => (
            "Échappé !".to_owned(),
            format!(
                "La police a perdu votre trace en {} s",
                game.duration.round()
            ),
        ),
        RaceMode::Pursuit => (
            "Arrêté".to_owned(),
            "Garder de la vitesse et de la place devant soi".to_owned(),
        ),
        RaceMode::Drift => (
            format!("{} points", p.score.round()),
            if count > 1 {
                format!("Place {} sur {count}", p.rank)
            } else {
                "Glisser plus longtemps rapporte plus".to_owned()
            },
        ),
        _ if p.finish == 0.0 => (
            "Course terminée".to_owned(),
            "Pas arrivé à temps cette fois".to_owned(),
        ),
        _ if count == 1 => (clock_text(p.finish), format!("Parcours terminé{best}")),
        _ => (
            match p.rank {
                1 => "Victoire !".to_owned(),
                n => format!("{n}e place"),
            },
            format!("Temps {}{best}", clock_text(p.finish)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_read_like_a_stopwatch() {
        assert_eq!(clock_text(0.0), "0:00.00");
        assert_eq!(clock_text(83.456), "1:23.46");
        assert_eq!(clock_text(59.999), "1:00.00");
    }

    #[test]
    fn rules_fit_each_mode() {
        let mut game = RaceGame::default();
        assert_eq!(rules_text(&game), "Course · 3 tours · 8 voitures");
        game.mode = RaceMode::TimeTrial;
        game.closed = false;
        assert_eq!(rules_text(&game), "Contre la montre · d'un bout à l'autre");
    }
}
