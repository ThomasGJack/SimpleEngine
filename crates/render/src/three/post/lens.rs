//! Phase 210 : appareil photo réel. Exposition par ouverture, pose et sensibilité, flou de la loi
//! des lentilles minces, flou de mouvement du temps de pose, défauts de l'objectif et bruit du
//! capteur.
//!
//! La focale vient du champ de la caméra et de la largeur du capteur : l'image et le flou ne
//! peuvent pas se contredire.

/// Appareil réel d'une image. `None` dans [`super::PostSettings::camera`] : caméra ordinaire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicalCamera {
    /// Largeur du capteur qui forme l'image (mm).
    pub sensor_width: f32,
    /// Ouverture (nombre f) ; `None` : automatique.
    pub aperture: Option<f32>,
    /// Temps de pose (s) ; `None` : automatique.
    pub shutter: Option<f32>,
    /// Sensibilité (ISO) ; `None` : automatique.
    pub iso: Option<f32>,
    /// Correction de l'exposition automatique (EV).
    pub compensation: f32,
    /// Distance nette (m) ; `None` : autofocus.
    pub focus: Option<f32>,
    /// Endroit visé par l'autofocus (0 à 1, depuis le coin en haut à gauche).
    pub focus_at: [f32; 2],
    /// Flou hors de la distance nette.
    pub depth_blur: bool,
    /// Flou de ce qui bouge pendant la pose.
    pub motion_blur: bool,
    /// Exposition d'un appareil (gris moyen partout) au lieu de celle de l'œil.
    pub metered: bool,
    /// Lamelles du diaphragme ; moins de 3 : ouverture ronde.
    pub blades: u32,
    /// Largeur du flou rapportée à sa hauteur (0,5 pour un anamorphique ×2).
    pub squeeze: f32,
    /// Coupe du flou vers les bords par le fût de l'objectif (0 à 1).
    pub cat_eye: f32,
    /// Lignes droites bombées (positif) ou pincées (négatif), en part de la demi-diagonale.
    pub distortion: f32,
    /// Changement de cadre avec la mise au point (0 à 1).
    pub breathing: f32,
    /// Assombrissement des coins (0 à 1 ; 1 : loi en cosinus puissance quatre).
    pub vignetting: f32,
    /// Franges de couleur vers les bords (0 à 1).
    pub fringe: f32,
    /// Reflets internes des lumières vives (0 à 1).
    pub flare: f32,
    /// Traînée horizontale des lumières vives (0 à 1).
    pub streak: f32,
    /// Bruit du capteur (0 à 1).
    pub noise: f32,
    /// Éclaircit les zones sombres sans toucher au reste (0 à 1).
    pub shadow_lift: f32,
}

impl Default for PhysicalCamera {
    fn default() -> Self {
        Self {
            sensor_width: 36.0,
            aperture: None,
            shutter: None,
            iso: None,
            compensation: 0.0,
            focus: None,
            focus_at: [0.5, 0.5],
            depth_blur: false,
            motion_blur: false,
            metered: false,
            blades: 7,
            squeeze: 1.0,
            cat_eye: 0.0,
            distortion: 0.0,
            breathing: 0.0,
            vignetting: 0.0,
            fringe: 0.0,
            flare: 0.0,
            streak: 0.0,
            noise: 0.0,
            shadow_lift: 0.0,
        }
    }
}

/// Réglages utilisés pour une image, relus de la carte graphique.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraReading {
    /// Ouverture (nombre f).
    pub aperture: f32,
    /// Temps de pose (s).
    pub shutter: f32,
    /// Sensibilité (ISO).
    pub iso: f32,
    /// Filtre gris (crans).
    pub gray_filter: f32,
    /// Focale (mm).
    pub focal: f32,
    /// Distance nette (m).
    pub focus: f32,
    /// Lumière mesurée (EV à 100 ISO).
    pub scene_ev: f32,
    /// Exposition réglée (EV à 100 ISO).
    pub ev: f32,
}

/// Une valeur saisie ou écrite « f/5,6 » vaut en vrai 4√2 = 5,657 : les crans d'un objectif sont
/// des puissances de √2 arrondies pour être gravées. Rend le tiers de cran exact à moins de 3 %.
#[must_use]
pub fn exact_aperture(engraved: f32) -> f32 {
    let thirds = (engraved.max(0.1).log2() * 6.0).round();
    let exact = (thirds / 6.0).exp2();
    if (exact / engraved - 1.0).abs() < 0.03 {
        exact
    } else {
        engraved
    }
}

