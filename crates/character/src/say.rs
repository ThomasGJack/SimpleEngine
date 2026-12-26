//! Faire dire une réplique à un personnage : la bouche et le visage suivent le texte tout seuls.

use se_core::{FixedStep, Tick};
use se_ecs::entity::Entity;
use se_ecs::world::World;

use crate::face::{Expression, Feeling, read_emotions, tone_of};
use crate::speech::Language;
use crate::{Character, LipSync};

/// Réplique à dire. Seul le texte est obligatoire : la langue et le ton se lisent dedans.
#[derive(Debug, Clone, Default)]
pub struct Line<'a> {
    /// Ce que dit le personnage.
    pub text: &'a str,
    /// Langue ; `None` : reconnue d'après le texte.
    pub language: Option<Language>,
    /// Jeu demandé (« avec colère puis regrette ») ; `None` : d'après les mots, phrase par phrase.
    pub tone: Option<&'a str>,
    /// Débit (1 : conversation) ; 0 vaut 1.
    pub speed: f32,
}

impl<'a> Line<'a> {
    /// Réplique dont la langue et le ton se lisent dans le texte.
    #[must_use]
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    /// Bouche et visage de la réplique dite à l'instant `now` du monde (s), par quelqu'un dont le
    /// visage est déjà `before`.
    ///
    /// # Errors
    /// Aucune émotion reconnue dans `tone` ; le message liste celles qui existent.
    pub fn perform(&self, before: Expression, now: f64) -> Result<(LipSync, Expression), String> {
        let mut lip = LipSync::from_text(self.text, self.speed);
        if let Some(language) = self.language {
            lip = lip.in_language(language);
        }
        lip.start = now;
        let face = express(&lip, self.tone, before, now)?;
        Ok((lip, face))
    }
}

/// Visage de quelqu'un qui dit `lip` à l'instant `now` : le jeu demandé par `tone`, ou celui des mots.
///
/// # Errors
/// Aucune émotion reconnue dans `tone`.
pub fn express(
    lip: &LipSync,
    tone: Option<&str>,
    mut face: Expression,
    now: f64,
) -> Result<Expression, String> {
    if let Some(tone) = tone.filter(|t| !t.trim().is_empty()) {
        face.play(&read_emotions(tone)?, now, lip.duration());
        return Ok(face);
    }
    let Some(speech) = lip.speech() else {
        return Ok(face);
    };
    let sentences = tone_of(&lip.text, lip.language());
    let letters = lip.text.chars().count().max(1) as f32;
    // Début de chaque phrase : celui de son premier son. Des sons calés sur une voix ne savent pas
    // de quel signe ils viennent : la place dans le texte donne alors l'instant.
    let placed = speech.said().iter().any(|s| s.at > 0);
    let at = |place: usize| {
        if !placed {
            return speech.duration() * place as f32 / letters;
        }
        (speech.timed())
            .find(|(said, ..)| said.word && said.at as usize >= place)
            .map_or_else(|| speech.duration(), |(_, start, _)| start)
    };
    for (k, sentence) in sentences.iter().enumerate() {
        let start = at(sentence.at);
        let end = (sentences.get(k + 1)).map_or_else(|| lip.duration(), |next| at(next.at));
        for (emotion, strength) in &sentence.step {
            let [rise, _, fall] = emotion.recipe().timing;
            let length = (end - start).max(0.6);
            let rise = rise.min(length * 0.4);
            face.feel(
                Feeling {
                    emotion: *emotion,
                    strength: *strength,
                    start: now + f64::from(start),
                    rise,
                    hold: Some(length - rise + 0.4),
                    fall,
                },
                now,
            );
        }
    }
    Ok(face)
}

/// Instant du monde (s) : celui sur lequel se calent bouche, émotions et clignements.
#[must_use]
pub fn world_time(world: &World) -> f64 {
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let step = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    tick as f64 * f64::from(step)
}

/// Fait dire `line` à une entité, si c'est un [`Character`]. Renvoie la durée de la réplique (s), ou
/// `None` pour une entité sans visage.
///
/// # Errors
/// Voir [`Line::perform`].
pub fn say(world: &mut World, entity: Entity, line: &Line<'_>) -> Result<Option<f32>, String> {
    if world.get::<Character>(entity).is_none() {
        return Ok(None);
    }
    let before = world.get::<Expression>(entity).cloned().unwrap_or_default();
    let (lip, face) = line.perform(before, world_time(world))?;
    let length = lip.duration();
    world.entity_mut(entity).insert((lip, face));
    Ok(Some(length))
}
