//! Phase 43 : l'IA voit et joue.
//!
//! - `view_from` : vue du dessus ou vue personnage (2D et 3D), centrée sur une entité ;
//! - `record_video` : courte vidéo (GIF enregistré + planche PNG des images pour l'IA) ;
//! - `read_ui` : textes à l'écran (composants `UiLabel`), lisibles même sans fenêtre ;
//! - `observe` : ce qui entoure un personnage (noms, distances, directions) ;
//! - `press_action` : l'IA tient des actions d'`input.toml` comme un joueur, N ticks ;
//! - `touch_play` : l'IA joue avec des doigts, comme sur un téléphone ([`crate::fingers`]) ;
//! - `playtest_report` : rapport de playtest / de bugs en Markdown, avec les erreurs vues.

use se_command::{Command, EntityId, entity_by_id, existing_ids};
use se_ecs::{Name, Transform, Transform3d, UiLabel};
use se_script::{LogLevel, ScriptActions, ScriptHost};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ScreenshotRequest, ToolContent, ToolDef, ToolHints};

/// Images au plus dans une vidéo.
pub const MAX_VIDEO_FRAMES: u64 = 24;
/// Ticks au plus simulés par `press_action` ou `record_video`.
pub const MAX_PLAY_TICKS: u64 = 1200;

fn id_prop() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "ID stable de l'entité" })
}

