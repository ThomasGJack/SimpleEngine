//! Des sons aux mouvements : chaque son attire la mâchoire, les lèvres et la langue vers sa forme,
//! plus ou moins fort et plus ou moins tôt, et la bouche suit la moyenne de ces attirances. C'est
//! ce qui arrondit les lèvres dès le « s » de « su » (fonctions de dominance, M. Cohen et D.
//! Massaro, « Modeling coarticulation in synthetic visual speech », 1993).
//!
//! « p », « b », « m », « f » et « v » échappent à la moyenne : ils ferment la bouche à coup sûr,
//! car c'est le défaut que l'œil pardonne le moins.

use super::phone::{Kind, Mouth, Phone};
use super::{Language, Reading, Said, read_aloud};

/// Temps que mettent les lèvres à se joindre avant un « p » et à se séparer après (s). La
/// fermeture des lèvres prend 50 à 80 ms dans la parole ordinaire (Löfqvist et Gracco, 1997).
const CLOSE: f32 = 0.055;
const OPEN: f32 = 0.055;
/// Au-delà, un son n'attire plus rien (s).
const REACH: f32 = 0.32;

/// Parole prête à être jouée : chaque son, son début, et le mouvement de la bouche à tout instant.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Speech {
    said: Vec<Said>,
    /// Début de chaque son (s), et fin du dernier.
    starts: Vec<f32>,
}

