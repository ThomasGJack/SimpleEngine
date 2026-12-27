//! Les huit émotions : quels muscles chacune fait bouger, de combien elle rougit ou pâlit le visage,
//! et comment elle monte et retombe.
//!
//! Recettes : unités d'action du Facial Action Coding System (Ekman, Friesen et Hager, 2002) pour
//! la joie, la tristesse, la peur, la colère, la surprise et le dégoût ; regard baissé, sourire
//! retenu, tête inclinée et rougeur pour la gêne (D. Keltner, 1995) ; paupières lourdes et coins
//! des lèvres tombants pour la fatigue (T. Sundelin et coll., 2013).

use serde::{Deserialize, Serialize};

use super::muscles::Muscle;

/// Émotion de base ; les autres en sont des mélanges (voir [`read_emotions`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emotion {
    /// Joie.
    #[serde(rename = "joie")]
    Joy,
    /// Tristesse.
    #[serde(rename = "tristesse")]
    Sadness,
    /// Peur.
    #[serde(rename = "peur")]
    Fear,
    /// Colère.
    #[serde(rename = "colere")]
    Anger,
    /// Surprise.
    #[serde(rename = "surprise")]
    Surprise,
    /// Dégoût.
    #[serde(rename = "degout")]
    Disgust,
    /// Gêne.
    #[serde(rename = "gene")]
    Shame,
    /// Fatigue.
    #[serde(rename = "fatigue")]
    Tired,
}

/// Ce qu'une émotion fait au visage.
#[derive(Debug, Clone, Copy)]
pub struct Recipe {
    /// Muscles d'un côté ou du milieu, et leur force ; un muscle du côté gauche vaut pour les deux.
    pub muscles: &'static [(Muscle, f32)],
    /// Sang au visage : 1 rouge, -1 pâle.
    pub blood: f32,
    /// Tête penchée en avant (+) ou en arrière (-), et sur le côté (degrés).
    pub head: [f32; 2],
    /// Regard vers le bas (-) ou le haut (+), et écarté de ce qu'on regarde (degrés).
    pub gaze: [f32; 2],
    /// Montée, durée et retombée habituelles (s). Les expressions spontanées durent de 0,5 à 4 s,
    /// la surprise moins de 1 s (Ekman, « Emotions Revealed », 2003).
    pub timing: [f32; 3],
}

impl Emotion {
    /// Toutes les émotions.
    pub const ALL: [Self; 8] = [
        Self::Joy,
        Self::Sadness,
        Self::Fear,
        Self::Anger,
        Self::Surprise,
        Self::Disgust,
        Self::Shame,
        Self::Tired,
    ];

