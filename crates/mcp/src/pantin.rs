//! Outils MCP de Pantin (phase 80) : créer et corriger des animations `.seclip` comme dans
//! l'éditeur — clés sur les os, courbes, couches, IK/FK, miroir, poses, retarget en un clic,
//! import d'un clip glTF, création depuis un texte, lecture en jeu, timeline des
//! cinématiques et export `.glb`.
//!
//! Chaque modification passe par `Command` (annulable, journal IA) : `WriteFile` pour les
//! fichiers, `SetComponent` pour l'`Animator` de l'entité. Le panneau Pantin de l'éditeur
//! appelle ces mêmes outils.

use std::path::Path;

use se_anim::pantin::{
    self, AuthoredClip, BoneKey, CLIP_EXTENSION, Curve, IkKey, LayerMode, TEXT_GESTURES,
};
use se_anim::{ClipEvent, RootKey, RootMotion, Skeleton, load_skeleton_glb};
use se_cine::{CINE_EXTENSION, Cinematic, Target};
use se_command::{Command, EntityId, entity_by_id};
use serde_json::{Map, Value, json};

use crate::ToolContent;
use crate::ToolHints;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};

/// Outils de ce module (groupe « animation » du catalogue).
pub const TOOLS: &[&str] = &[
    "pantin_create",
    "pantin_inspect",
    "pantin_set_key",
    "pantin_remove_key",
    "pantin_set_ik",
    "pantin_layer",
    "pantin_mirror",
    "pantin_pose",
    "pantin_retarget",
    "pantin_import",
    "pantin_from_text",
    "pantin_event",
    "pantin_root_motion",
    "pantin_play",
    "pantin_to_cine",
    "pantin_export",
];

fn path_prop() -> Value {
    json!({ "type": "string", "description": "Clip .seclip relatif aux assets (ex. anim/salut.seclip)" })
}

fn vec3_prop(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": what })
}

fn curve_prop() -> Value {
    json!({ "description": "Courbe jusqu'à la clé suivante : linear (défaut), step, smooth, ease_in, ease_out, ou {\"bezier\": [x1, y1, x2, y2]}" })
}