/// Force avec laquelle `phone` impose sa forme à l'organe `part`.
fn pull(phone: Phone, part: usize) -> f32 {
    let vowel = phone.is_vowel();
    match part {
        Mouth::JAW => match phone.kind() {
            Kind::Vowel => 1.0,
            Kind::Silence => 0.5,
            // « s », « z », « ch », « j » ne se disent que dents presque serrées.
            Kind::Hiss | Kind::Buzz if !matches!(phone, Phone::H | Phone::X) => 1.1,
            _ if phone.closes_lips() => 0.9,
            Kind::Glide => 0.45,
            _ => 0.35,
        },
        Mouth::ROUND | Mouth::SPREAD => match phone {
            Phone::Sh | Phone::Zh | Phone::W | Phone::Hy => 1.0,
            Phone::Rh | Phone::J => 0.6,
            _ if vowel => 1.0,
            Phone::Pause => 0.4,
            // Les autres consonnes laissent les lèvres à leurs voisines.
            _ => 0.12,
        },
        _ => {
            if vowel || phone == Phone::Pause {
                0.45
            } else if phone.mouth().0[part] > 0.05 {
                1.2
            } else {
                0.25
            }
        }
    }
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Speech {
    /// Parole dont les sons se suivent sans trou.
    #[must_use]
    pub fn new(said: Vec<Said>) -> Self {
        let mut t = 0.0;
        let mut starts = Vec::with_capacity(said.len() + 1);
        for s in &said {
            starts.push(t);
            t += s.duration;
        }
        starts.push(t);
        Self { said, starts }
    }

    /// Parole d'un texte ; sans langue, elle est reconnue.
    #[must_use]
    pub fn of(text: &str, language: Option<Language>, speed: f32) -> Self {
        let language = language.unwrap_or_else(|| Language::detect(text));
        Self::from(read_aloud(text, language, speed))
    }

    /// Sons, dans l'ordre.
    #[must_use]
    pub fn said(&self) -> &[Said] {
        &self.said
    }

    /// Chaque son avec son début et sa fin (s).
    pub fn timed(&self) -> impl Iterator<Item = (&Said, f32, f32)> {
        self.said
            .iter()
            .zip(self.starts.windows(2))
            .map(|(s, t)| (s, t[0], t[1]))
    }

    /// Durée totale (s).
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.starts.last().copied().unwrap_or(0.0)
    }

    /// Rang du son dit à l'instant `t`.
    #[must_use]
    pub fn index_at(&self, t: f32) -> Option<usize> {
        if self.said.is_empty() || t < 0.0 || t >= self.duration() {
            return None;
        }
        Some(
            self.starts
                .partition_point(|s| *s <= t)
                .saturating_sub(1)
                .min(self.said.len() - 1),
        )
    }

    /// Quelqu'un parle à l'instant `t` : faux avant, après, et dans les silences de plus de 0,3 s.
    #[must_use]
    pub fn speaking(&self, t: f32) -> bool {
        self.index_at(t).is_some_and(|i| {
            self.said[i].phone != Phone::Pause
                || self.said[i].duration < 0.3 && i > 0 && i + 1 < self.said.len()
        })
    }

    /// Accent à l'instant `t`, de 0 à 1 : une bosse douce de 0,4 s centrée sur chaque voyelle
    /// accentuée.
    #[must_use]
    pub fn accent_at(&self, t: f32) -> f32 {
        self.around(t, 0.25)
            .filter(|(s, ..)| s.accent > 0.0)
            .map(|(s, a, b)| s.accent * smooth(1.0 - ((t - (a + b) * 0.5).abs() / 0.2)))
            .fold(0.0, f32::max)
    }

    /// Sons à moins de `reach` secondes de `t`.
    fn around(&self, t: f32, reach: f32) -> impl Iterator<Item = (&Said, f32, f32)> {
        let from = self
            .starts
            .partition_point(|s| *s <= t - reach)
            .saturating_sub(1);
        let to = self
            .starts
            .partition_point(|s| *s < t + reach)
            .min(self.said.len());
        (from.min(to)..to).map(|i| (&self.said[i], self.starts[i], self.starts[i + 1]))
    }

    /// Forme de la bouche à l'instant `t` (s depuis le début).
    #[must_use]
    pub fn mouth_at(&self, t: f32) -> Mouth {
        if t < -REACH || t > self.duration() + REACH || self.said.is_empty() {
            return Mouth::default();
        }
        let mut sum = [0.0f32; 7];
        let mut weight = [0.0f32; 7];
        // Le silence d'avant et d'après la parole pèse un peu : la bouche y revient.
        let edge = |d: f32| (-(d.max(0.0)) / 0.06).exp() * 0.5;
        let rest = edge(t) + edge(self.duration() - t);
        weight.fill(rest + 1e-5);
        let (mut closed, mut teeth) = (0.0f32, 0.0f32);
        for (s, a, b) in self.around(t, REACH) {
            let half = (b - a) * 0.5;
            let mid = a + half;
            // Un son attire dès avant son début : 60 ms d'élan, un peu moins de traîne.
            let away = (t - mid).abs();
            let slope = if t < mid {
                0.055 + half * 0.55
            } else {
                0.045 + half * 0.55
            };
            let near = (-(away / slope).powi(2)).exp();
            let shape = s.phone.mouth();
            for part in 0..7 {
                let w = pull(s.phone, part) * near;
                sum[part] += w * shape.0[part];
                weight[part] += w;
            }
            let lips = if t < a {
                smooth(1.0 - (a - t) / CLOSE)
            } else {
                // Un « p » ou un « b » éclate avant sa fin : ce sont les lèvres qui se rouvrent.
                let burst = if matches!(s.phone, Phone::P | Phone::B) {
                    a + half * 1.5
                } else {
                    b - 0.012
                };
                smooth(1.0 - (t - burst) / OPEN)
            };
            if s.phone.closes_lips() {
                closed = closed.max(lips);
            } else if matches!(s.phone, Phone::F | Phone::V) {
                teeth = teeth.max(lips);
            }
        }
        let mut out: [f32; 7] = std::array::from_fn(|k| (sum[k] / weight[k]).clamp(0.0, 1.0));
        out[Mouth::CLOSED] = closed;
        out[Mouth::TEETH] = teeth * (1.0 - closed);
        // Un « a » accentué s'ouvre plus qu'un « a » qui passe.
        out[Mouth::JAW] *= 1.0 + 0.2 * self.accent_at(t);
        // Lèvres jointes ou dents posées : la mâchoire remonte avec elles.
        out[Mouth::JAW] *= 1.0 - 0.55 * closed.max(teeth);
        Mouth(out)
    }

    /// Écriture compacte : « son:durée en ms » séparés par des espaces, « ^ » et la force de
    /// l'accent en centièmes, « ' » devant le premier son d'un mot.
    #[must_use]
    pub fn write(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        for s in &self.said {
            if !out.is_empty() {
                out.push(' ');
            }
            if s.word {
                out.push('\'');
            }
            let _ = write!(out, "{}:{}", s.phone.code(), (s.duration * 1000.0).round());
            if s.accent > 0.0 {
                let _ = write!(out, "^{}", (s.accent * 100.0).round());
            }
        }
        out
    }

    /// Lit l'écriture de [`Self::write`].
    ///
    /// # Errors
    /// Dit quel morceau n'est pas un son et quels sons existent.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut said = Vec::new();
        for token in text.split_whitespace() {
            let bad = || {
                let known: Vec<&str> = Phone::ALL.iter().map(|p| p.code()).collect();
                format!(
                    "son « {token} » illisible (forme attendue « a:110 » ou « a:110^50 », sons connus : {})",
                    known.join(" ")
                )
            };
            let word = token.starts_with('\'');
            let body = token.strip_prefix('\'').unwrap_or(token);
            let (code, rest) = body.split_once(':').ok_or_else(bad)?;
            let (ms, accent) = rest.split_once('^').unwrap_or((rest, "0"));
            let ms: f32 = ms.parse().map_err(|_| bad())?;
            let accent: f32 = accent.parse().map_err(|_| bad())?;
            if !(0.0..=60_000.0).contains(&ms) || !(0.0..=100.0).contains(&accent) {
                return Err(bad());
            }
            said.push(Said {
                phone: Phone::from_code(code).ok_or_else(bad)?,
                duration: ms * 1e-3,
                accent: accent * 0.01,
                at: 0,
                word,
            });
        }
        Ok(Self::new(said))
    }
}

impl From<Reading> for Speech {
    fn from(reading: Reading) -> Self {
        Self::new(reading.said)
    }
}
