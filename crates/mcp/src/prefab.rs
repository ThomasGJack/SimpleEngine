//! Objets prêts à poser : un `.seprefab` réunit un modèle 3D, ses scripts, ses sons, ses
//! lumières, ses collisions et ses réglages ; il se pose d'un geste et reste lié à ses copies.
//!
//! - `prefab_assemble` : crée le prefab depuis une description courte, ou depuis un objet de la
//!   scène ; `prefab_edit` le change ;
//! - `prefab_info` : les prefabs du projet, le contenu de l'un d'eux, ou ce qu'un objet posé a de
//!   différent ;
//! - `prefab_instantiate` pose, `prefab_set` règle un objet, `prefab_apply` reporte un objet dans
//!   son prefab, `prefab_revert` fait l'inverse, `prefab_detach` coupe le lien ;
//! - `prefab_create` et `prefab_variant` : écriture directe, composant par composant.
//!
//! Le lien vivant (fusion à trois, scènes du projet) est dans [`se_command::prefab`].

use std::collections::BTreeSet;

use se_assetpipe::refs::list_files;
use se_command::prefab::{
    MANY_ROOTS, Parts, PrefabChange, apply_instance, capture, change_prefab, data_settings,
    detach_commands, differences, instance_parts, instance_root, instances_of, link_commands,
    prefab_commands, prefab_from_object, prefab_of, prefab_parts, prefab_users, revert_instance,
    setting_command, setting_value, store,
};
use se_command::{Command, EntityId, IdAllocator, assign_ids, entity_by_id};
use se_core::{
    PREFAB_EXTENSION, PREFAB_VERSION, Placement, PrefabEntity, PrefabFile, PrefabSetting,
    load_prefab, merge_patch, place, prefab_files, prefab_settings,
};
use se_ecs::entity::Entity;
use se_ecs::{LocalTransform, PARENT, SerializedComponents, Transform, Transform3d};
use se_physics::{Collider3d, FitKind};
use serde_json::{Map, Value, json};

use crate::components::starting_value;
use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Ce qu'une partie accepte, en plus de sa place.
const PIECE: [&str; 13] = [
    "model",
    "image",
    "size",
    "scripts",
    "sound",
    "light",
    "collider",
    "body",
    "zone",
    "data",
    "animation",
    "components",
    "prefab",
];
/// Place d'une partie dans l'objet.
const SPOT: [&str; 5] = ["name", "at", "rotation", "scale", "parent"];

/// Schéma des champs de [`PIECE`].
fn piece_schema() -> Map<String, Value> {
    let fields = json!({
        "model": { "type": "string", "description": "Modèle 3D : un .glb des assets ou une forme fournie (@cube, @porte…)" },
        "image": { "type": "string", "description": "Objet 2D : image des assets" },
        "size": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Objet 2D : taille de l'image en mètres" },
        "scripts": { "type": ["array", "string", "null"], "items": { "type": "string" }, "description": "Scripts Luau, exécutés dans cet ordre, par ex. [\"porte.luau\", \"son_porte.luau\"] ; les écrire avant avec write_script. Un script trouve une partie par entity.part(self, \"battant\")" },
        "sound": { "description": "Son joué depuis l'objet : \"audio/feu.ogg\", ou les champs d'AudioEmitter {\"sound\", \"volume\", \"looping\", \"playing\", \"max_distance\"}" },
        "light": { "description": "Lampe : true, ou les champs de PointLight {\"color\", \"intensity\", \"range\"}" },
        "collider": { "description": "Collision : auto (défaut avec un modèle ou une image), box, sphere, capsule, cylinder, convex, compound, mesh ; false : aucune ; ou les champs de Collider3d" },
        "body": { "description": "Corps physique : fixed (décor), dynamic (tombe, se pousse), kinematic (porte, plateforme bougée par un script), ou les champs de RigidBody3d ; absent : décor qui ne bouge pas" },
        "zone": { "description": "Zone qui appelle on_enter et on_exit des scripts : true, ou {\"size\": [x, y, z], \"offset\", \"radius\", \"detects\"}" },
        "data": { "type": ["object", "null"], "description": "Valeurs lues par les scripts, par ex. {\"vitesse\": 90} ; chacune devient un réglage de l'objet" },
        "animation": { "type": ["string", "null"], "description": "Animation du modèle jouée en boucle" },
        "components": { "type": "object", "description": "Tout autre composant, par nom ; null en retire un. \"@part:battant\" y désigne une partie là où un numéro d'entité est attendu" },
        "prefab": { "type": "string", "description": "Partie faite d'un autre prefab" }
    });
    let mut out = fields.as_object().cloned().unwrap_or_default();
    for (_, field) in &mut out {
        // Les champs sans type acceptent plusieurs formes ; null retire.
        if let Some(text) = field["description"].as_str()
            && field.get("type").is_none()
        {
            field["description"] = json!(format!("{text}. null retire"));
        }
    }
    out
}

