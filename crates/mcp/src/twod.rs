//! Outils MCP de la 2D avancée (phase 25) : tilemaps (création, peinture avec auto-tiling,
//! import Tiled `.tmx`, lecture), normal maps générées, options pixel art « cuites » dans un
//! PNG.
//!
//! Lumières (`Light2d`, `Lighting2d`, `Occluder2d`), parallax (`ParallaxLayer`), météo
//! (`Weather2d`), options pixel art (`PixelStyle`) et sprites 2.5D (`Billboard`) sont des
//! composants : ils se posent avec `create_entity` / `set_component`, puis se vérifient avec
//! `screenshot`. Toutes les modifications passent par `Command` (annulables, journalisées).

use std::path::Path;

use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{SerializedComponents, TileShape, Tilemap};
use se_tilemap::{PaintValue, TmxOptions};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Définitions des outils 2D.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "tilemap_create",
            description: "Crée une entité tilemap (composant Tilemap + Transform au coin bas gauche). `shape` : square | isometric | hex_pointy | hex_flat ; `width`/`height` en cellules ; `cell_size` [l, h] en mètres (défaut [1, 1]) ; `tileset` : PNG relatif aux assets ; `tile_px` [l, h] taille d'une tuile en pixels (défaut [16, 16]) ; `columns` : tuiles par ligne du tileset (défaut : largeur du PNG / tile_px) ; `fill` : tuile de remplissage (index dans le tileset, absent = vide) ; `occludes_light` : les tuiles bloquent la lumière 2D ; `autotile` : [{\"terrain\":1,\"layout\":\"simple16\"|\"blob47\",\"first_tile\":8}] ; `translation`, `name`. Peindre ensuite avec tilemap_paint. Annulable.",
            schema: object(
                json!({
                    "shape": { "type": "string", "enum": ["square", "isometric", "hex_pointy", "hex_flat"] },
                    "width": { "type": "integer", "minimum": 1, "maximum": 4096 },
                    "height": { "type": "integer", "minimum": 1, "maximum": 4096 },
                    "cell_size": { "type": "array", "items": { "type": "number" } },
                    "tileset": { "type": "string" },
                    "tile_px": { "type": "array", "items": { "type": "integer" } },
                    "columns": { "type": "integer", "minimum": 1 },
                    "fill": { "type": "integer", "minimum": 0 },
                    "occludes_light": { "type": "boolean" },
                    "autotile": { "type": "array", "items": { "type": "object" } },
                    "translation": { "type": "array", "items": { "type": "number" } },
                    "name": { "type": "string" }
                }),
                &["width", "height", "tileset"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "tilemap_paint",
            description: "Peint des cellules d'une tilemap (`id` de l'entité). Cellules : `cells` [[x,y],…] et/ou `rect` {x,y,w,h} (x vers la droite, y vers le haut, 0,0 = bas gauche). Valeur : `tile` (index dans le tileset), ou `terrain` (1..255 : auto-tiling, la bonne variante est choisie selon les voisins avec les règles `autotile`), ou `erase: true`. Renvoie le nombre de tuiles changées. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "cells": { "type": "array", "items": { "type": "array", "items": { "type": "integer" } } },
                    "rect": { "type": "object" },
                    "tile": { "type": "integer", "minimum": 0 },
                    "terrain": { "type": "integer", "minimum": 1, "maximum": 255 },
                    "erase": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "tilemap_import_tmx",
            description: "Importe une carte Tiled `.tmx` (relative aux assets) : une entité Tilemap par calque de tuiles (orthogonal, isométrique, hexagonal ; CSV ou base64 non compressé ; tileset intégré ou .tsx). `pixels_per_meter` (défaut 16) ; `translation`. Renvoie les IDs créés et les avertissements. Annulable (un seul undo).",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "pixels_per_meter": { "type": "number", "exclusiveMinimum": 0 },
                    "translation": { "type": "array", "items": { "type": "number" } }
                }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "tilemap_info",
            description: "Lit une tilemap (`id`) : forme, taille, bornes en mètres, tuiles utilisées, terrains et règles. Avec `point` [x, y] (mètres, monde) : cellule sous ce point ; avec `cell` [x, y] : centre de la cellule dans le monde.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "point": { "type": "array", "items": { "type": "number" } },
                    "cell": { "type": "array", "items": { "type": "integer" } }
                }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "sprite_normal_map",
            description: "Génère la normal map d'une image PNG (relief tiré de la luminosité ; `strength` 0.5 à 8, défaut 2) et l'écrit dans `output` (défaut : <image>_normal.png). Avec `id` : ajoute aussi le composant SpriteNormal à cette entité pour que les lumières 2D révèlent le relief. Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "image": { "type": "string" },
                    "output": { "type": "string" },
                    "strength": { "type": "number", "minimum": 0.1, "maximum": 16 },
                    "id": { "type": "integer", "minimum": 1 },
                    "confirm": { "type": "boolean" }
                }),
                &["image"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "sprite_bake_style",
            description: "Applique des options pixel art à une image PNG et écrit le résultat dans `output` : `palette_swap` {\"#rrggbb\": \"#rrggbb\"}, `rotsprite_degrees` (rotation RotSprite nette, sans flou), `outline` (couleur du contour d'1 pixel). Pour un effet en jeu sans fichier, utiliser plutôt le composant PixelStyle. Écraser demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "image": { "type": "string" },
                    "output": { "type": "string" },
                    "palette_swap": { "type": "object" },
                    "rotsprite_degrees": { "type": "number" },
                    "outline": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["image", "output"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn arg_id(args: &Map<String, Value>) -> Result<EntityId, String> {
    args.get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant ou invalide (entier ≥ 1 attendu)".to_owned())
}

fn arg_u32(args: &Map<String, Value>, name: &str) -> Result<Option<u32>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("argument « {name} » : entier positif attendu, reçu {v}")),
    }
}