/// Définitions des outils Pantin.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "pantin_create",
            description: "Crée un clip d'animation vide .seclip (Pantin) pour le modèle `model` (.glb riggé) : durée `duration` s, `looping`, une couche « base ». Ensuite : pantin_set_key / pantin_set_ik, puis pantin_play pour le voir en jeu. Annulable ; `confirm: true` pour écraser.",
            schema: object(
                json!({ "path": path_prop(), "model": { "type": "string" },
                        "duration": { "type": "number", "exclusiveMinimum": 0, "maximum": 600 },
                        "looping": { "type": "boolean" }, "name": { "type": "string" },
                        "confirm": { "type": "boolean" } }),
                &["path", "model", "duration"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_inspect",
            description: "Lit un clip .seclip : durée, couches (mode, poids, masque, nombre de clés), pistes d'os et IK avec leurs clés, événements et déplacement (events, root), poses enregistrées, instants des clés, os du squelette, et position (repère du modèle) de chaque os à l'instant `t` (défaut 0) pour vérifier la pose.",
            schema: object(
                json!({ "path": path_prop(), "t": { "type": "number", "minimum": 0 } }),
                &["path"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "pantin_set_key",
            description: "Pose une clé sur l'os `bone` à l'instant `t` : `rotation` [x, y, z] en degrés (Euler XYZ, relative au repos, repère local de l'os) ou, avec `model_space: true`, rotation autour des axes du modèle (X = droite, Y = haut, −Z = avant) ; `translation` [x, y, z] m (décalage, ex. bassin) ; `curve`. Couche `layer` (défaut « base », créée si absente). Remplace une clé au même instant. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "bone": { "type": "string" }, "t": { "type": "number", "minimum": 0 },
                        "rotation": vec3_prop("Degrés"), "translation": vec3_prop("Mètres"),
                        "model_space": { "type": "boolean" }, "curve": curve_prop(),
                        "layer": { "type": "string" } }),
                &["path", "bone", "t"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "pantin_remove_key",
            description: "Retire la clé de l'os (ou de la chaîne IK) `bone` à l'instant `t` dans la couche `layer` (défaut « base »). Annulable.",
            schema: object(
                json!({ "path": path_prop(), "bone": { "type": "string" }, "t": { "type": "number", "minimum": 0 },
                        "layer": { "type": "string" } }),
                &["path", "bone", "t"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_set_ik",
            description: "Clé IK sur la chaîne qui finit par `end` (ex. main.D, pied.G ; l'os et ses deux parents) : l'extrémité atteint `target` [x, y, z] (repère du modèle, m) ; `pole` = point vers lequel plier le coude / genou (défaut : pli actuel) ; `weight` 0 = FK, 1 = IK (défaut 1), animé entre les clés pour passer de l'un à l'autre. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "end": { "type": "string" }, "t": { "type": "number", "minimum": 0 },
                        "target": vec3_prop("Cible (repère du modèle)"), "pole": vec3_prop("Pôle"),
                        "weight": { "type": "number", "minimum": 0, "maximum": 1 }, "curve": curve_prop(),
                        "layer": { "type": "string" } }),
                &["path", "end", "t", "target"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "pantin_layer",
            description: "Crée ou règle la couche `name` : `mode` override (remplace) ou additive (s'ajoute), `weight` 0..1, `mask` (os racines touchés, [] = tout le corps), `muted`. `remove: true` supprime la couche. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "name": { "type": "string" },
                        "mode": { "type": "string", "enum": ["override", "additive"] },
                        "weight": { "type": "number", "minimum": 0, "maximum": 1 },
                        "mask": { "type": "array", "items": { "type": "string" } },
                        "muted": { "type": "boolean" }, "remove": { "type": "boolean" } }),
                &["path", "name"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_mirror",
            description: "Miroir : échange gauche et droite de tout le clip (.G ↔ .D, Left ↔ Right…), rotations et cibles IK symétrisées. Écrit dans `out` (défaut : le même fichier). Annulable ; `confirm: true` pour écraser un autre fichier.",
            schema: object(
                json!({ "path": path_prop(), "out": { "type": "string" }, "confirm": { "type": "boolean" } }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "pantin_pose",
            description: "Poses enregistrées : `action` « save » (la pose affichée à `t`, IK compris, sous `name`), « apply » (clés à `t` dans `layer` pour chaque os de la pose `name`), « list ». Annulable.",
            schema: object(
                json!({ "path": path_prop(), "action": { "type": "string", "enum": ["save", "apply", "list"] },
                        "name": { "type": "string" }, "t": { "type": "number", "minimum": 0 },
                        "layer": { "type": "string" } }),
                &["path", "action"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_retarget",
            description: "Retarget en un clic : le clip rejoué sur le squelette d'un autre modèle `model` (noms Mixamo reconnus, directions d'os et proportions corrigées), écrit dans `out` (.seclip). Renvoie les os sans correspondance. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "model": { "type": "string" }, "out": { "type": "string" },
                        "confirm": { "type": "boolean" } }),
                &["path", "model", "out"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_import",
            description: "Importe le clip `clip` d'un modèle .glb (`model`, ou `source` pour un autre fichier reciblé) en .seclip modifiable (`out`) : une clé par os tous les 1/`key_fps` s (défaut 10). Pour corriger une animation existante. Annulable.",
            schema: object(
                json!({ "model": { "type": "string" }, "clip": { "type": "string" },
                        "source": { "type": "string", "description": "Facultatif : .glb d'où vient le clip (ex. export Mixamo)" },
                        "out": { "type": "string" }, "key_fps": { "type": "number", "exclusiveMinimum": 0, "maximum": 60 },
                        "confirm": { "type": "boolean" } }),
                &["model", "clip", "out"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_from_text",
            description: "Crée un clip .seclip depuis un texte (ex. « salue de la main, fait une révérence puis applaudit ») : gestes reconnus enchaînés dans l'ordre du texte sur `duration` s (défaut 10, ou 1 par coup d'épée), calculés depuis la géométrie du squelette (IK pour mains et pieds). Gestes : salut, révérence, oui, non, saut, applaudit, pointe, regarde autour, victoire, danse, s'étire, coup d'épée (il avance d'un pas et blesse à l'image de l'impact : événement `hit`, à régler avec pantin_event ; jouer avec anim_play_emote). Corriger ensuite avec pantin_set_key. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "model": { "type": "string" }, "text": { "type": "string" },
                        "duration": { "type": "number", "exclusiveMinimum": 0, "maximum": 600 },
                        "confirm": { "type": "boolean" } }),
                &["path", "model", "text"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_event",
            description: "Événements posés sur la timeline d'un clip (phase 125) : `action` « add » (événement `name` à `t` s avec des données libres `data` ; remplace celui de même nom au même instant), « remove » (à `t`, ou tous ceux de ce nom sans `t`), « list ». Quand un personnage joue le clip, l'événement arrive à cet instant exact, une seule fois, à l'identique chez tous les joueurs. `hit` blesse les personnages (composant Health) devant lui, sans script : data {\"damage\": 25, \"reach\": 1.6, \"arc\": 100, \"height\": 1.5}, tout est facultatif. Tout autre nom est libre (pas, lancer, son…). Vérifier avec anim_events. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "action": { "type": "string", "enum": ["add", "remove", "list"] },
                        "name": { "type": "string" }, "t": { "type": "number", "minimum": 0 },
                        "data": { "description": "Données libres (JSON)" } }),
                &["path", "action"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "pantin_root_motion",
            description: "Déplacement porté par le clip (root motion, phase 125) : le personnage avance, monte ou tourne vraiment en jouant l'animation, arrêté par les murs. Au plus simple `forward` (m) entre `from_t` et `to_t` s (défaut tout le clip), avec `right`, `up` (m) et `turn` (degrés vers la gauche) facultatifs. Ou `keys` : [{\"t\", \"forward\", \"right\", \"up\", \"turn\", \"curve\"}], places par rapport au départ, qui remplacent les précédentes. Ou `from_bone` (ex. bassin) : le déplacement au sol de cet os devient celui du personnage (clip importé qui avance). `clear: true` retire tout. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "forward": { "type": "number" }, "right": { "type": "number" },
                        "up": { "type": "number" }, "turn": { "type": "number" },
                        "from_t": { "type": "number", "minimum": 0 }, "to_t": { "type": "number", "minimum": 0 },
                        "curve": curve_prop(),
                        "keys": { "type": "array", "items": { "type": "object" } },
                        "from_bone": { "type": "string" }, "clear": { "type": "boolean" } }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "pantin_play",
            description: "Joue le clip .seclip en jeu sur l'entité `id` (Model3d riggé) : écrit son Animator (clip = chemin du .seclip, temps 0, `looping`, `speed`). Le jeu le relit à chaud à chaque modification du fichier. Annulable.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 }, "path": path_prop(),
                        "looping": { "type": "boolean" }, "speed": { "type": "number", "minimum": 0 } }),
                &["id", "path"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "pantin_to_cine",
            description: "Timeline unifiée : place le clip `path` (.seclip, ou nom d'un clip du .glb) dans la cinématique `cine` (.secine) sur l'entité `target` (ID ou nom) à partir de `start` s, vitesse `speed` (défaut 1). Pistes Animator.clip / time / speed ajoutées, visibles dans le panneau Cinématique. Annulable.",
            schema: object(
                json!({ "cine": { "type": "string" }, "path": path_prop(),
                        "target": { "description": "ID (entier) ou nom de l'entité" },
                        "start": { "type": "number", "minimum": 0 }, "speed": { "type": "number", "exclusiveMinimum": 0 } }),
                &["cine", "path", "target"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "pantin_export",
            description: "Exporte le clip dans un .glb : copie du modèle du clip avec l'animation ajoutée (pré-calculée à 30 i/s, nommée `clip_name`, défaut le nom du clip), lisible par le jeu (Animator classique, GPU), Blender et tout outil glTF. Un .glb ne garde ni les événements ni le déplacement du clip : pour agir en jeu, jouer le .seclip. Écrit `out` (.glb). Annulable ; `confirm: true` pour écraser.",
            schema: object(
                json!({ "path": path_prop(), "out": { "type": "string" }, "clip_name": { "type": "string" },
                        "confirm": { "type": "boolean" } }),
                &["path", "out"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn reply(summary: String, value: &Value) -> Out {
    Ok((
        vec![ToolContent::Text(summary.clone()), json_text(value)],
        summary,
    ))
}

fn arg_f32(args: &Map<String, Value>, name: &str) -> Result<Option<f32>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|n| Some(n as f32))
            .ok_or_else(|| format!("argument « {name} » : nombre attendu")),
    }
}

fn arg_vec3(args: &Map<String, Value>, name: &str) -> Result<Option<[f32; 3]>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Array(a)) if a.len() == 3 => {
            let mut out = [0.0; 3];
            for (slot, v) in out.iter_mut().zip(a) {
                *slot = v
                    .as_f64()
                    .ok_or_else(|| format!("argument « {name} » : 3 nombres attendus"))?
                    as f32;
            }
            Ok(Some(out))
        }
        Some(_) => Err(format!(
            "argument « {name} » : tableau de 3 nombres attendu"
        )),
    }
}

fn arg_curve(args: &Map<String, Value>) -> Result<Curve, String> {
    match args.get("curve") {
        None | Some(Value::Null) => Ok(Curve::Linear),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
            format!(
                "courbe {v} inconnue ; courbes : {} (bezier : {{\"bezier\": [x1, y1, x2, y2]}})",
                Curve::NAMES.join(", ")
            )
        }),
    }
}

