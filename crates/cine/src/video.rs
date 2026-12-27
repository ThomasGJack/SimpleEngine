//! Export vidéo : la cinématique (et éventuellement un replay) est appliquée au monde image
//! par image, chaque image est rendue par l'application (seule à avoir le GPU), filtrée
//! (mode photo), encodée en JPEG et ajoutée à une vidéo AVI MJPEG. Le monde est remis
//! exactement dans son état d'origine à la fin, même en cas d'erreur.

use std::path::{Path, PathBuf};
use std::process::Command as Process;

use se_command::world_snapshot;
use se_core::{Engine, snapshot_previous_transforms};

use crate::{
    AviWriter, CameraPose, CineError, Cinematic, PhotoFilters, Replay, apply_at, encode_jpeg,
    state_commands,
};

/// Réglages de l'export.
#[derive(Debug, Clone)]
pub struct VideoOptions {
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Images par seconde (défaut : celle de la cinématique).
    pub fps: u32,
    /// Qualité JPEG (1 à 100).
    pub quality: u8,
    /// Filtres du mode photo appliqués à chaque image.
    pub filters: PhotoFilters,
    /// Replay joué pendant la cinématique, et sa vitesse (1 = temps réel).
    pub replay: Option<(Replay, f64)>,
}

impl VideoOptions {
    /// Réglages par défaut pour `cine` : 640×360, sa cadence, qualité 85.
    #[must_use]
    pub fn for_cinematic(cine: &Cinematic) -> Self {
        Self {
            width: 640,
            height: 360,
            fps: cine.fps,
            quality: 85,
            filters: PhotoFilters::default(),
            replay: None,
        }
    }
}

/// Fonction de rendu fournie par l'application : image PNG du monde vu par `pose`.
pub type RenderFn<'a> = &'a mut dyn FnMut(&mut Engine, &CameraPose) -> Result<Vec<u8>, String>;

/// Rend toutes les images de la cinématique. Renvoie la vidéo et les événements rencontrés
/// (`(instant, texte)`).
///
/// # Errors
/// Piste invalide, rendu impossible, encodage impossible. Le monde est restauré.
pub fn export_frames(
    cine: &Cinematic,
    engine: &mut Engine,
    options: &VideoOptions,
    render: RenderFn<'_>,
) -> Result<(AviWriter, Vec<(f64, String)>), CineError> {
    let original = world_snapshot(&mut engine.world, &engine.registry)?;
    let result = render_all(cine, engine, options, render);
    let back = state_commands(&mut engine.world, &engine.registry, &original)?;
    for command in back {
        command.apply(&mut engine.world, &engine.registry)?;
    }
    snapshot_previous_transforms(&mut engine.world);
    result
}

fn render_all(
    cine: &Cinematic,
    engine: &mut Engine,
    options: &VideoOptions,
    render: RenderFn<'_>,
) -> Result<(AviWriter, Vec<(f64, String)>), CineError> {
    let fps = options.fps.max(1);
    let frames = cine.frame_count(fps);
    let mut avi = AviWriter::new(options.width, options.height, fps);
    let mut events = Vec::new();
    let mut previous_t = -1.0;
    for frame in 0..frames {
        let t = f64::from(frame) / f64::from(fps);
        if let Some((replay, speed)) = &options.replay {
            let state = replay.state_at(replay.tick_at(t * speed));
            for command in state_commands(&mut engine.world, &engine.registry, &state)? {
                command.apply(&mut engine.world, &engine.registry)?;
            }
        }
        // Les inverses ne servent pas : l'état d'origine est restauré en bloc à la fin.
        let _ = apply_at(cine, &mut engine.world, &engine.registry, t)?;
        // Pas d'interpolation entre deux images de la cinématique : pose exacte.
        snapshot_previous_transforms(&mut engine.world);
        for event in cine.events_between(previous_t, t) {
            events.push((event.t, event.text.clone()));
        }
        previous_t = t;
        let pose = cine.camera_at(t);
        let png = render(engine, &pose).map_err(|message| CineError::Render { frame, message })?;
        let mut img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .map_err(|e| CineError::Render {
                frame,
                message: format!("PNG illisible : {e}"),
            })?
            .to_rgba8();
        if (img.width(), img.height()) != (options.width, options.height) {
            img = image::imageops::resize(
                &img,
                options.width,
                options.height,
                image::imageops::FilterType::Triangle,
            );
        }
        let (w, h) = (img.width(), img.height());
        let mut rgba = img.into_raw();
        options.filters.apply(&mut rgba, w, h);
        avi.push_jpeg(encode_jpeg(&rgba, w, h, options.quality)?);
    }
    Ok((avi, events))
}

