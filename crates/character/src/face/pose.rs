//! Le visage d'un instant : émotions, parole, regard et réglages réunis en une forme par muscle.

use super::component::Expression;
use super::emotion::Emotion;
use super::gaze::{Activity, blink_at, wander};
use super::muscles::{MUSCLES, Muscle};
use crate::speech::sync::LIPS_LEAD;
use crate::speech::{Mouth, Speech};

/// Part de `bouche_ouverte` qu'utilise la parole : la forme va jusqu'au bâillement (45 mm), alors
/// qu'un « a » ordinaire ouvre les lèvres de 10 à 15 mm.
const TALK_JAW: f32 = 0.40;

/// Ce qu'il faut savoir pour dessiner un visage.
#[derive(Debug, Clone, Copy, Default)]
pub struct FaceAsk<'a> {
    /// Instant du monde (s).
    pub now: f64,
    /// Un nombre par personne : elles ne clignent pas ensemble.
    pub seed: u32,
    /// Ce qu'elle ressent.
    pub expression: Option<&'a Expression>,
    /// Ce qu'elle dit, et où elle en est (s).
    pub speech: Option<(&'a Speech, f32)>,
    /// La phrase est une question.
    pub asks: bool,
    /// Humeur de fond ajoutée aux émotions (vie des PNJ).
    pub mood: [f32; 8],
    /// Elle regarde quelqu'un.
    pub someone: bool,
    /// Bouche d'une simple enveloppe sonore, dans l'ordre de [`crate::MOUTH_MORPHS`], quand il n'y a
    /// pas de texte.
    pub mouth: Option<[f32; 5]>,
    /// Muscles lus par Miroir : ils remplacent les autres.
    pub capture: &'a [(Muscle, f32)],
    /// Image arrêtée (aperçu, portrait) : ni clignement, ni regard qui erre.
    pub still: bool,
}

/// Visage à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FacePose {
    /// Poids de chaque muscle, dans l'ordre de [`super::FACE_MORPHS`].
    pub weights: [f32; MUSCLES],
    /// Rotation de la tête (degrés) : en avant, vers sa gauche, penchée.
    pub head: [f32; 3],
    /// Écart du regard autour de sa cible (degrés, vers sa gauche et vers le haut).
    pub gaze: [f32; 2],
    /// Sang au visage, -1 pâle à 1 rouge.
    pub blood: f32,
}

impl Default for FacePose {
    fn default() -> Self {
        Self {
            weights: [0.0; MUSCLES],
            head: [0.0; 3],
            gaze: [0.0; 2],
            blood: 0.0,
        }
    }
}

/// Muscles gardés à dix mètres : la mâchoire, le sourire, les sourcils et les yeux fermés.
const FAR: [Muscle; 9] = [
    Muscle::Jaw,
    Muscle::SmileL,
    Muscle::SmileR,
    Muscle::LowBrowL,
    Muscle::LowBrowR,
    Muscle::InnerBrowL,
    Muscle::InnerBrowR,
    Muscle::BlinkL,
    Muscle::BlinkR,
];

/// En dessous de cette distance (m), tous les muscles bougent.
pub const NEAR_FACE: f32 = 4.0;
/// Au-delà de cette distance (m), plus aucun.
pub const FAR_FACE: f32 = 25.0;

impl FacePose {
    /// Poids d'un muscle.
    #[must_use]
    pub fn get(&self, muscle: Muscle) -> f32 {
        self.weights[muscle as usize]
    }

    fn add(&mut self, muscle: Muscle, value: f32) {
        let m = muscle as usize;
        self.weights[m] += value;
        // Un muscle du côté gauche vaut pour les deux.
        if let Some(right) = mirror(muscle) {
            self.weights[right as usize] += value;
        }
    }

    fn raise(&mut self, muscle: Muscle, value: f32) {
        for m in [Some(muscle), mirror(muscle)].into_iter().flatten() {
            let w = &mut self.weights[m as usize];
            *w = w.max(value);
        }
    }