/// Diamètre du flou d'un point sur le capteur (mm), loi des lentilles minces. `focal` en mm,
/// distances en m.
#[must_use]
pub fn blur_diameter(focal: f32, aperture: f32, focus: f32, distance: f32) -> f32 {
    let f = focal / 1000.0;
    let s = focus.max(f * 1.01);
    let pupil = f / aperture;
    let image = f * s / (s - f);
    pupil * image * (1.0 / distance - 1.0 / s).abs() * 1000.0
}

/// Lentille du lancer de rayons de référence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThinLens {
    /// Rayon de l'ouverture vue de la scène (m).
    pub radius: f32,
    /// Distance nette (m).
    pub focus: f32,
    /// Lamelles ; moins de 3 : ronde.
    pub blades: u32,
    /// Largeur rapportée à la hauteur.
    pub squeeze: f32,
}

impl PhysicalCamera {
    /// Focale (mm) pour une projection (`proj.x_axis.x`).
    #[must_use]
    pub fn focal(&self, projection_x: f32) -> f32 {
        self.sensor_width * projection_x * 0.5
    }

    /// Valeurs bornées, utilisables sans autre vérification.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let or = |v: f32, d: f32| if v.is_finite() { v } else { d };
        let unit = |v: f32| or(v, 0.0).clamp(0.0, 1.0);
        let opt = |v: Option<f32>, lo: f32, hi: f32| {
            v.filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| v.clamp(lo, hi))
        };
        Self {
            sensor_width: or(self.sensor_width, 36.0).clamp(1.0, 200.0),
            aperture: opt(self.aperture, 0.7, 64.0).map(exact_aperture),
            shutter: opt(self.shutter, 1.0 / 32_000.0, 30.0),
            iso: opt(self.iso, 25.0, 409_600.0),
            compensation: or(self.compensation, 0.0).clamp(-8.0, 8.0),
            focus: opt(self.focus, 0.05, 100_000.0),
            focus_at: self.focus_at.map(|v| or(v, 0.5).clamp(0.0, 1.0)),
            blades: self.blades.min(16),
            squeeze: or(self.squeeze, 1.0).clamp(0.25, 1.0),
            cat_eye: unit(self.cat_eye),
            distortion: or(self.distortion, 0.0).clamp(-0.3, 0.3),
            breathing: unit(self.breathing),
            vignetting: unit(self.vignetting),
            fringe: unit(self.fringe),
            flare: unit(self.flare),
            streak: unit(self.streak),
            noise: unit(self.noise),
            shadow_lift: unit(self.shadow_lift),
            ..*self
        }
    }

    /// Rien de choisi : l'image est celle de l'exposition ordinaire.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        !self.metered && self.aperture.is_none() && self.shutter.is_none() && self.iso.is_none()
    }

    /// La même, sans ce qui floute ou abîme l'image (réglage d'accessibilité, casque VR).
    #[must_use]
    pub fn clean(&self) -> Self {
        Self {
            depth_blur: false,
            motion_blur: false,
            cat_eye: 0.0,
            distortion: 0.0,
            breathing: 0.0,
            vignetting: 0.0,
            fringe: 0.0,
            flare: 0.0,
            streak: 0.0,
            noise: 0.0,
            ..*self
        }
    }

    /// Lentille pour la référence calculée : seulement si l'ouverture et la distance sont fixées.
    #[must_use]
    pub fn thin_lens(&self, projection_x: f32) -> Option<ThinLens> {
        let s = self.sanitized();
        let (true, Some(aperture), Some(focus)) = (s.depth_blur, s.aperture, s.focus) else {
            return None;
        };
        // Mise au point de près : l'image se forme plus loin que la focale, le flou grandit d'autant.
        let focal = s.focal(projection_x) / 1000.0;
        let extension = 1.0 / (1.0 - (focal / focus).min(0.95));
        Some(ThinLens {
            radius: 0.5 * focal / aperture * extension,
            focus,
            blades: s.blades,
            squeeze: s.squeeze,
        })
    }

    /// Quatre plans d'uniformes et trois de défauts (`struct Post`, `camera*`). `nits` : cd/m² par
    /// unité de lumière ; `gray` : lumière d'entrée que la courbe de l'image rend en gris moyen.
    pub(super) fn uniform(
        &self,
        focal: f32,
        nits: f32,
        gray: f32,
        max_radius_px: f32,
        taps: f32,
    ) -> [[f32; 4]; 7] {
        let set = |v: Option<f32>| v.unwrap_or(0.0);
        let flag = |b: bool| if b { 1.0 } else { 0.0 };
        [
            [
                if self.is_plain() { 1.0 } else { 2.0 },
                self.sensor_width / 1000.0,
                focal / 1000.0,
                flag(self.metered),
            ],
            [
                set(self.aperture),
                set(self.shutter),
                set(self.iso),
                self.compensation,
            ],
            [set(self.focus), self.focus_at[0], self.focus_at[1], nits],
            [
                flag(self.depth_blur),
                flag(self.motion_blur),
                max_radius_px,
                self.noise,
            ],
            [self.blades as f32, self.squeeze, self.cat_eye, taps],
            [
                self.distortion,
                self.breathing,
                self.vignetting,
                self.fringe,
            ],
            [self.flare, self.streak, self.shadow_lift, gray],
        ]
    }
}