fn layer_arg(args: &Map<String, Value>) -> &str {
    args.get("layer").and_then(Value::as_str).unwrap_or("base")
}

fn skeleton(root: &Path, model: &str) -> Result<Skeleton, String> {
    let path = safe_path(root, model, "glb")?;
    load_skeleton_glb(&path).map_err(|e| e.to_string())
}

fn load_clip(root: &Path, rel: &str) -> Result<AuthoredClip, String> {
    let path = safe_path(root, rel, CLIP_EXTENSION)?;
    let text = std::fs::read_to_string(&path).map_err(|_| {
        format!("clip « {rel} » introuvable : créez-le avec pantin_create ou pantin_from_text")
    })?;
    AuthoredClip::from_json(&text, rel)
}

fn event_list(clip: &AuthoredClip) -> String {
    if clip.events.is_empty() {
        return "aucun".to_owned();
    }
    let names: Vec<String> = clip
        .events
        .iter()
        .map(|e| format!("{} à {} s", e.name, e.t))
        .collect();
    names.join(", ")
}

impl ToolContext<'_> {
    fn pantin_write(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        ext: &str,
        bytes: Vec<u8>,
        overwrite: bool,
    ) -> Result<(), String> {
        let path = safe_path(self.assets_root, rel, ext)?;
        if path.exists() && !overwrite {
            return Err(format!(
                "« {rel} » existe déjà : ajoutez \"confirm\": true pour l'écraser"
            ));
        }
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(bytes),
            },
        )?;
        Ok(())
    }

    fn save_clip(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        clip: &AuthoredClip,
    ) -> Result<(), String> {
        self.pantin_write(
            client,
            tool,
            rel,
            CLIP_EXTENSION,
            clip.to_json().into_bytes(),
            true,
        )
    }

    /// Modifie un clip existant : lecture, changement, vérification des os, écriture.
    fn edit_clip(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
        change: impl FnOnce(&mut AuthoredClip, &Skeleton) -> Result<String, String>,
    ) -> Out {
        let rel = arg_str(args, "path")?;
        let mut clip = load_clip(self.assets_root, rel)?;
        let skel = skeleton(self.assets_root, &clip.model)?;
        let summary = change(&mut clip, &skel)?;
        clip.validate_bones(&skel)?;
        self.save_clip(client, tool, rel, &clip)?;
        reply(
            format!("{rel} : {summary}"),
            &json!({ "path": rel, "keys": clip.key_count(), "layers": clip.layer_names(), "key_times": clip.key_times() }),
        )
    }

    fn pantin_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let model = arg_str(args, "model")?;
        let duration =
            arg_f32(args, "duration")?.ok_or("argument « duration » manquant (secondes)")?;
        let skel = skeleton(self.assets_root, model)?;
        if skel.nodes.is_empty() {
            return Err(format!(
                "modèle « {model} » sans squelette : il faut un .glb riggé"
            ));
        }
        let stem = Path::new(rel)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map_or(stem, str::to_owned);
        let mut clip = AuthoredClip::new(name, model, duration)?;
        clip.looping = args
            .get("looping")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.pantin_write(
            client,
            "pantin_create",
            rel,
            CLIP_EXTENSION,
            clip.to_json().into_bytes(),
            confirmed(args),
        )?;
        reply(
            format!(
                "clip « {rel} » créé ({duration} s, {} os)",
                skel.nodes.len()
            ),
            &json!({ "path": rel, "bones": skel.node_names() }),
        )
    }

    fn pantin_inspect(&self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let clip = load_clip(self.assets_root, rel)?;
        let skel = skeleton(self.assets_root, &clip.model)?;
        let t = arg_f32(args, "t")?.unwrap_or(0.0);
        let joints: Map<String, Value> = clip
            .joint_positions(&skel, t)?
            .into_iter()
            .map(|(name, p)| {
                let r = |v: f32| (v * 1000.0).round() / 1000.0;
                (name, json!([r(p.x), r(p.y), r(p.z)]))
            })
            .collect();
        let parents: Map<String, Value> = skel
            .nodes
            .iter()
            .map(|n| {
                let parent = n
                    .parent
                    .and_then(|p| skel.nodes.get(p))
                    .map(|p| p.name.clone());
                (n.name.clone(), json!(parent))
            })
            .collect();
        let value = json!({
            "path": rel,
            "clip": serde_json::to_value(&clip).unwrap_or_default(),
            "key_times": clip.key_times(),
            "bones": skel.node_names(),
            "parents": parents,
            "t": t,
            "joints": joints,
        });
        reply(
            format!(
                "clip « {rel} » : {} s, {} couche(s), {} clé(s)",
                clip.duration,
                clip.layers.len(),
                clip.key_count()
            ),
            &value,
        )
    }

    fn pantin_set_key(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let bone = arg_str(args, "bone")?.to_owned();
        let t = arg_f32(args, "t")?.ok_or("argument « t » manquant")?;
        let rotation = arg_vec3(args, "rotation")?.unwrap_or([0.0; 3]);
        let translation = arg_vec3(args, "translation")?;
        let curve = arg_curve(args)?;
        let model_space = args
            .get("model_space")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let layer = layer_arg(args).to_owned();
        self.edit_clip(client, "pantin_set_key", args, |clip, skel| {
            let index = skel.node_index(&bone).ok_or_else(|| {
                format!(
                    "os « {bone} » introuvable ; os existants : {}",
                    skel.node_names().join(", ")
                )
            })?;
            let rotation = if model_space {
                pantin::model_to_local(skel, index, rotation)
            } else {
                rotation
            };
            clip.set_key(
                &layer,
                &bone,
                BoneKey {
                    t,
                    rotation,
                    translation,
                    curve,
                },
            )?;
            Ok(format!("clé {bone} à {t} s (couche {layer})"))
        })
    }

    fn pantin_remove_key(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let bone = arg_str(args, "bone")?.to_owned();
        let t = arg_f32(args, "t")?.ok_or("argument « t » manquant")?;
        let layer = layer_arg(args).to_owned();
        self.edit_clip(client, "pantin_remove_key", args, |clip, _| {
            if clip.remove_key(&layer, &bone, t) {
                Ok(format!("clé {bone} à {t} s retirée"))
            } else {
                Err(format!(
                    "aucune clé de « {bone} » à {t} s dans la couche « {layer} » ; instants des clés : {:?}",
                    clip.key_times()
                ))
            }
        })
    }

    fn pantin_set_ik(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let end = arg_str(args, "end")?.to_owned();
        let t = arg_f32(args, "t")?.ok_or("argument « t » manquant")?;
        let target = arg_vec3(args, "target")?.ok_or("argument « target » manquant ([x, y, z])")?;
        let pole = arg_vec3(args, "pole")?;
        let weight = arg_f32(args, "weight")?.unwrap_or(1.0);
        let curve = arg_curve(args)?;
        let layer = layer_arg(args).to_owned();
        self.edit_clip(client, "pantin_set_ik", args, |clip, skel| {
            pantin::ik_chain(skel, &end, &clip.model)?;
            clip.set_ik_key(
                &layer,
                &end,
                IkKey {
                    t,
                    target,
                    pole,
                    weight,
                    curve,
                },
            )?;
            Ok(format!("clé IK {end} à {t} s (poids {weight})"))
        })
    }

    fn pantin_layer(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "name")?.to_owned();
        let mode = match args.get("mode").and_then(Value::as_str) {
            None => None,
            Some("override") => Some(LayerMode::Override),
            Some("additive") => Some(LayerMode::Additive),
            Some(other) => {
                return Err(format!(
                    "mode « {other} » inconnu ; modes : override, additive"
                ));
            }
        };
        let weight = arg_f32(args, "weight")?;
        let mask: Option<Vec<String>> = match args.get("mask") {
            Some(Value::Array(a)) => Some(
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            ),
            _ => None,
        };
        let muted = args.get("muted").and_then(Value::as_bool);
        let remove = args.get("remove").and_then(Value::as_bool).unwrap_or(false);
        self.edit_clip(client, "pantin_layer", args, |clip, _| {
            if remove {
                let before = clip.layers.len();
                clip.layers.retain(|l| l.name != name);
                if clip.layers.len() == before {
                    return Err(format!(
                        "couche « {name} » inconnue ; couches : {}",
                        clip.layer_names().join(", ")
                    ));
                }
                return Ok(format!("couche « {name} » supprimée"));
            }
            if weight.is_some_and(|w| !(0.0..=1.0).contains(&w)) {
                return Err("poids hors de 0..1".to_owned());
            }
            let layer = clip.layer_mut(&name);
            if let Some(mode) = mode {
                layer.mode = mode;
            }
            if let Some(w) = weight {
                layer.weight = w;
            }
            if let Some(mask) = mask {
                layer.mask = mask;
            }
            if let Some(m) = muted {
                layer.muted = m;
            }
            Ok(format!("couche « {name} » réglée"))
        })
    }

    fn pantin_mirror(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let out = args.get("out").and_then(Value::as_str).unwrap_or(rel);
        let clip = load_clip(self.assets_root, rel)?.mirrored();
        let skel = skeleton(self.assets_root, &clip.model)?;
        clip.validate_bones(&skel)?;
        self.pantin_write(
            client,
            "pantin_mirror",
            out,
            CLIP_EXTENSION,
            clip.to_json().into_bytes(),
            out == rel || confirmed(args),
        )?;
        reply(
            format!("miroir de « {rel} » écrit dans « {out} »"),
            &json!({ "path": out, "keys": clip.key_count() }),
        )
    }

    fn pantin_pose(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let action = arg_str(args, "action")?;
        if action == "list" {
            let clip = load_clip(self.assets_root, arg_str(args, "path")?)?;
            let value = serde_json::to_value(&clip.poses).unwrap_or_default();
            return reply(format!("{} pose(s)", clip.poses.len()), &value);
        }
        let name = arg_str(args, "name")?.to_owned();
        let t = arg_f32(args, "t")?.unwrap_or(0.0);
        let layer = layer_arg(args).to_owned();
        match action {
            "save" => self.edit_clip(client, "pantin_pose", args, |clip, skel| {
                let n = clip.save_pose(&name, skel, t)?;
                Ok(format!("pose « {name} » enregistrée ({n} os)"))
            }),
            "apply" => self.edit_clip(client, "pantin_pose", args, |clip, _| {
                let n = clip.apply_pose(&name, &layer, t)?;
                Ok(format!("pose « {name} » appliquée à {t} s ({n} clés)"))
            }),
            other => Err(format!(
                "action « {other} » inconnue ; actions : save, apply, list"
            )),
        }
    }

    fn pantin_retarget(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let model = arg_str(args, "model")?;
        let out = arg_str(args, "out")?;
        let clip = load_clip(self.assets_root, rel)?;
        let source = skeleton(self.assets_root, &clip.model)?;
        let target = skeleton(self.assets_root, model)?;
        let (moved, unmapped) = clip.retargeted(&source, &target, model)?;
        self.pantin_write(
            client,
            "pantin_retarget",
            out,
            CLIP_EXTENSION,
            moved.to_json().into_bytes(),
            confirmed(args),
        )?;
        reply(
            format!("« {rel} » reciblé sur « {model} » → « {out} »"),
            &json!({ "path": out, "unmapped": unmapped, "keys": moved.key_count() }),
        )
    }

    fn pantin_import(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let model = arg_str(args, "model")?;
        let name = arg_str(args, "clip")?;
        let out = arg_str(args, "out")?;
        let key_fps = arg_f32(args, "key_fps")?.unwrap_or(10.0);
        let target = skeleton(self.assets_root, model)?;
        let source_path = args.get("source").and_then(Value::as_str).unwrap_or(model);
        let source = if source_path == model {
            target.clone()
        } else {
            skeleton(self.assets_root, source_path)?
        };
        let clip = source
            .clip_index(name)
            .and_then(|i| source.clips.get(i))
            .ok_or_else(|| {
                format!(
                    "clip « {name} » introuvable dans « {source_path} » ; clips : {}",
                    source.clip_names().join(", ")
                )
            })?;
        let clip = if source_path == model {
            clip.clone()
        } else {
            let map = se_anim::BoneMap::auto(&source, &target);
            se_anim::retarget_clip(&source, clip, &target, &map, pantin::PANTIN_FPS)
        };
        let mut authored = AuthoredClip::from_clip(&target, &clip, model, key_fps);
        authored.name = name.to_owned();
        self.pantin_write(
            client,
            "pantin_import",
            out,
            CLIP_EXTENSION,
            authored.to_json().into_bytes(),
            confirmed(args),
        )?;
        reply(
            format!(
                "clip « {name} » importé dans « {out} » ({} clés)",
                authored.key_count()
            ),
            &json!({ "path": out, "keys": authored.key_count(), "duration": authored.duration }),
        )
    }

    fn pantin_from_text(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let model = arg_str(args, "model")?;
        let text = arg_str(args, "text")?;
        let duration = arg_f32(args, "duration")?.unwrap_or_else(|| pantin::text_duration(text));
        let skel = skeleton(self.assets_root, model)?;
        let stem = Path::new(rel)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (clip, gestures) = pantin::from_text(text, &skel, model, &stem, duration)?;
        self.pantin_write(
            client,
            "pantin_from_text",
            rel,
            CLIP_EXTENSION,
            clip.to_json().into_bytes(),
            confirmed(args),
        )?;
        reply(
            format!(
                "clip « {rel} » créé depuis le texte : {}",
                gestures.join(" → ")
            ),
            &json!({ "path": rel, "gestures": gestures, "keys": clip.key_count(), "duration": duration,
                     "events": clip.events, "moves_forward": -clip.root.sample(duration).offset.z,
                     "known_gestures": TEXT_GESTURES.iter().map(|(g, _)| *g).collect::<Vec<_>>() }),
        )
    }

    fn pantin_event(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let action = arg_str(args, "action")?;
        if action == "list" {
            let clip = load_clip(self.assets_root, arg_str(args, "path")?)?;
            return reply(
                format!("{} événement(s)", clip.events.len()),
                &json!({ "duration": clip.duration, "events": clip.events }),
            );
        }
        let name = arg_str(args, "name")?.to_owned();
        let t = arg_f32(args, "t")?;
        match action {
            "add" => {
                let t = t.ok_or("argument « t » manquant (instant de l'événement, s)")?;
                let data = args.get("data").cloned().unwrap_or_default();
                if name == se_combat::HIT_EVENT && !data.is_null() {
                    serde_json::from_value::<se_combat::MeleeHit>(data.clone()).map_err(|e| {
                        format!("données de « hit » : {e} ; champs : damage, reach, arc, height")
                    })?;
                }
                self.edit_clip(client, "pantin_event", args, |clip, _| {
                    let summary = format!("événement « {name} » à {t} s");
                    clip.set_event(ClipEvent { t, name, data })?;
                    Ok(summary)
                })
            }
            "remove" => self.edit_clip(client, "pantin_event", args, |clip, _| {
                match clip.remove_event(&name, t) {
                    0 => Err(format!(
                        "aucun événement « {name} » à retirer ; événements : {}",
                        event_list(clip)
                    )),
                    n => Ok(format!("{n} événement(s) « {name} » retiré(s)")),
                }
            }),
            other => Err(format!(
                "action « {other} » inconnue ; actions : add, remove, list"
            )),
        }
    }

    fn pantin_root_motion(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let clear = args.get("clear").and_then(Value::as_bool).unwrap_or(false);
        let from_bone = args
            .get("from_bone")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let keys: Option<Vec<RootKey>> = match args.get("keys") {
            None | Some(Value::Null) => None,
            Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| {
                format!("clés invalides : {e} ; champs : t, forward, right, up, turn, curve")
            })?),
        };
        let mut offsets = [0.0; 4];
        let mut simple = false;
        for (slot, name) in offsets.iter_mut().zip(["forward", "right", "up", "turn"]) {
            if let Some(v) = arg_f32(args, name)? {
                *slot = v;
                simple = true;
            }
        }
        if !clear && from_bone.is_none() && keys.is_none() && !simple {
            return Err(
                "rien à régler : donnez forward (m), keys, from_bone, ou clear: true".to_owned(),
            );
        }
        if simple && keys.is_some() {
            return Err("donnez forward / right / up / turn, ou keys, pas les deux".to_owned());
        }
        let from_t = arg_f32(args, "from_t")?.unwrap_or(0.0);
        let to_t = arg_f32(args, "to_t")?;
        let curve = arg_curve(args)?;
        self.edit_clip(client, "pantin_root_motion", args, |clip, _| {
            if clear {
                clip.root = RootMotion::default();
            }
            if let Some(bone) = from_bone {
                clip.root.from_bone = Some(bone);
            }
            if let Some(keys) = keys {
                clip.root.keys.clear();
                for key in keys {
                    clip.set_root_key(key)?;
                }
            }
            if simple {
                let to_t = to_t.unwrap_or(clip.duration);
                if to_t <= from_t {
                    return Err(format!("to_t ({to_t} s) doit suivre from_t ({from_t} s)"));
                }
                clip.root.keys.clear();
                clip.set_root_key(RootKey {
                    t: from_t,
                    curve,
                    ..RootKey::default()
                })?;
                let [forward, right, up, turn] = offsets;
                clip.set_root_key(RootKey {
                    t: to_t,
                    forward,
                    right,
                    up,
                    turn,
                    curve: Curve::Linear,
                })?;
            }
            if clip.root.is_empty() {
                return Ok("déplacement retiré".to_owned());
            }
            let end = clip.root.sample(clip.duration);
            let bone = clip
                .root
                .from_bone
                .as_ref()
                .map(|b| format!(", plus celui de l'os {b}"))
                .unwrap_or_default();
            Ok(format!(
                "déplacement : {:.2} m en avant, {:.2} m à droite, {:.2} m en haut, {:.0}°{bone}",
                -end.offset.z, end.offset.x, end.offset.y, end.yaw
            ))
        })
    }

    fn pantin_play(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id >= 1)
            .map(EntityId)
            .ok_or("argument « id » manquant ou invalide (entier ≥ 1 attendu)")?;
        let rel = arg_str(args, "path")?;
        let clip = load_clip(self.assets_root, rel)?;
        entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let looping = args
            .get("looping")
            .and_then(Value::as_bool)
            .unwrap_or(clip.looping);
        let speed = arg_f32(args, "speed")?.unwrap_or(1.0);
        self.execute(
            client,
            "pantin_play",
            Command::SetComponent {
                id,
                name: "Animator".to_owned(),
                value: json!({ "clip": rel, "time": 0.0, "speed": speed, "looping": looping }),
            },
        )?;
        reply(
            format!("entité {} joue « {rel} »", id.0),
            &json!({ "id": id.0, "clip": rel, "duration": clip.duration }),
        )
    }

    fn pantin_to_cine(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let cine_rel = arg_str(args, "cine")?;
        let clip = arg_str(args, "path")?;
        let target = match args.get("target") {
            Some(Value::Number(n)) => Target::Id(
                n.as_u64()
                    .filter(|n| *n >= 1)
                    .ok_or("target : ID ≥ 1 attendu")?,
            ),
            Some(Value::String(s)) if !s.is_empty() => Target::Name(s.clone()),
            _ => return Err("argument « target » manquant (ID ou nom de l'entité)".to_owned()),
        };
        let start = args.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let speed = args.get("speed").and_then(Value::as_f64).unwrap_or(1.0);
        if Path::new(clip)
            .extension()
            .is_some_and(|e| e == CLIP_EXTENSION)
        {
            load_clip(self.assets_root, clip)?;
        }
        let path = safe_path(self.assets_root, cine_rel, CINE_EXTENSION)?;
        let text = std::fs::read_to_string(&path).map_err(|_| {
            format!("cinématique « {cine_rel} » introuvable : créez-la avec cine_create")
        })?;
        let mut cine = Cinematic::from_json(&text, cine_rel).map_err(|e| e.to_string())?;
        cine.add_anim_clip(target.clone(), clip, start, speed)
            .map_err(|e| e.to_string())?;
        self.pantin_write(
            client,
            "pantin_to_cine",
            cine_rel,
            CINE_EXTENSION,
            cine.to_json().into_bytes(),
            true,
        )?;
        reply(
            format!("« {clip} » placé dans « {cine_rel} » sur {target} à {start} s"),
            &json!({ "cine": cine_rel, "clip": clip, "start": start, "tracks": cine.tracks.len() }),
        )
    }

    fn pantin_export(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        let out = arg_str(args, "out")?;
        let clip = load_clip(self.assets_root, rel)?;
        let skel = skeleton(self.assets_root, &clip.model)?;
        let mut baked = pantin::bake(&clip, &skel)?;
        if let Some(name) = args.get("clip_name").and_then(Value::as_str) {
            name.clone_into(&mut baked.name);
        }
        if baked.name.is_empty() {
            "pantin".clone_into(&mut baked.name);
        }
        let model_path = safe_path(self.assets_root, &clip.model, "glb")?;
        let glb = std::fs::read(&model_path)
            .map_err(|e| format!("modèle « {} » illisible : {e}", clip.model))?;
        let bytes = pantin::export_glb(&glb, &skel, &baked)?;
        let size = bytes.len();
        self.pantin_write(client, "pantin_export", out, "glb", bytes, confirmed(args))?;
        reply(
            format!(
                "« {rel} » exporté dans « {out} » (clip « {} », {size} octets)",
                baked.name
            ),
            &json!({ "path": out, "clip": baked.name, "bytes": size, "frames": baked.channels().first().map_or(0, |c| c.times.len()) }),
        )
    }
}

