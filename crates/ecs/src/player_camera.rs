//! Caméra du joueur : à pied (troisième et première personne) et en véhicule (derrière, capot,
//! intérieur, de haut). Le composant ne porte que des réglages ; le calcul est dans `se_camera`.

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Vue à pied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootView {
    /// Derrière l'épaule.
    #[default]
    ThirdPerson,
    /// Par les yeux du personnage.
    FirstPerson,
}

/// Vue en véhicule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveView {
    /// Derrière le véhicule.
    #[default]
    Chase,
    /// Sur le capot.
    Hood,
    /// À la place du conducteur.
    Interior,
    /// De haut.
    Top,
}

/// Caméra qui suit le joueur. Les valeurs par défaut conviennent à un personnage de 1,80 m et à
/// une voiture ; `{}` suffit.
///
/// En ligne, chaque joueur a la sienne : poser le composant sur une entité de la scène suffit.
/// En solo, le poser sur l'entité qui porte `Camera3d`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlayerCamera {
    /// Coupée : la caméra du jeu ne bouge plus.
    pub enabled: bool,
    /// En solo : nom de l'entité suivie. Vide : le joueur de la scène.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub follow: String,
    /// Vues à pied, dans l'ordre de la touche ; la première est celle du départ.
    pub foot_views: Vec<FootView>,
    /// Vues en véhicule, dans l'ordre de la touche ; la première est celle du départ.
    pub drive_views: Vec<DriveView>,

    /// À pied : distance derrière le joueur (m).
    pub distance: f32,
    /// Hauteur du pivot au-dessus des pieds (m).
    pub height: f32,
    /// Décalage vers l'épaule droite (m), négatif : gauche.
    pub shoulder: f32,
    /// Temps de rattrapage à pied (s), 0 : collée.
    pub smooth: f32,
    /// Champ de vision vertical à pied (degrés).
    pub fov: f32,
    /// Hauteur des yeux en première personne (m).
    pub eye_height: f32,
    /// Champ de vision vertical en première personne (degrés).
    pub first_person_fov: f32,
    /// Jusqu'où le regard descend et monte (degrés).
    pub pitch: [f32; 2],

    /// En véhicule : distance derrière lui (m), pour une voiture de 4,4 m.
    pub drive_distance: f32,
    /// Hauteur au-dessus de lui (m).
    pub drive_height: f32,
    /// Temps de rattrapage en véhicule (s).
    pub drive_smooth: f32,
    /// Champ de vision vertical en véhicule (degrés).
    pub drive_fov: f32,
    /// Place de la caméra du capot depuis le centre du véhicule (m) : droite, haut, arrière.
    pub hood: [f32; 3],
    /// Yeux du conducteur au-dessus de son siège (m) : droite, haut, arrière.
    pub driver_eyes: [f32; 3],
    /// Le modèle du véhicule a un vrai habitacle, au pare-brise ouvert : le montrer depuis le
    /// poste de conduite. Sinon le véhicule n'y est pas dessiné, car ses vitres sont opaques.
    pub cabin: bool,

    /// Degrés ajoutés au champ de vision à la vitesse maximale.
    pub speed_fov: f32,
    /// Tremblement dû à la vitesse et aux chocs (0 à 1).
    pub shake: f32,
    /// Flou de mouvement (0 à 1) ; absent : celui des réglages de rendu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motion_blur: Option<f32>,

    /// Durée de la vue d'accident (s), 0 : jamais.
    pub crash_seconds: f32,
    /// Vitesse de l'image de la voiture au début de l'accident (0,05 à 1).
    pub crash_slow: f32,
    /// Vitesse perdue d'un coup qui déclenche la vue d'accident (m/s).
    pub crash_speed: f32,

    /// Espace gardé entre la caméra et les murs (m).
    pub margin: f32,
    /// Distance maximale de vision (m).
    pub far: f32,
}

impl PlayerCamera {
    /// Tangage le plus bas et le plus haut à pied (degrés), dans l'ordre et sans retournement.
    #[must_use]
    pub fn pitch_limits(&self) -> [f32; 2] {
        let sane = |p: f32| {
            if p.is_finite() {
                p.clamp(-88.0, 88.0)
            } else {
                0.0
            }
        };
        let [low, high] = self.pitch.map(sane);
        [low.min(high), high.max(low)]
    }
}

impl Default for PlayerCamera {
    fn default() -> Self {
        Self {
            enabled: true,
            follow: String::new(),
            foot_views: vec![FootView::ThirdPerson, FootView::FirstPerson],
            drive_views: vec![
                DriveView::Chase,
                DriveView::Hood,
                DriveView::Interior,
                DriveView::Top,
            ],
            distance: 3.2,
            height: 1.55,
            shoulder: 0.45,
            smooth: 0.07,
            fov: 58.0,
            eye_height: 1.66,
            first_person_fov: 62.0,
            pitch: [-60.0, 70.0],
            drive_distance: 6.2,
            drive_height: 2.3,
            drive_smooth: 0.2,
            drive_fov: 58.0,
            hood: [0.0, 0.62, -0.35],
            driver_eyes: [0.0, 1.0, 0.05],
            cabin: false,
            speed_fov: 14.0,
            shake: 0.5,
            motion_blur: None,
            crash_seconds: 1.8,
            crash_slow: 0.3,
            crash_speed: 9.0,
            margin: 0.25,
            far: 4000.0,
        }
    }
}

/// Réglage du flou de mouvement voulu par la caméra du joueur (0 : coupé), appliqué par-dessus
/// les réglages de rendu de la scène.
#[derive(crate::resource::Resource, Debug, Clone, Copy, PartialEq)]
pub struct CameraBlur(pub f32);

/// Regard immédiat d'une caméra tournée par un script : elle suit la souris à chaque image, sans
/// attendre le tick. À poser sur l'entité qui porte `Camera3d` ; [`PlayerCamera`] n'en a pas besoin.
///
/// Le script garde la main : il continue de tourner la caméra avec `input.motion` à chaque tick.
/// Le moteur montre seulement d'avance ce que le prochain tick va faire. Si la caméra ne tourne
/// pas comme la souris (cinématique, menu, joueur à terre), il la laisse à sa place.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraLook {
    /// Coupé : la caméra attend le tick.
    pub enabled: bool,
    /// Joueur qui regarde, à partir de 1.
    pub player: u8,
    /// Action d'`input.toml` qui tourne vers la gauche.
    pub left: String,
    /// Action qui tourne vers la droite.
    pub right: String,
    /// Action qui lève le regard.
    pub up: String,
    /// Action qui le baisse.
    pub down: String,
    /// Degrés tournés par le script pour un degré de `input.motion`.
    pub scale: f32,
    /// Jusqu'où le regard descend et monte (degrés).
    pub pitch: [f32; 2],
    /// Point autour duquel la caméra tourne, dans son repère (m) : droite, haut, arrière.
    /// `[0, 0, 0]` : elle-même ; `[0, 0, -4]` : le personnage, 4 m devant elle.
    pub pivot: [f32; 3],
}

impl Default for CameraLook {
    fn default() -> Self {
        Self {
            enabled: true,
            player: 1,
            left: "look_left".to_owned(),
            right: "look_right".to_owned(),
            up: "look_up".to_owned(),
            down: "look_down".to_owned(),
            scale: 1.0,
            pitch: [-88.0, 88.0],
            pivot: [0.0; 3],
        }
    }
}
