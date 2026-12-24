//! Outils MCP du pixel art (phase 14) : `sprite_create`, `sprite_draw`, `sprite_recolor`,
//! `sprite_preview`, `anim_add_frame`, `anim_set_timing`, `anim_generate`.
//!
//! Chaque modification écrit le `.sesprite`, sa spritesheet `.png` et son `.seanim` en un seul
//! lot de `Command::WriteFile` : annulable, journalisé, et rechargé à chaud par le jeu.

use se_pixel::{
    Canvas, Clip, DrawOp, Palette, Rgba, SpriteDoc, Symmetry, derived_paths, import_aseprite,
    preview, save_command,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

fn path_prop() -> Value {
    json!({ "type": "string", "description": "Chemin du .sesprite relatif au dossier assets, ex. sprites/piece.sesprite" })
}

/// Définitions des outils pixel art.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn pixel_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "sprite_create",
            description: "Crée un sprite pixel art .sesprite (calques, frames) et exporte aussitôt sa spritesheet .png + .seanim à côté. `width`/`height` en pixels (1 à 1024), `frames` (défaut 1), `layers` (noms, défaut un calque), `fill` (couleur de fond, défaut transparent), `palette` (chemin d'un .sepalette). Ou `from_aseprite` : chemin d'un .ase/.aseprite à importer (calques, durées, tags). Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "width": { "type": "integer", "minimum": 1, "maximum": 1024 },
                    "height": { "type": "integer", "minimum": 1, "maximum": 1024 },
                    "frames": { "type": "integer", "minimum": 1, "maximum": 1024 },
                    "layers": { "type": "array", "items": { "type": "string" } },
                    "fill": { "type": "string" },
                    "palette": { "type": "string" },
                    "from_aseprite": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "sprite_draw",
            description: "Dessine sur un calque d'une frame (`frame`, `layer` : indices, défaut 0). `ops` : liste d'opérations appliquées dans l'ordre, coordonnées en pixels depuis le coin haut gauche, couleurs « #rrggbb[aa] » (absente ou « transparent » = gomme) : {\"op\":\"pixels\",\"points\":[[x,y],…],\"color\"}, {\"op\":\"line\",\"from\":[x,y],\"to\":[x,y],\"color\"}, {\"op\":\"rect\",\"x\",\"y\",\"w\",\"h\",\"filled\":true,\"color\"}, {\"op\":\"circle\",\"center\":[x,y],\"radius\",\"filled\":true,\"color\"}, {\"op\":\"ellipse\",\"center\",\"radii\":[rx,ry],\"filled\",\"color\"}, {\"op\":\"fill\",\"at\":[x,y],\"color\"}, {\"op\":\"clear\"}, {\"op\":\"rows\",\"x\":0,\"y\":0,\"rows\":[\"..11..\",\".1221.\"],\"colors\":{\"1\":\"#000\",\"2\":\"#f08a3c\"}} (« . » = ne pas toucher : idéal pour dessiner un sprite entier). `mirror_x`/`mirror_y` : symétrie. `preview: true` renvoie aussi l'image. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "frame": { "type": "integer", "minimum": 0 },
                    "layer": { "type": "integer", "minimum": 0 },
                    "ops": { "type": "array", "items": { "type": "object" } },
                    "mirror_x": { "type": "boolean" },
                    "mirror_y": { "type": "boolean" },
                    "preview": { "type": "boolean" }
                }),
                &["path", "ops"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "sprite_recolor",
            description: "Remplace une couleur par une autre (`from`, `to`), dans tout le sprite ou seulement `frame` et/ou `layer`. Renvoie le nombre de pixels changés et les couleurs utilisées. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "frame": { "type": "integer", "minimum": 0 },
                    "layer": { "type": "integer", "minimum": 0 }
                }),
                &["path", "from", "to"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "sprite_preview",
            description: "Image PNG du sprite pour vérifier le dessin : toutes les frames côte à côte (ou `frame`), agrandies `scale` fois (défaut : environ 256 px de haut), sur un damier. `onion: true` montre les frames voisines en transparence. Renvoie aussi taille, frames, calques, durées, clips et couleurs.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "frame": { "type": "integer", "minimum": 0 },
                    "scale": { "type": "integer", "minimum": 1, "maximum": 32 },
                    "onion": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "anim_add_frame",
            description: "Ajoute une frame à la position `at` (défaut : à la fin), copie de la frame `copy_from` ou transparente, avec `duration_ms` (défaut 100). Les clips sont décalés. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "at": { "type": "integer", "minimum": 0 },
                    "copy_from": { "type": "integer", "minimum": 0 },
                    "duration_ms": { "type": "integer", "minimum": 1 }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "anim_set_timing",
            description: "Règle la durée des frames en millisecondes : `duration_ms` pour toutes (ou pour `frame` seule), ou `durations` : une valeur par frame. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "duration_ms": { "type": "integer", "minimum": 1 },
                    "frame": { "type": "integer", "minimum": 0 },
                    "durations": { "type": "array", "items": { "type": "integer", "minimum": 1 } }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "anim_generate",
            description: "Définit les clips d'animation (`clips` : [{\"name\":\"idle\",\"from\":0,\"to\":3,\"looping\":true}], facultatif) et régénère la spritesheet .png + le .seanim du sprite. Renvoie les composants prêts à l'emploi pour create_entity, ex. {\"Sprite\": {\"image\": \"sprites/piece.png\", \"size\": [1, 1], \"filter\": \"nearest\"}, \"SpriteAnimation\": {\"anim\": \"sprites/piece.seanim\"}}. Le jeu recharge l'image et l'animation à chaud. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "clips": { "type": "array", "items": { "type": "object" } }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "sprite_add_layer",
            description: "Ajoute un calque (`name`, défaut « calque N ») au-dessus des autres, transparent sur toutes les frames. Renvoie son indice. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "name": { "type": "string" } }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "sprite_set_layer",
            description: "Règle un calque (`layer`, indice) : `name` (renommer), `visible` (masquer/afficher), `opacity` (0 à 255). Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "layer": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" },
                    "visible": { "type": "boolean" },
                    "opacity": { "type": "integer", "minimum": 0, "maximum": 255 }
                }),
                &["path", "layer"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "sprite_remove_layer",
            description: "Supprime le calque `layer` (indice) sur toutes les frames ; demande `confirm: true`. Le dernier calque ne peut pas être supprimé. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "layer": { "type": "integer", "minimum": 0 },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "layer"],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "anim_remove_frame",
            description: "Supprime la frame `frame` (indice) ; demande `confirm: true`. Les clips sont décalés. La dernière frame ne peut pas être supprimée. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "frame": { "type": "integer", "minimum": 0 },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "frame"],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
    ]
}

