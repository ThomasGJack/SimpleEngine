//! Phase 210 : appareil photo réel. [`PhotoCamera`], posé sur l'entité qui porte `Camera3d`, se
//! règle comme un vrai boîtier : ouverture, temps de pose, sensibilité, focale, capteur et mise au
//! point. Ce qui n'est pas réglé est automatique.
//!
//! Ce module ne contient que des réglages et des noms ; l'optique est calculée par `se_render`.

use crate::prelude::{Component, Resource};
use serde::{Deserialize, Serialize};

/// Capteur de l'appareil : plus il est grand, plus le fond est flou à cadrage égal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraSensor {
    /// 36 × 24 mm (24 × 36).
    #[default]
    FullFrame,
    /// 24,89 × 18,66 mm, cinéma.
    Super35,
    /// 23,5 × 15,6 mm.
    ApsC,
    /// 17,3 × 13 mm.
    MicroFourThirds,
    /// 9,8 × 7,3 mm, téléphone.
    Phone,
}

impl CameraSensor {
    /// Largeur et hauteur (mm).
    #[must_use]
    pub fn size(self) -> [f32; 2] {
        match self {
            Self::FullFrame => [36.0, 24.0],
            Self::Super35 => [24.89, 18.66],
            Self::ApsC => [23.5, 15.6],
            Self::MicroFourThirds => [17.3, 13.0],
            Self::Phone => [9.8, 7.3],
        }
    }

    /// Partie du capteur (mm) qui forme une image de rapport `aspect` (largeur / hauteur).
    #[must_use]
    pub fn crop(self, aspect: f32) -> [f32; 2] {
        let [w, h] = self.size();
        let aspect = if aspect.is_finite() {
            aspect.clamp(0.05, 20.0)
        } else {
            1.0
        };
        if aspect >= w / h {
            [w, w / aspect]
        } else {
            [h * aspect, h]
        }
    }

    /// Champ de vision vertical (degrés) d'une focale (mm).
    #[must_use]
    pub fn fov(self, focal: f32, aspect: f32) -> f32 {
        (self.crop(aspect)[1] * 0.5 / focal.max(1.0))
            .atan()
            .to_degrees()
            * 2.0
    }
}

/// Objectif : forme du flou et défauts, dosés par [`PhotoCamera::defects`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraLens {
    /// Objectif courant, sept lamelles.
    #[default]
    Standard,
    /// Grand-angle : lignes droites bombées, coins sombres.
    Wide,
    /// Portrait : flou rond, coins un peu sombres à pleine ouverture.
    Portrait,
    /// Téléobjectif : lignes droites à peine pincées.
    Telephoto,
    /// Anamorphique de cinéma : flou ovale, traînées bleues des lumières vives.
    Anamorphic,
}

/// Façon dont l'exposition automatique s'habitue à la lumière.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraAdaptation {
    /// Comme l'œil : vite à la lumière, lentement au noir ; une nuit reste sombre.
    #[default]
    Eye,
    /// Comme la cellule d'un appareil : même gris moyen partout, dans la limite de ses réglages.
    Camera,
}

/// Réglages tout prêts, en un clic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhotoPreset {
    /// Image nette et lisible, tout automatique : pour jouer.
    #[default]
    Game,
    /// 85 mm à f/1,8 : visage net, fond fondu.
    Portrait,
    /// 24 mm à f/11 : net du premier plan à l'horizon.
    Landscape,
    /// Objectif anamorphique de 50 mm, 24 images par seconde : flou de mouvement et grain légers.
    Cinema,
}

