//! Cordes, câbles, chaînes, poulies et ponts suspendus (phase 205) : ce qui se règle et ce qui se
//! voit. Le calcul est dans `se_rope`.

use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::EntityId;
use crate::component::Component;

/// Genre de corde. Masse, raideur, souplesse et résistance viennent de vraies fiches techniques.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RopeKind {
    /// Ficelle de polyester.
    Twine,
    /// Corde de chanvre.
    #[default]
    Rope,
    /// Cordage de polyester à trois torons.
    Polyester,
    /// Câble d'acier.
    SteelCable,
    /// Chaîne d'acier à maillons.
    Chain,
    /// Élastique gainé (sandow).
    Bungee,
    /// Tuyau souple.
    Hose,
}

impl RopeKind {
    /// Toutes les sortes.
    pub const ALL: [Self; 7] = [
        Self::Twine,
        Self::Rope,
        Self::Polyester,
        Self::SteelCable,
        Self::Chain,
        Self::Bungee,
        Self::Hose,
    ];

    /// Nom dans les fichiers.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Twine => "twine",
            Self::Rope => "rope",
            Self::Polyester => "polyester",
            Self::SteelCable => "steel_cable",
            Self::Chain => "chain",
            Self::Bungee => "bungee",
            Self::Hose => "hose",
        }
    }

    /// Nom en clair.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Twine => "ficelle",
            Self::Rope => "corde",
            Self::Polyester => "cordage",
            Self::SteelCable => "câble d'acier",
            Self::Chain => "chaîne",
            Self::Bungee => "élastique",
            Self::Hose => "tuyau",
        }
    }

    /// Diamètre courant (m).
    #[must_use]
    pub fn usual(self) -> f32 {
        match self {
            Self::Twine => 0.002,
            Self::Rope => 0.02,
            Self::Polyester | Self::SteelCable => 0.012,
            Self::Chain => 0.008,
            Self::Bungee => 0.01,
            Self::Hose => 0.025,
        }
    }

    /// Diamètre hors tout pour un diamètre nominal `d` : un maillon est plus large que son fil.
    #[must_use]
    pub fn width(self, d: f32) -> f32 {
        d * if self == Self::Chain { 3.4 } else { 1.0 }
    }
}

/// Corde entre deux points.
///
/// ```json
/// "Rope": { "kind": "steel_cable", "from": 3, "to": 5, "to_anchor": [0, 0.5, 0], "length": 12 }
/// ```
///
/// Un bout sans objet est fixé au monde, sauf s'il est libre (`from_free`, `to_free`).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Rope {
    /// Genre.
    pub kind: RopeKind,
    /// Diamètre (m) ; absent : le plus courant de ce genre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diameter: Option<f32>,
    /// Longueur sans effort (m) ; absente : tendue tout juste entre ses deux bouts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
    /// Objet du premier bout ; absent : la place de la corde elle-même.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<EntityId>,
    /// Attache dans le repère de cet objet (m).
    pub from_anchor: Vec3,
    /// Le premier bout n'est attaché à rien.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_free: bool,
    /// Objet du second bout ; absent : `to_anchor` part de la place de la corde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<EntityId>,
    /// Attache dans le repère de cet objet (m).
    pub to_anchor: Vec3,
    /// Le second bout n'est attaché à rien.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub to_free: bool,
    /// Poulies (`Pulley`) par où elle passe, dans l'ordre.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<EntityId>,
    /// Matière de la bibliothèque ; absente : celle du genre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Frottement ; absent : celui du genre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub friction: Option<f32>,
    /// Treuil au premier bout (m/s) : négatif enroule, positif déroule.
    #[serde(skip_serializing_if = "is_zero")]
    pub winch: f32,
    /// Longueur (m) où le treuil s'arrête en enroulant.
    #[serde(skip_serializing_if = "is_zero")]
    pub winch_min: f32,
    /// Longueur (m) où il s'arrête en déroulant ; zéro : sans limite.
    #[serde(skip_serializing_if = "is_zero")]
    pub winch_max: f32,
    /// Ne casse jamais et ne s'use pas.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unbreakable: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "forme demandée par serde"
)]
fn is_zero(x: &f32) -> bool {
    *x == 0.0
}

/// Poulie : une corde qui passe par elle glisse dans sa gorge.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Pulley {
    /// Rayon à fond de gorge (m).
    pub radius: f32,
    /// Axe, dans le repère de l'objet.
    pub axis: Vec3,
    /// Centre, dans le repère de l'objet (m).
    pub center: Vec3,
    /// Part de l'effort transmise quand la corde fait un demi-tour (0,96 sur roulements).
    pub efficiency: f32,
}

impl Default for Pulley {
    fn default() -> Self {
        Self {
            radius: 0.15,
            axis: Vec3::Z,
            center: Vec3::ZERO,
            efficiency: 0.96,
        }
    }
}

/// Forme d'une corde à l'écran. Écrite par le serveur, seulement quand elle a bougé.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RopeLine {
    /// Points compactés, mesurés depuis la place de l'entité ([`RopeLine::points`]).
    pub shape: String,
    /// Genre et diamètre (m) dessinés.
    pub kind: RopeKind,
    /// Diamètre (m).
    pub diameter: f32,
    /// Diamètre (m) de chaque morceau, quand ils diffèrent (câbles et suspentes d'un pont).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub widths: Vec<f32>,
    /// Part de la tension de rupture (0 à 1), par pas d'un vingtième.
    pub strain: f32,
    /// Part de la section encore entière au point le plus usé, par pas d'un vingtième.
    pub whole: f32,
}

