//! Phase 210 : appareil photo de la scène ([`PhotoCamera`]) vers celui du rendu.

use se_ecs::{CameraAdaptation, CameraLens, PhotoCamera, PhotoReading};
use se_render::{CameraReading, PhysicalCamera};

/// Ce qu'un objectif fait à l'image, défauts à fond.
fn lens(lens: CameraLens) -> PhysicalCamera {
    let base = PhysicalCamera::default();
    match lens {
        CameraLens::Standard => PhysicalCamera {
            blades: 7,
            cat_eye: 0.3,
            distortion: 0.01,
            breathing: 0.5,
            vignetting: 0.35,
            fringe: 0.15,
            flare: 0.3,
            ..base
        },
        CameraLens::Wide => PhysicalCamera {
            blades: 7,
            cat_eye: 0.3,
            distortion: 0.06,
            breathing: 0.3,
            vignetting: 0.8,
            fringe: 0.5,
            flare: 0.8,
            ..base
        },
        CameraLens::Portrait => PhysicalCamera {
            blades: 0,
            cat_eye: 0.5,
            breathing: 0.5,
            vignetting: 0.4,
            fringe: 0.1,
            flare: 0.2,
            ..base
        },
        CameraLens::Telephoto => PhysicalCamera {
            blades: 9,
            cat_eye: 0.4,
            distortion: -0.015,
            breathing: 0.6,
            vignetting: 0.3,
            fringe: 0.1,
            flare: 0.2,
            ..base
        },
        CameraLens::Anamorphic => PhysicalCamera {
            blades: 0,
            squeeze: 0.5,
            cat_eye: 0.3,
            distortion: 0.04,
            breathing: 1.0,
            vignetting: 0.5,
            fringe: 0.3,
            flare: 0.3,
            streak: 1.0,
            ..base
        },
    }
}

/// Appareil du rendu pour une image de rapport `aspect` ; `None` s'il est coupé.
#[must_use]
pub fn physical_camera(camera: &PhotoCamera, aspect: f32) -> Option<PhysicalCamera> {
    if !camera.enabled {
        return None;
    }
    let lens = lens(camera.lens);
    let defects = camera.defects.clamp(0.0, 1.0);
    Some(
        PhysicalCamera {
            sensor_width: camera.sensor.crop(aspect)[0],
            aperture: camera.aperture,
            shutter: camera.shutter,
            iso: camera.iso,
            compensation: camera.compensation,
            focus: camera.focus,
            focus_at: camera.focus_at,
            depth_blur: camera.depth_blur,
            motion_blur: camera.motion_blur,
            metered: camera.adaptation == CameraAdaptation::Camera,
            cat_eye: lens.cat_eye * defects,
            distortion: lens.distortion * defects,
            breathing: lens.breathing * defects,
            vignetting: lens.vignetting * defects,
            fringe: lens.fringe * defects,
            flare: lens.flare * defects,
            streak: lens.streak * defects,
            noise: camera.noise,
            shadow_lift: camera.shadow_lift,
            ..lens
        }
        .sanitized(),
    )
}

/// Réglages relus après une image.
#[must_use]
pub fn photo_reading(r: &CameraReading) -> PhotoReading {
    PhotoReading {
        aperture: r.aperture,
        shutter: r.shutter,
        iso: r.iso,
        gray_filter: r.gray_filter,
        focal: r.focal,
        focus: r.focus,
        scene_ev: r.scene_ev,
        ev: r.ev,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_ecs::PhotoPreset;

    #[test]
    fn a_game_camera_adds_nothing_and_a_disabled_one_disappears() {
        let plain = physical_camera(&PhotoCamera::default(), 1.78).unwrap();
        assert!(plain.is_plain());
        let game = physical_camera(&PhotoPreset::Game.camera(), 1.78).unwrap();
        assert!(game.metered);
        assert_eq!(game, PhysicalCamera { ..game.clean() });
        let off = PhotoCamera {
            enabled: false,
            ..PhotoPreset::Cinema.camera()
        };
        assert_eq!(physical_camera(&off, 1.78), None);
    }

    #[test]
    fn defects_follow_their_dose() {
        let mut camera = PhotoPreset::Cinema.camera();
        camera.defects = 0.0;
        let clean = physical_camera(&camera, 1.78).unwrap();
        assert_eq!((clean.streak, clean.vignetting), (0.0, 0.0));
        assert_eq!(clean.squeeze, 0.5);
        camera.defects = 1.0;
        assert!(physical_camera(&camera, 1.78).unwrap().streak > 0.9);
    }
}