/// Schéma de l'objet lui-même (sans `prefab`, réservé aux parties), de ses parties et réglages.
fn whole_schema(extra: Value) -> Value {
    let mut part = piece_schema();
    let mut out = part.clone();
    out.remove("prefab");
    let spot = json!({
        "name": { "type": "string" },
        "at": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3, "description": "Place par rapport au parent, en mètres" },
        "rotation": { "type": ["array", "number"], "items": { "type": "number" }, "description": "Degrés : [x, y, z], ou un nombre (autour de la verticale en 3D)" },
        "scale": { "type": ["array", "number"], "items": { "type": "number" } },
        "parent": { "type": "string", "description": "Partie qui la porte ; absent : l'objet" }
    });
    part.extend(spot.as_object().cloned().unwrap_or_default());
    out.insert(
        "path".into(),
        json!({ "type": "string", "description": "ex. prefabs/porte.seprefab" }),
    );
    out.insert(
        "description".into(),
        json!({ "type": "string", "description": "À quoi sert l'objet, en une phrase" }),
    );
    out.insert(
        "parts".into(),
        json!({ "type": "array", "items": { "type": "object", "properties": part, "required": ["name"] }, "description": "Autres morceaux, attachés à l'objet" }),
    );
    out.insert(
        "settings".into(),
        json!({ "type": "object", "description": "Réglages proposés sur chaque objet posé : nom → \"Composant.champ\", \"partie:Composant.champ\", ou {\"entity\", \"field\", \"label\", \"min\", \"max\"} ; null en retire un" }),
    );
    out.extend(extra.as_object().cloned().unwrap_or_default());
    object(Value::Object(out), &["path"])
}

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1, "description": "Objet posé, ou l'une de ses parties" });
    vec![
        ToolDef {
            name: "prefab_assemble",
            description: "Crée un objet prêt à poser : un seul fichier .seprefab qui relie un modèle 3D (.glb) ou une image, un ou plusieurs scripts, un son, une lampe, une collision, une zone et des valeurs. Exemple : {\"path\": \"prefabs/porte.seprefab\", \"model\": \"models/cadre.glb\", \"scripts\": [\"porte.luau\"], \"data\": {\"vitesse\": 90}, \"parts\": [{\"name\": \"battant\", \"model\": \"models/battant.glb\", \"at\": [0.5, 0, 0], \"body\": \"kinematic\"}, {\"name\": \"lampe\", \"at\": [0, 2.4, 0], \"light\": {\"range\": 6}}]}. La collision est tirée du modèle. Chaque valeur de `data` devient un réglage. `from` : crée plutôt le prefab depuis un objet de la scène et tout ce qui y est attaché, puis le lie. Vérifie que les fichiers existent. Poser ensuite avec prefab_instantiate ou place_assets, autant de fois que voulu. Écraser demande `confirm: true` et met à jour les objets déjà posés. Annulable.",
            schema: whole_schema(json!({
                "from": { "type": "integer", "minimum": 1, "description": "ID d'un objet de la scène à transformer en prefab" },
                "confirm": { "type": "boolean" }
            })),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_edit",
            description: "Change un prefab, et du même coup tous les objets déjà posés, dans la scène ouverte et dans les autres scènes du projet ; ce qui a été changé à la main sur un objet y reste. Mêmes champs que prefab_assemble : ceux donnés changent, les autres restent. `parts` : change les parties qui existent déjà sous ce nom, ajoute les autres ; `remove` : parties à retirer. `scripts` remplace toute la liste. Une seule annulation.",
            schema: whole_schema(json!({
                "remove": { "type": "array", "items": { "type": "string" } }
            })),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_info",
            description: "Sans argument : les prefabs du projet, leur rôle et combien d'objets posés les utilisent. `path` : parties, composants, réglages et valeurs d'un prefab. `id` : prefab d'un objet posé, ses réglages et ce qu'il a de différent. Lecture seule.",
            schema: object(json!({ "path": { "type": "string" }, "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "prefab_set",
            description: "Change les réglages d'un seul objet posé, par leur nom : {\"id\": 12, \"settings\": {\"vitesse\": 45}}. prefab_info les liste. Annulable.",
            schema: object(
                json!({ "id": id, "settings": { "type": "object" } }),
                &["id", "settings"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "prefab_apply",
            description: "Reporte dans le prefab ce qu'un objet posé a de différent (changements, objets ajoutés dedans, parties effacées) : tous les autres objets posés suivent. Ses réglages restent à lui, sauf `settings: true`. Annulable.",
            schema: object(
                json!({ "id": id, "settings": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_revert",
            description: "Rend un objet posé identique à son prefab : changements faits à la main perdus, parties effacées recréées. Il garde sa place et ses réglages, sauf `settings: true`. Annulable.",
            schema: object(
                json!({ "id": id, "settings": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_detach",
            description: "Coupe le lien entre un objet posé et son prefab : il reste tel quel dans la scène et ne suit plus les changements. Annulable.",
            schema: object(json!({ "id": id }), &["id"]),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_create",
            description: "Crée un prefab .seprefab. Soit `entities` : [{\"name\", \"components\"} ou {\"name\", \"prefab\": \"autre.seprefab\", \"transform\": {...}, \"overrides\": {\"enfant\": {\"Composant\": {…}}}}] (imbrication) ; une entité suit une autre entité du prefab avec \"parent\": \"corps\" et \"local\": {\"translation\": [x, y, z]} (place dans le repère du parent), soit `ids` : entités du monde copiées (positions rendues relatives à la première). Écraser demande `confirm: true` et met à jour les objets déjà posés. Pour réunir un modèle 3D, des scripts et des sons : prefab_assemble, plus simple. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string", "description": "ex. prefabs/maison.seprefab" },
                    "entities": { "type": "array", "items": { "type": "object" } },
                    "ids": { "type": "array", "items": { "type": "integer" } },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_variant",
            description: "Crée une variante d'un prefab : `base` (prefab d'origine), `overrides` par nom d'entité ({\"toit\": {\"Sprite\": {\"color\": [1,0,0,1]}}} ; null retire un composant ; noms imbriqués « porte/poignee »), `entities` à ajouter. La variante suit les changements de sa base. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "base": { "type": "string" },
                    "overrides": { "type": "object" },
                    "entities": { "type": "array", "items": { "type": "object" } },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "base"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "prefab_instantiate",
            description: "Pose un prefab dans la scène, en une seule annulation : le modèle, ses scripts, ses sons, ses lumières et ses collisions arrivent ensemble. `name` : nom de l'objet (ses parties s'appellent « porte_1/lampe ») ; `transform` : place, en 2D {\"translation\": [x, y], \"rotation\", \"scale\"} ou en 3D {\"translation\": [x, y, z], \"rotation\": [degrés…]} ; `settings` : réglages de cet objet seul (prefab_info les liste). L'objet reste lié à son prefab : changer le prefab le met à jour. Renvoie les IDs créés, celui de l'objet d'abord.",
            schema: object(
                json!({
                    "path": { "type": "string" },
                    "name": { "type": "string" },
                    "transform": { "type": "object" },
                    "settings": { "type": "object" }
                }),
                &["path"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn settings(args: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    match args.get("settings") {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(other) => Err(format!("« settings » : objet attendu, reçu {other}")),
    }
}

fn flag(args: &Map<String, Value>, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool) == Some(true)
}

/// Refuse un champ inconnu : une faute de frappe ne doit pas passer sans rien dire.
fn check_keys(what: &str, args: &Map<String, Value>, known: &[&[&str]]) -> Result<(), String> {
    let known: Vec<&str> = known.concat();
    match args.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(format!(
            "{what} : champ « {k} » inconnu ; possibles : {}",
            known.join(", ")
        )),
        None => Ok(()),
    }
}

/// Fusionne `value` dans le composant `name`, qui part de sa valeur de départ s'il est absent.
/// `false` et `null` le retirent, `true` ne change rien d'autre que sa présence.
fn apply_field(
    components: &mut SerializedComponents,
    name: &str,
    value: &Value,
) -> Result<(), String> {
    match value {
        Value::Null | Value::Bool(false) => {
            components.remove(name);
        }
        Value::Bool(true) | Value::Object(_) => {
            let current = components
                .entry(name.to_owned())
                .or_insert_with(|| starting_value(name));
            if value.is_object() {
                merge_patch(current, value);
            }
        }
        other => return Err(format!("« {name} » : objet ou true attendu, reçu {other}")),
    }
    Ok(())
}

/// Trois nombres, ou un seul mis à la place `lone` ; les autres valent `rest`.
fn numbers(
    name: &str,
    value: &Value,
    rest: f32,
    lone: impl Fn(f32) -> [f32; 3],
) -> Result<[f32; 3], String> {
    #[allow(clippy::cast_possible_truncation)]
    let number = |v: &Value| v.as_f64().filter(|n| n.is_finite()).map(|n| n as f32);
    let wrong = || format!("« {name} » : nombres attendus, reçu {value}");
    if let Some(n) = number(value) {
        return Ok(lone(n));
    }
    let list = value.as_array().filter(|l| (2..=3).contains(&l.len()));
    let mut out = [rest; 3];
    for (slot, v) in out.iter_mut().zip(list.ok_or_else(wrong)?) {
        *slot = number(v).ok_or_else(wrong)?;
    }
    Ok(out)
}

/// Place d'une partie : `at`, `rotation` et `scale` changent `before`.
fn spot(
    args: &Map<String, Value>,
    flat: bool,
    before: Option<LocalTransform>,
) -> Result<LocalTransform, String> {
    let given = |name: &str| args.get(name).filter(|v| !v.is_null());
    let at = given("at")
        .map(|v| numbers("at", v, 0.0, |x| [x, 0.0, 0.0]))
        .transpose()?;
    let scale = given("scale")
        .map(|v| numbers("scale", v, 1.0, |s| [s; 3]))
        .transpose()?;
    let turn = given("rotation");
    if flat {
        let mut t = match before {
            Some(LocalTransform::D2(t)) => t,
            _ => Transform::IDENTITY,
        };
        if let Some([x, y, _]) = at {
            t.translation = glam::Vec2::new(x, y);
        }
        if let Some([x, y, _]) = scale {
            t.scale = glam::Vec2::new(x, y);
        }
        if let Some(v) = turn {
            t.rotation = numbers("rotation", v, 0.0, |z| [0.0, 0.0, z])?[2].to_radians();
        }
        return Ok(LocalTransform::D2(t));
    }
    let mut t = match before {
        Some(LocalTransform::D3(t)) => t,
        _ => Transform3d::IDENTITY,
    };
    if let Some(at) = at {
        t.translation = at.into();
    }
    if let Some(scale) = scale {
        t.scale = scale.into();
    }
    if let Some(v) = turn {
        t.rotation = numbers("rotation", v, 0.0, |y| [0.0, y, 0.0])?.into();
    }
    Ok(LocalTransform::D3(t))
}

/// Réglages demandés : `"partie:Composant.champ"` ou la forme complète.
fn read_setting(name: &str, value: &Value) -> Result<PrefabSetting, String> {
    if let Some(text) = value.as_str() {
        let (entity, field) = match text.split_once(':') {
            Some((part, field)) => (Some(part.to_owned()), field),
            None => (None, text),
        };
        return Ok(PrefabSetting {
            entity,
            field: field.to_owned(),
            ..PrefabSetting::default()
        });
    }
    serde_json::from_value(value.clone()).map_err(|e| {
        format!("réglage « {name} » invalide : {e}. Exemple : \"Data.vitesse\" ou {{\"entity\": \"lampe\", \"field\": \"PointLight.range\", \"min\": 1, \"max\": 20}}")
    })
}

fn is_flat(components: &SerializedComponents) -> bool {
    ["Transform", "Sprite", "Collider", "RigidBody"]
        .iter()
        .any(|c| components.contains_key(*c))
}

fn list<'a>(items: impl IntoIterator<Item = &'a String>) -> String {
    let items: Vec<&str> = items.into_iter().map(String::as_str).collect();
    if items.is_empty() {
        "aucun".to_owned()
    } else {
        items.join(", ")
    }
}

/// Où un prefab a été mis à jour, en une phrase.
fn updated(change: &PrefabChange) -> String {
    let elsewhere: usize = change.scenes.iter().map(|(_, n)| n).sum();
    match (change.open, elsewhere) {
        (0, 0) => String::new(),
        (open, 0) => format!(", {open} objet(s) posé(s) mis à jour"),
        (open, _) => format!(
            ", {} objet(s) posé(s) mis à jour ({open} dans la scène ouverte, {elsewhere} dans {})",
            open + elsewhere,
            change
                .scenes
                .iter()
                .map(|(s, _)| format!("« {s} »"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

impl ToolContext<'_> {
    pub(crate) fn call_prefab(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "prefab_assemble" => self.prefab_assemble(client, args),
            "prefab_edit" => self.prefab_edit(client, args),
            "prefab_info" => self.prefab_info(args),
            "prefab_set" => self.prefab_set(client, args),
            "prefab_apply" => self.prefab_apply(client, args),
            "prefab_revert" => self.prefab_revert(client, args),
            "prefab_detach" => self.prefab_detach(client, args),
            "prefab_create" => self.prefab_create(client, args),
            "prefab_variant" => self.prefab_variant(client, args),
            "prefab_instantiate" => self.prefab_instantiate(client, args),
            _ => return None,
        })
    }

    // ------------------------------------------------------------ Fichiers cités

    /// Le fichier `rel` existe dans les assets, avec l'une des extensions `exts`.
    fn need_file(&self, what: &str, rel: &str, exts: &[&str]) -> Result<(), String> {
        let found = exts
            .iter()
            .any(|ext| safe_path(self.assets_root, rel, ext).is_ok_and(|p| p.is_file()));
        if found {
            return Ok(());
        }
        let known: Vec<String> = list_files(self.assets_root)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|f| {
                let ext = f
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                exts.contains(&ext.as_str())
            })
            .collect();
        let shown: Vec<String> = known.iter().take(30).cloned().collect();
        let more = known.len() - shown.len();
        let more = if more > 0 {
            format!(" et {more} autre(s)")
        } else {
            String::new()
        };
        Err(format!(
            "{what} « {rel} » introuvable dans les assets ; existants : {}{more}",
            list(&shown)
        ))
    }

    fn need_model(&self, rel: &str) -> Result<(), String> {
        if !rel.starts_with('@') {
            return self.need_file("modèle", rel, &["glb", "setree"]);
        }
        if let Some(shape) = se_tree::Shape::from_model(rel) {
            return shape.map(|_| ()).map_err(|e| e.to_string());
        }
        if se_render::ModelData::builtin(rel).is_some() {
            return Ok(());
        }
        Err(format!(
            "modèle « {rel} » inconnu ; formes fournies : {}",
            se_render::BUILTIN_MODELS.join(", ")
        ))
    }

    /// Scripts demandés, tous présents ; `notes` reçoit les erreurs de syntaxe.
    fn need_scripts(&self, value: &Value, notes: &mut Vec<String>) -> Result<Vec<String>, String> {
        let paths: Vec<String> = match value {
            Value::Null => Vec::new(),
            Value::String(s) => vec![s.clone()],
            other => serde_json::from_value(other.clone())
                .map_err(|_| format!("« scripts » : liste de chemins attendue, reçu {other}"))?,
        };
        for rel in &paths {
            let (path, _) = self.script_file(rel)?;
            let Ok(source) = std::fs::read_to_string(&path) else {
                return Err(format!(
                    "script « {rel} » introuvable ; existants : {}. L'écrire d'abord avec write_script",
                    list(&self.all_scripts())
                ));
            };
            if let Ok(Some(e)) = se_script::check_source(rel, &source) {
                let line = e.line.map_or("?".to_owned(), |l| l.to_string());
                notes.push(format!("script « {rel} », ligne {line} : {}", e.message));
            }
        }
        Ok(paths)
    }

    // ------------------------------------------------------------ Assembler

    /// Applique les champs courts de `args` aux composants d'une partie. `fresh` : la partie
    /// vient d'être créée, elle reçoit la collision de son modèle ou de son image.
    fn dress(
        &self,
        components: &mut SerializedComponents,
        args: &Map<String, Value>,
        flat: bool,
        fresh: bool,
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        let text = |name: &str| args.get(name).and_then(Value::as_str);
        if let Some(model) = text("model") {
            self.need_model(model)?;
            apply_field(components, "Model3d", &json!({ "model": model }))?;
        }
        if let Some(image) = text("image") {
            if !image.starts_with('@') {
                self.need_file("image", image, &["png", "ktx2"])?;
            }
            apply_field(components, "Sprite", &json!({ "image": image }))?;
        }
        if let Some(size) = args.get("size") {
            apply_field(components, "Sprite", &json!({ "size": size }))?;
        }
        if let Some(scripts) = args.get("scripts") {
            let paths = self.need_scripts(scripts, notes)?;
            match paths.split_first() {
                Some((path, more)) => {
                    components.insert("Script".to_owned(), json!({ "path": path, "more": more }));
                }
                None => {
                    components.remove("Script");
                }
            }
        }
        if let Some(sound) = args.get("sound") {
            let sound = match sound {
                Value::String(path) => json!({ "sound": path }),
                other => other.clone(),
            };
            if let Some(path) = sound["sound"].as_str() {
                self.need_file("son", path, &["ogg", "wav"])?;
            }
            apply_field(components, "AudioEmitter", &sound)?;
        }
        if let Some(light) = args.get("light") {
            apply_field(components, "PointLight", light)?;
        }
        if let Some(zone) = args.get("zone") {
            apply_field(components, "Zone", zone)?;
        }
        if let Some(data) = args.get("data") {
            apply_field(components, "Data", data)?;
        }
        if let Some(body) = args.get("body") {
            let body = match body {
                Value::String(kind) => json!({ "kind": kind }),
                other => other.clone(),
            };
            let name = if flat { "RigidBody" } else { "RigidBody3d" };
            apply_field(components, name, &body)?;
        }
        if let Some(clip) = args.get("animation") {
            self.dress_animation(components, clip)?;
        }
        self.dress_collider(components, args, flat, fresh)?;
        if let Some(Value::Object(others)) = args.get("components") {
            for (name, value) in others {
                match value {
                    Value::Null => {
                        components.remove(name);
                    }
                    Value::Object(_) => apply_field(components, name, value)?,
                    other => {
                        components.insert(name.clone(), other.clone());
                    }
                }
            }
        }
        Ok(())
    }

    fn dress_animation(
        &self,
        components: &mut SerializedComponents,
        clip: &Value,
    ) -> Result<(), String> {
        let Some(clip) = clip.as_str() else {
            components.remove("Animator");
            return Ok(());
        };
        let model = components
            .get("Model3d")
            .and_then(|m| m["model"].as_str())
            .ok_or("« animation » demande un modèle 3D (`model`)")?;
        // Un clip .seclip se joue sur n'importe quel squelette ; les autres sont dans le modèle.
        if clip.ends_with(".seclip") {
            self.need_file("animation", clip, &["seclip"])?;
        } else if !model.starts_with('@') {
            let info = crate::model_info::inspect_glb(&self.assets_root.join(model), model)?;
            let known: Vec<String> = info["animations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a["name"].as_str().map(str::to_owned))
                .collect();
            if !known.iter().any(|k| k == clip) {
                return Err(format!(
                    "« {model} » n'a pas d'animation « {clip} » ; ses animations : {}",
                    list(&known)
                ));
            }
        }
        apply_field(components, "Animator", &json!({ "clip": clip }))
    }

    fn dress_collider(
        &self,
        components: &mut SerializedComponents,
        args: &Map<String, Value>,
        flat: bool,
        fresh: bool,
    ) -> Result<(), String> {
        let name = if flat { "Collider" } else { "Collider3d" };
        let looks = args.contains_key("model") || args.contains_key("image");
        let (kind, extra) = match args.get("collider") {
            // Nouveau modèle : la collision existante le suit ; une partie neuve en reçoit une.
            None if looks && (fresh || components.contains_key(name)) => ("auto", None),
            None => return Ok(()),
            Some(Value::String(kind)) => (kind.as_str(), None),
            Some(Value::Bool(true)) => ("auto", None),
            Some(Value::Object(fields)) if !fields.contains_key("shape") => ("auto", Some(fields)),
            Some(other) => return apply_field(components, name, other),
        };
        let shape = if flat {
            let size = components.get("Sprite").map(|s| s["size"].clone());
            let side = |i: usize| {
                let side = size.as_ref().and_then(|s| s[i].as_f64());
                side.unwrap_or(1.0) / 2.0
            };
            match kind {
                "auto" | "box" => {
                    json!({ "shape": { "box": { "half_extents": [side(0), side(1)] } } })
                }
                "circle" | "sphere" => {
                    json!({ "shape": { "circle": { "radius": side(0).max(side(1)) } } })
                }
                other => {
                    return Err(format!(
                        "« collider » : « {other} » inconnu en 2D ; possibles : auto, box, circle"
                    ));
                }
            }
        } else {
            let fit = FitKind::parse(kind).ok_or_else(|| {
                let known = FitKind::ALL.map(|(n, _)| n).join(", ");
                format!("« collider » : « {kind} » inconnu ; possibles : {known}, false")
            })?;
            let model = components
                .get("Model3d")
                .and_then(|m| m["model"].as_str())
                .ok_or("« collider » demande un modèle 3D (`model`), ou sa forme : {\"shape\": {\"box\": {\"half_extents\": [1, 1, 1]}}}")?;
            // Un corps qui bouge, même piloté par un script, a besoin d'une forme pleine.
            let moves = components
                .get("RigidBody3d")
                .is_some_and(|b| b["kind"].as_str().is_some_and(|k| k != "fixed"));
            let (shape, offset) = self.fitted(model, fit, moves, (None, None))?;
            let mut collider = Collider3d::new(shape);
            collider.offset = offset;
            let mut value = serde_json::to_value(&collider).map_err(|e| e.to_string())?;
            if let Some(fields) = value.as_object_mut() {
                fields.remove("density");
            }
            value
        };
        let before = components.get(name).cloned();
        let mut value = before.clone().unwrap_or_else(|| shape.clone());
        value["shape"] = shape["shape"].clone();
        if !flat {
            // Centré : le composant n'écrit pas de décalage.
            if let Some(fields) = value.as_object_mut() {
                match shape.get("offset") {
                    Some(offset) => fields.insert("offset".to_owned(), offset.clone()),
                    None => fields.remove("offset"),
                };
            }
            let material = components
                .get("RealMaterial")
                .and_then(|m| m["material"].as_str());
            self.weigh(&mut value, material, None);
        }
        if let Some(extra) = extra {
            merge_patch(&mut value, &Value::Object(extra.clone()));
        }
        components.insert(name.to_owned(), value);
        Ok(())
    }

    /// Vérifie puis écrit un prefab, copies comprises. `after` : commandes à faire ensuite.
    fn write_prefab(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        file: &PrefabFile,
        after: Vec<Command>,
    ) -> Result<PrefabChange, String> {
        safe_path(self.assets_root, rel, PREFAB_EXTENSION)?;
        self.install_physics_components()?;
        let registry = &self.engine.registry;
        let edited = Some((rel, file));
        let parts = prefab_parts(self.assets_root, registry, rel, edited)?;
        if let Some(parts) = &parts {
            check_settings(parts, &file.settings)?;
        }
        let mut change = change_prefab(
            self.assets_root,
            &mut self.engine.world,
            &self.engine.registry,
            rel,
            file,
        )?;
        change.commands.extend(after);
        self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("prefab {rel}"),
                commands: std::mem::take(&mut change.commands),
            },
        )?;
        Ok(change)
    }

    /// Refuse d'écraser `rel` sans confirmation.
    fn may_write(&self, tool: &str, rel: &str, args: &Map<String, Value>) -> Result<(), String> {
        let path = safe_path(self.assets_root, rel, PREFAB_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez {tool} avec \"confirm\": true"
            ));
        }
        Ok(())
    }

    /// Écrit un prefab donné composant par composant.
    fn new_prefab(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        file: &PrefabFile,
        args: &Map<String, Value>,
    ) -> Out {
        self.may_write(tool, rel, args)?;
        let change = self.write_prefab(client, tool, rel, file, Vec::new())?;
        let names: Vec<String> = se_core::resolve_prefab(self.assets_root, rel, "")
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|e| e.name)
            .collect();
        let summary = format!(
            "prefab « {rel} » : {} entité(s) une fois résolu{}",
            names.len(),
            updated(&change)
        );
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!({ "entities": names, "skipped": change.skipped })),
            ],
            summary,
        ))
    }

    /// Contenu rendu après une écriture.
    fn written(&mut self, rel: &str, change: &PrefabChange, notes: &[String], done: &str) -> Out {
        let mut value = self.describe_prefab(rel)?;
        if !notes.is_empty() {
            value["warnings"] = json!(notes);
        }
        if !change.skipped.is_empty() {
            value["skipped_scenes"] = json!(change.skipped);
        }
        let parts = value["parts"].as_object().map_or(0, Map::len);
        let summary = format!(
            "prefab « {rel} » {done} : {parts} partie(s){}",
            updated(change)
        );
        Ok((
            vec![ToolContent::Text(summary.clone()), json_text(&value)],
            summary,
        ))
    }

    fn prefab_assemble(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        self.may_write("prefab_assemble", &rel, args)?;
        self.install_physics_components()?;
        if args.contains_key("from") {
            return self.prefab_from(client, &rel, args);
        }
        let stem = rel.rsplit('/').next().unwrap_or(&rel);
        let root = stem.trim_end_matches(".seprefab").to_owned();
        let mut file = PrefabFile {
            version: PREFAB_VERSION,
            entities: vec![PrefabEntity {
                name: root.clone(),
                ..PrefabEntity::default()
            }],
            ..PrefabFile::default()
        };
        let before = Parts {
            parts: [(root.clone(), SerializedComponents::new())].into(),
            root,
        };
        let mut notes = Vec::new();
        self.edit_file(&mut file, &before, args, true, &mut notes)?;
        let change = self.write_prefab(client, "prefab_assemble", &rel, &file, Vec::new())?;
        self.written(&rel, &change, &notes, "prêt à poser")
    }

    /// `prefab_assemble` avec `from` : l'objet de la scène devient le prefab et lui reste lié.
    fn prefab_from(&mut self, client: &str, rel: &str, args: &Map<String, Value>) -> Out {
        let known: &[&str] = &["path", "from", "confirm", "description", "settings"];
        check_keys("avec `from`", args, &[known])
            .map_err(|e| format!("{e}. Changer le reste ensuite avec prefab_edit"))?;
        let id = args["from"].as_u64().map(EntityId);
        let id = id.ok_or("« from » : ID d'entité attendu")?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let object = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let (mut file, links) =
            prefab_from_object(&self.engine.world, &self.engine.registry, object)?;
        let root = file.entities.first().map(|e| e.name.clone());
        let parts = Parts {
            root: root.unwrap_or_default(),
            parts: file
                .entities
                .iter()
                .map(|e| (e.name.clone(), e.components.clone()))
                .collect(),
        };
        let every: Vec<String> = parts.parts.keys().cloned().collect();
        data_settings(&mut file, &parts, &every);
        file_texts(&mut file, args)?;
        let change = self.write_prefab(
            client,
            "prefab_assemble",
            rel,
            &file,
            link_commands(rel, &links),
        )?;
        self.written(rel, &change, &[], &format!("créé depuis l'objet {id}"))
    }

    fn prefab_edit(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        self.install_physics_components()?;
        let mut file = self.open_prefab(&rel)?;
        let before =
            prefab_parts(self.assets_root, &self.engine.registry, &rel, None)?.ok_or(MANY_ROOTS)?;
        let mut notes = Vec::new();
        remove_parts(&mut file, &before, args)?;
        self.edit_file(&mut file, &before, args, false, &mut notes)?;
        file.version = PREFAB_VERSION;
        let change = self.write_prefab(client, "prefab_edit", &rel, &file, Vec::new())?;
        self.written(&rel, &change, &notes, "modifié")
    }

    /// Applique une description courte à `file`, dont le contenu actuel est `before`.
    fn edit_file(
        &self,
        file: &mut PrefabFile,
        before: &Parts,
        args: &Map<String, Value>,
        fresh: bool,
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        let mut parts = before.clone();
        let root = parts.parts.entry(before.root.clone()).or_default();
        let shows = |k: &str| args.contains_key(k);
        let more = args.get("components").and_then(Value::as_object);
        let flat = is_flat(root)
            || shows("image")
            || shows("size")
            || more.is_some_and(|c| c.contains_key("Sprite") || c.contains_key("Transform"));
        self.dress(root, args, flat, fresh, notes)?;
        let mut touched = vec![before.root.clone()];
        let wanted = args.get("parts").and_then(Value::as_array);
        for item in wanted.into_iter().flatten() {
            let item = item
                .as_object()
                .ok_or("« parts » : liste d'objets attendue")?;
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.trim().is_empty())
                .ok_or("« parts » : chaque partie a un « name »")?
                .to_owned();
            check_keys(&format!("partie « {name} »"), item, &[&PIECE, &SPOT])?;
            if let Some(nested) = item.get("prefab").and_then(Value::as_str) {
                if parts.parts.contains_key(&name) || file.entities.iter().any(|e| e.name == name) {
                    return Err(format!(
                        "la partie « {name} » existe déjà : la retirer d'abord avec `remove`"
                    ));
                }
                self.need_file("prefab", nested, &[PREFAB_EXTENSION])?;
                let extra = PIECE
                    .iter()
                    .find(|k| **k != "prefab" && item.contains_key(**k));
                if let Some(extra) = extra {
                    return Err(format!(
                        "partie « {name} » : « {extra} » ne va pas avec « prefab » ; changer « {nested} » ou en faire une variante"
                    ));
                }
                file.entities.push(PrefabEntity {
                    name,
                    prefab: Some(nested.to_owned()),
                    parent: Some(parent_name(item, &before.root)),
                    local: Some(spot(item, flat, None)?),
                    ..PrefabEntity::default()
                });
                continue;
            }
            let new = !parts.parts.contains_key(&name);
            let is_root = name == before.root;
            let components = parts.parts.entry(name.clone()).or_default();
            self.dress(components, item, flat, new, notes)
                .map_err(|e| format!("partie « {name} » : {e}"))?;
            let moved = SPOT[1..].iter().any(|k| item.contains_key(*k));
            if moved && is_root {
                return Err(format!(
                    "« {name} » est l'objet lui-même : sa place se choisit en le posant"
                ));
            }
            if new || moved {
                let was = components.get(PARENT).cloned().unwrap_or_default();
                let local = serde_json::from_value(was["local"].clone()).ok();
                let holder = was["part"].as_str().unwrap_or(&before.root);
                components.insert(
                    PARENT.to_owned(),
                    json!({
                        "part": parent_name(item, holder),
                        "local": spot(item, flat, local)?,
                    }),
                );
            }
            touched.push(name);
        }
        for name in &touched {
            let now = &parts.parts[name];
            let Some(was) = before.parts.get(name).filter(|_| !fresh) else {
                if let Some(e) = file.entities.iter_mut().find(|e| e.name == *name) {
                    e.components = now.clone();
                } else {
                    file.entities.push(new_entity(name, now.clone()));
                }
                continue;
            };
            let names: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
            for component in names {
                let (a, b) = (was.get(component), now.get(component));
                if a != b && !store(file, name, component, a, b) {
                    return Err(format!(
                        "« {name} » vient d'un autre prefab : sa place s'y change"
                    ));
                }
            }
        }
        // Une valeur déjà là dont le réglage a été retiré ne le retrouve pas.
        let mut news = parts;
        for (name, components) in &mut news.parts {
            let had =
                (before.parts.get(name).and_then(|c| c.get("Data"))).and_then(Value::as_object);
            if let Some(Value::Object(data)) = components.get_mut("Data") {
                data.retain(|key, _| !had.is_some_and(|h| h.contains_key(key)));
            }
        }
        data_settings(file, &news, &touched);
        file_texts(file, args)
    }

    fn open_prefab(&self, rel: &str) -> Result<PrefabFile, String> {
        self.need_file("prefab", rel, &[PREFAB_EXTENSION])?;
        load_prefab(self.assets_root, rel).map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ Lire

    fn describe_prefab(&mut self, rel: &str) -> Result<Value, String> {
        self.install_physics_components()?;
        let file = self.open_prefab(rel)?;
        let known = prefab_settings(self.assets_root, &file).map_err(|e| e.to_string())?;
        let mut value = json!({ "path": rel });
        if !file.description.is_empty() {
            value["description"] = json!(file.description);
        }
        if let Some(base) = &file.base {
            value["variant_of"] = json!(base);
        }
        match prefab_parts(self.assets_root, &self.engine.registry, rel, None)? {
            Some(parts) => {
                value["object"] = json!(parts.root);
                value["parts"] = json!(
                    parts
                        .parts
                        .iter()
                        .map(|(n, c)| (n.clone(), brief(c)))
                        .collect::<Map<_, _>>()
                );
                value["settings"] = setting_values(&known, &parts);
            }
            None => {
                value["entities"] =
                    json!(file.entities.iter().map(|e| &e.name).collect::<Vec<_>>());
                value["note"] = json!(MANY_ROOTS);
            }
        }
        let users = prefab_users(self.assets_root, rel);
        if users.len() > 1 {
            value["used_by"] = json!(users[1..]);
        }
        let ids: Vec<u64> = instances_of(&mut self.engine.world, rel)
            .into_iter()
            .filter_map(|e| self.engine.world.get::<EntityId>(e).map(|i| i.0))
            .collect();
        value["placed_ids"] = json!(ids);
        Ok(value)
    }

    fn prefab_info(&mut self, args: &Map<String, Value>) -> Out {
        if args.get("id").is_some_and(|v| !v.is_null()) {
            return self.object_info(args);
        }
        if let Some(rel) = args.get("path").and_then(Value::as_str) {
            let value = self.describe_prefab(rel)?;
            return Ok((vec![json_text(&value)], format!("prefab « {rel} »")));
        }
        let mut out = Vec::new();
        for rel in prefab_files(self.assets_root) {
            let placed = instances_of(&mut self.engine.world, &rel).len();
            out.push(match load_prefab(self.assets_root, &rel) {
                Ok(file) => {
                    json!({ "path": rel, "description": file.description, "placed": placed })
                }
                Err(e) => json!({ "path": rel, "error": e.to_string() }),
            });
        }
        let summary = format!("{} prefab(s) dans le projet", out.len());
        Ok((vec![json_text(&json!({ "prefabs": out }))], summary))
    }

    /// Objet posé désigné par `id` : lui ou l'une de ses parties.
    fn placed(&mut self, args: &Map<String, Value>) -> Result<Entity, String> {
        self.install_physics_components()?;
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("argument « id » manquant (ID d'un objet posé)")?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, EntityId(id)).map_err(|e| e.to_string())?;
        if let Some(root) = instance_root(world, entity) {
            return Ok(root);
        }
        let linked: Vec<String> = instances_of(world, "")
            .into_iter()
            .take(20)
            .filter_map(|e| world.get::<EntityId>(e).map(ToString::to_string))
            .collect();
        Err(format!(
            "l'entité {id} n'est pas un objet posé depuis un prefab ; objets liés : {}. Pour en faire un prefab : prefab_assemble avec `from`",
            list(&linked)
        ))
    }

    fn object_info(&mut self, args: &Map<String, Value>) -> Out {
        let root = self.placed(args)?;
        let world = &self.engine.world;
        let registry = &self.engine.registry;
        let rel = prefab_of(world, root)?;
        let (found, added) = instance_parts(world, root);
        let mine = capture(world, registry, &found)?;
        let id = |e: Entity| world.get::<EntityId>(e).map(|i| i.0);
        let mut value = json!({
            "id": id(root),
            "path": rel,
            "parts": found.iter().map(|(n, e)| (n.clone(), json!(id(*e)))).collect::<Map<_, _>>(),
            "added": added.iter().filter_map(|e| id(*e)).collect::<Vec<_>>(),
        });
        let summary = match self.open_prefab(&rel) {
            Err(e) => {
                value["error"] = json!(e);
                format!("prefab de l'objet illisible : « {rel} »")
            }
            Ok(file) => {
                let known = prefab_settings(self.assets_root, &file).map_err(|e| e.to_string())?;
                let model =
                    prefab_parts(self.assets_root, registry, &rel, None)?.ok_or(MANY_ROOTS)?;
                let changes: Vec<Value> = differences(&model, &mine)
                    .into_iter()
                    .map(|d| match (d.field.is_empty(), d.model, d.mine) {
                        (true, Some(_), _) => json!({ "part": d.part, "change": "effacée" }),
                        (true, ..) => json!({ "part": d.part, "change": "ajoutée" }),
                        (_, model, mine) => {
                            json!({ "part": d.part, "field": d.field, "prefab": model, "here": mine })
                        }
                    })
                    .collect();
                value["settings"] = setting_values(&known, &mine);
                let count = changes.len();
                value["differences"] = json!(changes);
                format!("objet posé depuis « {rel} » : {count} différence(s)")
            }
        };
        Ok((vec![json_text(&value)], summary))
    }

    // ------------------------------------------------------------ Objets posés

    fn on_object(
        &mut self,
        client: &str,
        tool: &str,
        label: String,
        commands: Vec<Command>,
    ) -> Out {
        if commands.is_empty() {
            let text = format!("{label} : rien à changer");
            return Ok((vec![ToolContent::Text(text.clone())], text));
        }
        let batch = Command::Batch {
            label: label.clone(),
            commands,
        };
        self.execute(client, tool, batch)?;
        Ok((vec![ToolContent::Text(label.clone())], label))
    }

    fn prefab_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let root = self.placed(args)?;
        let rel = prefab_of(&self.engine.world, root)?;
        let known = prefab_settings(self.assets_root, &self.open_prefab(&rel)?)
            .map_err(|e| e.to_string())?;
        let wanted = settings(args)?;
        let engine = &mut *self.engine;
        // Deux réglages peuvent toucher le même composant : chacun part du résultat du précédent.
        let (mut commands, mut undo) = (Vec::new(), Vec::new());
        let mut failed = None;
        for (name, value) in &wanted {
            let step = setting_command(&engine.world, &engine.registry, root, &known, name, value)
                .and_then(|c| {
                    let done = c.clone().apply(&mut engine.world, &engine.registry);
                    done.map(|(_, back)| (c, back)).map_err(|e| e.to_string())
                });
            match step {
                Ok((command, back)) => {
                    commands.push(command);
                    undo.push(back);
                }
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        for back in undo.into_iter().rev() {
            back.apply(&mut engine.world, &engine.registry)
                .map_err(|e| e.to_string())?;
        }
        if let Some(e) = failed {
            return Err(e);
        }
        let label = format!("réglages de l'objet : {}", list(wanted.keys()));
        self.on_object(client, "prefab_set", label, commands)
    }

    fn prefab_apply(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let root = self.placed(args)?;
        let rel = prefab_of(&self.engine.world, root)?;
        let (mut change, left) = apply_instance(
            self.assets_root,
            &mut self.engine.world,
            &self.engine.registry,
            root,
            flag(args, "settings"),
        )?;
        let commands = std::mem::take(&mut change.commands);
        let label = format!("objet reporté dans « {rel} »{}", updated(&change));
        let (mut content, summary) = self.on_object(client, "prefab_apply", label, commands)?;
        if !left.is_empty() || !change.skipped.is_empty() {
            content.push(json_text(&json!({
                "not_applied": left,
                "skipped_scenes": change.skipped,
            })));
        }
        Ok((content, summary))
    }

    fn prefab_revert(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let root = self.placed(args)?;
        let rel = prefab_of(&self.engine.world, root)?;
        let commands = revert_instance(
            self.assets_root,
            &self.engine.world,
            &self.engine.registry,
            root,
            flag(args, "settings"),
        )?;
        let label = format!("objet remis comme « {rel} »");
        self.on_object(client, "prefab_revert", label, commands)
    }

    fn prefab_detach(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let root = self.placed(args)?;
        let commands = detach_commands(&self.engine.world, root);
        self.on_object(
            client,
            "prefab_detach",
            "objet détaché de son prefab".to_owned(),
            commands,
        )
    }

    // ------------------------------------------------------------ Écriture directe

    fn prefab_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let entities: Vec<PrefabEntity> = if let Some(Value::Array(ids)) = args.get("ids") {
            self.entities_from_ids(ids)?
        } else {
            let list = args
                .get("entities")
                .cloned()
                .ok_or("donner `entities` (liste) ou `ids` (entités du monde)")?;
            serde_json::from_value(list).map_err(|e| format!("« entities » invalide : {e}"))?
        };
        let prefab = PrefabFile {
            version: PREFAB_VERSION,
            entities,
            ..PrefabFile::default()
        };
        self.new_prefab(client, "prefab_create", &rel, &prefab, args)
    }

    fn entities_from_ids(&mut self, ids: &[Value]) -> Result<Vec<PrefabEntity>, String> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut out: Vec<PrefabEntity> = Vec::new();
        let mut entities = Vec::new();
        let mut origin: Option<Placement> = None;
        for v in ids {
            let id = v
                .as_u64()
                .filter(|i| *i >= 1)
                .map(EntityId)
                .ok_or("« ids » : entiers ≥ 1 attendus")?;
            let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
            let mut components = self
                .engine
                .registry
                .serialize_entity(&self.engine.world, entity)
                .map_err(|e| e.to_string())?;
            let name = components
                .remove("Name")
                .and_then(|n| n.as_str().map(str::to_owned))
                .unwrap_or_else(|| format!("entite_{}", id.0));
            let mut name = name.replace('/', "_");
            while out.iter().any(|e| e.name == name) {
                name.push('_');
            }
            // Positions relatives à la première entité (inverse de sa translation).
            if origin.is_none() {
                origin = if let Some(t) = components.get("Transform3d") {
                    let tr = t.get("translation").cloned().unwrap_or(json!([0, 0, 0]));
                    let neg: Vec<Value> = tr
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|x| json!(-x.as_f64().unwrap_or(0.0)))
                                .collect()
                        })
                        .unwrap_or_default();
                    Placement::from_json(&json!({ "translation": neg })).ok()
                } else if let Some(t) = components.get("Transform") {
                    let tr = t.get("translation").cloned().unwrap_or(json!([0, 0]));
                    let neg: Vec<Value> = tr
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|x| json!(-x.as_f64().unwrap_or(0.0)))
                                .collect()
                        })
                        .unwrap_or_default();
                    Placement::from_json(&json!({ "translation": neg })).ok()
                } else {
                    None
                };
            }
            if let Some(p) = &origin
                && (components.contains_key("Transform") || components.contains_key("Transform3d"))
            {
                place(&mut components, p)?;
            }
            components.remove(se_ecs::PARENT);
            entities.push(entity);
            out.push(PrefabEntity {
                name,
                components,
                ..PrefabEntity::default()
            });
        }
        if out.is_empty() {
            return Err("« ids » est vide".to_owned());
        }
        // Liens entre les entités copiées : par nom, avec la place dans le repère du parent.
        let world = &self.engine.world;
        for (i, entity) in entities.iter().enumerate() {
            let parent = se_ecs::parent_of(world, *entity)
                .and_then(|p| entities.iter().position(|e| *e == p));
            if let Some(parent) = parent {
                out[i].parent = Some(out[parent].name.clone());
                out[i].local = world.get::<se_ecs::Parent>(*entity).and_then(|p| p.local);
            }
        }
        Ok(out)
    }

    fn prefab_variant(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let base = arg_str(args, "base")?.to_owned();
        safe_path(self.assets_root, &base, se_core::PREFAB_EXTENSION)?;
        let overrides = match args.get("overrides") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("« overrides » invalide : {e}"))?,
            None => Default::default(),
        };
        let entities = match args.get("entities") {
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("« entities » invalide : {e}"))?,
            None => Vec::new(),
        };
        let prefab = PrefabFile {
            version: PREFAB_VERSION,
            base: Some(base),
            overrides,
            entities,
            ..PrefabFile::default()
        };
        self.new_prefab(client, "prefab_variant", &rel, &prefab, args)
    }

    fn prefab_instantiate(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        safe_path(self.assets_root, &rel, se_core::PREFAB_EXTENSION)?;
        let instance = args
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut alloc = self
            .engine
            .world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        self.install_physics_components()?;
        let mut commands = Vec::new();
        let names = prefab_commands(
            (self.assets_root, &self.engine.registry),
            &rel,
            &instance,
            args.get("transform"),
            &settings(args)?,
            &mut || alloc.allocate(),
            &mut commands,
        )?;
        let created: Vec<u64> = commands
            .iter()
            .filter_map(|c| match c {
                Command::CreateEntity { id, .. } => id.map(|id| id.0),
                _ => None,
            })
            .collect();
        self.execute(
            client,
            "prefab_instantiate",
            Command::Batch {
                label: format!("instancier {rel}"),
                commands,
            },
        )?;

        let summary = format!("prefab « {rel} » instancié : {} entité(s)", created.len());
        Ok((
            vec![
                ToolContent::Text(summary.clone()),
                json_text(&json!({ "ids": created, "names": names })),
            ],
            summary,
        ))
    }
}