    /// Visage entier à l'instant demandé.
    #[must_use]
    pub fn at(ask: &FaceAsk) -> Self {
        let mut out = Self::default();
        let mut levels = ask.mood;
        if let Some(e) = ask.expression {
            for (l, v) in levels.iter_mut().zip(e.levels(ask.now)) {
                *l = l.max(v);
            }
            out.blood = e.blood(ask.now);
        }
        let speaking = ask.speech.is_some_and(|(s, t)| s.speaking(t));
        let chosen = ask.expression.map_or(Activity::Auto, |e| e.activity);
        let activity = match chosen {
            Activity::Auto if speaking => Activity::Speaking,
            Activity::Auto => Activity::Rest,
            a => a,
        };

        // Émotions. Plusieurs fortes à la fois se partagent le visage au lieu de l'écraser.
        let sum: f32 = levels.iter().sum();
        let share = if sum > 1.2 { 1.2 / sum } else { 1.0 };
        for (emotion, level) in Emotion::ALL.into_iter().zip(levels) {
            if level <= 0.0 {
                continue;
            }
            let recipe = emotion.recipe();
            let level = level * share;
            for (muscle, force) in recipe.muscles {
                out.add(*muscle, force * level);
            }
            out.head[0] += recipe.head[0] * level;
            out.head[2] += recipe.head[1] * level;
            out.gaze[1] += recipe.gaze[0] * level;
            out.gaze[0] += recipe.gaze[1] * level;
        }
        // Un sourire n'est jamais tout à fait égal des deux côtés.
        let side = 0.94 + 0.06 * super::gaze::dice(ask.seed, 0, 9);
        out.weights[Muscle::SmileR as usize] *= side;
        if let Some(e) = ask.expression {
            for (name, value) in &e.muscles {
                for m in Muscle::named(name) {
                    out.weights[m as usize] += value;
                }
            }
        }
        out.oppose();
        if let Some((speech, t)) = ask.speech {
            out.talk(speech, t, ask.asks);
        }
        if let Some([jaw, round, spread, closed, teeth]) = ask.mouth {
            out.add(Muscle::Jaw, jaw * TALK_JAW);
            out.add(Muscle::Round, round);
            out.add(Muscle::Stretch, spread * 0.55);
            out.raise(Muscle::Press, closed);
            out.add(Muscle::Teeth, teeth);
        }
        if !ask.still {
            out.eyes(ask, activity, levels[Emotion::Tired as usize]);
            out.breathe(ask);
        }
        for (muscle, value) in ask.capture {
            out.weights[*muscle as usize] = *value;
        }
        out.finish();
        out
    }

    /// Un muscle et son contraire ne tirent pas tous les deux à fond.
    fn oppose(&mut self) {
        for (a, b) in [
            (Muscle::SmileL, Muscle::CornersDown),
            (Muscle::SmileR, Muscle::CornersDown),
            (Muscle::WideL, Muscle::BlinkL),
            (Muscle::WideR, Muscle::BlinkR),
            (Muscle::Part, Muscle::Press),
        ] {
            let both = self.get(a).min(self.get(b));
            self.weights[a as usize] -= both * 0.5;
            self.weights[b as usize] -= both * 0.5;
        }
    }

    /// Pose la parole sur la bouche : elle prend le dessus sur l'émotion, sauf aux coins des lèvres.
    fn talk(&mut self, speech: &Speech, t: f32, asks: bool) {
        let mouth = speech.mouth_at(t + LIPS_LEAD).0;
        let near = |d: f32| super::gaze::ease(1.0 - d.max(0.0) / 0.25);
        let on = near(-t).min(near(t - speech.duration()));
        for (muscle, keep) in [
            (Muscle::Jaw, 0.25),
            (Muscle::Press, 0.15),
            (Muscle::Part, 0.35),
            (Muscle::Stretch, 0.4),
            (Muscle::Chin, 0.5),
            (Muscle::UpperLip, 0.7),
            (Muscle::LowerLip, 0.6),
            (Muscle::CornersDown, 0.8),
            (Muscle::SmileL, 0.75),
            (Muscle::SmileR, 0.75),
        ] {
            self.weights[muscle as usize] *= 1.0 - (1.0 - keep) * on;
        }
        let closed = mouth[Mouth::CLOSED].max(mouth[Mouth::TEETH]);
        // Lèvres jointes : ce que l'émotion écarte se referme aussi.
        for muscle in [
            Muscle::Jaw,
            Muscle::Part,
            Muscle::UpperLip,
            Muscle::LowerLip,
        ] {
            self.weights[muscle as usize] *= 1.0 - mouth[Mouth::CLOSED];
        }
        self.add(Muscle::Jaw, mouth[Mouth::JAW] * TALK_JAW);
        self.add(
            Muscle::Part,
            mouth[Mouth::JAW].min(0.4) * 0.5 * (1.0 - closed),
        );
        self.add(Muscle::Round, mouth[Mouth::ROUND]);
        self.add(Muscle::Stretch, mouth[Mouth::SPREAD] * 0.55);
        self.raise(Muscle::Press, mouth[Mouth::CLOSED]);
        self.add(Muscle::Teeth, mouth[Mouth::TEETH]);
        self.add(Muscle::TongueUp, mouth[Mouth::TONGUE_UP]);
        self.add(Muscle::TongueFront, mouth[Mouth::TONGUE_FRONT]);
        // L'accent du mot : sourcils qui se lèvent, tête qui plonge de 2 à 3 degrés.
        let accent = speech.accent_at(t);
        self.add(Muscle::InnerBrowL, accent * 0.22);
        self.add(Muscle::OuterBrowL, accent * 0.28);
        self.head[0] += accent * 2.6;
        if asks {
            let end = super::gaze::ease((t - speech.duration() + 1.1) / 0.5) * on;
            self.add(Muscle::InnerBrowL, end * 0.35);
            self.add(Muscle::OuterBrowL, end * 0.35);
            self.head[0] -= end * 3.0;
        }
    }

