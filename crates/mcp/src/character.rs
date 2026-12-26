//! Phase 32 : outils des personnages modulaires, du tissu simulé et du lip sync.
//!
//! Toutes les modifications passent par `Command` (annulables, journalisées) : les
//! personnages vivent dans l'ECS (composants « Character », « Cloth », « LipSync ») et
//! `character_save` écrit le `.secharacter` par `Command::WriteFile`.

use se_character::{
    CHARACTER_EXTENSION, COLOR_KEYS, Catalog, Character, CharacterPortraitist, CharacterPreviewer,
    Cloth, Figure, LipSync, PORTRAIT_LIGHTS, PROPORTION_RANGE, PortraitAsk, REQUIRED_SLOTS, SLOTS,
};
use se_command::{Command, EntityId, entity_by_id};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

const NO_GPU: &str =
    "aperçu indisponible : ce moteur n'a pas de GPU (lancer le client ou l'éditeur avec --mcp)";

/// Côté d'une image demandée, en pixels.
fn side(args: &Map<String, Value>, name: &str, default: u32) -> Result<u32, String> {
    match args.get(name) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (64..=1024).contains(n))
            .ok_or_else(|| format!("« {name} » doit être un entier entre 64 et 1024")),
    }
}

fn id_schema() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "ID de l'entité personnage" })
}