/// Nom de la partie qui porte `item`.
fn parent_name(item: &Map<String, Value>, default: &str) -> String {
    let given = item.get("parent").and_then(Value::as_str);
    given.unwrap_or(default).to_owned()
}

fn new_entity(name: &str, mut components: SerializedComponents) -> PrefabEntity {
    let to = components.remove(PARENT).unwrap_or_default();
    PrefabEntity {
        name: name.to_owned(),
        components,
        parent: to["part"].as_str().map(str::to_owned),
        local: serde_json::from_value(to["local"].clone()).ok(),
        ..PrefabEntity::default()
    }
}

/// `remove` : retire des parties, et celles qu'elles portent, avec leurs réglages.
fn remove_parts(
    file: &mut PrefabFile,
    before: &Parts,
    args: &Map<String, Value>,
) -> Result<(), String> {
    let wanted: Vec<String> = match args.get("remove") {
        None | Some(Value::Null) => return Ok(()),
        Some(v) => serde_json::from_value(v.clone())
            .map_err(|_| format!("« remove » : liste de noms attendue, reçu {v}"))?,
    };
    for name in wanted {
        if name == before.root {
            return Err(format!(
                "« {name} » est l'objet lui-même : il ne se retire pas"
            ));
        }
        if !file.entities.iter().any(|e| e.name == name) {
            return Err(if before.parts.contains_key(&name) {
                format!("« {name} » vient d'un autre prefab : l'y retirer")
            } else {
                let own = file.entities.iter().map(|e| &e.name);
                format!("partie « {name} » introuvable ; parties : {}", list(own))
            });
        }
        let mut gone = vec![name];
        while let Some(name) = gone.pop() {
            let under = |p: &str| p == name || p.starts_with(&format!("{name}/"));
            file.entities.retain(|e| {
                if e.parent.as_deref().is_some_and(under) {
                    gone.push(e.name.clone());
                }
                e.name != name
            });
            file.settings
                .retain(|_, s| !s.entity.as_deref().is_some_and(under));
        }
    }
    Ok(())
}