    /// Clignements, petites saccades, paupières qui suivent le regard.
    fn eyes(&mut self, ask: &FaceAsk, activity: Activity, tired: f32) {
        let drift = wander(ask.seed, activity, ask.someone, ask.now);
        self.gaze[0] += drift[0];
        self.gaze[1] += drift[1];
        if activity == Activity::Reading {
            self.gaze[1] -= 18.0;
            self.head[0] += 6.0;
        }
        let blink = blink_at(ask.seed, activity.blinks_per_minute(), 1.0 + tired, ask.now);
        self.raise(Muscle::BlinkL, blink);
    }

    /// Un visage vivant n'est jamais tout à fait immobile.
    fn breathe(&mut self, ask: &FaceAsk) {
        let phase = f64::from(super::gaze::dice(ask.seed, 0, 11)) * 50.0;
        let wave =
            |period: f64| (((ask.now + phase) / period) * std::f64::consts::TAU).sin() as f32;
        self.head[0] += 0.5 * wave(4.3) + 0.3 * wave(2.7);
        self.head[1] += 0.7 * wave(6.1);
        self.head[2] += 0.5 * wave(7.9);
    }

    /// Bornes et commandes qui se déduisent des autres.
    fn finish(&mut self) {
        for w in &mut self.weights {
            *w = w.clamp(0.0, 1.0);
        }
        self.weights[Muscle::Seal as usize] = self.get(Muscle::Press) * self.get(Muscle::Jaw);
        let bulge = |w: f32| 4.0 * w * (1.0 - w);
        self.weights[Muscle::BulgeL as usize] = bulge(self.get(Muscle::BlinkL));
        self.weights[Muscle::BulgeR as usize] = bulge(self.get(Muscle::BlinkR));
    }

    /// Paupières qui accompagnent des yeux tournés de `pitch` degrés vers le haut.
    pub fn follow_lids(&mut self, pitch: f32) {
        let down = (-pitch / 30.0).clamp(0.0, 1.0) * 0.45;
        let up = (pitch / 25.0).clamp(0.0, 1.0) * 0.5;
        for (blink, wide) in [
            (Muscle::BlinkL, Muscle::WideL),
            (Muscle::BlinkR, Muscle::WideR),
        ] {
            let b = &mut self.weights[blink as usize];
            *b = down + *b * (1.0 - down);
            let w = &mut self.weights[wide as usize];
            *w = w.max(up);
        }
        self.finish();
    }

    /// Allège le visage selon sa distance (m) : tout de près, quatre mouvements à dix mètres, rien au
    /// loin. Le passage est progressif, pour qu'aucun muscle ne saute.
    pub fn simplify(&mut self, distance: f32) {
        if distance <= NEAR_FACE {
            return;
        }
        let fine = (1.0 - (distance - NEAR_FACE) / 2.0).clamp(0.0, 1.0);
        let rough = ((FAR_FACE - distance) / 5.0).clamp(0.0, 1.0);
        // Sans le mouvement des lèvres, la mâchoire se ferme d'elle-même sur « p », « b » et « m ».
        self.weights[Muscle::Jaw as usize] *= 1.0 - self.get(Muscle::Press) * (1.0 - fine);
        for m in Muscle::ALL {
            let part = if FAR.contains(m) { rough } else { fine };
            self.weights[*m as usize] *= part;
        }
    }
}

/// Le même muscle de l'autre côté.
fn mirror(muscle: Muscle) -> Option<Muscle> {
    use Muscle as M;
    Some(match muscle {
        M::InnerBrowL => M::InnerBrowR,
        M::OuterBrowL => M::OuterBrowR,
        M::LowBrowL => M::LowBrowR,
        M::WideL => M::WideR,
        M::CheekL => M::CheekR,
        M::SquintL => M::SquintR,
        M::NoseL => M::NoseR,
        M::SmileL => M::SmileR,
        M::BlinkL => M::BlinkR,
        _ => return None,
    })
}