fn arg_pair<T: serde::de::DeserializeOwned>(
    args: &Map<String, Value>,
    name: &str,
) -> Result<Option<[T; 2]>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|_| format!("argument « {name} » : paire [a, b] attendue, reçu {v}")),
    }
}

fn png_size(path: &Path) -> Result<(u32, u32), String> {
    image::image_dimensions(path).map_err(|e| {
        format!(
            "image « {} » illisible : {e} (vérifiez le chemin, relatif au dossier assets)",
            path.display()
        )
    })
}

fn load_rgba(path: &Path) -> Result<image::RgbaImage, String> {
    image::open(path)
        .map(|i| i.into_rgba8())
        .map_err(|e| format!("image « {} » illisible : {e}", path.display()))
}

fn encode_png(img: &image::RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("encodage PNG impossible : {e}"))?;
    Ok(out.into_inner())
}

fn tilemap_summary(map: &Tilemap) -> Value {
    let used: std::collections::BTreeSet<u32> = map
        .tiles
        .iter()
        .filter(|t| **t != 0)
        .map(|t| (t & se_ecs::TILE_ID_MASK) - 1)
        .collect();
    let (min, max) = se_tilemap::map_bounds(map);
    json!({
        "shape": map.shape,
        "width": map.width,
        "height": map.height,
        "cell_size": map.cell_size,
        "tileset": map.tileset,
        "bounds_m": { "min": [min.x, min.y], "max": [max.x, max.y] },
        "tiles_used": used,
        "filled_cells": map.tiles.iter().filter(|t| **t != 0).count(),
        "terrains": map.terrain.iter().filter(|t| **t != 0).collect::<std::collections::BTreeSet<_>>(),
        "autotile": map.autotile,
        "occludes_light": map.occludes_light,
    })
}

