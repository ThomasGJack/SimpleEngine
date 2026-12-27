//! Visages qui parlent et qui clignent (`se_character`, phase 200) face aux seuils et aux mesures
//! publiés : accord entre le son et les lèvres, lèvres jointes sur p, b et m, clignements.

use se_character::LipSync;
use se_character::face::{Activity, count_blinks};
use se_character::speech::{Language, Phone, Speech, Voice, align, sync, trial_voice};

use super::timed;
use crate::probe::{Ask, Probe, ProbeError, Reading};

/// Voir le module.
#[derive(Debug, Clone, Copy, Default)]
pub struct Faces;

/// Dix phrases pleines de p, b et m, dans les langues du moteur.
const SENTENCES: [(&str, &str); 10] = [
    ("fr", "Papa m'a promis une belle pomme et un bon pain."),
    ("fr", "Maman ne répond jamais avant midi, même en décembre."),
    ("en", "Bob bumped into my lamp and broke the bulb."),
    ("en", "Maybe tomorrow we will climb the map room steps."),
    ("es", "Mi primo Pablo compra pan blanco por la mañana."),
    ("de", "Am Abend bringt Mama immer bunte Blumen mit."),
    ("it", "Il bambino mangia sempre pane e prosciutto."),
    ("pt", "A minha prima comprou um bom livro para mim."),
    ("pl", "Proszę, mam pomysł na bardzo dobry obiad."),
    ("ja", "まいばん ぱんを たべます。"),
];

/// Images par seconde de l'écran qui montre la bouche.
const FPS: f32 = 60.0;

impl Probe for Faces {
    fn name(&self) -> &'static str {
        "faces"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/character/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut out = Vec::new();
        for (name, activity) in [
            ("repos", Activity::Rest),
            ("lecture", Activity::Reading),
            ("parole", Activity::Speaking),
        ] {
            let measure = format!("clignements/{name}");
            if ask.wants(&measure) {
                // Une heure de dix personnes.
                let rate = activity.blinks_per_minute();
                let (seen, ms) = timed(|| {
                    (0..10)
                        .map(|seed| count_blinks(seed, rate, 0.0, 3600.0))
                        .sum::<usize>()
                });
                out.push(Reading::new(measure, seen as f64 / 600.0).costing(ms, "essai"));
            }
        }
        if ask.wants("levres/") {
            let (seen, ms) = timed(speak);
            let seen = seen.map_err(ProbeError::Failed)?;
            for (measure, value) in [
                ("levres/fermees", seen.closed),
                ("levres/son-en-avance", seen.ahead),
                ("levres/son-en-retard", seen.late),
            ] {
                out.push(Reading::new(measure, value).costing(ms, "essai"));
            }
        }
        Ok(out)
    }
}

/// Ce que donnent les dix phrases.
struct Spoken {
    /// Part des p, b, m où une image au moins montre les lèvres jointes (%).
    closed: f64,
    /// Plus grande avance du son sur les lèvres (ms).
    ahead: f64,
    /// Plus grand retard du son sur les lèvres (ms).
    late: f64,
}

/// Chaque phrase est dite par une voix plus lente que le texte ne le prévoit ; la bouche ne connaît que
/// le texte et l'enregistrement.
fn speak() -> Result<Spoken, String> {
    let rate = 24_000;
    let (mut shut, mut all) = (0u32, 0u32);
    let (mut ahead, mut late) = (0.0f32, 0.0f32);
    for (code, text) in SENTENCES {
        let language =
            Language::from_code(code).ok_or_else(|| format!("langue « {code} » absente"))?;
        let truth = Speech::of(text, Some(language), 0.88);
        let voice = trial_voice(&truth, Voice::default(), rate);
        let plan = LipSync::from_text(text, 1.0).in_language(language);
        let said = plan.speech().ok_or("phrase sans aucun son")?.said();
        let lip = LipSync::from_speech(text, &align(said, &voice, rate)?.speech);
        let speech = lip.speech().ok_or("phrase sans aucun son")?;
        let closed = |t: f32| lip.weights_at(t)[3];
        for (sound, start, end) in speech.timed() {
            if !matches!(sound.phone, Phone::P | Phone::B | Phone::M) {
                continue;
            }
            all += 1;
            let first = (start * FPS).ceil() as u32;
            let last = (end * FPS).floor() as u32;
            shut += u32::from((first..=last).any(|k| closed(k as f32 / FPS) > 0.9));
        }
        for gap in sync::offsets(speech, &voice, rate, FPS, closed) {
            late = late.max(gap.sound_late());
            ahead = ahead.max(-gap.sound_late());
        }
    }
    Ok(Spoken {
        closed: 100.0 * f64::from(shut) / f64::from(all.max(1)),
        ahead: 1000.0 * f64::from(ahead),
        late: 1000.0 * f64::from(late),
    })
}