impl PhotoPreset {
    /// Tous, dans l'ordre des boutons.
    pub const ALL: [Self; 4] = [Self::Game, Self::Portrait, Self::Landscape, Self::Cinema];

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Portrait => "portrait",
            Self::Landscape => "landscape",
            Self::Cinema => "cinema",
        }
    }

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "Jeu",
            Self::Portrait => "Portrait",
            Self::Landscape => "Paysage",
            Self::Cinema => "Cinéma",
        }
    }

    /// Lit un nom, en anglais ou en français.
    ///
    /// # Errors
    /// Nom inconnu ; le message donne les noms possibles.
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_lowercase().as_str() {
            "game" | "jeu" => Ok(Self::Game),
            "portrait" => Ok(Self::Portrait),
            "landscape" | "paysage" => Ok(Self::Landscape),
            "cinema" | "cinéma" => Ok(Self::Cinema),
            other => Err(format!(
                "réglage de caméra « {other} » inconnu ; existants : game, portrait, landscape, cinema"
            )),
        }
    }

    /// Les réglages correspondants.
    #[must_use]
    pub fn camera(self) -> PhotoCamera {
        let base = PhotoCamera::default();
        match self {
            Self::Game => PhotoCamera {
                adaptation: CameraAdaptation::Camera,
                ..base
            },
            Self::Portrait => PhotoCamera {
                lens: CameraLens::Portrait,
                focal: Some(85.0),
                aperture: Some(1.8),
                depth_blur: true,
                adaptation: CameraAdaptation::Camera,
                defects: 0.3,
                ..base
            },
            Self::Landscape => PhotoCamera {
                lens: CameraLens::Wide,
                focal: Some(24.0),
                aperture: Some(11.0),
                depth_blur: true,
                adaptation: CameraAdaptation::Camera,
                defects: 0.15,
                ..base
            },
            Self::Cinema => PhotoCamera {
                sensor: CameraSensor::Super35,
                lens: CameraLens::Anamorphic,
                focal: Some(50.0),
                aperture: Some(2.8),
                shutter: Some(1.0 / 48.0),
                depth_blur: true,
                motion_blur: true,
                adaptation: CameraAdaptation::Camera,
                defects: 0.5,
                noise: 0.3,
                ..base
            },
        }
    }
}

/// Appareil photo réel de la caméra `Camera3d` de la même entité. `{}` : tout automatique, image
/// nette et exposition de l'œil, comme sans appareil.
///
/// Un réglage absent est automatique. Ouverture, pose et sensibilité toutes données : l'exposition
/// est fixe, comme en mode manuel.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhotoCamera {
    /// Coupé : la caméra redevient ordinaire.
    pub enabled: bool,
    /// Taille du capteur.
    pub sensor: CameraSensor,
    /// Objectif : forme du flou et défauts.
    pub lens: CameraLens,
    /// Focale (mm). Absente : celle qui donne le champ de `Camera3d`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focal: Option<f32>,
    /// Ouverture : 1,8 pour f/1,8. Petit nombre : plus de lumière, fond plus flou.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aperture: Option<f32>,
    /// Temps de pose (s) : 0,008 pour 1/125.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shutter: Option<f32>,
    /// Sensibilité (ISO).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub iso: Option<f32>,
    /// Correction de l'exposition automatique (EV) : +1 = deux fois plus clair.
    pub compensation: f32,
    /// Distance de mise au point (m). Absente : `focus_on`, puis l'autofocus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<f32>,
    /// Nom de l'objet à garder net.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub focus_on: String,
    /// Endroit de l'image où l'autofocus vise : 0 à 1 depuis le coin en haut à gauche.
    pub focus_at: [f32; 2],
    /// Flou de ce qui est hors de la distance nette.
    pub depth_blur: bool,
    /// Flou de ce qui bouge pendant la pose.
    pub motion_blur: bool,
    /// Exposition automatique de l'œil ou d'un appareil.
    pub adaptation: CameraAdaptation,
    /// Défauts de l'objectif (0 à 1) : distorsion, coins sombres, franges, reflets, respiration.
    pub defects: f32,
    /// Bruit du capteur (0 à 1 ; 1 : celui d'un vrai capteur à cette sensibilité).
    pub noise: f32,
    /// Éclaircit les zones sombres (0 à 1) sans toucher au reste, comme l'œil qui s'habitue à
    /// l'intérieur d'une voiture en plein soleil.
    pub shadow_lift: f32,
}

impl Default for PhotoCamera {
    fn default() -> Self {
        Self {
            enabled: true,
            sensor: CameraSensor::FullFrame,
            lens: CameraLens::Standard,
            focal: None,
            aperture: None,
            shutter: None,
            iso: None,
            compensation: 0.0,
            focus: None,
            focus_on: String::new(),
            focus_at: [0.5, 0.5],
            depth_blur: false,
            motion_blur: false,
            adaptation: CameraAdaptation::Eye,
            defects: 0.0,
            noise: 0.0,
            shadow_lift: 0.0,
        }
    }
}

impl PhotoCamera {
    /// Focale (mm) : la sienne, sinon celle qui donne `fov` (degrés, vertical).
    #[must_use]
    pub fn focal_for(&self, fov: f32, aspect: f32) -> f32 {
        self.focal.filter(|f| f.is_finite()).map_or_else(
            || {
                let half = (fov.clamp(0.5, 179.0) * 0.5).to_radians().tan();
                self.sensor.crop(aspect)[1] * 0.5 / half
            },
            |f| f.clamp(1.0, 5000.0),
        )
    }

    /// Champ de vision vertical (degrés) : celui de la focale, sinon `fov`.
    #[must_use]
    pub fn fov_for(&self, fov: f32, aspect: f32) -> f32 {
        if self.enabled && self.focal.is_some() {
            self.sensor.fov(self.focal_for(fov, aspect), aspect)
        } else {
            fov
        }
    }
}

