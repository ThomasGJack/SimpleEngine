//! Phase 46 : outils MCP de génération de contenu (`se_gen`).
//!
//! Tout est écrit sous `<assets>/generated/` et noté dans `generated/generated.json`.
//! Le guide de style du projet est `<assets>/style.toml` (guide par défaut s'il manque).
//! Le générateur intégré est local et gratuit ; aucun service payant n'est appelé.
//! Blender (gratuit, libre) sert de fournisseur facultatif : `blender_model` exécute un
//! script Python Blender sans fenêtre, `generate_model` accepte `"provider": "blender"`.

use std::path::Path;

use se_gen::{
    AudioProvider, BLENDER_INSTALL_HINT, BlenderProvider, BuiltinGenerator, GeneratedFile,
    ModelProvider, ModelRequest, StyleGuide, TextureProvider, check_name, find_blender,
    generate_model_files, generate_model_from_image, known_objects, save_generated_file,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{FileChange, Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Dossier du contenu généré, relatif aux assets.
pub const GENERATED_DIR: &str = "generated";
/// Guide de style du projet, relatif aux assets.
pub const STYLE_FILE: &str = "style.toml";

/// Définitions des outils de génération.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes, Scripts};
    let name = json!({ "type": "string", "description": "Nom du fichier sans extension (lettres, chiffres, _ et -)" });
    let seed = json!({ "type": "integer", "minimum": 0, "description": "Graine : même graine = même résultat" });
    let confirm =
        json!({ "type": "boolean", "description": "true pour remplacer un fichier existant" });
    vec![
        ToolDef {
            name: "generate_model",
            description: "Texte → modèle 3D .glb dans generated/ : retopologie, UV, LOD (_lod1, _lod2), squelette auto pour les personnages, couleurs du guide de style (style.toml). Renvoie fichier, triangles, taille en mètres et note de style. Placez-le ensuite avec create_entity {\"Model3d\": {\"model\": \"generated/<nom>.glb\"}, \"Transform3d\": …}.",
            schema: object(
                json!({ "prompt": { "type": "string", "description": "Description, ex. « un vieux puits en pierre »" }, "name": name, "seed": seed, "lods": { "type": "boolean" }, "provider": { "type": "string", "enum": ["integre", "blender"], "description": "« blender » : le modèle intégré passe dans Blender (biseau, ombrage lissé) ; défaut « integre »" }, "confirm": confirm }),
                &["prompt", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "blender_status",
            description: "Dit si Blender est installé sur cette machine (chemin, version) et, sinon, comment l'installer. À appeler avant blender_model.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "blender_model",
            description: "Modèle 3D construit par un script Python Blender (bpy), exécuté sans fenêtre, puis même chaîne que generate_model (retopologie, UV, LOD, manifeste, note de style) → generated/<nom>.glb. La scène part vide. Fournis : SE_NAME, SE_SEED, SE_PALETTE {rôle: (r,g,b)}, math, random (graine posée), se_material(rôle) (Principled BSDF aux couleurs du guide : bois, pierre, toit, metal, feuillage, tissu, peau, eau, terre, lumiere), se_assign(obj, rôle), se_smooth(obj). Unités en mètres ; Z vers le haut dans Blender (converti en Y vers le haut à l'export). Les print() du script sont renvoyés ; une erreur donne la ligne du script. Python complet, sans bac à sable : permission scripts.",
            schema: object(
                json!({ "script": { "type": "string", "description": "Code Python bpy, ex. bpy.ops.mesh.primitive_cylinder_add(radius=0.8, depth=0.9); se_assign(bpy.context.active_object, \"pierre\")" }, "name": name, "prompt": { "type": "string", "description": "Ce que représente le modèle (pour le manifeste ; « personnage » ajoute un squelette)" }, "seed": seed, "lods": { "type": "boolean" }, "timeout_s": { "type": "integer", "minimum": 5, "maximum": 600 }, "confirm": confirm }),
                &["script", "name"],
            ),
            permission: Scripts,
            hints: ToolHints::DESTROY.online(),
        },
        ToolDef {
            name: "generate_model_from_image",
            description: "Image PNG (chemin relatif aux assets) → modèle 3D .glb extrudé, couleurs ramenées à la palette du guide de style : pour un dessin ou un logo. Pour un objet réel photographié, photo_object.",
            schema: object(
                json!({ "image": { "type": "string" }, "name": name, "confirm": confirm }),
                &["image", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "generate_texture",
            description: "Texture PNG tuilable dans generated/ (bois, pierre, herbe, brique, tuiles, tissu, metal, eau), teintée par le guide de style.",
            schema: object(
                json!({ "prompt": { "type": "string" }, "name": name, "size": { "type": "integer", "description": "Puissance de deux, 8 à 2048 (défaut 256)" }, "seed": seed, "confirm": confirm }),
                &["prompt", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "generate_sound",
            description: "Bruitage WAV dans generated/ (pas, coup, ramasser, piece, porte, eau, clic). Vérifiable avec check_sound.",
            schema: object(
                json!({ "prompt": { "type": "string" }, "name": name, "seed": seed, "confirm": confirm }),
                &["prompt", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "generate_music",
            description: "Musique d'ambiance WAV en boucle dans generated/ ; l'humeur est lue dans la description (calme, aventure, mystère, combat).",
            schema: object(
                json!({ "prompt": { "type": "string" }, "name": name, "bars": { "type": "integer", "minimum": 1, "maximum": 64 }, "seed": seed, "confirm": confirm }),
                &["prompt", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "generate_voice",
            description: "Réplique d'un personnage en WAV (voix « babillage » style jeu de vie, hauteur `pitch` en Hz, 220 par défaut) dans generated/.",
            schema: object(
                json!({ "text": { "type": "string" }, "name": name, "pitch": { "type": "number" }, "seed": seed, "confirm": confirm }),
                &["text", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "get_style_guide",
            description: "Lit le guide de style du projet (style.toml) : palette par rôle de matériau, rugosité, budget de triangles, références, et les objets que sait faire le générateur intégré.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_style_guide",
            description: "Modifie le guide de style : `palette` {rôle: \"#rrggbb\"}, `name`, `roughness`, `max_triangles`, `segments`, `notes`, `references` (PNG relatifs aux assets : la palette prend leurs couleurs dominantes). Tout ce qui sera généré ensuite le suit.",
            schema: object(
                json!({
                    "palette": { "type": "object" }, "name": { "type": "string" },
                    "roughness": { "type": "number" }, "max_triangles": { "type": "integer" },
                    "segments": { "type": "integer" }, "notes": { "type": "string" },
                    "references": { "type": "array", "items": { "type": "string" } }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
    ]
}

pub(crate) fn style(assets: &Path) -> Result<StyleGuide, String> {
    let path = assets.join(STYLE_FILE);
    if path.exists() {
        StyleGuide::load(&path).map_err(|e| e.to_string())
    } else {
        Ok(StyleGuide::default())
    }
}

fn seed(args: &Map<String, Value>) -> u64 {
    args.get("seed").and_then(Value::as_u64).unwrap_or(0)
}

fn guard(out_dir: &Path, file: &str, args: &Map<String, Value>) -> Result<(), String> {
    if out_dir.join(file).exists() && !confirmed(args) {
        return Err(format!(
            "confirmation requise : « {GENERATED_DIR}/{file} » existe déjà ; rappelez avec \"confirm\": true pour le remplacer"
        ));
    }
    Ok(())
}

fn file_tool(
    assets: &Path,
    args: &Map<String, Value>,
    kind: &str,
    ext: &str,
    prompt_key: &str,
    make: impl FnOnce(&str, &StyleGuide) -> Result<Vec<u8>, se_gen::GenError>,
) -> Out {
    let prompt = arg_str(args, prompt_key)?;
    let name = arg_str(args, "name")?;
    check_name(name).map_err(|e| e.to_string())?;
    let style = style(assets)?;
    let out_dir = assets.join(GENERATED_DIR);
    let file = format!("{name}.{ext}");
    guard(&out_dir, &file, args)?;
    let bytes = make(prompt, &style).map_err(|e| e.to_string())?;
    let entry = save_generated_file(
        &out_dir,
        &style,
        GeneratedFile {
            kind: kind.to_owned(),
            name: name.to_owned(),
            prompt: prompt.to_owned(),
            file: file.clone(),
            provider: "intégré".to_owned(),
        },
        &bytes,
    )
    .map_err(|e| e.to_string())?;
    let summary = format!(
        "{kind} « {GENERATED_DIR}/{} » générée ({} octets)",
        entry.file,
        bytes.len()
    );
    Ok((
        vec![json_text(
            &json!({ "file": format!("{GENERATED_DIR}/{file}"), "bytes": bytes.len() }),
        )],
        summary,
    ))
}

fn model_reply(entry: &se_gen::GeneratedModel) -> Out {
    let value = serde_json::to_value(entry).unwrap_or_default();
    let summary = format!(
        "modèle « {GENERATED_DIR}/{} » : {} triangles, {} LOD, note de style {}/100{}",
        entry.file,
        entry.triangles,
        entry.lods.len(),
        entry.style.score,
        if entry.bones > 0 {
            format!(", squelette de {} os", entry.bones)
        } else {
            String::new()
        }
    );
    Ok((
        vec![json_text(&value), ToolContent::Text(summary.clone())],
        summary,
    ))
}

/// Exécute un outil de génération ; `None` si `tool` n'en est pas un.
pub fn call(assets: &Path, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    let out = match tool {
        "generate_model" => (|| {
            let request = ModelRequest {
                prompt: arg_str(args, "prompt")?.to_owned(),
                name: arg_str(args, "name")?.to_owned(),
                seed: seed(args),
                lods: args.get("lods").and_then(Value::as_bool).unwrap_or(true),
            };
            check_name(&request.name).map_err(|e| e.to_string())?;
            let out_dir = assets.join(GENERATED_DIR);
            guard(&out_dir, &format!("{}.glb", request.name), args)?;
            let mut provider: Box<dyn ModelProvider> = match args
                .get("provider")
                .and_then(Value::as_str)
            {
                None | Some("integre" | "intégré") => Box::new(BuiltinGenerator),
                Some("blender") => Box::new(BlenderProvider::detect().map_err(|e| e.to_string())?),
                Some(other) => {
                    return Err(format!(
                        "fournisseur « {other} » inconnu ; disponibles : integre, blender"
                    ));
                }
            };
            let entry =
                generate_model_files(provider.as_mut(), &request, &style(assets)?, &out_dir)
                    .map_err(|e| e.to_string())?;
            model_reply(&entry)
        })(),
        "blender_status" => Ok(match find_blender() {
            Some(runner) => {
                let version = runner.version();
                let value = json!({
                    "found": version.is_ok(),
                    "runner": runner.describe(),
                    "version": version.as_ref().ok(),
                    "error": version.as_ref().err().map(ToString::to_string),
                });
                let summary = match &version {
                    Ok(v) => format!("Blender {v} trouvé ({})", runner.describe()),
                    Err(e) => format!("Blender trouvé mais ne répond pas : {e}"),
                };
                (vec![json_text(&value)], summary)
            }
            None => {
                let summary = format!("Blender introuvable ; {BLENDER_INSTALL_HINT}");
                (
                    vec![json_text(
                        &json!({ "found": false, "hint": BLENDER_INSTALL_HINT }),
                    )],
                    summary,
                )
            }
        }),
        "blender_model" => (|| {
            let script = arg_str(args, "script")?;
            let name = arg_str(args, "name")?;
            let request = ModelRequest {
                prompt: args
                    .get("prompt")
                    .and_then(Value::as_str)
                    .unwrap_or(name)
                    .to_owned(),
                name: name.to_owned(),
                seed: seed(args),
                lods: args.get("lods").and_then(Value::as_bool).unwrap_or(true),
            };
            check_name(&request.name).map_err(|e| e.to_string())?;
            let out_dir = assets.join(GENERATED_DIR);
            guard(&out_dir, &format!("{}.glb", request.name), args)?;
            let mut provider = BlenderProvider::detect()
                .map_err(|e| e.to_string())?
                .with_script(script);
            if let Some(t) = args.get("timeout_s").and_then(Value::as_u64) {
                provider = provider.with_timeout(std::time::Duration::from_secs(t.clamp(5, 600)));
            }
            let entry = generate_model_files(&mut provider, &request, &style(assets)?, &out_dir)
                .map_err(|e| e.to_string())?;
            let (mut content, summary) = model_reply(&entry)?;
            if !provider.last_log.is_empty() {
                content.push(ToolContent::Text(format!(
                    "sortie du script :\n{}",
                    provider.last_log
                )));
            }
            Ok((content, summary))
        })(),
        "generate_model_from_image" => (|| {
            let image = safe_path(assets, arg_str(args, "image")?, "png")?;
            let png = std::fs::read(&image)
                .map_err(|e| format!("image « {} » illisible : {e}", image.display()))?;
            let request = ModelRequest {
                prompt: arg_str(args, "image")?.to_owned(),
                name: arg_str(args, "name")?.to_owned(),
                seed: 0,
                lods: true,
            };
            check_name(&request.name).map_err(|e| e.to_string())?;
            let out_dir = assets.join(GENERATED_DIR);
            guard(&out_dir, &format!("{}.glb", request.name), args)?;
            let entry = generate_model_from_image(
                &mut BuiltinGenerator,
                &png,
                &request,
                &style(assets)?,
                &out_dir,
            )
            .map_err(|e| e.to_string())?;
            model_reply(&entry)
        })(),
        "generate_texture" => {
            let size = args.get("size").and_then(Value::as_u64).unwrap_or(256) as u32;
            file_tool(assets, args, "texture", "png", "prompt", |p, s| {
                BuiltinGenerator.texture(p, s, size, seed(args))
            })
        }
        "generate_sound" => file_tool(assets, args, "son", "wav", "prompt", |p, _| {
            BuiltinGenerator.sound(p, seed(args))
        }),
        "generate_music" => {
            let bars = args.get("bars").and_then(Value::as_u64).unwrap_or(8) as u32;
            file_tool(assets, args, "musique", "wav", "prompt", |p, _| {
                BuiltinGenerator.music(p, bars, seed(args))
            })
        }
        "generate_voice" => {
            let pitch = args.get("pitch").and_then(Value::as_f64).unwrap_or(220.0) as f32;
            file_tool(assets, args, "voix", "wav", "text", |t, _| {
                BuiltinGenerator.voice(t, pitch, seed(args))
            })
        }
        "get_style_guide" => (|| {
            let style = style(assets)?;
            let value = json!({ "guide": style, "objets_integres": known_objects() });
            let summary = format!(
                "guide « {} » ({} couleurs)",
                style.name,
                style.palette.len()
            );
            Ok((vec![json_text(&value)], summary))
        })(),
        _ => return None,
    };
    Some(out)
}

/// Prépare `set_style_guide` ; l'appelant écrit le fichier par une commande annulable.
pub(crate) fn set_style_guide(
    assets: &Path,
    args: &Map<String, Value>,
) -> Result<FileChange, String> {
    if args.is_empty() {
        return Err("rien à changer : donnez au moins palette, name, roughness, max_triangles, segments, notes ou references".to_owned());
    }
    let mut style = style(assets)?;
    if let Some(Value::Object(p)) = args.get("palette") {
        for (role, hex) in p {
            let hex = hex
                .as_str()
                .ok_or(format!("palette « {role} » : texte « #rrggbb » attendu"))?;
            se_gen::parse_hex(hex).map_err(|e| format!("palette « {role} » : {e}"))?;
            style.palette.insert(role.clone(), hex.to_owned());
        }
    }
    if let Some(v) = args.get("name").and_then(Value::as_str) {
        v.clone_into(&mut style.name);
    }
    if let Some(v) = args.get("notes").and_then(Value::as_str) {
        v.clone_into(&mut style.notes);
    }
    if let Some(v) = args.get("roughness").and_then(Value::as_f64) {
        style.roughness = (v as f32).clamp(0.0, 1.0);
    }
    if let Some(v) = args.get("max_triangles").and_then(Value::as_u64) {
        style.max_triangles = v as usize;
    }
    if let Some(v) = args.get("segments").and_then(Value::as_u64) {
        style.segments = (v as u32).clamp(3, 32);
    }
    if let Some(refs) = args.get("references") {
        let refs: Vec<String> = serde_json::from_value(refs.clone())
            .map_err(|_| "argument « references » : liste de chemins PNG attendue".to_owned())?;
        for r in &refs {
            safe_path(assets, r, "png")?;
        }
        style
            .adopt_references(assets, &refs)
            .map_err(|e| e.to_string())?;
    }
    let path = assets.join(STYLE_FILE);
    let contents = style
        .to_toml(&path)
        .map_err(|e| e.to_string())?
        .into_bytes();
    let summary = format!(
        "guide de style « {} » enregistré dans {STYLE_FILE}",
        style.name
    );
    let answer = (
        vec![json_text(&serde_json::to_value(&style).unwrap_or_default())],
        summary,
    );
    Ok(FileChange {
        path,
        contents,
        answer,
    })
}
