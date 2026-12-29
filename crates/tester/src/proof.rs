//! Preuve d'un défaut : les mêmes gestes, dans une partie neuve, le montrent encore.

use std::sync::Arc;

use se_core::{ReplayOptions, Session};

use crate::bearings::position;
use crate::defect::{Kind, Suspect};
use crate::error::TesterError;
use crate::explore::free;
use crate::game::{Game, Painter};
use crate::notes::state_of;
use crate::press::Moves;
use crate::progress::Progress;
use crate::watch::{Fate, Lens, Watch};

/// Ce qui prouve un défaut.
pub struct Proof {
    /// Partie à rejouer.
    pub session: Session,
    /// La relecture donne le même état à chaque tick.
    pub replays: bool,
    /// Image au moment du défaut.
    pub picture: Option<Vec<u8>>,
}

/// Rejoue `moves` depuis le départ et dit si ce défaut s'y montre. Le jeu reste à la fin de la
/// partie.
///
/// # Errors
/// Partie impossible à relancer.
pub fn shows(
    game: &mut Game<'_>,
    lens: &Arc<Lens>,
    suspect: &Suspect,
    moves: &Moves,
    record: bool,
) -> Result<bool, TesterError> {
    game.restart()?;
    if record {
        game.record(moves.ticks())?;
    }
    let mut watch = Watch::new(lens.clone(), suspect.player, game);
    let mut died = false;
    let total = moves.ticks();
    game.repeat(moves, |game, heard| {
        let held = game.held();
        let fate = watch.look(game, held, heard);
        // Morts des derniers instants seulement : ce sont celles du défaut.
        if fate != Fate::Alive && game.moves.ticks() + 3 >= total {
            died = true;
        }
    });
    let seen = watch
        .suspects
        .iter()
        .any(|s| s.kind == suspect.kind && s.key == suspect.key);
    Ok(match suspect.kind {
        Kind::Impossible => still_impossible(game, lens, suspect),
        Kind::TooHard => died,
        // Vérifié en se débattant, après l'enregistrement.
        Kind::Stuck => {
            if lens.bearings.restart.is_some() && Progress::read(game).lost() {
                return Ok(false);
            }
            record
                || !free(game, lens, |game, held| {
                    game.play(held, None);
                })
        }
        // Établis par une comparaison de parties, pas par une seule.
        Kind::Trap | Kind::DeadButton | Kind::BadRestart => true,
        _ => seen,
    })
}

fn still_impossible(game: &mut Game<'_>, lens: &Lens, suspect: &Suspect) -> bool {
    let progress = Progress::read(game);
    if progress.wins().iter().any(|(_, on)| *on) {
        return false;
    }
    if !suspect.key.starts_with("objet ") {
        return true;
    }
    let Some(id) = suspect.about else {
        return true;
    };
    // L'objet est toujours là, dans son état de départ.
    let start = game
        .start()
        .entities()
        .iter()
        .find(|e| e.id == id)
        .and_then(|e| e.components.get("Data"))
        .and_then(|d| serde_json::to_string(d).ok());
    let near = lens
        .bearings
        .hero
        .and_then(|h| position(game, h))
        .zip(suspect.place)
        .is_none_or(|(a, b)| (a - b).length() < lens.scenery.size());
    let now = state_of(game, id);
    near && now.as_deref() != Some("absent") && (start.is_none() || now == start)
}

/// Prouve un soupçon, ou l'écarte (`None`). `step` reçoit le nom de chaque étape qui commence.
///
/// # Errors
/// Partie impossible à relancer ou à enregistrer.
pub fn prove(
    game: &mut Game<'_>,
    lens: &Arc<Lens>,
    suspect: &Suspect,
    painter: &mut Option<Painter>,
    step: &dyn Fn(&'static str),
) -> Result<Option<Proof>, TesterError> {
    step("joue la partie");
    let shown = shows(game, lens, suspect, &suspect.moves, true)?;
    let session = game.engine.stop_recording()?;
    if !shown {
        return Ok(None);
    }
    step("prend l'image");
    let picture = painter
        .as_mut()
        .and_then(|paint| paint(&mut game.engine).ok());
    step("cherche une sortie");
    if suspect.kind == Kind::Stuck
        && free(game, lens, |game, held| {
            game.play(held, None);
        })
    {
        return Ok(None);
    }
    step("rejoue la partie enregistrée");
    let replays = game
        .engine
        .replay_session(&session, ReplayOptions::default())
        .is_ok_and(|r| r.identical);
    Ok(Some(Proof {
        session,
        replays,
        picture,
    }))
}