/// Outils Pantin ; `None` si `tool` n'en fait pas partie.
pub(crate) fn call(
    ctx: &mut ToolContext<'_>,
    client: &str,
    tool: &str,
    args: &Map<String, Value>,
) -> Option<Out> {
    Some(match tool {
        "pantin_create" => ctx.pantin_create(client, args),
        "pantin_inspect" => ctx.pantin_inspect(args),
        "pantin_set_key" => ctx.pantin_set_key(client, args),
        "pantin_remove_key" => ctx.pantin_remove_key(client, args),
        "pantin_set_ik" => ctx.pantin_set_ik(client, args),
        "pantin_layer" => ctx.pantin_layer(client, args),
        "pantin_mirror" => ctx.pantin_mirror(client, args),
        "pantin_pose" => ctx.pantin_pose(client, args),
        "pantin_retarget" => ctx.pantin_retarget(client, args),
        "pantin_import" => ctx.pantin_import(client, args),
        "pantin_from_text" => ctx.pantin_from_text(client, args),
        "pantin_event" => ctx.pantin_event(client, args),
        "pantin_root_motion" => ctx.pantin_root_motion(client, args),
        "pantin_play" => ctx.pantin_play(client, args),
        "pantin_to_cine" => ctx.pantin_to_cine(client, args),
        "pantin_export" => ctx.pantin_export(client, args),
        _ => return None,
    })
}
