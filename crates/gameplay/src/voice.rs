//! Une réplique se voit sur le visage de celui qui la dit : bouche et émotion suivent le texte
//! (phase 200). Rien à animer, dans les dialogues écrits comme dans ceux d'une IA.

use se_character::{Character, Expression, Line, LipSync, world_time};
use se_ecs::EntityId;

use crate::error::{GameResult, GameplayError};
use crate::tx::{GameComponent, Tx};

impl GameComponent for Character {
    const NAME: &'static str = "Character";
}

impl GameComponent for LipSync {
    const NAME: &'static str = "LipSync";
}

impl GameComponent for Expression {
    const NAME: &'static str = "Expression";
}

/// Fait dire `text` à `id` avec le jeu `tone` (ou celui des mots). Renvoie la durée de la réplique
/// (s) ; `None` pour quelqu'un sans visage articulé, qui parle alors par le texte seul.
pub(crate) fn speak(
    tx: &mut Tx<'_>,
    id: EntityId,
    text: &str,
    tone: Option<&str>,
) -> GameResult<Option<f32>> {
    // Une clé de traduction (« forge.bonjour ») ne se dit pas.
    let key = !text.contains(char::is_whitespace)
        && (text.trim_end_matches(['.', '!', '?', '…'])).contains(['.', '_']);
    if key {
        return Ok(None);
    }
    let line = Line {
        tone,
        ..Line::new(text)
    };
    let before = tx.get::<Expression>(id)?.unwrap_or_default();
    let (lip, face) = line
        .perform(before, world_time(tx.world()))
        .map_err(GameplayError::refused)?;
    if tx.get::<Character>(id)?.is_none() {
        return Ok(None);
    }
    let seconds = lip.duration();
    tx.set(id, lip)?;
    tx.set(id, face)?;
    Ok(Some(seconds))
}
