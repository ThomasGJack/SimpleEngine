//! Phase 78 : outils de Miroir, la capture faciale locale.
//!
//! `mirror_from_video` analyse une vidéo donnée en images PNG numérotées (dossier relatif aux
//! assets, ex. sortie de `ffmpeg -i prise.mp4 visage/%04d.png`) et, si on lui donne le son,
//! le combine ; `mirror_from_voice` anime le visage depuis la voix seule (mode dégradé) ;
//! les deux enregistrent un clip `.seface` par `Command::WriteFile`. `mirror_apply` fait jouer
//! un clip à un personnage (composant « FaceCapture », annulable). Rien ne sort de la machine.

use se_character::{
    FACE_CHANNELS, FACE_CLIP_EXTENSION, FaceCapture, FaceClip, FaceTracker, VideoFrame,
    analyze_voice, combine,
};
use se_command::{Command, EntityId};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext, ToolHints};

/// Outils de ce module (pour le catalogue).
pub(crate) const TOOLS: &[&str] = &["mirror_from_video", "mirror_from_voice", "mirror_apply"];

/// Plafond d'images analysées par appel (10 min à 25 i/s).
const MAX_FRAMES: usize = 15_000;

/// Définitions des outils de la phase 78.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::Scenes;
    vec![
        ToolDef {
            name: "mirror_from_video",
            description: "Capture faciale locale depuis une vidéo : `frames` = dossier d'images PNG numérotées (relatif aux assets), `fps` (25 par défaut), `sound` optionnel (.wav/.ogg de la même prise : bouche renforcée par la voix). Enregistre le clip dans `save` (.seface, `confirm: true` pour écraser). Renvoie durée, part des images où le visage est trouvé et ouverture moyenne de la bouche. Rien n'est envoyé hors de la machine.",
            schema: object(
                json!({
                    "frames": { "type": "string" },
                    "fps": { "type": "number" },
                    "sound": { "type": "string" },
                    "save": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["frames", "save"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "mirror_from_voice",
            description: "Anime un visage depuis la voix seule (mode dégradé, local) : `sound` (.wav/.ogg). Bouche estimée par l'énergie, les formants et les fricatives. Enregistre le clip dans `save` (.seface, `confirm: true` pour écraser).",
            schema: object(
                json!({
                    "sound": { "type": "string" },
                    "save": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["sound", "save"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "mirror_apply",
            description: "Fait jouer un clip .seface (`clip`) au visage d'un personnage ou d'une Figure (`id`) ; `loop` pour le répéter. Écrit les blend shapes de la bouche et du sourire à chaque pas. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "clip": { "type": "string" },
                    "loop": { "type": "boolean" }
                }),
                &["id", "clip"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
    ]
}

fn load_png(path: &std::path::Path) -> Result<VideoFrame, String> {
    let img = image::open(path)
        .map_err(|e| format!("image « {} » illisible : {e}", path.display()))?
        .to_rgba8();
    Ok(VideoFrame {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

fn summary_of(clip: &FaceClip) -> Value {
    let n = clip.frames.len().max(1) as f32;
    let mean_open = clip.frames.iter().map(|f| f[0]).sum::<f32>() / n;
    json!({
        "source": clip.source,
        "fps": clip.fps,
        "frames": clip.frames.len(),
        "duration": (clip.duration() * 100.0).round() / 100.0,
        "confidence": clip.confidence,
        "mean_mouth_open": (mean_open * 1000.0).round() / 1000.0,
        "channels": FACE_CHANNELS,
    })
}

impl ToolContext<'_> {
    pub(crate) fn call_mirror(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !TOOLS.contains(&tool) {
            return None;
        }
        if !self.engine.registry.contains("Character") {
            let _ = se_character::register_character_components(&mut self.engine.registry);
        } else if !self.engine.registry.contains("FaceCapture") {
            let _ = self.engine.registry.register::<FaceCapture>("FaceCapture");
        }
        Some(match tool {
            "mirror_from_video" => self.mirror_from_video(client, args),
            "mirror_from_voice" => self.mirror_from_voice(client, args),
            _ => self.mirror_apply(client, args),
        })
    }

    fn voice_clip(&self, rel: &str) -> Result<FaceClip, String> {
        let path = self.assets_root.join(rel);
        if !path.starts_with(self.assets_root) || rel.contains("..") {
            return Err(format!("chemin « {rel} » hors des assets"));
        }
        let (samples, rate) = se_audio::sound_samples(&path).map_err(|e| e.to_string())?;
        Ok(analyze_voice(&samples, rate))
    }

    fn save_face_clip(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
        clip: &FaceClip,
    ) -> Out {
        let rel = arg_str(args, "save")?;
        let path = safe_path(self.assets_root, rel, FACE_CLIP_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez {tool} avec \"confirm\": true pour l'écraser"
            ));
        }
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some((clip.to_pretty_json() + "\n").into_bytes()),
            },
        )?;
        let mut out = summary_of(clip);
        out["saved"] = json!(rel);
        let summary = format!(
            "clip de visage « {rel} » enregistré ({} images, {:.1} s)",
            clip.frames.len(),
            clip.duration()
        );
        Ok((vec![json_text(&out)], summary))
    }

    fn mirror_from_video(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "frames")?;
        if rel.contains("..") {
            return Err(format!("chemin « {rel} » hors des assets"));
        }
        let dir = self.assets_root.join(rel);
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .map_err(|e| format!("dossier d'images « {rel} » illisible : {e}"))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")))
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(format!(
                "aucune image PNG dans « {rel} » ; extraire la vidéo, ex. ffmpeg -i prise.mp4 {rel}/%04d.png"
            ));
        }
        if files.len() > MAX_FRAMES {
            return Err(format!(
                "{} images dans « {rel} » ; maximum {MAX_FRAMES} par appel",
                files.len()
            ));
        }
        let fps = args
            .get("fps")
            .and_then(Value::as_f64)
            .map_or(25.0, |f| f as f32)
            .clamp(1.0, 240.0);
        let mut tracker = FaceTracker::new();
        for f in &files {
            tracker.push(&load_png(f)?);
        }
        let mut clip = tracker.finish(fps);
        if let Some(sound) = args.get("sound").and_then(Value::as_str) {
            clip = combine(&clip, &self.voice_clip(sound)?);
        }
        if clip.confidence < 0.2 {
            return Err(format!(
                "visage trouvé dans {:.0} % des images seulement : cadrer le visage de face, bien éclairé, ou utiliser mirror_from_voice",
                clip.confidence * 100.0
            ));
        }
        self.save_face_clip(client, "mirror_from_video", args, &clip)
    }

    fn mirror_from_voice(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let clip = self.voice_clip(arg_str(args, "sound")?)?;
        if clip.frames.is_empty() {
            return Err("son trop court pour animer un visage".into());
        }
        self.save_face_clip(client, "mirror_from_voice", args, &clip)
    }

    fn mirror_apply(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id >= 1)
            .map(EntityId)
            .ok_or("argument « id » manquant (entier ≥ 1 attendu)")?;
        let rel = arg_str(args, "clip")?;
        let path = safe_path(self.assets_root, rel, FACE_CLIP_EXTENSION)?;
        let clip = FaceClip::from_file(&path).map_err(|e| e.to_string())?;
        let duration = clip.duration();
        let capture = FaceCapture {
            path: rel.to_owned(),
            clip: Some(clip),
            time: 0.0,
            looping: args.get("loop").and_then(Value::as_bool).unwrap_or(false),
            live: None,
        };
        let value = serde_json::to_value(&capture).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "mirror_apply",
            Command::SetComponent {
                id,
                name: "FaceCapture".to_owned(),
                value,
            },
        )?;
        let summary = format!(
            "clip « {rel} » ({duration:.1} s) joué par l'entité {}",
            id.0
        );
        Ok((
            vec![json_text(
                &json!({ "id": id.0, "clip": rel, "duration": duration }),
            )],
            summary,
        ))
    }
}