/// Ce que l'appareil a réellement utilisé pour une image.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PhotoReading {
    /// Ouverture : 1,8 pour f/1,8.
    pub aperture: f32,
    /// Temps de pose (s).
    pub shutter: f32,
    /// Sensibilité (ISO).
    pub iso: f32,
    /// Filtre gris ajouté devant l'objectif en pleine lumière (crans) ; 0 : aucun.
    pub gray_filter: f32,
    /// Focale (mm).
    pub focal: f32,
    /// Distance nette (m).
    pub focus: f32,
    /// Lumière de la scène mesurée par la cellule, en EV à 100 ISO (15 : plein soleil).
    pub scene_ev: f32,
    /// Exposition réglée, en EV à 100 ISO.
    pub ev: f32,
}

impl PhotoReading {
    /// « 85 mm, f/1,8, 1/2000 s, 100 ISO, net à 2,1 m ».
    #[must_use]
    pub fn sentence(&self) -> String {
        let comma = |s: String| s.replace('.', ",");
        let shutter = if self.shutter < 0.35 {
            format!("1/{:.0} s", 1.0 / self.shutter.max(1e-6))
        } else {
            comma(format!("{:.1} s", self.shutter))
        };
        let focus = if self.focus >= 1000.0 {
            "net à l'infini".to_owned()
        } else if self.focus < 10.0 {
            comma(format!("net à {:.2} m", self.focus))
        } else {
            format!("net à {:.0} m", self.focus)
        };
        let filter = if self.gray_filter > 0.05 {
            comma(format!(", filtre gris {:.1} crans", self.gray_filter))
        } else {
            String::new()
        };
        format!(
            "{:.0} mm, {}, {shutter}, {:.0} ISO, {focus}{filter}",
            self.focal,
            comma(format!("f/{:.1}", self.aperture)),
            self.iso,
        )
    }
}

/// Appareil d'une capture : remplace un instant celui de la scène, sans rien y changer. Pris par le
/// rendu, qui pose ensuite [`PhotoResult`].
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct PhotoRequest {
    /// Appareil de cette image.
    pub camera: PhotoCamera,
    /// Place la caméra devant `focus_on` et le cadre : le buste d'un personnage, un objet entier.
    pub frame: bool,
}

/// Réglages de la dernière capture faite avec un appareil réel.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct PhotoResult(pub PhotoReading);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_focal_length_gives_the_known_field_of_view() {
        // 24 × 36, 50 mm : 27,0° en hauteur sur l'image entière.
        let full = CameraSensor::FullFrame;
        assert!((full.fov(50.0, 1.5) - 26.99).abs() < 0.02);
        // En 16:9, la largeur du capteur sert entière : 39,6° en largeur.
        let v = full.fov(50.0, 16.0 / 9.0).to_radians();
        let h = 2.0 * ((v * 0.5).tan() * 16.0 / 9.0).atan();
        assert!((h.to_degrees() - 39.6).abs() < 0.05);
    }

    #[test]
    fn without_a_focal_length_the_framing_does_not_change() {
        let camera = PhotoCamera::default();
        assert_eq!(camera.fov_for(58.0, 1.7), 58.0);
        let same = PhotoCamera {
            focal: Some(camera.focal_for(58.0, 1.7)),
            ..camera
        };
        assert!((same.fov_for(20.0, 1.7) - 58.0).abs() < 1e-3);
    }

    #[test]
    fn presets_are_read_in_both_languages_and_the_game_stays_sharp() {
        for preset in PhotoPreset::ALL {
            assert_eq!(PhotoPreset::parse(preset.name()), Ok(preset));
            assert_eq!(PhotoPreset::parse(preset.label()), Ok(preset));
        }
        assert!(PhotoPreset::parse("sport").unwrap_err().contains("cinema"));
        let game = PhotoPreset::Game.camera();
        assert!(!game.depth_blur && !game.motion_blur && game.defects == 0.0);
        assert!(game.focal.is_none() && game.noise == 0.0);
    }

    #[test]
    fn a_reading_is_a_sentence() {
        let r = PhotoReading {
            aperture: 1.8,
            shutter: 1.0 / 2000.0,
            iso: 100.0,
            gray_filter: 0.0,
            focal: 85.0,
            focus: 2.1,
            scene_ev: 14.0,
            ev: 14.0,
        };
        assert_eq!(
            r.sentence(),
            "85 mm, f/1,8, 1/2000 s, 100 ISO, net à 2,10 m"
        );
    }
}