/// `description` et `settings` demandés.
fn file_texts(file: &mut PrefabFile, args: &Map<String, Value>) -> Result<(), String> {
    if let Some(text) = args.get("description").and_then(Value::as_str) {
        text.clone_into(&mut file.description);
    }
    for (name, value) in settings(args)? {
        if value.is_null() {
            file.settings.remove(&name);
            continue;
        }
        let setting = read_setting(&name, &value)?;
        // Le nom donné remplace celui tiré de `data`.
        file.settings
            .retain(|_, s| s.field != setting.field || s.entity != setting.entity);
        file.settings.insert(name, setting);
    }
    Ok(())
}

/// Chaque réglage désigne une partie et un composant qui existent.
fn check_settings<'a>(
    parts: &Parts,
    settings: impl IntoIterator<Item = (&'a String, &'a PrefabSetting)>,
) -> Result<(), String> {
    for (name, setting) in settings {
        let part = setting.entity.as_ref().unwrap_or(&parts.root);
        let components = parts.parts.get(part).ok_or_else(|| {
            format!(
                "réglage « {name} » : partie « {part} » introuvable ; parties : {}",
                list(parts.parts.keys())
            )
        })?;
        let component = setting.field.split('.').next().unwrap_or_default();
        if !components.contains_key(component) {
            return Err(format!(
                "réglage « {name} » : « {part} » n'a pas de composant « {component} » ; les siens : {}",
                list(components.keys())
            ));
        }
    }
    Ok(())
}