/// État d'une corde ou d'un pont, tenu par le serveur : une partie reprise continue sans secousse.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RopeState {
    /// Points, mesurés depuis la place de l'entité (m).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Vec3>,
    /// Leurs vitesses (m/s).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub velocities: Vec<Vec3>,
    /// Longueur sans effort de chaque brin (m).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rests: Vec<f32>,
    /// Part encore entière de chaque brin ; 0 : coupé.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub wholes: Vec<f32>,
    /// Immobile.
    pub resting: bool,
}

/// Pas de position le plus fin (m).
const FINEST: f32 = 0.0005;
/// Marque d'une coupure entre deux points.
const CUT: i16 = i16::MIN;

impl RopeLine {
    /// Compacte des morceaux de corde (monde, m) mesurés depuis `origin`.
    #[must_use]
    pub fn pack(pieces: &[Vec<DVec3>], origin: DVec3) -> String {
        use base64::Engine as _;
        let near: Vec<Vec<Vec3>> = pieces
            .iter()
            .map(|p| p.iter().map(|p| (*p - origin).as_vec3()).collect())
            .collect();
        let far = near
            .iter()
            .flatten()
            .fold(0.0_f32, |m, p| m.max(p.abs().max_element()));
        let step = (far / 32_000.0).max(FINEST);
        let mut bytes = step.to_le_bytes().to_vec();
        for (i, piece) in near.iter().enumerate() {
            if i > 0 {
                bytes.extend([CUT; 3].iter().flat_map(|c| c.to_le_bytes()));
            }
            for p in piece {
                let q = (*p / step)
                    .round()
                    .clamp(Vec3::splat(-32_000.0), Vec3::splat(32_000.0));
                bytes.extend(q.to_array().iter().flat_map(|c| (*c as i16).to_le_bytes()));
            }
        }
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes)
    }

    /// Morceaux de la corde, mesurés depuis la place de l'entité. Vide si le texte est abîmé.
    #[must_use]
    pub fn points(&self) -> Vec<Vec<Vec3>> {
        use base64::Engine as _;
        let Ok(bytes) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(&self.shape) else {
            return Vec::new();
        };
        let Some((step, rest)) = bytes.split_first_chunk::<4>() else {
            return Vec::new();
        };
        let step = f32::from_le_bytes(*step);
        if !step.is_finite() {
            return Vec::new();
        }
        let mut pieces = vec![Vec::new()];
        for c in rest.as_chunks::<6>().0 {
            let q = [0, 2, 4].map(|k| i16::from_le_bytes([c[k], c[k + 1]]));
            if q == [CUT; 3] {
                pieces.push(Vec::new());
            } else if let Some(piece) = pieces.last_mut() {
                piece.push(Vec3::from_array(q.map(f32::from)) * step);
            }
        }
        pieces.retain(|p| p.len() > 1);
        pieces
    }
}

/// Pont suspendu : deux câbles porteurs sur deux pylônes, des suspentes et un tablier. Sa place est
/// le milieu du tablier au repos ; il va le long de son axe X.
///
/// Seule la portée est obligatoire : les câbles, les suspentes et le tablier se calculent pour la
/// charge prévue. `bridge_create` (MCP) pose aussi les pylônes et les panneaux du tablier.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SuspensionBridge {
    /// Distance entre les pylônes (m).
    pub span: f32,
    /// Largeur du tablier (m).
    pub width: f32,
    /// Flèche des câbles porteurs (m) ; absente : un dixième de la portée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sag: Option<f32>,
    /// Diamètre des câbles porteurs (m) ; absent : calculé pour la charge prévue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cable: Option<f32>,
    /// Écart entre deux suspentes (m) ; absent : calculé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f32>,
    /// Masse du tablier (kg par mètre de pont) ; absente : celle de son genre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_mass: Option<f32>,
    /// Charge prévue (kg par mètre de pont), en plus de son poids ; absente : celle de son genre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load: Option<f32>,
    /// Passerelle de planches pour piétons, au lieu d'un tablier d'acier pour voitures.
    pub planks: bool,
    /// Ne casse jamais.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unbreakable: bool,
    /// Panneaux du tablier, d'un pylône à l'autre : objets cinématiques menés par le pont.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<EntityId>,
}

impl Default for SuspensionBridge {
    fn default() -> Self {
        Self {
            span: 60.0,
            width: 7.0,
            sag: None,
            cable: None,
            spacing: None,
            deck_mass: None,
            load: None,
            planks: false,
            unbreakable: false,
            panels: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_travels_as_a_short_text() {
        let origin = DVec3::new(50_000.0, 10.0, -3.0);
        let pieces = vec![
            (0..20)
                .map(|i| origin + DVec3::new(i as f64 * 0.7, -0.013 * i as f64, 0.2))
                .collect::<Vec<_>>(),
            vec![origin, origin + DVec3::Y],
        ];
        let line = RopeLine {
            shape: RopeLine::pack(&pieces, origin),
            ..RopeLine::default()
        };
        assert!(line.shape.len() < 200);
        let back = line.points();
        assert_eq!(back.len(), 2);
        for (a, b) in pieces.iter().flatten().zip(back.iter().flatten()) {
            assert!((*a - origin).as_vec3().distance(*b) < 0.001);
        }
    }

    #[test]
    fn a_damaged_line_draws_nothing() {
        for text in ["", "abc", "!!!", "AAAA"] {
            let line = RopeLine {
                shape: text.to_owned(),
                ..RopeLine::default()
            };
            assert!(line.points().is_empty());
        }
    }
}
