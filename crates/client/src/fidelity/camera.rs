//! Appareil photo réel (phase 210) : exposition automatique de quatre scènes connues, flou d'un
//! point, flou de mouvement, et flou d'une scène face au calcul rayon par rayon.
//!
//! Mesures : « ev/soleil », « ev/couvert », « ev/piece », « ev/maison », « point/distance », « motion/essai »
//! et « traced » (%).

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use se_core::Engine;
use se_ecs::{
    CameraAdaptation, Environment, LightScaleMode, PhotoCamera, PhotoReading, PhotoRequest,
    PhotoResult, PointLight, RenderQuality, RenderSettings, Weather,
};
use se_fidelity::{Ask, Probe, ProbeError, Reading};
use se_render::{OffscreenRenderer, ScreenshotRequest, TextureFilter, optics};

use super::{failed, picture};
use crate::capture::Capturer;

/// Scène connue : nom, fichier, puis heure et temps s'ils ne sont pas ceux du fichier.
type Place = (&'static str, &'static str, Option<(f32, Weather)>);

const PLACES: [Place; 4] = [
    ("soleil", "exterieur_soleil", Some((13.0, Weather::Clear))),
    ("couvert", "exterieur_soleil", Some((13.0, Weather::Storm))),
    ("piece", "piece_reference_nuit", None),
    ("maison", "piece_reference_nuit", None),
];

/// Ampoule de tous les jours, 60 W d'autrefois (lm), dans la pièce de référence, dont le plafonnier
/// donne 3 000 lm.
const HOME_BULB: f32 = 806.0;

/// Voir le module.
pub struct Photo {
    /// Dossier des assets du moteur.
    pub assets: PathBuf,
}

impl Photo {
    /// Photographie `scene`, tout en automatique : l'image et les réglages choisis. `lumens` :
    /// puissance de ses lampes, si elle change.
    ///
    /// # Errors
    /// Scène introuvable, pas de GPU.
    pub fn shoot(
        &self,
        scene: &str,
        sky: Option<(f32, Weather)>,
        lumens: Option<f32>,
    ) -> Result<(Vec<u8>, PhotoReading)> {
        let mut engine = Engine::new(20.0)?;
        engine.load_scene(super::light::scene_file(&self.assets, scene))?;
        let world = &mut engine.world;
        for mut settings in world.query::<&mut RenderSettings>().iter_mut(world) {
            settings.quality = Some(RenderQuality::Medium);
            settings.light_scale = Some(LightScaleMode::Real);
        }
        if let Some((hour, weather)) = sky {
            for mut env in world.query::<&mut Environment>().iter_mut(world) {
                env.time_of_day = hour;
                env.weather = weather;
            }
        }
        if lumens.is_some() {
            for mut lamp in world.query::<&mut PointLight>().iter_mut(world) {
                lamp.lumens = lumens;
            }
        }
        world.insert_resource(PhotoRequest {
            camera: PhotoCamera {
                adaptation: CameraAdaptation::Camera,
                ..PhotoCamera::default()
            },
            frame: false,
        });
        let outside = sky.is_some();
        let png = Capturer::new(self.assets.clone(), TextureFilter::Linear)
            .capture(
                &mut engine,
                &ScreenshotRequest {
                    width: 480,
                    height: 270,
                    center: None,
                    view_height: None,
                    eye: outside.then_some([7.0, 2.0, 7.0]),
                    look_at: outside.then_some([0.0, 0.8, -3.0]),
                },
            )
            .map_err(|e| anyhow!(e))?;
        let read = (engine.world.remove_resource::<PhotoResult>())
            .ok_or_else(|| anyhow!("la photo n'a rendu aucun réglage"))?;
        Ok((png, read.0))
    }
}

impl Probe for Photo {
    fn name(&self) -> &'static str {
        "photo"
    }

    fn sources(&self) -> &'static [&'static str] {
        &[
            "crates/render",
            "crates/look",
            "crates/client/src/photo_camera.rs",
        ]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let renderer =
            OffscreenRenderer::new(16, 16).map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        let mut out = Vec::new();
        for (name, scene, sky) in PLACES {
            if ask.wants(&format!("ev/{name}")) {
                let (png, read) = self
                    .shoot(scene, sky, (name == "maison").then_some(HOME_BULB))
                    .map_err(failed)?;
                let mut r = Reading::new(format!("ev/{name}"), f64::from(read.ev));
                r.pictures = vec![se_fidelity::Picture {
                    title: read.sentence(),
                    png,
                }];
                out.push(r);
            }
        }
        let gpu = renderer.gpu();
        if ask.wants("point/") {
            let trials = optics::point_blur(gpu).map_err(failed)?;
            for (distance, t) in optics::POINTS.into_iter().zip(trials) {
                let name = format!("point/{distance}");
                out.push(Reading::new(name, f64::from(t.measured)).expecting(f64::from(t.law)));
            }
        }
        if ask.wants("motion/") {
            let trials = optics::motion_blur(gpu).map_err(failed)?;
            for (i, t) in trials.into_iter().enumerate() {
                let name = format!("motion/{}", i + 1);
                out.push(Reading::new(name, f64::from(t.measured)).expecting(f64::from(t.law)));
            }
        }
        if ask.wants("traced") {
            // Sans ray tracing, les autres mesures restent bonnes.
            if let Ok(blur) = optics::blur_against_traced(gpu) {
                let mut r = Reading::new("traced", f64::from(blur.gap * 100.0));
                r.pictures = vec![
                    picture("moteur", &blur.real_time)?,
                    picture("référence", &blur.traced)?,
                ];
                out.push(r);
            }
        }
        Ok(out)
    }
}
