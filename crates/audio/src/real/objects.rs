//! Objets réels frappés en laboratoire : le calcul est jugé contre leurs notes publiées.

use std::sync::LazyLock;

use glam::Vec3;
use se_matter::Library;
use serde::{Deserialize, Serialize};

use crate::AudioError;
use crate::contact::{Mode, Outline, Partial, RATE, Rendered, SoundBody, Strike, Substance};

const DATA: &str = include_str!("../../data/objets_mesures.toml");

/// Un objet réel, ses dimensions et ce qu'on a mesuré quand il sonne.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeasuredObject {
    /// Nom court, pour les outils.
    pub id: String,
    /// Nom.
    pub name: String,
    /// Matériau de la bibliothèque.
    pub material: String,
    /// Côtés d'une plaque ou d'un bloc (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
    /// Rayon, hauteur et paroi d'un récipient (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// Hauteur (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// Paroi (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<f32>,
    /// Module d'Young publié avec la mesure (GPa).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub young: Option<f32>,
    /// Coefficient de Poisson publié.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poisson: Option<f32>,
    /// Masse volumique publiée (kg/m³).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f32>,
    /// A servi à régler une constante du calcul : ne compte pas comme preuve.
    #[serde(default)]
    pub tuned: bool,
    /// Premières hauteurs qui ont servi à retrouver ses dimensions.
    #[serde(default)]
    pub fitted: usize,
    /// Article et tableau.
    pub source: String,
    /// Conditions de la mesure.
    pub note: String,
    /// Notes : hauteur (Hz), puis extinction de l'amplitude (1/s) si elle est publiée.
    pub notes: Vec<Vec<f32>>,
}

/// Une note mesurée et celle du calcul.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct NoteCheck {
    /// Hauteur mesurée (Hz).
    pub measured_hz: f32,
    /// Hauteur calculée (Hz).
    pub computed_hz: f32,
    /// Écart (%).
    pub pitch_percent: f32,
    /// Temps mesuré pour perdre 60 dB (s).
    pub measured_t60: Option<f32>,
    /// Temps calculé (s).
    pub computed_t60: f32,
    /// Écart (%).
    pub duration_percent: Option<f32>,
    /// La hauteur a servi à retrouver les dimensions : elle ne prouve rien.
    pub fitted: bool,
}

/// Un objet jugé.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ObjectCheck {
    /// Objet et mesures d'origine.
    pub object: MeasuredObject,
    /// Note par note.
    pub notes: Vec<NoteCheck>,
    /// Écart de hauteur moyen, sans les notes qui ont servi (%).
    pub pitch_percent: f32,
    /// Écart de durée moyen (%).
    pub duration_percent: Option<f32>,
}

static OBJECTS: LazyLock<Result<Vec<MeasuredObject>, String>> = LazyLock::new(|| {
    #[derive(Deserialize)]
    struct File {
        object: Vec<MeasuredObject>,
    }
    toml::from_str::<File>(DATA)
        .map(|f| f.object)
        .map_err(|e| e.to_string())
});

/// Tous les objets mesurés.
///
/// # Errors
/// Fichier de données illisible.
pub fn measured_objects() -> Result<&'static [MeasuredObject], AudioError> {
    OBJECTS
        .as_deref()
        .map_err(|e| AudioError::Limit(format!("objets mesurés illisibles : {e}")))
}

impl MeasuredObject {
    /// L'objet tel que le calcul le voit.
    ///
    /// # Errors
    /// Matière inconnue ou dimensions absentes.
    pub fn body(&self, library: &Library) -> Result<SoundBody, AudioError> {
        let missing = |what: &str| AudioError::Limit(format!("« {} » : {what}", self.id));
        let material = library
            .material(&self.material)
            .map_err(|e| missing(&e.to_string()))?;
        let mut s = Substance::of(material).ok_or_else(|| missing("matière qui ne vibre pas"))?;
        s.young = self.young.map_or(s.young, |e| e * 1e9);
        s.poisson = self.poisson.unwrap_or(s.poisson);
        s.density = self.density.unwrap_or(s.density);
        let outline = match (self.size, self.radius, self.height) {
            (Some(size), ..) => Outline::Box(Vec3::from(size)),
            (None, Some(radius), Some(height)) => Outline::Tube(radius, height),
            (None, Some(radius), None) => Outline::Ball(radius),
            _ => return Err(missing("dimensions absentes (size, ou radius et height)")),
        };
        let mass = match (outline, self.wall) {
            (Outline::Tube(r, h), Some(t)) => {
                s.density * std::f32::consts::PI * r * t * (2.0 * h + r)
            }
            _ => s.density * outline.volume(),
        };
        Ok(SoundBody::new(s, outline, Some(mass), self.wall))
    }
}