    /// Nom dans les fichiers (« colere »).
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Joy => "joie",
            Self::Sadness => "tristesse",
            Self::Fear => "peur",
            Self::Anger => "colere",
            Self::Surprise => "surprise",
            Self::Disgust => "degout",
            Self::Shame => "gene",
            Self::Tired => "fatigue",
        }
    }

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Joy => "Joie",
            Self::Sadness => "Tristesse",
            Self::Fear => "Peur",
            Self::Anger => "Colère",
            Self::Surprise => "Surprise",
            Self::Disgust => "Dégoût",
            Self::Shame => "Gêne",
            Self::Tired => "Fatigue",
        }
    }

    /// Ce que l'émotion fait au visage.
    #[must_use]
    pub fn recipe(self) -> Recipe {
        use Muscle as M;
        match self {
            Self::Joy => Recipe {
                muscles: &[
                    (M::SmileL, 0.85),
                    (M::CheekL, 0.75),
                    (M::SquintL, 0.25),
                    (M::Part, 0.45),
                    (M::UpperLip, 0.12),
                ],
                blood: 0.15,
                head: [-3.0, 0.0],
                gaze: [0.0, 0.0],
                timing: [0.45, 2.5, 1.2],
            },
            Self::Sadness => Recipe {
                muscles: &[
                    (M::InnerBrowL, 1.0),
                    (M::LowBrowL, 0.30),
                    (M::CornersDown, 0.85),
                    (M::Chin, 0.45),
                    (M::BlinkL, 0.16),
                    (M::CheekL, 0.12),
                ],
                blood: 0.1,
                head: [9.0, 3.0],
                gaze: [-10.0, 2.0],
                timing: [1.2, 4.0, 2.5],
            },
            Self::Fear => Recipe {
                muscles: &[
                    (M::InnerBrowL, 0.95),
                    (M::OuterBrowL, 0.55),
                    (M::LowBrowL, 0.45),
                    (M::WideL, 1.0),
                    (M::SquintL, 0.15),
                    (M::Stretch, 0.75),
                    (M::Part, 0.6),
                    (M::LowerLip, 0.35),
                    (M::Jaw, 0.10),
                    (M::Neck, 0.8),
                    (M::Nostrils, 0.4),
                ],
                blood: -0.8,
                head: [-5.0, 0.0],
                gaze: [0.0, 0.0],
                timing: [0.2, 2.0, 1.5],
            },
            Self::Anger => Recipe {
                muscles: &[
                    (M::LowBrowL, 1.0),
                    (M::WideL, 0.45),
                    (M::SquintL, 0.75),
                    (M::Press, 0.65),
                    (M::Chin, 0.35),
                    (M::Nostrils, 0.85),
                    (M::NoseL, 0.15),
                    (M::CornersDown, 0.25),
                    (M::Neck, 0.3),
                ],
                blood: 0.75,
                head: [5.0, 0.0],
                gaze: [0.0, 0.0],
                timing: [0.4, 3.0, 2.0],
            },
            Self::Surprise => Recipe {
                muscles: &[
                    (M::InnerBrowL, 1.0),
                    (M::OuterBrowL, 1.0),
                    (M::WideL, 0.8),
                    (M::Jaw, 0.42),
                    (M::Part, 0.3),
                ],
                blood: 0.0,
                head: [-4.0, 0.0],
                gaze: [0.0, 0.0],
                timing: [0.12, 0.8, 0.6],
            },
            Self::Disgust => Recipe {
                muscles: &[
                    (M::NoseL, 1.0),
                    (M::UpperLip, 0.8),
                    (M::LowBrowL, 0.45),
                    (M::SquintL, 0.45),
                    (M::CheekL, 0.25),
                    (M::CornersDown, 0.45),
                    (M::Chin, 0.4),
                    (M::LowerLip, 0.15),
                ],
                blood: -0.2,
                head: [-5.0, -4.0],
                gaze: [-3.0, 5.0],
                timing: [0.35, 2.0, 1.2],
            },
            Self::Shame => Recipe {
                muscles: &[
                    (M::SmileL, 0.32),
                    (M::Press, 0.55),
                    (M::InnerBrowL, 0.45),
                    (M::BlinkL, 0.18),
                    (M::Chin, 0.25),
                ],
                blood: 1.0,
                head: [11.0, 7.0],
                gaze: [-14.0, 12.0],
                timing: [0.7, 3.5, 2.5],
            },
            Self::Tired => Recipe {
                muscles: &[
                    (M::BlinkL, 0.48),
                    (M::CornersDown, 0.3),
                    (M::InnerBrowL, 0.2),
                    (M::Part, 0.2),
                    (M::Jaw, 0.03),
                ],
                blood: -0.35,
                head: [8.0, 4.0],
                gaze: [-8.0, 0.0],
                timing: [2.0, 8.0, 3.0],
            },
        }
    }
}