/// Valeur de chaque réglage, avec ses bornes.
fn setting_values(
    known: &std::collections::BTreeMap<String, PrefabSetting>,
    parts: &Parts,
) -> Value {
    let one = |s: &PrefabSetting| {
        let mut out = json!({ "value": setting_value(parts, s), "field": s.field });
        if let Some(part) = &s.entity {
            out["part"] = json!(part);
        }
        for (key, bound) in [("min", s.min), ("max", s.max)] {
            if let Some(bound) = bound {
                out[key] = json!(bound);
            }
        }
        out
    };
    json!(
        known
            .iter()
            .map(|(n, s)| (n.clone(), one(s)))
            .collect::<Map<_, _>>()
    )
}

/// Composants d'une partie, sans les formes de collision détaillées (des milliers de points).
fn brief(components: &SerializedComponents) -> Value {
    let short = |v: &Value| {
        let text = v.to_string();
        if text.len() > 600 {
            json!(format!("{} caractères", text.len()))
        } else {
            v.clone()
        }
    };
    let one = |v: &Value| match v {
        Value::Object(map) => json!(
            map.iter()
                .map(|(k, v)| (k.clone(), short(v)))
                .collect::<Map<_, _>>()
        ),
        other => short(other),
    };
    json!(
        components
            .iter()
            .map(|(n, v)| (n.clone(), one(v)))
            .collect::<Map<_, _>>()
    )
}