/// Chemin de `ffmpeg` s'il est dans le `PATH`.
#[must_use]
pub fn find_ffmpeg() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["ffmpeg.exe"]
    } else {
        &["ffmpeg"]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|p| p.is_file())
}

/// Convertit un `.avi` en `.mp4` (H.264, ou MPEG-4 si H.264 indisponible) avec `ffmpeg`.
///
/// # Errors
/// `ffmpeg` absent ou en échec (sa sortie d'erreur est incluse).
pub fn transcode_mp4(avi: &Path, mp4: &Path) -> Result<(), CineError> {
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        CineError::Invalid("ffmpeg introuvable dans le PATH : seul le .avi est produit".into())
    })?;
    let mut last = String::new();
    for codec in [["-c:v", "libx264"], ["-c:v", "mpeg4"]] {
        let out = Process::new(&ffmpeg)
            .args(["-y", "-loglevel", "error", "-i"])
            .arg(avi)
            .args(codec)
            .args([
                "-c:a",
                "aac",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
            ])
            .arg(mp4)
            .output()
            .map_err(|e| CineError::Invalid(format!("ffmpeg ne démarre pas : {e}")))?;
        if out.status.success() {
            return Ok(());
        }
        last = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    }
    Err(CineError::Invalid(format!("ffmpeg a échoué : {last}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ease, Key, Target, inspect_avi};
    use se_command::{Command, EntityId};
    use serde_json::json;

    #[test]
    fn exports_every_frame_and_restores_the_world() {
        let mut engine = Engine::new(20.0).unwrap();
        Command::CreateEntity {
            id: None,
            components: [
                ("Name".to_owned(), json!("cube")),
                ("Transform".to_owned(), json!({"translation": [0, 0]})),
            ]
            .into(),
            scene_order: None,
        }
        .apply(&mut engine.world, &engine.registry)
        .unwrap();
        let mut cine = Cinematic::new("t", 2.0, 10).unwrap();
        for (t, x) in [(0.0, 0.0), (2.0, 10.0)] {
            cine.add_key(
                Target::Name("cube".into()),
                "Transform",
                "translation",
                Key {
                    t,
                    value: json!([x, 0]),
                    ease: Ease::Linear,
                },
            )
            .unwrap();
        }
        cine.add_event(1.0, "milieu").unwrap();
        let before = world_snapshot(&mut engine.world, &engine.registry).unwrap();
        let mut xs = Vec::new();
        let mut render = |engine: &mut Engine, _: &CameraPose| {
            let e = se_command::entity_by_id(&mut engine.world, EntityId(1)).unwrap();
            xs.push(
                engine
                    .world
                    .get::<se_ecs::Transform>(e)
                    .unwrap()
                    .translation
                    .x,
            );
            let img = image::RgbaImage::from_pixel(16, 8, image::Rgba([200, 30, 30, 255]));
            let mut png = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .unwrap();
            Ok(png)
        };
        let mut options = VideoOptions::for_cinematic(&cine);
        options.width = 16;
        options.height = 8;
        let (avi, events) = export_frames(&cine, &mut engine, &options, &mut render).unwrap();
        assert_eq!(avi.len(), 20);
        assert_eq!(inspect_avi(&avi.finish()).unwrap().frames, 20);
        assert_eq!(events, vec![(1.0, "milieu".to_owned())]);
        assert!((xs[10] - 5.0).abs() < 1e-4, "{xs:?}");
        let after = world_snapshot(&mut engine.world, &engine.registry).unwrap();
        assert_eq!(before, after, "monde restauré");
    }
}