/// Juge le calcul contre un objet mesuré.
///
/// # Errors
/// Voir [`MeasuredObject::body`].
pub fn check_object(object: &MeasuredObject) -> Result<ObjectCheck, AudioError> {
    let library = Library::builtin().map_err(|e| AudioError::Limit(e.to_string()))?;
    let modes = object.body(library)?.all_modes();
    Ok(judge(object, &modes))
}

/// Chaque note mesurée répond à une seule note calculée, dans l'ordre des hauteurs : celui qui
/// rend l'écart total le plus petit.
pub(super) fn judge(object: &MeasuredObject, modes: &[Mode]) -> ObjectCheck {
    let (n, m) = (object.notes.len(), modes.len());
    let hz = |i: usize| object.notes[i].first().copied().unwrap_or(1.0);
    let far = |i: usize, j: usize| (modes[j].hz / hz(i)).ln().abs();
    // Meilleur total des notes i.. avec les modes j..
    let mut best = vec![vec![f32::INFINITY; m + 1]; n + 1];
    best[n].fill(0.0);
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            best[i][j] = best[i][j + 1].min(far(i, j) + best[i + 1][j + 1]);
        }
    }
    let mut notes = Vec::with_capacity(n);
    let mut j = 0;
    for i in 0..n {
        while j < m && best[i][j] == best[i][j + 1] {
            j += 1;
        }
        let Some(mode) = modes.get(j) else { break };
        j += 1;
        let measured_t60 = object.notes[i].get(1).map(|d| 1000.0_f32.ln() / d);
        notes.push(NoteCheck {
            measured_hz: hz(i),
            computed_hz: mode.hz,
            pitch_percent: 100.0 * (mode.hz / hz(i) - 1.0),
            measured_t60,
            computed_t60: mode.t60(),
            duration_percent: measured_t60.map(|t| 100.0 * (mode.t60() / t - 1.0)),
            fitted: i < object.fitted,
        });
    }
    let mean = |v: Vec<f32>| {
        (!v.is_empty()).then(|| v.iter().map(|x| x.abs()).sum::<f32>() / v.len() as f32)
    };
    ObjectCheck {
        object: object.clone(),
        pitch_percent: mean(
            notes
                .iter()
                .filter(|n| !n.fitted)
                .map(|n| n.pitch_percent)
                .collect(),
        )
        .unwrap_or(0.0),
        duration_percent: mean(notes.iter().filter_map(|n| n.duration_percent).collect()),
        notes,
    }
}

impl ObjectCheck {
    /// Deux sons à écouter l'un après l'autre : les notes publiées, puis celles du calcul, au
    /// même dosage. Le premier est refait à partir des nombres de l'article : ce n'est pas un
    /// enregistrement.
    #[must_use]
    pub fn sounds(&self) -> [Rendered; 2] {
        let build = |measured: bool| {
            let partials = self
                .notes
                .iter()
                .map(|n| {
                    let t60 = n
                        .measured_t60
                        .filter(|_| measured)
                        .unwrap_or(n.computed_t60);
                    Partial {
                        hz: if measured {
                            n.measured_hz
                        } else {
                            n.computed_hz
                        },
                        decay: 1000.0_f32.ln() / t60,
                        pressure: 1.0 / (self.notes.len() as f32).sqrt(),
                    }
                })
                .collect();
            Strike::ringing(partials, 16.0 / RATE as f32).render()
        };
        [build(true), build(false)]
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::contact::supported_plate_modes;

    #[test]
    #[ignore = "affichage"]
    fn show() {
        for o in measured_objects().unwrap() {
            let c = check_object(o).unwrap();
            println!(
                "{} : {:.1} % {:?} %",
                o.id, c.pitch_percent, c.duration_percent
            );
            for n in c.notes {
                println!("   {n:?}");
            }
        }
    }

    /// L'ancien calcul tenait les bords de toute plaque : il se trompait bien plus.
    #[test]
    fn measured_objects_are_closer_than_with_edges_held() {
        let library = Library::builtin().unwrap();
        for o in measured_objects()
            .unwrap()
            .iter()
            .filter(|o| o.size.is_some())
        {
            let new = check_object(o).unwrap();
            let old = judge(o, &supported_plate_modes(&o.body(library).unwrap()));
            println!(
                "{} : {:.1} % au lieu de {:.1} %",
                o.id, new.pitch_percent, old.pitch_percent
            );
            println!(
                "   durées {:?} au lieu de {:?}",
                new.duration_percent, old.duration_percent
            );
            assert!(new.pitch_percent < 5.0, "{} : {}", o.id, new.pitch_percent);
            assert!(new.pitch_percent <= old.pitch_percent + 0.5, "{}", o.id);
        }
    }
}
