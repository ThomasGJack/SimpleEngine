//! Outils MCP des cinématiques, du mode photo et des replays (phase 59) : `cine_create`,
//! `cine_add_key`, `cine_list`, `cine_preview`, `cine_export_video`, `photo_capture`,
//! `photo_save`, `replay_record`, `replay_stop`, `replay_play`.
//!
//! Fichiers écrits par `Command::WriteFile` (annulables, journalisés) ; le monde n'est
//! modifié durablement que par `replay_play` (lot de commandes annulable). Aperçus et
//! exports remettent le monde exactement dans son état d'origine.

use std::fmt::Write as _;
use std::path::Path;

use se_cine::{
    CAMERA_FIELDS, CameraPose, Cinematic, Ease, Key, PhotoFilters, Replay, ReplayRecorder, Target,
    VideoOptions, apply_at, export_frames, find_ffmpeg, inspect_avi, install_replay_system,
    restore, state_commands, transcode_mp4,
};
use se_command::Command;
use se_core::{Engine, snapshot_previous_transforms};
use se_ecs::PhotoResult;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ScreenshotRequest, ToolContent, ToolContext, ToolHints};

fn filter_props() -> Value {
    json!({
        "exposure": { "type": "number", "description": "Exposition en IL, -3 à 3 (0 = neutre)" },
        "contrast": { "type": "number", "description": "Contraste, 0 à 3 (1 = neutre)" },
        "saturation": { "type": "number", "description": "Saturation, 0 à 3 (1 = neutre, 0 = gris)" },
        "vignette": { "type": "number", "description": "Vignette, 0 à 1" },
        "grain": { "type": "number", "description": "Grain, 0 à 1" },
        "monochrome": { "type": "boolean", "description": "Noir et blanc" },
        "seed": { "type": "integer", "description": "Graine du grain" }
    })
}

fn merged(mut base: Value, extra: Value) -> Value {
    if let (Value::Object(b), Value::Object(e)) = (&mut base, extra) {
        b.extend(e);
    }
    base
}

fn cine_path() -> Value {
    json!({ "type": "string", "description": "Chemin du .secine relatif au dossier assets, ex. cine/survol.secine" })
}

/// Filtres, appareil photo et heure des deux outils de photo.
fn photo_props() -> Value {
    merged(
        merged(filter_props(), crate::photo::lens_props()),
        crate::photo::hour_props(),
    )
}

fn camera_props() -> Value {
    json!({
        "eye": { "type": "array", "items": { "type": "number" }, "description": "3D : position de l'œil [x, y, z]" },
        "look_at": { "type": "array", "items": { "type": "number" }, "description": "3D : point regardé [x, y, z]" },
        "center": { "type": "array", "items": { "type": "number" }, "description": "2D : centre de la vue [x, y]" },
        "view_height": { "type": "number", "description": "2D : hauteur visible en mètres" }
    })
}