fn opt_usize(args: &Map<String, Value>, name: &str) -> Result<Option<usize>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("« {name} » doit être un entier ≥ 0")),
    }
}

fn opt_u32(args: &Map<String, Value>, name: &str) -> Result<Option<u32>, String> {
    opt_usize(args, name).map(|v| v.map(|n| u32::try_from(n).unwrap_or(u32::MAX)))
}

fn color_arg(args: &Map<String, Value>, name: &str) -> Result<Rgba, String> {
    Rgba::parse(arg_str(args, name)?).map_err(|e| format!("« {name} » : {e}"))
}

fn sprite_info(doc: &SpriteDoc, rel: &str) -> Value {
    let (png, anim) = derived_paths(rel);
    json!({
        "path": rel,
        "size": [doc.width(), doc.height()],
        "frames": doc.frames.len(),
        "durations_ms": doc.frames.iter().map(|f| f.duration_ms).collect::<Vec<_>>(),
        "layers": doc.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        "clips": doc.clips,
        "colors": doc.used_colors().iter().map(|c| c.to_hex()).collect::<Vec<_>>(),
        "spritesheet": png,
        "anim": anim,
    })
}

fn preview_png(
    doc: &SpriteDoc,
    frame: Option<usize>,
    scale: Option<u32>,
    onion: bool,
) -> Result<Vec<u8>, String> {
    let scale = scale.unwrap_or_else(|| (256 / doc.height().max(1)).clamp(1, 16));
    let image: Canvas = preview(doc, frame, scale, onion).map_err(|e| e.to_string())?;
    image.to_png().map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    fn sprite_rel(&self, args: &Map<String, Value>) -> Result<String, String> {
        let rel = arg_str(args, "path")?;
        safe_path(self.assets_root, rel, "sesprite")?;
        Ok(rel.replace('\\', "/"))
    }

    fn load_sprite(&self, rel: &str) -> Result<SpriteDoc, String> {
        let path = self.assets_root.join(rel);
        let text = std::fs::read_to_string(&path).map_err(|e| {
            format!("sprite « {rel} » illisible ({e}) : créez-le d'abord avec sprite_create")
        })?;
        SpriteDoc::from_json(&text, rel).map_err(|e| e.to_string())
    }

    /// Écrit le sprite et ses exports par une commande annulable.
    fn save_sprite(
        &mut self,
        client: &str,
        tool: &str,
        doc: &SpriteDoc,
        rel: &str,
    ) -> Result<(), String> {
        let command = save_command(doc, self.assets_root, rel, &format!("{tool} {rel}"))
            .map_err(|e| e.to_string())?;
        self.execute(client, tool, command)?;
        Ok(())
    }

    fn sprite_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        if self.assets_root.join(&rel).exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez sprite_create avec \"confirm\": true pour l'écraser"
            ));
        }
        let mut doc = if let Some(ase) = args.get("from_aseprite").and_then(Value::as_str) {
            let ext = std::path::Path::new(ase)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default()
                .to_owned();
            let ext = if ext == "ase" { "ase" } else { "aseprite" };
            let path = safe_path(self.assets_root, ase, ext)?;
            let bytes = std::fs::read(&path)
                .map_err(|e| format!("fichier Aseprite « {ase} » illisible : {e}"))?;
            import_aseprite(&bytes, ase).map_err(|e| e.to_string())?
        } else {
            let dim = |name: &str| -> Result<u32, String> {
                opt_u32(args, name)?.ok_or_else(|| {
                    format!("argument « {name} » manquant (pixels, 1 à 1024), ou donnez « from_aseprite »")
                })
            };
            let frames = opt_usize(args, "frames")?.unwrap_or(1);
            let mut doc =
                SpriteDoc::new(dim("width")?, dim("height")?, frames).map_err(|e| e.to_string())?;
            if let Some(names) = args.get("layers").and_then(Value::as_array) {
                let names: Vec<String> = names
                    .iter()
                    .filter_map(|n| n.as_str().map(str::to_owned))
                    .collect();
                if let Some(first) = names.first() {
                    doc.layers[0].name.clone_from(first);
                }
                for name in names.iter().skip(1) {
                    doc.add_layer(name.clone());
                }
            }
            if args.get("fill").is_some() {
                let fill = color_arg(args, "fill")?;
                for f in 0..doc.frames.len() {
                    if let Ok(cel) = doc.cel_mut(f, 0) {
                        cel.fill(fill);
                    }
                }
            }
            doc
        };
        if let Some(p) = args.get("palette").and_then(Value::as_str) {
            let path = safe_path(self.assets_root, p, "sepalette")?;
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("palette « {p} » illisible : {e}"))?;
            Palette::from_json(&text, p).map_err(|e| e.to_string())?;
            doc.palette = Some(p.to_owned());
        }
        self.save_sprite(client, "sprite_create", &doc, &rel)?;
        let summary = format!(
            "sprite « {rel} » créé : {}×{}, {} frame(s), {} calque(s)",
            doc.width(),
            doc.height(),
            doc.frames.len(),
            doc.layers.len()
        );
        Ok((vec![json_text(&sprite_info(&doc, &rel))], summary))
    }

    fn sprite_draw(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        let frame = opt_usize(args, "frame")?.unwrap_or(0);
        let layer = opt_usize(args, "layer")?.unwrap_or(0);
        let symmetry = Symmetry {
            mirror_x: args.get("mirror_x").and_then(Value::as_bool) == Some(true),
            mirror_y: args.get("mirror_y").and_then(Value::as_bool) == Some(true),
        };
        let ops = args
            .get("ops")
            .and_then(Value::as_array)
            .ok_or("argument « ops » manquant (liste d'opérations)")?;
        let cel = doc.cel_mut(frame, layer).map_err(|e| e.to_string())?;
        let mut changed = 0;
        for (i, op) in ops.iter().enumerate() {
            let op: DrawOp = serde_json::from_value(op.clone()).map_err(|e| {
                format!(
                    "opération n° {i} invalide : {e} ; opérations : pixels, line, rect, circle, ellipse, fill, clear, rows"
                )
            })?;
            changed += op
                .apply(cel, symmetry)
                .map_err(|e| format!("opération n° {i} : {e}"))?;
        }
        self.save_sprite(client, "sprite_draw", &doc, &rel)?;
        let summary = format!(
            "{} opération(s) sur « {rel} », frame {frame}, calque {layer} : {changed} pixel(s) modifié(s)",
            ops.len()
        );
        let mut content = vec![ToolContent::Text(summary.clone())];
        if args.get("preview").and_then(Value::as_bool) == Some(true) {
            content.insert(
                0,
                ToolContent::Png(preview_png(&doc, Some(frame), None, false)?),
            );
        }
        Ok((content, summary))
    }

    fn sprite_recolor(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        let (from, to) = (color_arg(args, "from")?, color_arg(args, "to")?);
        let changed = doc
            .recolor(
                from,
                to,
                opt_usize(args, "frame")?,
                opt_usize(args, "layer")?,
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err(format!(
                "aucun pixel de couleur {from} dans « {rel} » ; couleurs utilisées : {}",
                doc.used_colors()
                    .iter()
                    .map(|c| c.to_hex())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        self.save_sprite(client, "sprite_recolor", &doc, &rel)?;
        let summary = format!("{changed} pixel(s) {from} → {to} dans « {rel} »");
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&sprite_info(&doc, &rel)),
            ],
            summary,
        ))
    }

    fn sprite_preview(&mut self, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let doc = self.load_sprite(&rel)?;
        let png = preview_png(
            &doc,
            opt_usize(args, "frame")?,
            opt_u32(args, "scale")?,
            args.get("onion").and_then(Value::as_bool) == Some(true),
        )?;
        let summary = format!("aperçu de « {rel} » ({} octets)", png.len());
        Ok((
            vec![ToolContent::Png(png), json_text(&sprite_info(&doc, &rel))],
            summary,
        ))
    }

    fn anim_add_frame(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        let index = doc
            .add_frame(
                opt_usize(args, "at")?,
                opt_usize(args, "copy_from")?,
                opt_u32(args, "duration_ms")?,
            )
            .map_err(|e| e.to_string())?;
        self.save_sprite(client, "anim_add_frame", &doc, &rel)?;
        let summary = format!(
            "frame {index} ajoutée à « {rel} » ({} frames)",
            doc.frames.len()
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn anim_set_timing(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        if let Some(list) = args.get("durations").and_then(Value::as_array) {
            if list.len() != doc.frames.len() {
                return Err(format!(
                    "« durations » : {} valeurs pour {} frames",
                    list.len(),
                    doc.frames.len()
                ));
            }
            for (f, v) in doc.frames.iter_mut().zip(list) {
                f.duration_ms = v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n >= 1)
                    .ok_or("« durations » : entiers ≥ 1 attendus (millisecondes)")?;
            }
        } else {
            let ms = opt_u32(args, "duration_ms")?
                .filter(|n| *n >= 1)
                .ok_or("donnez « duration_ms » (≥ 1) ou « durations »")?;
            match opt_usize(args, "frame")? {
                Some(f) => {
                    doc.check_frame(f).map_err(|e| e.to_string())?;
                    doc.frames[f].duration_ms = ms;
                }
                None => doc.frames.iter_mut().for_each(|f| f.duration_ms = ms),
            }
        }
        self.save_sprite(client, "anim_set_timing", &doc, &rel)?;
        let durations: Vec<u32> = doc.frames.iter().map(|f| f.duration_ms).collect();
        let summary = format!("durées de « {rel} » : {durations:?} ms");
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn anim_generate(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        if let Some(clips) = args.get("clips") {
            let clips: Vec<Clip> = serde_json::from_value(clips.clone()).map_err(|e| {
                format!("« clips » invalide : {e} ; attendu [{{\"name\", \"from\", \"to\", \"looping\"}}]")
            })?;
            doc.clips.clear();
            for clip in clips {
                doc.set_clip(clip).map_err(|e| e.to_string())?;
            }
        }
        self.save_sprite(client, "anim_generate", &doc, &rel)?;
        let (png, anim) = derived_paths(&rel);
        let aspect = doc.width() as f32 / doc.height().max(1) as f32;
        let components = json!({
            "Sprite": {
                "image": png,
                "size": [aspect, 1.0],
                "filter": "nearest",
                "region": [0, 0, doc.width(), doc.height()]
            },
            "SpriteAnimation": { "anim": anim },
        });
        let summary = format!(
            "spritesheet « {png} » et animation « {anim} » générées ({} frames, {} clip(s))",
            doc.frames.len(),
            doc.clips.len()
        );
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!({ "components": components, "sprite": sprite_info(&doc, &rel) })),
            ],
            summary,
        ))
    }

    fn sprite_add_layer(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| format!("calque {}", doc.layers.len() + 1), str::to_owned);
        let index = doc.add_layer(name.clone());
        self.save_sprite(client, "sprite_add_layer", &doc, &rel)?;
        let summary = format!("calque {index} « {name} » ajouté à « {rel} »");
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn sprite_set_layer(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        let index = opt_usize(args, "layer")?.ok_or("argument « layer » manquant (indice)")?;
        let count = doc.layers.len();
        let layer = doc.layers.get_mut(index).ok_or_else(|| {
            format!(
                "calque {index} introuvable dans « {rel} » : {count} calque(s), indices 0 à {}",
                count.saturating_sub(1)
            )
        })?;
        if let Some(name) = args.get("name").and_then(Value::as_str) {
            name.clone_into(&mut layer.name);
        }
        if let Some(visible) = args.get("visible").and_then(Value::as_bool) {
            layer.visible = visible;
        }
        if let Some(opacity) = opt_u32(args, "opacity")? {
            layer.opacity = u8::try_from(opacity.min(255)).unwrap_or(u8::MAX);
        }
        let summary = format!(
            "calque {index} « {} » : visible {}, opacité {}",
            layer.name, layer.visible, layer.opacity
        );
        self.save_sprite(client, "sprite_set_layer", &doc, &rel)?;
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn sprite_remove_layer(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        let layer = opt_usize(args, "layer")?.ok_or("argument « layer » manquant (indice)")?;
        if !crate::dispatch::confirmed(args) {
            return Err(format!(
                "confirmation requise : supprimer le calque {layer} de « {rel} » ? Rappelez sprite_remove_layer avec \"confirm\": true"
            ));
        }
        doc.remove_layer(layer).map_err(|e| e.to_string())?;
        self.save_sprite(client, "sprite_remove_layer", &doc, &rel)?;
        let summary = format!("calque {layer} supprimé de « {rel} »");
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn anim_remove_frame(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = self.sprite_rel(args)?;
        let mut doc = self.load_sprite(&rel)?;
        let frame = opt_usize(args, "frame")?.ok_or("argument « frame » manquant (indice)")?;
        if !crate::dispatch::confirmed(args) {
            return Err(format!(
                "confirmation requise : supprimer la frame {frame} de « {rel} » ? Rappelez anim_remove_frame avec \"confirm\": true"
            ));
        }
        doc.remove_frame(frame).map_err(|e| e.to_string())?;
        self.save_sprite(client, "anim_remove_frame", &doc, &rel)?;
        let summary = format!(
            "frame {frame} supprimée de « {rel} » ({} frames)",
            doc.frames.len()
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    /// Outils pixel art ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_pixel(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "sprite_create" => self.sprite_create(client, args),
            "sprite_draw" => self.sprite_draw(client, args),
            "sprite_recolor" => self.sprite_recolor(client, args),
            "sprite_preview" => self.sprite_preview(args),
            "anim_add_frame" => self.anim_add_frame(client, args),
            "anim_set_timing" => self.anim_set_timing(client, args),
            "anim_generate" => self.anim_generate(client, args),
            "sprite_add_layer" => self.sprite_add_layer(client, args),
            "sprite_set_layer" => self.sprite_set_layer(client, args),
            "sprite_remove_layer" => self.sprite_remove_layer(client, args),
            "anim_remove_frame" => self.anim_remove_frame(client, args),
            _ => return None,
        })
    }
}