/// Mots qui nomment une émotion ou un mélange, sans accent, par début de mot.
const NAMES: &[(&str, &[(Emotion, f32)])] = &[
    (
        "joie joyeu heureu content gai rire souri amuse joy happ glad cheer smil",
        &[(Emotion::Joy, 0.9)],
    ),
    (
        "trist peine chagrin pleur malheur sad sorrow cry",
        &[(Emotion::Sadness, 0.9)],
    ),
    (
        "peur effray terrifi craint panique fear afraid scar terrif",
        &[(Emotion::Fear, 0.9)],
    ),
    (
        "coler fach furi enerv rage anger angry mad",
        &[(Emotion::Anger, 0.9)],
    ),
    (
        "surpri etonn stupef amaz astonish",
        &[(Emotion::Surprise, 0.9)],
    ),
    (
        "degout ecoeur repugn disgust gross",
        &[(Emotion::Disgust, 0.9)],
    ),
    (
        "gene honte embarras timid shame embarrass shy",
        &[(Emotion::Shame, 0.9)],
    ),
    (
        "fatigu epuis las tired exhaust sleep",
        &[(Emotion::Tired, 0.9)],
    ),
    (
        "regret remord desol excus sorry remorse",
        &[(Emotion::Sadness, 0.6), (Emotion::Shame, 0.6)],
    ),
    (
        "mepri dedain contempt scorn",
        &[(Emotion::Disgust, 0.45), (Emotion::Anger, 0.3)],
    ),
    (
        "inquiet anxi souci stress worr nervous",
        &[(Emotion::Fear, 0.45), (Emotion::Sadness, 0.3)],
    ),
    ("fier fiert proud pride", &[(Emotion::Joy, 0.5)]),
    (
        "decu decept disappoint",
        &[(Emotion::Sadness, 0.6), (Emotion::Surprise, 0.15)],
    ),
    (
        "jalou jealous envi",
        &[(Emotion::Anger, 0.45), (Emotion::Sadness, 0.35)],
    ),
    (
        "soulag relie",
        &[(Emotion::Joy, 0.45), (Emotion::Tired, 0.25)],
    ),
    ("ennu bore", &[(Emotion::Tired, 0.5)]),
    (
        "amour amoureu tendre love tender",
        &[(Emotion::Joy, 0.5), (Emotion::Shame, 0.15)],
    ),
    ("neutre calme serein neutral calm", &[]),
];

/// Mots qui dosent.
const DOSES: &[(&str, f32)] = &[
    ("tres", 1.15),
    ("fort", 1.15),
    ("grand", 1.15),
    ("extrem", 1.25),
    ("very", 1.15),
    ("peu", 0.5),
    ("leger", 0.5),
    ("petit", 0.5),
    ("slight", 0.5),
    ("little", 0.5),
];

/// Lettres sans accent, en minuscules.
pub(crate) fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' | 'ì' => 'i',
            'ô' | 'ö' | 'ó' | 'õ' | 'ò' => 'o',
            'û' | 'ü' | 'ù' | 'ú' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            '’' => '\'',
            c => c,
        })
        .collect::<String>()
        .replace('œ', "oe")
}

/// Étape d'une indication de jeu : les émotions à montrer ensemble.
pub type Step = Vec<(Emotion, f32)>;

/// Lit une indication de jeu en français ou en anglais : « avec colère puis regrette », « un peu
/// triste », « joie et surprise ». Une étape par « puis ».
///
/// # Errors
/// Un mot d'émotion inconnu : la liste de ceux qui existent.
pub fn read_emotions(text: &str) -> Result<Vec<Step>, String> {
    let text = plain(text)
        .replace(" ensuite", " puis ")
        .replace(" then ", " puis ")
        .replace("->", " puis ");
    let mut steps = Vec::new();
    for part in text.split(" puis ") {
        let mut step: Step = Vec::new();
        let mut dose = 1.0;
        let mut known = false;
        for word in part
            .split(|c: char| !c.is_alphabetic())
            .filter(|w| !w.is_empty())
        {
            if let Some((_, d)) = DOSES.iter().find(|(w, _)| word.starts_with(w)) {
                dose = *d;
                continue;
            }
            let found = NAMES
                .iter()
                .find(|(all, _)| all.split(' ').any(|root| word.starts_with(root)));
            if let Some((_, mix)) = found {
                known = true;
                for (emotion, strength) in *mix {
                    let s = (strength * dose).min(1.0);
                    match step.iter_mut().find(|(e, _)| e == emotion) {
                        Some((_, old)) => *old = old.max(s),
                        None => step.push((*emotion, s)),
                    }
                }
                dose = 1.0;
            }
        }
        if !known {
            return Err(format!(
                "aucune émotion reconnue dans « {} » ; émotions : {} ; mélanges : regret, inquiétude, mépris, \
                 fierté, déception, jalousie, soulagement, ennui, tendresse, neutre",
                part.trim(),
                Emotion::ALL.map(Emotion::key).join(", ")
            ));
        }
        steps.push(step);
    }
    Ok(steps)
}