impl CameraReading {
    /// Décode les deux texels écrits par `camera.wgsl`.
    pub(super) fn decode(texels: [[f32; 4]; 2], focal: f32, fixed: &PhysicalCamera) -> Self {
        let [state, set] = texels;
        // Les réglages imposés sont rendus tels quels, sans l'arrondi de la texture.
        let aperture = fixed.aperture.unwrap_or_else(|| set[0].exp2());
        let shutter = fixed.shutter.unwrap_or_else(|| (-set[1]).exp2());
        let iso = fixed.iso.unwrap_or_else(|| 100.0 * set[2].exp2());
        let gray_filter = set[3].max(0.0);
        Self {
            aperture,
            shutter,
            iso,
            gray_filter,
            focal,
            focus: fixed
                .focus
                .unwrap_or_else(|| 1.0 / (state[2] + state[3]).max(1e-6)),
            scene_ev: state[0] + state[1] - if state[1] > 0.5 { 1.0 } else { 0.0 },
            ev: (aperture * aperture / shutter).log2() - (iso / 100.0).log2() + gray_filter,
        }
    }
}

/// Nombre sur 16 bits (IEEE 754 demi-précision).
pub(super) fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = i32::from(h >> 10 & 0x1f);
    let mantissa = f32::from(h & 0x3ff);
    sign * match exponent {
        0 => mantissa * (-24f32).exp2(),
        31 => f32::INFINITY,
        e => (1.0 + mantissa / 1024.0) * ((e - 15) as f32).exp2(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engraved_apertures_are_exact_stops() {
        assert!((exact_aperture(5.6) - 5.656_854).abs() < 1e-4);
        assert!((exact_aperture(1.4) - std::f32::consts::SQRT_2).abs() < 1e-5);
        assert!((exact_aperture(1.8) - 1.781_797).abs() < 1e-4);
        assert_eq!(exact_aperture(2.0), 2.0);
    }

    #[test]
    fn blur_follows_the_thin_lens_law() {
        // 50 mm à f/2, net à 2 m, point à 4 m : c = A·f·(d−s) / (d·(s−f)) = 0,3205 mm.
        assert!((blur_diameter(50.0, 2.0, 2.0, 4.0) - 0.320_5).abs() < 1e-3);
        assert!(blur_diameter(50.0, 2.0, 2.0, 2.0) < 1e-6);
    }

    #[test]
    fn half_floats_are_decoded() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x0000), 0.0);
        assert!((half_to_f32(0x3555) - 0.333_25).abs() < 1e-4);
    }

    #[test]
    fn a_wild_camera_is_bounded() {
        let wild = PhysicalCamera {
            aperture: Some(f32::NAN),
            iso: Some(-3.0),
            shutter: Some(1e9),
            focus_at: [f32::INFINITY, 4.0],
            ..PhysicalCamera::default()
        }
        .sanitized();
        assert_eq!((wild.aperture, wild.iso), (None, None));
        assert_eq!(wild.shutter, Some(30.0));
        assert_eq!(wild.focus_at, [0.5, 1.0]);
    }
}