/// Définitions des outils de la phase 59.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn cine_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    let key_props = json!({
        "t": { "type": "number", "description": "Instant en secondes (0 à la durée)" },
        "value": { "description": "Valeur à cet instant : nombre ou tableau de nombres (interpolés), sinon coupe franche" },
        "ease": { "type": "string", "enum": Ease::names(), "description": "Courbe jusqu'à la clé suivante (défaut linear)" },
        "target": { "description": "Entité animée : nom (composant Name) ou ID" },
        "component": { "type": "string", "description": "Composant, ex. Transform3d, Transform, Camera3d, Sprite" },
        "field": { "type": "string", "description": "Champ pointé, ex. translation, rotation, target, color.3 ; vide = composant entier" },
        "camera": { "type": "string", "enum": CAMERA_FIELDS, "description": "Au lieu de target : champ de la caméra de capture" },
        "event": { "type": "string", "description": "Au lieu de target/camera : événement texte à l'instant t" }
    });
    vec![
        ToolDef {
            name: "cine_create",
            description: "Crée une cinématique .secine vide : `duration` en secondes (≤ 3600), `fps` de l'export vidéo (défaut 24), `name`. Ajoutez ensuite des clés avec cine_add_key. Dans le jeu : `cine.play(chemin)` en Luau, ou le composant `CinePlayback` sur une entité (démarre avec la scène). Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "path": cine_path(),
                    "duration": { "type": "number" },
                    "fps": { "type": "integer", "minimum": 1, "maximum": 120 },
                    "name": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "duration"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "cine_add_key",
            description: "Ajoute des clés à une cinématique (même instant = remplacée). Une clé anime soit un champ de composant d'une entité (`target` + `component` + `field`, ex. {\"target\":\"camera\",\"component\":\"Transform3d\",\"field\":\"translation\",\"t\":0,\"value\":[11,7.5,13]}), soit la caméra de capture (`camera`: eye | look_at | center | view_height), soit un événement texte (`event`). Donnez une clé (champs à la racine) ou plusieurs dans `keys`. Annulable.",
            schema: object(
                merged(
                    json!({
                        "path": cine_path(),
                        "keys": { "type": "array", "items": { "type": "object", "properties": key_props.clone() } }
                    }),
                    key_props,
                ),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "cine_list",
            description: "Sans `path` : liste les cinématiques (.secine) et replays (.sereplay) du dossier assets. Avec `path` : détail d'une cinématique (durée, fps, pistes, clés, caméra, événements) ou d'un replay (ticks, durée, entités).",
            schema: object(json!({ "path": { "type": "string" } }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "cine_preview",
            description: "Image PNG de la cinématique à l'instant `t` (secondes), vue par sa caméra de capture, avec les filtres photo éventuels. Le monde est remis dans son état d'origine. Taille `width`×`height` (défaut 640×360).",
            schema: object(
                merged(
                    json!({
                        "path": cine_path(),
                        "t": { "type": "number" },
                        "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                        "height": { "type": "integer", "minimum": 16, "maximum": 4096 }
                    }),
                    filter_props(),
                ),
                &["path", "t"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "cine_export_video",
            description: "Exporte la cinématique en vidéo AVI MJPEG (`output`, ex. videos/survol.avi), rendue image par image hors écran : `width`×`height` (défaut 640×360), `fps` (défaut celle de la cinématique), `quality` JPEG 1-100 (défaut 85), filtres photo. `replay` : chemin d'un .sereplay joué pendant la cinématique (`speed`, défaut 1). Si ffmpeg est installé, produit aussi un .mp4 à côté (`mp4: false` pour l'éviter). Écraser demande `confirm: true`. Le .avi est annulable ; le monde revient à son état d'origine.",
            schema: object(
                merged(
                    json!({
                        "path": cine_path(),
                        "output": { "type": "string" },
                        "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                        "height": { "type": "integer", "minimum": 16, "maximum": 4096 },
                        "fps": { "type": "integer", "minimum": 1, "maximum": 120 },
                        "quality": { "type": "integer", "minimum": 1, "maximum": 100 },
                        "replay": { "type": "string" },
                        "speed": { "type": "number" },
                        "mp4": { "type": "boolean" },
                        "confirm": { "type": "boolean" }
                    }),
                    filter_props(),
                ),
                &["path", "output"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "photo_capture",
            description: "Mode photo : capture PNG avec caméra libre (3D `eye`/`look_at`, 2D `center`/`view_height`), résolution au choix (`width`×`height`, défaut 1920×1080) et filtres (exposition, contraste, saturation, vignette, grain, noir et blanc). En 3D, règle un vrai appareil photo pour cette image : `look` (portrait, landscape, cinema) ou focale, ouverture, pose, sensibilité ; `subject` place l'appareil devant un objet et le garde net ; `hour` choisit l'heure (« sunset »). Exemple : {\"look\": \"portrait\", \"focal\": 85, \"aperture\": \"f/1.8\", \"subject\": \"Alice\", \"hour\": \"sunset\"}. Renvoie l'image et les réglages utilisés. Ne modifie rien.",
            schema: object(
                merged(
                    merged(
                        json!({
                            "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                            "height": { "type": "integer", "minimum": 16, "maximum": 4096 }
                        }),
                        camera_props(),
                    ),
                    photo_props(),
                ),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "photo_save",
            description: "Comme photo_capture, puis enregistre le PNG dans `output` (ex. photos/village.png). Écraser demande `confirm: true`. Annulable.",
            schema: object(
                merged(
                    merged(
                        json!({
                            "output": { "type": "string" },
                            "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
                            "height": { "type": "integer", "minimum": 16, "maximum": 4096 },
                            "confirm": { "type": "boolean" }
                        }),
                        camera_props(),
                    ),
                    photo_props(),
                ),
                &["output"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        crate::photo::def(),
        ToolDef {
            name: "replay_record",
            description: "Enregistre un replay .sereplay (état du monde à chaque tick). Avec `ticks` : exécute la simulation pendant ce nombre de ticks en enregistrant, puis écrit le fichier. Sans `ticks` : démarre un enregistrement continu (pendant la lecture normale du jeu) terminé par replay_stop. Écraser demande `confirm: true`.",
            schema: object(
                json!({
                    "path": { "type": "string", "description": "Chemin du .sereplay relatif au dossier assets" },
                    "ticks": { "type": "integer", "minimum": 1, "maximum": 72000 },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "replay_stop",
            description: "Termine l'enregistrement continu lancé par replay_record et écrit le fichier .sereplay. Annulable (le fichier).",
            schema: object(json!({}), &[]),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "replay_play",
            description: "Place le monde dans l'état d'un replay à un instant : `tick` (absolu) ou `seconds` depuis le début (défaut : début). Entités créées, supprimées et composants restaurés en un seul lot annulable (undo revient à l'état d'avant).",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "tick": { "type": "integer", "minimum": 0 },
                    "seconds": { "type": "number", "minimum": 0 }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn dim(args: &Map<String, Value>, name: &str, default: u32) -> Result<u32, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (16..=4096).contains(n))
            .ok_or_else(|| format!("« {name} » doit être un entier entre 16 et 4096")),
    }
}

fn filters(args: &Map<String, Value>) -> Result<PhotoFilters, String> {
    let mut map = Map::new();
    for key in [
        "exposure",
        "contrast",
        "saturation",
        "vignette",
        "grain",
        "monochrome",
        "seed",
    ] {
        if let Some(v) = args.get(key) {
            map.insert(key.to_owned(), v.clone());
        }
    }
    serde_json::from_value::<PhotoFilters>(Value::Object(map))
        .map(PhotoFilters::clamped)
        .map_err(|e| format!("filtres photo invalides : {e}"))
}

#[allow(clippy::cast_possible_truncation)]
fn floats<const N: usize>(
    args: &Map<String, Value>,
    name: &str,
) -> Result<Option<[f32; N]>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let items: Option<Vec<f32>> = v
                .as_array()
                .filter(|a| a.len() == N)
                .map(|a| a.iter().map(|n| n.as_f64().map(|n| n as f32)).collect())
                .and_then(|v: Option<Vec<f32>>| v);
            items
                .and_then(|v| v.try_into().ok())
                .map(Some)
                .ok_or_else(|| format!("« {name} » doit être un tableau de {N} nombres"))
        }
    }
}

fn request(pose: &CameraPose, width: u32, height: u32) -> ScreenshotRequest {
    ScreenshotRequest {
        width,
        height,
        center: pose.center,
        view_height: pose.view_height,
        eye: pose.eye,
        look_at: pose.look_at,
    }
}

fn filtered_png(png: Vec<u8>, filters: &PhotoFilters) -> Result<Vec<u8>, String> {
    if filters.is_neutral() {
        return Ok(png);
    }
    let mut img = image_rgba(&png)?;
    let (w, h) = (img.0, img.1);
    filters.apply(&mut img.2, w, h);
    encode_png(&img.2, w, h)
}

fn image_rgba(png: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| format!("capture PNG illisible : {e}"))?
        .to_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

fn encode_png(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let img =
        image::RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or("image de taille incohérente")?;
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| format!("encodage PNG impossible : {e}"))?;
    Ok(out)
}

fn list_files(root: &Path, dir: &Path, ext: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            list_files(root, &path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext)
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

impl ToolContext<'_> {
    fn load_cine(&self, rel: &str) -> Result<Cinematic, String> {
        let path = safe_path(self.assets_root, rel, "secine")?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            format!("cinématique « {rel} » illisible ({e}) : créez-la d'abord avec cine_create")
        })?;
        Cinematic::from_json(&text, rel).map_err(|e| e.to_string())
    }

    fn load_replay(&self, rel: &str) -> Result<Replay, String> {
        let path = safe_path(self.assets_root, rel, "sereplay")?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            format!("replay « {rel} » illisible ({e}) : enregistrez-le avec replay_record")
        })?;
        Replay::from_json(&text, rel).map_err(|e| e.to_string())
    }

    pub(crate) fn write_file(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        ext: &str,
        bytes: Vec<u8>,
        overwrite_ok: bool,
    ) -> Result<String, String> {
        let path = safe_path(self.assets_root, rel, ext)?;
        if path.exists() && !overwrite_ok {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez {tool} avec \"confirm\": true pour l'écraser"
            ));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("dossier de « {rel} » impossible à créer : {e}"))?;
        }
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(bytes),
            },
        )?;
        Ok(path.to_string_lossy().into_owned())
    }

    fn capture_pose(
        &mut self,
        pose: &CameraPose,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        let Some(capture) = self.screenshot.as_mut() else {
            return Err("capture indisponible : ce moteur tourne sans rendu (pas de GPU)".into());
        };
        capture(self.engine, &request(pose, width, height))
    }

    fn cine_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let duration = args
            .get("duration")
            .and_then(Value::as_f64)
            .ok_or("argument « duration » manquant (secondes)")?;
        let fps = args
            .get("fps")
            .and_then(Value::as_u64)
            .map_or(24, |f| u32::try_from(f).unwrap_or(0));
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| stem(&rel), str::to_owned);
        let cine = Cinematic::new(name, duration, fps).map_err(|e| e.to_string())?;
        self.write_file(
            client,
            "cine_create",
            &rel,
            "secine",
            cine.to_json().into_bytes(),
            confirmed(args),
        )?;
        let summary = format!("cinématique « {rel} » créée ({duration} s, {fps} i/s)");
        Ok((
            vec![json_text(
                &json!({"path": rel, "duration": duration, "fps": fps}),
            )],
            summary,
        ))
    }

    fn cine_add_key(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let mut cine = self.load_cine(&rel)?;
        let keys: Vec<Map<String, Value>> = match args.get("keys").and_then(Value::as_array) {
            Some(list) => list
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    k.as_object()
                        .cloned()
                        .ok_or_else(|| format!("keys[{i}] : objet attendu"))
                })
                .collect::<Result<_, _>>()?,
            None => vec![args.clone()],
        };
        for (i, k) in keys.iter().enumerate() {
            add_one(&mut cine, k).map_err(|e| {
                if keys.len() > 1 {
                    format!("keys[{i}] : {e}")
                } else {
                    e
                }
            })?;
        }
        self.write_file(
            client,
            "cine_add_key",
            &rel,
            "secine",
            cine.to_json().into_bytes(),
            true,
        )?;
        let total: usize = cine.tracks.iter().map(|t| t.keys.len()).sum::<usize>()
            + cine.camera.values().map(Vec::len).sum::<usize>();
        let summary = format!(
            "{} clé(s) ajoutée(s) à « {rel} » ({} piste(s), {total} clé(s), {} événement(s))",
            keys.len(),
            cine.tracks.len() + cine.camera.len(),
            cine.events.len()
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn cine_list(&mut self, args: &Map<String, Value>) -> Out {
        if let Some(rel) = args.get("path").and_then(Value::as_str) {
            if rel.ends_with(".sereplay") {
                let replay = self.load_replay(rel)?;
                let state = replay.state_at(replay.end_tick);
                let info = json!({
                    "path": rel,
                    "tick_rate": replay.tick_rate,
                    "start_tick": replay.start_tick,
                    "end_tick": replay.end_tick,
                    "duration": replay.duration(),
                    "frames_with_changes": replay.frames.len(),
                    "entities_at_end": state.len(),
                });
                return Ok((vec![json_text(&info)], format!("replay « {rel} » lu")));
            }
            let cine = self.load_cine(rel)?;
            let tracks: Vec<Value> = cine
                .tracks
                .iter()
                .map(|t| {
                    json!({
                        "target": t.target, "component": t.component, "field": t.field,
                        "keys": t.keys.len(),
                        "from": t.keys.first().map(|k| k.t), "to": t.keys.last().map(|k| k.t)
                    })
                })
                .collect();
            let camera: Map<String, Value> = cine
                .camera
                .iter()
                .map(|(f, k)| (f.clone(), json!(k.len())))
                .collect();
            let info = json!({
                "path": rel, "name": cine.name, "duration": cine.duration, "fps": cine.fps,
                "frames": cine.frame_count(cine.fps), "tracks": tracks, "camera": camera,
                "events": cine.events,
            });
            return Ok((vec![json_text(&info)], format!("cinématique « {rel} » lue")));
        }
        let mut cines = Vec::new();
        let mut replays = Vec::new();
        list_files(self.assets_root, self.assets_root, "secine", &mut cines);
        list_files(self.assets_root, self.assets_root, "sereplay", &mut replays);
        let summary = format!(
            "{} cinématique(s), {} replay(s)",
            cines.len(),
            replays.len()
        );
        Ok((
            vec![json_text(
                &json!({ "cinematics": cines, "replays": replays }),
            )],
            summary,
        ))
    }

    fn cine_preview(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let cine = self.load_cine(&rel)?;
        let t = args
            .get("t")
            .and_then(Value::as_f64)
            .ok_or("argument « t » manquant (secondes)")?
            .clamp(0.0, cine.duration);
        let (w, h) = (dim(args, "width", 640)?, dim(args, "height", 360)?);
        let filters = filters(args)?;
        let inverses = apply_at(&cine, &mut self.engine.world, &self.engine.registry, t)
            .map_err(|e| e.to_string())?;
        snapshot_previous_transforms(&mut self.engine.world);
        let shot = self.capture_pose(&cine.camera_at(t), w, h);
        let restored = restore(&mut self.engine.world, &self.engine.registry, inverses);
        snapshot_previous_transforms(&mut self.engine.world);
        restored.map_err(|e| format!("monde non restauré après l'aperçu : {e}"))?;
        let png = filtered_png(shot?, &filters)?;
        let summary = format!("aperçu de « {rel} » à {t:.2} s ({w}×{h})");
        Ok((
            vec![ToolContent::Png(png), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn cine_export_video(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let output = arg_str(args, "output")?.to_owned();
        let out_path = safe_path(self.assets_root, &output, "avi")?;
        if out_path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {output} » existe déjà. Rappelez cine_export_video avec \"confirm\": true pour l'écraser"
            ));
        }
        let cine = self.load_cine(&rel)?;
        let mut options = VideoOptions::for_cinematic(&cine);
        options.width = dim(args, "width", 640)?;
        options.height = dim(args, "height", 360)?;
        if let Some(fps) = args.get("fps").and_then(Value::as_u64) {
            options.fps = u32::try_from(fps)
                .ok()
                .filter(|f| (1..=120).contains(f))
                .ok_or("« fps » doit être entre 1 et 120")?;
        }
        if let Some(q) = args.get("quality").and_then(Value::as_u64) {
            options.quality = u8::try_from(q.clamp(1, 100)).unwrap_or(85);
        }
        options.filters = filters(args)?;
        if let Some(replay) = args.get("replay").and_then(Value::as_str) {
            let speed = args.get("speed").and_then(Value::as_f64).unwrap_or(1.0);
            if !(speed.is_finite() && speed > 0.0) {
                return Err("« speed » doit être un nombre > 0".into());
            }
            options.replay = Some((self.load_replay(replay)?, speed));
        }
        let start = std::time::Instant::now();
        let Some(capture) = self.screenshot.as_mut() else {
            return Err("capture indisponible : ce moteur tourne sans rendu (pas de GPU)".into());
        };
        let (w, h) = (options.width, options.height);
        let mut render =
            |engine: &mut Engine, pose: &CameraPose| capture(engine, &request(pose, w, h));
        let (avi, events) =
            export_frames(&cine, self.engine, &options, &mut render).map_err(|e| e.to_string())?;
        let bytes = avi.finish();
        let info = inspect_avi(&bytes).map_err(|e| e.to_string())?;
        let size = bytes.len();
        let written = self.write_file(client, "cine_export_video", &output, "avi", bytes, true)?;
        let want_mp4 = args.get("mp4").and_then(Value::as_bool).unwrap_or(true);
        let mp4 = if want_mp4 && find_ffmpeg().is_some() {
            let mp4_rel = format!("{}.mp4", output.trim_end_matches(".avi"));
            let mp4_path = Path::new(&written).with_extension("mp4");
            match transcode_mp4(Path::new(&written), &mp4_path) {
                Ok(()) => json!(mp4_rel),
                Err(e) => json!(format!("échec : {e}")),
            }
        } else {
            Value::Null
        };
        let seconds = start.elapsed().as_secs_f64();
        let result = json!({
            "output": output,
            "frames": info.frames,
            "fps": info.fps,
            "size": [info.width, info.height],
            "duration": f64::from(info.frames) / f64::from(info.fps.max(1)),
            "bytes": size,
            "codec": info.codec,
            "mp4": mp4,
            "events": events.iter().map(|(t, text)| json!({"t": t, "text": text})).collect::<Vec<_>>(),
            "render_seconds": (seconds * 10.0).round() / 10.0,
        });
        let summary = format!(
            "vidéo « {output} » : {} images à {} i/s ({}×{}, {} Ko) en {seconds:.1} s",
            info.frames,
            info.fps,
            info.width,
            info.height,
            size / 1024
        );
        Ok((
            vec![json_text(&result), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn photo(&mut self, args: &Map<String, Value>) -> Result<(Vec<u8>, String, Value), String> {
        let (w, h) = (dim(args, "width", 1920)?, dim(args, "height", 1080)?);
        let pose = CameraPose {
            center: floats::<2>(args, "center")?,
            view_height: args
                .get("view_height")
                .and_then(Value::as_f64)
                .map(|v| v as f32),
            eye: floats::<3>(args, "eye")?,
            look_at: floats::<3>(args, "look_at")?,
        };
        let filters = filters(args)?;
        let prepared = self.prepare_photo(args)?;
        let captured = self.capture_pose(&pose, w, h);
        let used = self.finish_photo(prepared);
        let png = filtered_png(captured?, &filters)?;
        let mut summary = format!("photo {w}×{h}");
        let mut value = Value::Null;
        if let Some(PhotoResult(reading)) = used {
            let _ = write!(summary, " : {}", reading.sentence());
            value = serde_json::to_value(reading).map_err(|e| e.to_string())?;
        }
        Ok((png, summary, value))
    }

    fn photo_capture(&mut self, args: &Map<String, Value>) -> Out {
        let (png, summary, used) = self.photo(args)?;
        Ok((photo_answer(png, &summary, &used), summary))
    }

    fn photo_save(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let output = arg_str(args, "output")?.to_owned();
        safe_path(self.assets_root, &output, "png")?;
        let (png, summary, used) = self.photo(args)?;
        self.write_file(
            client,
            "photo_save",
            &output,
            "png",
            png.clone(),
            confirmed(args),
        )?;
        let summary = format!("{summary}, enregistrée dans « {output} »");
        Ok((photo_answer(png, &summary, &used), summary))
    }

    fn replay_record(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let path = safe_path(self.assets_root, &rel, "sereplay")?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez replay_record avec \"confirm\": true pour l'écraser"
            ));
        }
        if self.engine.world.contains_resource::<ReplayRecorder>() {
            return Err(
                "un enregistrement est déjà en cours : terminez-le avec replay_stop".into(),
            );
        }
        let rate = 1.0 / self.engine.step().as_secs_f64();
        let mut recorder = ReplayRecorder::new(self.engine.registry.clone(), rate);
        match args.get("ticks").and_then(Value::as_u64) {
            Some(ticks) => {
                // État initial, puis un enregistrement à la fin de chaque tick.
                let first = self.engine.tick_count();
                recorder
                    .capture_at(&mut self.engine.world, first)
                    .map_err(|e| e.to_string())?;
                for _ in 0..ticks {
                    self.engine.tick();
                    let tick = self.engine.tick_count();
                    recorder
                        .capture_at(&mut self.engine.world, tick)
                        .map_err(|e| e.to_string())?;
                }
                let replay = recorder.finish();
                let text = replay.to_json();
                let bytes = text.len();
                self.write_file(
                    client,
                    "replay_record",
                    &rel,
                    "sereplay",
                    text.into_bytes(),
                    true,
                )?;
                let summary = format!(
                    "replay « {rel} » : {ticks} tick(s) enregistrés ({:.2} s, {} Ko), tick actuel {}",
                    replay.duration(),
                    bytes / 1024,
                    self.engine.tick_count()
                );
                Ok((vec![ToolContent::Text(summary.clone())], summary))
            }
            None => {
                install_replay_system(self.engine);
                recorder.path = Some(rel.clone());
                self.engine.world.insert_resource(recorder);
                let summary = format!(
                    "enregistrement continu vers « {rel} » démarré : lancez la simulation (run/step) puis replay_stop"
                );
                Ok((vec![ToolContent::Text(summary.clone())], summary))
            }
        }
    }

    fn replay_stop(&mut self, client: &str) -> Out {
        let recorder = self
            .engine
            .world
            .remove_resource::<ReplayRecorder>()
            .ok_or(
                "aucun enregistrement en cours : démarrez-en un avec replay_record (sans ticks)",
            )?;
        let rel = recorder
            .path
            .clone()
            .ok_or("enregistrement sans fichier de destination")?;
        let ticks = recorder.recorded_ticks();
        let error = recorder.last_error.clone();
        let replay = recorder.finish();
        self.write_file(
            client,
            "replay_stop",
            &rel,
            "sereplay",
            replay.to_json().into_bytes(),
            true,
        )?;
        let mut summary = format!(
            "replay « {rel} » écrit : {ticks} tick(s), {:.2} s",
            replay.duration()
        );
        if let Some(e) = error {
            summary.push_str(&format!(" (dernière erreur : {e})"));
        }
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn replay_play(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let replay = self.load_replay(&rel)?;
        let tick = match (
            args.get("tick").and_then(Value::as_u64),
            args.get("seconds").and_then(Value::as_f64),
        ) {
            (Some(tick), _) => {
                if !(replay.start_tick..=replay.end_tick).contains(&tick) {
                    return Err(format!(
                        "tick {tick} hors du replay « {rel} » (ticks {} à {})",
                        replay.start_tick, replay.end_tick
                    ));
                }
                tick
            }
            (None, Some(s)) => replay.tick_at(s),
            (None, None) => replay.start_tick,
        };
        let state = replay.state_at(tick);
        let commands = state_commands(&mut self.engine.world, &self.engine.registry, &state)
            .map_err(|e| e.to_string())?;
        let changes = commands.len();
        self.execute(
            client,
            "replay_play",
            Command::Batch {
                label: format!("replay {rel} tick {tick}"),
                commands,
            },
        )?;
        snapshot_previous_transforms(&mut self.engine.world);
        let summary = format!(
            "monde placé au tick {tick} de « {rel} » ({changes} changement(s), {} entité(s))",
            state.len()
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    pub(crate) fn call_cine(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "cine_create" => self.cine_create(client, args),
            "cine_add_key" => self.cine_add_key(client, args),
            "cine_list" => self.cine_list(args),
            "cine_preview" => self.cine_preview(args),
            "cine_export_video" => self.cine_export_video(client, args),
            "photo_capture" => self.photo_capture(args),
            "photo_save" => self.photo_save(client, args),
            "photo_camera" => self.photo_camera(client, args),
            "replay_record" => self.replay_record(client, args),
            "replay_stop" => self.replay_stop(client),
            "replay_play" => self.replay_play(client, args),
            _ => return None,
        })
    }
}

/// Image, réglages de l'appareil s'il y en a un, et résumé.
fn photo_answer(png: Vec<u8>, summary: &str, used: &Value) -> Vec<ToolContent> {
    let mut content = vec![ToolContent::Png(png)];
    if !used.is_null() {
        content.push(json_text(used));
    }
    content.push(ToolContent::Text(summary.to_owned()));
    content
}

fn stem(rel: &str) -> String {
    Path::new(rel)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn add_one(cine: &mut Cinematic, k: &Map<String, Value>) -> Result<(), String> {
    let t = k
        .get("t")
        .and_then(Value::as_f64)
        .ok_or("« t » manquant (instant en secondes)")?;
    if let Some(text) = k.get("event").and_then(Value::as_str) {
        return cine.add_event(t, text).map_err(|e| e.to_string());
    }
    let value = k
        .get("value")
        .cloned()
        .ok_or("« value » manquant (nombre ou tableau de nombres)")?;
    let ease: Ease = match k.get("ease") {
        None | Some(Value::Null) => Ease::Linear,
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
            format!(
                "courbe « {} » inconnue ; courbes : {}",
                v.as_str().unwrap_or("?"),
                Ease::names().join(", ")
            )
        })?,
    };
    let key = Key { t, value, ease };
    if let Some(field) = k.get("camera").and_then(Value::as_str) {
        return cine.add_camera_key(field, key).map_err(|e| e.to_string());
    }
    let target = match k.get("target") {
        Some(Value::String(name)) => Target::Name(name.clone()),
        Some(v) if v.as_u64().is_some_and(|id| id >= 1) => Target::Id(v.as_u64().unwrap_or(1)),
        _ => {
            return Err(
                "« target » manquant : nom ou ID de l'entité (ou donnez « camera » ou « event »)"
                    .into(),
            );
        }
    };
    let component = k
        .get("component")
        .and_then(Value::as_str)
        .ok_or("« component » manquant, ex. Transform3d")?;
    let field = k.get("field").and_then(Value::as_str).unwrap_or_default();
    cine.add_key(target, component, field, key)
        .map_err(|e| e.to_string())
}