/// Définitions des outils de la phase 32.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let def = |name, hints, description, schema, permission| ToolDef {
        name,
        description,
        schema,
        permission,
        hints,
    };
    vec![
        def(
            "character_list_parts",
            ToolHints::READ,
            "Liste les pièces de personnage par emplacement (corps, tete, yeux obligatoires ; cheveux, haut, bas, chaussures, chapeau, cape), leurs blend shapes, les clés de couleur et les bornes des proportions. `slot` filtre un emplacement.",
            object(json!({ "slot": { "type": "string" } }), &[]),
            Read,
        ),
        def(
            "character_create",
            ToolHints::CHANGE,
            "Crée un personnage (entité avec Character + Transform3d). Sans `character` ni `from` : tiré au hasard avec `seed` (même graine = même personnage). `character` : description complète {\"name\", \"parts\": {emplacement: pièce}, \"colors\": {clé: \"#rrggbb\"}, \"morphs\": {nom: 0..1}, \"proportions\": {\"taille\", \"largeur\", \"tete\"}} ; `from` : chemin d'un .secharacter. `position` [x, y, z], `animation` : clip (\"marche\", \"repos\"). Renvoie l'ID et la description. Annulable.",
            object(
                json!({
                    "seed": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" },
                    "character": { "type": "object" },
                    "from": { "type": "string" },
                    "position": { "type": "array", "items": { "type": "number" } },
                    "animation": { "type": "string" }
                }),
                &[],
            ),
            Scenes,
        ),
        def(
            "character_set",
            ToolHints::SET,
            "Modifie un personnage par fusion partielle : `changes` = {\"parts\": {\"cheveux\": \"cheveux_longs\", \"chapeau\": null}, \"colors\": {\"haut\": \"#aa3322\"}, \"morphs\": {\"sourire\": 0.8}, \"proportions\": {\"taille\": 1.1}, \"name\": \"…\"} (`null` retire). Vérifié contre le catalogue (erreur = rien ne change). Annulable.",
            object(
                json!({ "id": id_schema(), "changes": { "type": "object" } }),
                &["id", "changes"],
            ),
            Scenes,
        ),
        def(
            "character_randomize",
            ToolHints::CHANGE,
            "Tire au hasard un personnage existant avec `seed`. `keep` : emplacements, clés de couleur, \"morphs\", \"proportions\" ou \"name\" à garder. Annulable.",
            object(
                json!({
                    "id": id_schema(),
                    "seed": { "type": "integer", "minimum": 0 },
                    "keep": { "type": "array", "items": { "type": "string" } }
                }),
                &["id"],
            ),
            Scenes,
        ),
        def(
            "character_save",
            ToolHints::OVERWRITE,
            "Sauvegarde un personnage dans un fichier .secharacter (JSON versionné, relatif aux assets, ex. \"characters/pnj/alix.secharacter\"). Écraser demande `confirm: true`. Annulable.",
            object(
                json!({
                    "id": id_schema(),
                    "path": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["id", "path"],
            ),
            Scenes,
        ),
        def(
            "character_preview",
            ToolHints::READ,
            "Image PNG d'un personnage seul, de face (`id` d'une entité ou `path` d'un .secharacter), pour vérifier le résultat. `width`/`height` : 64 à 1024 (défaut 256×384).",
            object(
                json!({
                    "id": id_schema(),
                    "path": { "type": "string" },
                    "width": { "type": "integer" },
                    "height": { "type": "integer" }
                }),
                &[],
            ),
            Read,
        ),
        def(
            "character_portrait",
            ToolHints::READ,
            "Portrait d'un personnage (`id` d'une entité ou `path` d'un .secharacter), dessiné par le jeu et par l'image de référence qui suit la lumière sans raccourci. Renvoie les deux images côte à côte (jeu à gauche) et le tableau des écarts : front, joues, nez, lèvres, menton, oreilles, puis tout le visage. `light` : contre-jour (défaut), soleil, ombre, lampe. `turn` : angle de l'œil en degrés (défaut 25). `samples` : tirages par pixel de la référence (défaut 128 ; 0 : image du jeu seule). `width`/`height` : 64 à 1024 (défaut 480×600).",
            object(
                json!({
                    "id": id_schema(),
                    "path": { "type": "string" },
                    "light": { "type": "string", "enum": PORTRAIT_LIGHTS },
                    "turn": { "type": "number", "minimum": -180, "maximum": 180 },
                    "samples": { "type": "integer", "minimum": 0, "maximum": 4096 },
                    "width": { "type": "integer" },
                    "height": { "type": "integer" }
                }),
                &[],
            ),
            Read,
        ),
        def(
            "cloth_attach",
            ToolHints::SET,
            "Simule en tissu un habit du modèle de catalogue, déjà porté (pour de vrais vêtements taillés sur le corps : `clothes_dress`) (NeDO sur GPU si des poids sont présents, sinon solveur classique ; purement visuel, calculé par chaque client). `garment` : emplacement porté (ex. \"cape\", \"bas\"). Options : `iterations` (5 par défaut), `solver` (auto, nedo, classique). Annulable.",
            object(
                json!({
                    "id": id_schema(),
                    "garment": { "type": "string" },
                    "iterations": { "type": "integer" },
                    "solver": { "type": "string" }
                }),
                &["id", "garment"],
            ),
            Scenes,
        ),
        def(
            "cloth_set_params",
            ToolHints::SET,
            "Règle le tissu d'un personnage (après cloth_attach) : `iterations` (1-50), `solver`, `density` (kg/m²), `stretch` (N/m), `bend`, `pin_height` (m attachés sous le haut du vêtement), `enabled`. Annulable.",
            object(
                json!({
                    "id": id_schema(),
                    "iterations": { "type": "integer" },
                    "solver": { "type": "string" },
                    "density": { "type": "number" },
                    "stretch": { "type": "number" },
                    "bend": { "type": "number" },
                    "pin_height": { "type": "number" },
                    "friction": { "type": "number" },
                    "enabled": { "type": "boolean" }
                }),
                &["id"],
            ),
            Scenes,
        ),
        def(
            "lipsync_say",
            ToolHints::CHANGE,
            "Fait parler un personnage : `text` en français (visèmes par règles graphème → phonème, `speed` = débit) ou `sound` (chemin d'un .ogg/.wav : bouche pilotée par l'amplitude). Annulable.",
            object(
                json!({
                    "id": id_schema(),
                    "text": { "type": "string" },
                    "sound": { "type": "string" },
                    "speed": { "type": "number" }
                }),
                &["id"],
            ),
            Scenes,
        ),
    ]
}

fn invalid(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl ToolContext<'_> {
    fn catalog(&self) -> Result<Catalog, String> {
        crate::dispatch::bring(self.assets_root, "characters")?;
        Catalog::load(self.assets_root).map_err(invalid)
    }

    fn entity_id(args: &Map<String, Value>) -> Result<EntityId, String> {
        args.get("id")
            .and_then(Value::as_u64)
            .filter(|id| *id >= 1)
            .map(EntityId)
            .ok_or_else(|| "argument « id » manquant (entier ≥ 1 attendu)".to_owned())
    }

    fn component<T: se_ecs::component::Component + Clone>(
        &mut self,
        id: EntityId,
        name: &str,
    ) -> Result<T, String> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(invalid)?;
        world.get::<T>(entity).cloned().ok_or_else(|| {
            format!(
                "l'entité {} n'a pas de composant « {name} » (character_create, cloth_attach)",
                id.0
            )
        })
    }

    fn set(&mut self, client: &str, tool: &str, id: EntityId, name: &str, value: Value) -> Out {
        let out = self.execute(
            client,
            tool,
            Command::SetComponent {
                id,
                name: name.to_owned(),
                value: value.clone(),
            },
        )?;
        let summary = format!("{name} de l'entité {} modifié", id.0);
        Ok((
            vec![json_text(
                &json!({ "id": id.0, name: value, "summary": out["summary"] }),
            )],
            summary,
        ))
    }

    fn character_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let catalog = self.catalog()?;
        let mut character = if let Some(value) = args.get("character") {
            serde_json::from_value::<Character>(value.clone())
                .map_err(|e| format!("« character » invalide : {e} ; voir character_list_parts"))?
        } else if let Some(rel) = args.get("from").and_then(Value::as_str) {
            let path = safe_path(self.assets_root, rel, CHARACTER_EXTENSION)?;
            Character::from_file(&path).map_err(invalid)?
        } else {
            let seed = args.get("seed").and_then(Value::as_u64).unwrap_or_else(|| {
                self.engine.tick_count().wrapping_mul(7919)
                    + se_command::existing_ids(&mut self.engine.world).len() as u64
            });
            Character::random(&catalog, seed)
        };
        if let Some(name) = args.get("name").and_then(Value::as_str) {
            name.clone_into(&mut character.name);
        }
        character.validate(&catalog).map_err(invalid)?;
        let position = args
            .get("position")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_f64).collect::<Vec<_>>())
            .unwrap_or_default();
        let translation = [0, 1, 2].map(|i| position.get(i).copied().unwrap_or(0.0));
        let value = serde_json::to_value(&character).map_err(invalid)?;
        let mut components = se_ecs::SerializedComponents::new();
        components.insert("Name".into(), json!(character.name));
        components.insert("Transform3d".into(), json!({ "translation": translation }));
        components.insert("Character".into(), value.clone());
        if let Some(clip) = args.get("animation").and_then(Value::as_str) {
            components.insert("Animator".into(), json!({ "clip": clip }));
        }
        let out = self.execute(
            client,
            "character_create",
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )?;
        let summary = format!(
            "personnage « {} » créé (entité {})",
            character.name, out["id"]
        );
        Ok((
            vec![json_text(&json!({ "id": out["id"], "character": value }))],
            summary,
        ))
    }

    fn character_randomize(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = Self::entity_id(args)?;
        let catalog = self.catalog()?;
        let old: Character = self.component(id, "Character")?;
        let seed = args
            .get("seed")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| self.engine.tick_count() ^ (id.0 << 20));
        let mut next = Character::random(&catalog, seed);
        let keep: Vec<String> = args
            .get("keep")
            .and_then(|k| serde_json::from_value(k.clone()).ok())
            .unwrap_or_default();
        for key in &keep {
            match key.as_str() {
                "morphs" => next.morphs.clone_from(&old.morphs),
                "proportions" => next.proportions = old.proportions,
                "name" => next.name.clone_from(&old.name),
                k if SLOTS.contains(&k) => match old.parts.get(k) {
                    Some(part) => drop(next.parts.insert(k.to_owned(), part.clone())),
                    None => drop(next.parts.remove(k)),
                },
                k if COLOR_KEYS.contains(&k) => {
                    if let Some(c) = old.colors.get(k) {
                        next.colors.insert(k.to_owned(), c.clone());
                    }
                }
                other => {
                    return Err(format!(
                        "« keep » : « {other} » inconnu ; valeurs : {}, {}, morphs, proportions, name",
                        SLOTS.join(", "),
                        COLOR_KEYS.join(", ")
                    ));
                }
            }
        }
        // Les morphs gardés peuvent ne plus exister avec les nouvelles pièces.
        let available = next.available_morphs(&catalog);
        next.morphs.retain(|name, _| available.contains(name));
        next.validate(&catalog).map_err(invalid)?;
        let value = serde_json::to_value(&next).map_err(invalid)?;
        self.set(client, "character_randomize", id, "Character", value)
    }

    fn character_save(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = Self::entity_id(args)?;
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, CHARACTER_EXTENSION)?;
        let character: Character = self.component(id, "Character")?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez character_save avec \"confirm\": true pour l'écraser"
            ));
        }
        let text = character.to_pretty_json() + "\n";
        self.execute(
            client,
            "character_save",
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(text.into_bytes()),
            },
        )?;
        let summary = format!("personnage {} sauvegardé dans « {rel} »", id.0);
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    /// Personnage d'un outil d'image : `path` d'un fichier, ou `id` d'une entité avec sa Figure.
    fn sitter(&mut self, args: &Map<String, Value>) -> Result<(Character, Option<Figure>), String> {
        match (args.get("path").and_then(Value::as_str), args.get("id")) {
            (Some(rel), _) => {
                let path = safe_path(self.assets_root, rel, CHARACTER_EXTENSION)?;
                Ok((Character::from_file(&path).map_err(invalid)?, None))
            }
            (None, Some(_)) => {
                let id = Self::entity_id(args)?;
                let character = self.component(id, "Character")?;
                Ok((character, self.component(id, "Figure").ok()))
            }
            (None, None) => Err("donner « id » (entité) ou « path » (.secharacter)".into()),
        }
    }

    fn character_preview(&mut self, args: &Map<String, Value>) -> Out {
        let (character, figure) = self.sitter(args)?;
        let (w, h) = (side(args, "width", 256)?, side(args, "height", 384)?);
        let world = &mut self.engine.world;
        let Some(mut previewer) = world.remove_non_send::<CharacterPreviewer>() else {
            return Err(NO_GPU.into());
        };
        let png = (previewer.0)(&character, figure.as_ref(), w, h);
        world.insert_non_send(previewer);
        let png = png?;
        let summary = format!("aperçu de « {} » ({w}×{h})", character.name);
        Ok((
            vec![ToolContent::Png(png), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn character_portrait(&mut self, args: &Map<String, Value>) -> Out {
        let (character, figure) = self.sitter(args)?;
        let light = args.get("light").and_then(Value::as_str);
        let light = light.unwrap_or(PORTRAIT_LIGHTS[0]).to_owned();
        if !PORTRAIT_LIGHTS.contains(&light.as_str()) {
            return Err(format!(
                "lumière « {light} » inconnue ; lumières : {}",
                PORTRAIT_LIGHTS.join(", ")
            ));
        }
        let turn = args.get("turn").and_then(Value::as_f64).unwrap_or(25.0);
        let samples = args.get("samples").and_then(Value::as_u64).unwrap_or(128);
        let ask = PortraitAsk {
            light,
            turn: turn.clamp(-180.0, 180.0) as f32,
            size: (side(args, "width", 480)?, side(args, "height", 600)?),
            samples: samples.min(4096) as u32,
        };
        let world = &mut self.engine.world;
        let Some(mut maker) = world.remove_non_send::<CharacterPortraitist>() else {
            return Err(NO_GPU.into());
        };
        let portrait = (maker.0)(&character, figure.as_ref(), &ask);
        world.insert_non_send(maker);
        let portrait = portrait?;
        let percent = |gap: f32| f64::from((gap * 1000.0).round()) / 10.0;
        let round = |c: [f32; 3]| c.map(|v| (f64::from(v) * 1e4).round() / 1e4);
        let zones: Vec<Value> = (portrait.zones.iter())
            .map(|z| {
                json!({
                    "zone": z.name,
                    "jeu": round(z.realtime),
                    "reference": round(z.reference),
                    "ecart_pourcent": percent(z.gap),
                })
            })
            .collect();
        let summary = match portrait.gap {
            Some(gap) => format!(
                "portrait de « {} » ({}) : {} % d'écart moyen avec la référence sur le visage",
                character.name,
                ask.light,
                percent(gap)
            ),
            None => format!(
                "portrait de « {} » ({}) : {}",
                character.name,
                ask.light,
                portrait.note.as_deref().unwrap_or("référence absente")
            ),
        };
        let table = json!({
            "lumiere": ask.light,
            "ecart_visage_pourcent": portrait.gap.map(percent),
            "zones": zones,
            "note": portrait.note,
        });
        Ok((
            vec![
                ToolContent::Png(portrait.png),
                json_text(&table),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }

    fn cloth_attach(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = Self::entity_id(args)?;
        let garment = arg_str(args, "garment")?;
        let character: Character = self.component(id, "Character")?;
        if !character.parts.contains_key(garment) || REQUIRED_SLOTS.contains(&garment) {
            let worn: Vec<&str> = character
                .parts
                .keys()
                .map(String::as_str)
                .filter(|s| !REQUIRED_SLOTS.contains(s))
                .collect();
            return Err(format!(
                "le personnage {} ne porte rien en « {garment} » ; vêtements portés : {}",
                id.0,
                worn.join(", ")
            ));
        }
        let mut cloth = Cloth::new(garment);
        if let Some(n) = args.get("iterations").and_then(Value::as_u64) {
            cloth.iterations = u32::try_from(n).unwrap_or(u32::MAX);
        }
        if let Some(s) = args.get("solver").and_then(Value::as_str) {
            s.clone_into(&mut cloth.solver);
        }
        cloth.validate()?;
        let value = serde_json::to_value(&cloth).map_err(invalid)?;
        self.set(client, "cloth_attach", id, "Cloth", value)
    }

    fn cloth_set_params(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = Self::entity_id(args)?;
        let cloth: Cloth = self.component(id, "Cloth")?;
        let mut value = serde_json::to_value(&cloth).map_err(invalid)?;
        for key in [
            "iterations",
            "solver",
            "density",
            "stretch",
            "bend",
            "pin_height",
            "friction",
            "enabled",
        ] {
            if let Some(v) = args.get(key) {
                value[key] = v.clone();
            }
        }
        let next: Cloth = serde_json::from_value(value.clone()).map_err(invalid)?;
        next.validate()?;
        self.set(client, "cloth_set_params", id, "Cloth", value)
    }

    fn lipsync_say(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = Self::entity_id(args)?;
        let _: Character = self.component(id, "Character")?;
        let lip = match (
            args.get("text").and_then(Value::as_str),
            args.get("sound").and_then(Value::as_str),
        ) {
            (Some(text), _) => {
                #[allow(clippy::cast_possible_truncation)]
                let speed = args.get("speed").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                LipSync::from_text(text, speed)
            }
            (None, Some(rel)) => {
                let path = safe_path(
                    self.assets_root,
                    rel,
                    rel.rsplit('.').next().unwrap_or("ogg"),
                )?;
                let rate = 30.0;
                let envelope = se_audio::sound_envelope(&path, rate).map_err(invalid)?;
                LipSync::from_amplitude(&envelope, rate)
            }
            (None, None) => {
                return Err("donner « text » (français) ou « sound » (.ogg/.wav)".into());
            }
        };
        let value = serde_json::to_value(&lip).map_err(invalid)?;
        let duration = lip.duration();
        let (mut content, _) = self.set(client, "lipsync_say", id, "LipSync", value)?;
        let summary = format!("le personnage {} parle pendant {duration:.2} s", id.0);
        content.push(ToolContent::Text(summary.clone()));
        Ok((content, summary))
    }

    /// Outils de la phase 32 ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_character(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !(tool.starts_with("character_") || tool.starts_with("cloth_") || tool == "lipsync_say")
        {
            return None;
        }
        // Hôte qui n'a pas appelé `se_character::install_character` : composants enregistrés
        // à la demande (le lip sync n'avance alors qu'avec le système installé).
        if !self.engine.registry.contains("Character") {
            let _ = se_character::register_character_components(&mut self.engine.registry);
        }
        Some(match tool {
            "character_list_parts" => self.catalog().map(|catalog| {
                let slot = args.get("slot").and_then(Value::as_str);
                let slots: Vec<Value> = SLOTS
                    .iter()
                    .filter(|s| slot.is_none_or(|x| x == **s))
                    .map(|s| json!({ "slot": s, "required": REQUIRED_SLOTS.contains(s), "parts": catalog.parts_in(s).collect::<Vec<_>>() }))
                    .collect();
                let value = json!({
                    "slots": slots,
                    "color_keys": COLOR_KEYS,
                    "proportions": { "keys": ["taille", "largeur", "tete"], "range": [PROPORTION_RANGE.0, PROPORTION_RANGE.1] },
                    "animations": ["marche", "repos"],
                });
                (vec![json_text(&value)], format!("{} pièces", catalog.parts.len()))
            }),
            "character_create" => self.character_create(client, args),
            "character_set" => (|| {
                let id = Self::entity_id(args)?;
                let changes = args.get("changes").ok_or("argument « changes » manquant (objet)")?;
                let old: Character = self.component(id, "Character")?;
                let next = old.patched(changes, &self.catalog()?).map_err(invalid)?;
                self.set(client, "character_set", id, "Character", serde_json::to_value(next).map_err(invalid)?)
            })(),
            "character_randomize" => self.character_randomize(client, args),
            "character_save" => self.character_save(client, args),
            "character_preview" => self.character_preview(args),
            "character_portrait" => self.character_portrait(args),
            "cloth_attach" => self.cloth_attach(client, args),
            "cloth_set_params" => self.cloth_set_params(client, args),
            "lipsync_say" => self.lipsync_say(client, args),
            _ => return None,
        })
    }
}