impl ToolContext<'_> {
    /// Exécute un outil 2D ; `None` si `tool` n'en est pas un.
    pub(crate) fn call_twod(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "tilemap_create" => self.tilemap_create(client, args),
            "tilemap_paint" => self.tilemap_paint(client, args),
            "tilemap_import_tmx" => self.tilemap_import_tmx(client, args),
            "tilemap_info" => self.tilemap_info(args),
            "sprite_normal_map" => self.sprite_normal_map(client, args),
            "sprite_bake_style" => self.sprite_bake_style(client, args),
            _ => return None,
        })
    }

    fn read_tilemap(&mut self, id: EntityId) -> Result<Tilemap, String> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        world.get::<Tilemap>(entity).cloned().ok_or_else(|| {
            format!(
                "l'entité {id} n'a pas de composant Tilemap ; créez-en une avec tilemap_create ou query_entities pour trouver les tilemaps"
            )
        })
    }

    fn tilemap_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let shape: TileShape = match args.get("shape") {
            None | Some(Value::Null) => TileShape::Square,
            Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
                format!("forme « {v} » inconnue ; formes : square, isometric, hex_pointy, hex_flat")
            })?,
        };
        let width = arg_u32(args, "width")?.ok_or("argument « width » manquant")?;
        let height = arg_u32(args, "height")?.ok_or("argument « height » manquant")?;
        let cell_size = arg_pair::<f32>(args, "cell_size")?.unwrap_or([1.0, 1.0]);
        let tileset = arg_str(args, "tileset")?.to_owned();
        let tileset_path = safe_path(self.assets_root, &tileset, "png")?;
        let (pw, ph) = png_size(&tileset_path)?;
        let tile_px = arg_pair::<u32>(args, "tile_px")?.unwrap_or([16, 16]);
        if tile_px[0] == 0 || tile_px[1] == 0 || tile_px[0] > pw || tile_px[1] > ph {
            return Err(format!(
                "tile_px {tile_px:?} invalide pour un tileset de {pw}×{ph} pixels"
            ));
        }
        let columns = arg_u32(args, "columns")?.unwrap_or(pw / tile_px[0]).max(1);
        let mut map = se_tilemap::new_map(shape, width, height, cell_size);
        map.tileset = tileset;
        map.tile_px = tile_px;
        map.columns = columns;
        map.occludes_light = args
            .get("occludes_light")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(rules) = args.get("autotile") {
            map.autotile = serde_json::from_value(rules.clone()).map_err(|e| {
                format!("autotile invalide : {e} ; attendu [{{\"terrain\":1,\"layout\":\"simple16\",\"first_tile\":8}}]")
            })?;
        }
        if let Some(fill) = arg_u32(args, "fill")? {
            map.tiles.fill(fill + 1);
        }
        se_tilemap::validate(&map).map_err(|e| e.to_string())?;
        se_tilemap::validate_tileset(&map, (pw, ph)).map_err(|e| e.to_string())?;
        let translation = arg_pair::<f32>(args, "translation")?.unwrap_or([0.0, 0.0]);
        let mut components = SerializedComponents::new();
        components.insert(
            "Tilemap".into(),
            serde_json::to_value(&map).map_err(|e| e.to_string())?,
        );
        components.insert("Transform".into(), json!({ "translation": translation }));
        if let Some(name) = args.get("name").and_then(Value::as_str) {
            components.insert("Name".into(), json!(name));
        }
        let out = self.execute(
            client,
            "tilemap_create",
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )?;
        let (min, max) = se_tilemap::map_bounds(&map);
        let summary = format!(
            "tilemap {width}×{height} créée (entité {}), {:.1}×{:.1} m",
            out["id"],
            max.x - min.x,
            max.y - min.y
        );
        Ok((vec![json_text(&out)], summary))
    }

    fn tilemap_paint(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let mut map = self.read_tilemap(id)?;
        let mut cells: Vec<(u32, u32)> = match args.get("cells") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => serde_json::from_value::<Vec<[u32; 2]>>(v.clone())
                .map_err(|_| "argument « cells » : liste de [x, y] attendue".to_owned())?
                .into_iter()
                .map(|[x, y]| (x, y))
                .collect(),
        };
        if let Some(rect) = args.get("rect") {
            let get = |k: &str| rect.get(k).and_then(Value::as_u64).map(|v| v as u32);
            let (Some(x), Some(y), Some(w), Some(h)) = (get("x"), get("y"), get("w"), get("h"))
            else {
                return Err("argument « rect » : {\"x\",\"y\",\"w\",\"h\"} attendu".to_owned());
            };
            for cy in y..y.saturating_add(h) {
                for cx in x..x.saturating_add(w) {
                    cells.push((cx, cy));
                }
            }
        }
        if cells.is_empty() {
            return Err("aucune cellule : donnez `cells` [[x,y],…] et/ou `rect`".to_owned());
        }
        let value = if args.get("erase").and_then(Value::as_bool) == Some(true) {
            PaintValue::Erase
        } else if let Some(t) = arg_u32(args, "terrain")? {
            PaintValue::Terrain(u8::try_from(t).map_err(|_| "terrain : 1 à 255".to_owned())?)
        } else if let Some(t) = arg_u32(args, "tile")? {
            PaintValue::Tile(t + 1)
        } else {
            return Err("valeur manquante : `tile`, `terrain` ou `erase: true`".to_owned());
        };
        let changed = se_tilemap::paint(&mut map, &cells, value).map_err(|e| e.to_string())?;
        let out = self.execute(
            client,
            "tilemap_paint",
            Command::SetComponent {
                id,
                name: "Tilemap".into(),
                value: serde_json::to_value(&map).map_err(|e| e.to_string())?,
            },
        )?;
        let summary = format!(
            "{changed} tuile(s) changée(s) sur {} cellule(s) peinte(s)",
            cells.len()
        );
        Ok((
            vec![json_text(&json!({ "changed": changed, "result": out }))],
            summary,
        ))
    }

    fn tilemap_import_tmx(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, "tmx")?;
        let options = TmxOptions {
            pixels_per_meter: args
                .get("pixels_per_meter")
                .and_then(Value::as_f64)
                .map_or(se_tilemap::DEFAULT_PIXELS_PER_METER, |v| v as f32),
        };
        let import = se_tilemap::import_tmx(&path, &options).map_err(|e| e.to_string())?;
        if import.layers.is_empty() {
            return Err(format!(
                "« {rel} » ne contient aucun calque de tuiles ; avertissements : {}",
                import.warnings.join(" ; ")
            ));
        }
        // Le tileset est relatif au .tmx : on le rend relatif au dossier assets.
        let tmx_dir = Path::new(rel).parent().unwrap_or(Path::new(""));
        let translation = arg_pair::<f32>(args, "translation")?.unwrap_or([0.0, 0.0]);
        let mut commands = Vec::new();
        for (name, mut map) in import.layers {
            map.tileset = tmx_dir
                .join(&map.tileset)
                .to_string_lossy()
                .replace('\\', "/");
            let mut components = SerializedComponents::new();
            components.insert(
                "Tilemap".into(),
                serde_json::to_value(&map).map_err(|e| e.to_string())?,
            );
            components.insert("Transform".into(), json!({ "translation": translation }));
            components.insert("Name".into(), json!(name));
            commands.push(Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            });
        }
        let count = commands.len();
        let ids_before = se_command::existing_ids(&mut self.engine.world);
        let out = self.execute(
            client,
            "tilemap_import_tmx",
            Command::Batch {
                label: format!("import de « {rel} »"),
                commands,
            },
        )?;
        let mut created: Vec<u64> = se_command::existing_ids(&mut self.engine.world)
            .into_iter()
            .filter(|id| !ids_before.contains(id))
            .map(|id| id.0)
            .collect();
        created.sort_unstable();
        let summary = format!("« {rel} » importé : {count} calque(s)");
        Ok((
            vec![json_text(&json!({
                "ids": created,
                "warnings": import.warnings,
                "result": out
            }))],
            summary,
        ))
    }

    fn tilemap_info(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_id(args)?;
        let map = self.read_tilemap(id)?;
        let origin = {
            let world = &mut self.engine.world;
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world
                .get::<se_ecs::Transform>(entity)
                .map_or(glam::Vec2::ZERO, |t| t.translation)
        };
        let mut info = tilemap_summary(&map);
        if let Some([x, y]) = arg_pair::<f32>(args, "point")? {
            let cell = se_tilemap::world_to_cell(&map, glam::Vec2::new(x, y) - origin);
            info["cell_at_point"] = json!(cell.map(|(cx, cy)| [cx, cy]));
        }
        if let Some([cx, cy]) = arg_pair::<u32>(args, "cell")? {
            if cx >= map.width || cy >= map.height {
                return Err(format!(
                    "cellule [{cx}, {cy}] hors de la carte ({}×{})",
                    map.width, map.height
                ));
            }
            let c = se_tilemap::cell_center(&map, cx, cy) + origin;
            info["cell_center_m"] = json!([c.x, c.y]);
        }
        Ok((vec![json_text(&info)], format!("tilemap {id} lue")))
    }

    fn write_png(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        img: &image::RgbaImage,
        confirm: bool,
    ) -> Result<Command, String> {
        let path = safe_path(self.assets_root, rel, "png")?;
        if path.exists() && !confirm {
            return Err(format!(
                "« {rel} » existe déjà : relancez avec `confirm: true` pour l'écraser"
            ));
        }
        let _ = (client, tool);
        Ok(Command::WriteFile {
            path: path.to_string_lossy().into_owned(),
            contents: Some(encode_png(img)?),
        })
    }

    fn sprite_normal_map(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "image")?;
        let source = load_rgba(&safe_path(self.assets_root, rel, "png")?)?;
        let output = args.get("output").and_then(Value::as_str).map_or_else(
            || rel.trim_end_matches(".png").to_owned() + "_normal.png",
            str::to_owned,
        );
        let strength = args.get("strength").and_then(Value::as_f64).unwrap_or(2.0) as f32;
        let data = se_pixel::normal_map(&source, strength);
        let mut commands =
            vec![self.write_png(client, "sprite_normal_map", &output, &data, confirmed(args))?];
        if args.get("id").is_some() {
            let id = arg_id(args)?;
            commands.push(Command::SetComponent {
                id,
                name: "SpriteNormal".into(),
                value: json!({ "image": output }),
            });
        }
        let out = self.execute(
            client,
            "sprite_normal_map",
            Command::Batch {
                label: format!("normal map de « {rel} »"),
                commands,
            },
        )?;
        let summary = format!("normal map « {output} » générée");
        Ok((
            vec![
                json_text(&json!({ "output": output, "result": out })),
                ToolContent::Png(encode_png(&data)?),
            ],
            summary,
        ))
    }

    fn sprite_bake_style(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "image")?;
        let output = arg_str(args, "output")?.to_owned();
        let source = load_rgba(&safe_path(self.assets_root, rel, "png")?)?;
        let style = se_ecs::PixelStyle {
            rotsprite: args.get("rotsprite_degrees").is_some(),
            palette_swap: match args.get("palette_swap") {
                None | Some(Value::Null) => Default::default(),
                Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
                    "palette_swap : objet {\"#rrggbb\": \"#rrggbb\"} attendu".to_owned()
                })?,
            },
            outline: args
                .get("outline")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        let degrees = args
            .get("rotsprite_degrees")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32;
        let baked = se_pixel::apply_pixel_style(&source, &style, degrees.to_radians())
            .map_err(|e| e.to_string())?;
        let command = self.write_png(
            client,
            "sprite_bake_style",
            &output,
            &baked,
            confirmed(args),
        )?;
        let out = self.execute(client, "sprite_bake_style", command)?;
        let summary = format!(
            "« {output} » écrit ({}×{} px)",
            baked.width(),
            baked.height()
        );
        Ok((
            vec![
                json_text(
                    &json!({ "output": output, "size": [baked.width(), baked.height()], "result": out }),
                ),
                ToolContent::Png(encode_png(&baked)?),
            ],
            summary,
        ))
    }
}