fn view_props() -> Value {
    json!({
        "view": { "type": "string", "enum": ["top", "character"], "description": "top = vue du dessus, character = vue proche du personnage (3D : derrière lui)" },
        "target": id_prop(),
        "distance": { "type": "number", "minimum": 1, "description": "Hauteur visible (2D) ou distance de la caméra (3D), en mètres" },
        "width": { "type": "integer", "minimum": 16, "maximum": 4096 },
        "height": { "type": "integer", "minimum": 16, "maximum": 4096 }
    })
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let mut video = view_props();
    if let Some(map) = video.as_object_mut() {
        map.insert(
            "ticks".into(),
            json!({ "type": "integer", "minimum": 1, "maximum": MAX_PLAY_TICKS, "description": "Durée simulée (20 ticks = 1 s à 20 Hz), défaut 40" }),
        );
        map.insert(
            "frames".into(),
            json!({ "type": "integer", "minimum": 2, "maximum": MAX_VIDEO_FRAMES, "description": "Nombre d'images, défaut 8" }),
        );
        map.insert(
            "path".into(),
            json!({ "type": "string", "description": "GIF à écrire sous les assets, défaut captures/video.gif" }),
        );
    }
    vec![
        ToolDef {
            name: "view_from",
            description: "Capture d'écran depuis un point de vue : `view: \"top\"` (dessus) ou `\"character\"` (proche du personnage `target` ; en 3D derrière et au-dessus de lui). `distance` règle le cadrage. Renvoie une image PNG. Le HUD (UiLabel) est dessiné dessus.",
            schema: object(view_props(), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "record_video",
            description: "Filme une courte séquence : fait avancer la simulation de `ticks` en prenant `frames` images (vue `view`/`target` comme view_from). Écrit un GIF animé (`path`, défaut captures/video.gif) et renvoie une planche PNG de toutes les images, numérotées dans l'ordre, pour voir le mouvement. Met la simulation en pause.",
            schema: object(video, &[]),
            permission: Permission::Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "read_ui",
            description: "Lit l'interface affichée au joueur : chaque texte à l'écran (composants UiLabel) avec son rôle (objectif, dialogue…), sa position et s'il est visible. Fonctionne sans fenêtre.",
            schema: object(
                json!({ "all": { "type": "boolean", "description": "Inclure les textes masqués" } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "observe",
            description: "Ce que perçoit le personnage `id` : les entités dans un rayon `radius` (défaut 15 m), triées par distance, avec nom, position, distance, direction (« est », « nord-ouest »…), composants et données (Data). À utiliser pour décider où aller.",
            schema: object(
                json!({ "id": id_prop(), "radius": { "type": "number", "minimum": 0.5 } }),
                &["id"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "press_action",
            description: "Joue comme un joueur : tient les actions d'input.toml `actions` (ex. [\"move_right\", \"interact\"]) pendant `ticks` ticks (défaut 1 ; 20 = 1 s), avec la valeur `value` (0 à 1, défaut 1), puis les relâche. `player` : joueur de l'écran (défaut 1). `motion` : pour une action de visée (souris, stick), degrés tournés au total pendant ces ticks (sans `motion` : comme un stick poussé à `value`). `mouse` : point du monde 2D visé à la souris ([x, y], lu par `input.mouse_position`). La simulation est mise en pause et avance de ces ticks. Renvoie la position de `watch` (une entité, souvent le personnage) avant/après et les nouveaux logs.",
            schema: object(
                json!({
                    "actions": { "type": "array", "items": { "type": "string" } },
                    "ticks": { "type": "integer", "minimum": 1, "maximum": MAX_PLAY_TICKS },
                    "value": { "type": "number", "minimum": 0, "maximum": 1 },
                    "player": { "type": "integer", "minimum": 1 },
                    "motion": { "type": "number", "minimum": 0 },
                    "mouse": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "watch": id_prop()
                }),
                &["actions"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        crate::fingers::def(),
        ToolDef {
            name: "playtest_report",
            description: "Écrit le rapport d'un playtest en Markdown (`path` sous les assets, défaut reports/playtest.md ; écraser demande `confirm: true`) : `title`, `summary`, `result` (ex. « quête terminée »), `steps` (ce que l'IA a fait), `bugs` ([{\"title\", \"severity\": \"bloquant|majeur|mineur\", \"steps\", \"expected\", \"actual\"}]). Les erreurs de scripts et d'outils vues pendant la partie sont ajoutées automatiquement. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "title": { "type": "string" },
                    "summary": { "type": "string" },
                    "result": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "string" } },
                    "bugs": { "type": "array", "items": { "type": "object" } },
                    "confirm": { "type": "boolean" }
                }),
                &["title"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

/// Position d'une entité : (x, y, z) et vrai si elle est en 3D.
pub(crate) fn position(
    ctx: &mut ToolContext<'_>,
    id: EntityId,
) -> Result<([f32; 3], bool), String> {
    let world = &mut ctx.engine.world;
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    if let Some(t) = world.get::<Transform3d>(entity) {
        return Ok(([t.translation.x, t.translation.y, t.translation.z], true));
    }
    if let Some(t) = world.get::<Transform>(entity) {
        return Ok(([t.translation.x, t.translation.y, 0.0], false));
    }
    Err(format!(
        "l'entité {id} n'a ni Transform ni Transform3d : pas de position"
    ))
}

pub(crate) fn opt_id(args: &Map<String, Value>, name: &str) -> Result<Option<EntityId>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|id| *id >= 1)
            .map(|id| Some(EntityId(id)))
            .ok_or_else(|| format!("argument « {name} » invalide (entier ≥ 1 attendu)")),
    }
}

pub(crate) fn opt_u64(
    args: &Map<String, Value>,
    name: &str,
    default: u64,
    max: u64,
) -> Result<u64, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=max).contains(n))
            .ok_or_else(|| format!("« {name} » doit être un entier entre 1 et {max}")),
    }
}

/// Direction lisible d'un vecteur (x vers l'est, y vers le nord en 2D ; −z vers le nord en 3D).
fn direction(dx: f32, dy: f32) -> &'static str {
    if dx.hypot(dy) < 0.3 {
        return "ici";
    }
    let angle = dy.atan2(dx).to_degrees();
    const NAMES: [&str; 8] = [
        "est",
        "nord-est",
        "nord",
        "nord-ouest",
        "ouest",
        "sud-ouest",
        "sud",
        "sud-est",
    ];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = (((angle + 360.0 + 22.5) % 360.0) / 45.0) as usize;
    NAMES[index.min(7)]
}

impl ToolContext<'_> {
    fn view_request(&mut self, args: &Map<String, Value>) -> Result<ScreenshotRequest, String> {
        let dim = |name: &str, default: u32| -> Result<u32, String> {
            match args.get(name) {
                None => Ok(default),
                Some(v) => v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (16..=4096).contains(n))
                    .ok_or_else(|| format!("« {name} » doit être un entier entre 16 et 4096")),
            }
        };
        let view = args.get("view").and_then(Value::as_str).unwrap_or("top");
        if !matches!(view, "top" | "character") {
            return Err(format!(
                "vue « {view} » inconnue ; vues : top (dessus), character (personnage)"
            ));
        }
        let target = opt_id(args, "target")?;
        if view == "character" && target.is_none() {
            return Err(
                "la vue « character » demande `target` : l'ID du personnage (voir query_entities)"
                    .into(),
            );
        }
        #[allow(clippy::cast_possible_truncation)]
        let distance = args
            .get("distance")
            .and_then(Value::as_f64)
            .map(|d| d as f32);
        let mut request = ScreenshotRequest {
            width: dim("width", 960)?,
            height: dim("height", 540)?,
            center: None,
            view_height: None,
            eye: None,
            look_at: None,
        };
        let Some(target) = target else {
            request.view_height = distance;
            return Ok(request);
        };
        let ([x, y, z], is_3d) = position(self, target)?;
        if is_3d {
            if view == "top" {
                let d = distance.unwrap_or(25.0);
                request.eye = Some([x, y + d, z + d * 0.02]);
                request.look_at = Some([x, y, z]);
            } else {
                let d = distance.unwrap_or(5.0);
                request.eye = Some([x, y + d * 0.5 + 1.0, z + d]);
                request.look_at = Some([x, y + 1.0, z]);
            }
        } else {
            request.center = Some([x, y]);
            request.view_height = Some(distance.unwrap_or(if view == "top" { 20.0 } else { 7.0 }));
        }
        Ok(request)
    }

    pub(crate) fn capture(&mut self, request: &ScreenshotRequest) -> Result<Vec<u8>, String> {
        let Some(capture) = self.screenshot.as_mut() else {
            return Err(
                "capture indisponible : ce moteur tourne sans rendu (pas de GPU)".to_owned(),
            );
        };
        capture(self.engine, request)
    }

    fn view_from(&mut self, args: &Map<String, Value>) -> Out {
        let request = self.view_request(args)?;
        let png = self.capture(&request)?;
        let s = format!(
            "vue « {} » {}×{}, tick {}",
            args.get("view").and_then(Value::as_str).unwrap_or("top"),
            request.width,
            request.height,
            self.engine.tick_count()
        );
        Ok((vec![ToolContent::Png(png), ToolContent::Text(s.clone())], s))
    }

    fn record_video(&mut self, args: &Map<String, Value>) -> Out {
        let ticks = opt_u64(args, "ticks", 40, MAX_PLAY_TICKS)?;
        let frames = opt_u64(args, "frames", 8, MAX_VIDEO_FRAMES)?.max(2);
        let rel = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("captures/video.gif");
        let path = safe_path(self.assets_root, rel, "gif")?;
        let mut request = self.view_request(args)?;
        if args.get("width").is_none() {
            request.width = 480;
            request.height = 270;
        }
        self.run.paused = true;
        let mut images = Vec::new();
        let mut at_ticks = Vec::new();
        let start = self.engine.tick_count();
        for i in 0..frames {
            if i > 0 {
                let target_tick = start + ticks * i / (frames - 1);
                let n = target_tick.saturating_sub(self.engine.tick_count());
                self.engine.run_ticks(n);
            }
            // La vue suit la cible si elle bouge.
            if args.get("target").is_some() {
                request = ScreenshotRequest {
                    width: request.width,
                    height: request.height,
                    ..self.view_request(args)?
                };
            }
            let png = self.capture(&request)?;
            let img = image::load_from_memory(&png)
                .map_err(|e| format!("image capturée illisible : {e}"))?
                .to_rgba8();
            images.push(img);
            at_ticks.push(self.engine.tick_count());
        }
        // GIF animé.
        let mut gif = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut gif, 10);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .map_err(|e| format!("GIF : {e}"))?;
            let delay_ms = (ticks * 50 / (frames - 1)).clamp(20, 2000);
            #[allow(clippy::cast_possible_truncation)]
            let delay = image::Delay::from_numer_denom_ms(delay_ms as u32, 1);
            for img in &images {
                encoder
                    .encode_frame(image::Frame::from_parts(img.clone(), 0, 0, delay))
                    .map_err(|e| format!("GIF : {e}"))?;
            }
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("dossier impossible : {e}"))?;
        }
        std::fs::write(&path, &gif).map_err(|e| format!("« {rel} » impossible à écrire : {e}"))?;
        // Planche : 4 images par ligne, séparées de 4 px.
        let (w, h) = (request.width, request.height);
        let cols = 4u32.min(u32::try_from(images.len()).unwrap_or(4));
        let rows = u32::try_from(images.len()).unwrap_or(1).div_ceil(cols);
        let gap = 4;
        let mut sheet = image::RgbaImage::from_pixel(
            cols * (w + gap) - gap,
            rows * (h + gap) - gap,
            image::Rgba([20, 20, 24, 255]),
        );
        for (i, img) in images.iter().enumerate() {
            let i = u32::try_from(i).unwrap_or(0);
            let (cx, cy) = ((i % cols) * (w + gap), (i / cols) * (h + gap));
            image::imageops::overlay(&mut sheet, img, i64::from(cx), i64::from(cy));
        }
        let mut png = Vec::new();
        sheet
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| format!("planche PNG : {e}"))?;
        let s = format!(
            "vidéo de {} images sur {ticks} ticks ({:.1} s) écrite dans « {rel} »",
            images.len(),
            ticks as f32 / 20.0
        );
        Ok((
            vec![
                ToolContent::Png(png),
                ToolContent::Text(s.clone()),
                json_text(
                    &json!({ "gif": rel, "frames_at_ticks": at_ticks, "grid_columns": cols }),
                ),
            ],
            s,
        ))
    }

    fn read_ui(&mut self, args: &Map<String, Value>) -> Out {
        let all = args.get("all").and_then(Value::as_bool) == Some(true);
        let world = &mut self.engine.world;
        let mut rows = Vec::new();
        for id in existing_ids(world) {
            let Ok(entity) = entity_by_id(world, id) else {
                continue;
            };
            let Some(label) = world.get::<UiLabel>(entity) else {
                continue;
            };
            if !all && !label.visible {
                continue;
            }
            rows.push(json!({
                "id": id.0,
                "text": label.text,
                "role": label.role,
                "position": label.position,
                "visible": label.visible,
            }));
        }
        rows.sort_by(|a, b| {
            let y = |v: &Value| v["position"][1].as_f64().unwrap_or(0.0);
            y(a).total_cmp(&y(b))
        });
        let text: Vec<String> = rows
            .iter()
            .map(|r| {
                let role = r["role"].as_str().unwrap_or_default();
                let t = r["text"].as_str().unwrap_or_default();
                if role.is_empty() {
                    format!("- {t}")
                } else {
                    format!("- [{role}] {t}")
                }
            })
            .collect();
        let s = format!("{} texte(s) à l'écran", rows.len());
        Ok((
            vec![
                ToolContent::Text(if text.is_empty() {
                    "aucun texte à l'écran (aucun composant UiLabel visible)".into()
                } else {
                    text.join("\n")
                }),
                json_text(&json!({ "labels": rows })),
            ],
            s,
        ))
    }

    fn observe(&mut self, args: &Map<String, Value>) -> Out {
        let id = opt_id(args, "id")?.ok_or("argument « id » manquant (le personnage)")?;
        #[allow(clippy::cast_possible_truncation)]
        let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(15.0) as f32;
        let (me, is_3d) = position(self, id)?;
        let mut rows = Vec::new();
        for other in existing_ids(&mut self.engine.world) {
            if other == id {
                continue;
            }
            let Ok((p, _)) = position(self, other) else {
                continue;
            };
            // Plan de jeu : (x, y) en 2D, (x, −z) en 3D.
            let (dx, dy) = if is_3d {
                (p[0] - me[0], me[2] - p[2])
            } else {
                (p[0] - me[0], p[1] - me[1])
            };
            let dist = dx.hypot(dy);
            if dist > radius {
                continue;
            }
            let world = &mut self.engine.world;
            let Ok(entity) = entity_by_id(world, other) else {
                continue;
            };
            let name = world.get::<Name>(entity).map(|n| n.0.clone());
            let components = self
                .engine
                .registry
                .serialize_entity(world, entity)
                .map_err(|e| e.to_string())?;
            let data = components.get("Data").cloned();
            rows.push((
                dist,
                json!({
                    "id": other.0,
                    "name": name,
                    "position": if is_3d { json!(p) } else { json!([p[0], p[1]]) },
                    "distance": (dist * 100.0).round() / 100.0,
                    "direction": direction(dx, dy),
                    "offset": [(dx * 100.0).round() / 100.0, (dy * 100.0).round() / 100.0],
                    "components": components.keys().collect::<Vec<_>>(),
                    "data": data,
                }),
            ));
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let lines: Vec<String> = rows
            .iter()
            .map(|(_, r)| {
                format!(
                    "- {} (id {}) : {} m, {}",
                    r["name"].as_str().unwrap_or("sans nom"),
                    r["id"],
                    r["distance"],
                    r["direction"].as_str().unwrap_or("?")
                )
            })
            .collect();
        let me_json = if is_3d {
            json!(me)
        } else {
            json!([me[0], me[1]])
        };
        let s = format!("{} entité(s) à moins de {radius} m", rows.len());
        let list: Vec<Value> = rows.into_iter().map(|(_, r)| r).collect();
        Ok((
            vec![
                ToolContent::Text(format!(
                    "personnage {id} en {me_json} ; autour :\n{}",
                    if lines.is_empty() {
                        "(rien)".to_owned()
                    } else {
                        lines.join("\n")
                    }
                )),
                json_text(&json!({ "self": { "id": id.0, "position": me_json }, "around": list })),
            ],
            s,
        ))
    }

    fn press_action(&mut self, args: &Map<String, Value>) -> Out {
        let actions: Vec<String> = match args.get("actions") {
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| v.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .ok_or("« actions » doit être une liste de noms d'actions")?,
            Some(Value::String(s)) => vec![s.clone()],
            _ => return Err("argument « actions » manquant (liste de noms d'input.toml)".into()),
        };
        let ticks = opt_u64(args, "ticks", 1, MAX_PLAY_TICKS)?;
        #[allow(clippy::cast_possible_truncation)]
        let value = args
            .get("value")
            .and_then(Value::as_f64)
            .map_or(1.0, |v| v.clamp(0.0, 1.0) as f32);
        let watch = opt_id(args, "watch")?;
        let mouse = args
            .get("mouse")
            .map(<[f32; 2] as serde::Deserialize>::deserialize)
            .transpose()
            .map_err(|_| "« mouse » doit être un point [x, y] du monde 2D")?;
        #[allow(clippy::cast_possible_truncation)]
        let player = opt_u64(args, "player", 1, 255)? as u8;
        let map = self.sync_input_map()?;
        {
            let known = self.engine.world.get_resource::<ScriptActions>().ok_or(
                "aucune action d'entrée : le projet n'a pas d'input.toml (voir list_input_actions, apply_input_preset)",
            )?;
            let context = known.player(player)?.context.clone();
            let active = map
                .as_ref()
                .map(|m| crate::inputs::active_actions(m, context.as_deref()));
            for a in &actions {
                if !known.contains(a) {
                    return Err(format!(
                        "action « {a} » inconnue ; actions d'input.toml : {}",
                        known.known().collect::<Vec<_>>().join(", ")
                    ));
                }
                if let Some(active) = active.as_ref().filter(|list| !list.contains(a)) {
                    return Err(format!(
                        "action « {a} » sans effet dans le contexte « {} » du joueur {player} ; actions actives : {}",
                        context.as_deref().unwrap_or("aucun"),
                        active.join(", ")
                    ));
                }
            }
        }
        let step = self
            .engine
            .world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.05, |s| s.0);
        #[allow(clippy::cast_possible_truncation)]
        let motion = match args.get("motion").and_then(Value::as_f64) {
            Some(total) if total.is_finite() => total as f32 / ticks as f32,
            _ => map.unwrap_or_default().settings().stick_speed * value * step,
        };
        let before = match watch {
            Some(id) => Some(position(self, id)?.0),
            None => None,
        };
        let log_seq = self
            .engine
            .world
            .get_non_send::<ScriptHost>()
            .and_then(|h| h.logs.since(0).last().map(|l| l.seq))
            .unwrap_or(0);
        self.run.paused = true;
        if mouse.is_some() {
            let world = &mut self.engine.world;
            world.insert_resource(se_core::MousePoint(mouse));
        }
        for _ in 0..ticks {
            if let Some(mut a) = self.engine.world.get_resource_mut::<ScriptActions>()
                && let Ok(p) = a.player_mut(player)
            {
                for name in &actions {
                    p.record(name, true, value);
                    p.record_motion(name, motion);
                }
            }
            self.engine.run_ticks(1);
        }
        if let Some(mut a) = self.engine.world.get_resource_mut::<ScriptActions>()
            && let Ok(p) = a.player_mut(player)
        {
            for name in &actions {
                p.record(name, false, 0.0);
            }
        }
        // Le relâchement est vu par les scripts au tick suivant.
        self.engine.run_ticks(1);
        let after = match watch {
            Some(id) => Some(position(self, id)?.0),
            None => None,
        };
        let logs: Vec<String> = self
            .engine
            .world
            .get_non_send::<ScriptHost>()
            .map(|h| h.logs.since(log_seq).map(ToString::to_string).collect())
            .unwrap_or_default();
        let s = format!(
            "{} tenue(s) {ticks} tick(s), tick actuel {}",
            actions.join(" + "),
            self.engine.tick_count()
        );
        Ok((
            vec![
                ToolContent::Text(s.clone()),
                json_text(&json!({ "before": before, "after": after, "logs": logs })),
            ],
            s,
        ))
    }

    fn playtest_report(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let title = arg_str(args, "title")?;
        let rel = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("reports/playtest.md");
        let path = safe_path(self.assets_root, rel, "md")?;
        if path.exists() && !crate::dispatch::confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez playtest_report avec \"confirm\": true ou un autre `path`"
            ));
        }
        let text = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default();
        let mut md = format!("# {title}\n\n");
        md.push_str(&format!(
            "*Playtest réalisé par l'IA (client MCP « {client} »), tick {}.*\n\n",
            self.engine.tick_count()
        ));
        if !text("result").is_empty() {
            md.push_str(&format!("**Résultat :** {}\n\n", text("result")));
        }
        if !text("summary").is_empty() {
            md.push_str(&format!("{}\n\n", text("summary")));
        }
        if let Some(Value::Array(steps)) = args.get("steps") {
            md.push_str("## Ce que l'IA a fait\n\n");
            for (i, s) in steps.iter().enumerate() {
                md.push_str(&format!("{}. {}\n", i + 1, s.as_str().unwrap_or_default()));
            }
            md.push('\n');
        }
        let bugs = args
            .get("bugs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        md.push_str(&format!("## Bugs trouvés ({})\n\n", bugs.len()));
        if bugs.is_empty() {
            md.push_str("Aucun.\n\n");
        }
        for (i, bug) in bugs.iter().enumerate() {
            let f = |k: &str| bug.get(k).and_then(Value::as_str).unwrap_or("—");
            md.push_str(&format!(
                "### {}. {} ({})\n\n- **Reproduire :** {}\n- **Attendu :** {}\n- **Obtenu :** {}\n\n",
                i + 1,
                f("title"),
                f("severity"),
                f("steps"),
                f("expected"),
                f("actual"),
            ));
        }
        // Erreurs vues pendant la partie, ajoutées sans que l'IA ait à les recopier.
        let script_errors: Vec<String> = self
            .engine
            .world
            .get_non_send::<ScriptHost>()
            .map(|h| {
                h.logs
                    .since(0)
                    .filter(|l| l.level != LogLevel::Info)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let tool_errors: Vec<String> = self
            .log
            .entries()
            .filter_map(|e| {
                e.result
                    .as_ref()
                    .err()
                    .map(|err| format!("{} : {err}", e.tool))
            })
            .collect();
        md.push_str("## Erreurs relevées automatiquement\n\n");
        if script_errors.is_empty() && tool_errors.is_empty() {
            md.push_str("Aucune.\n");
        }
        for e in script_errors.iter().rev().take(30).rev() {
            md.push_str(&format!("- script : {e}\n"));
        }
        for e in tool_errors.iter().rev().take(30).rev() {
            md.push_str(&format!("- outil : {e}\n"));
        }
        self.execute(
            client,
            "playtest_report",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(md.clone().into_bytes()),
            },
        )?;
        let s = format!(
            "rapport « {rel} » écrit : {} bug(s), {} erreur(s) de script",
            bugs.len(),
            script_errors.len()
        );
        Ok((vec![ToolContent::Text(s.clone()), ToolContent::Text(md)], s))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_play(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "view_from" => self.view_from(args),
            "record_video" => self.record_video(args),
            "read_ui" => self.read_ui(args),
            "observe" => self.observe(args),
            "press_action" => self.press_action(args),
            "touch_play" => self.touch_play(args),
            "playtest_report" => self.playtest_report(client, args),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::direction;

    #[test]
    fn directions() {
        assert_eq!(direction(1.0, 0.0), "est");
        assert_eq!(direction(0.0, 2.0), "nord");
        assert_eq!(direction(-1.0, -1.0), "sud-ouest");
        assert_eq!(direction(0.0, 0.1), "ici");
    }
}
