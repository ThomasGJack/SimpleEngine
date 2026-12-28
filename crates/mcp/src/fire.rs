//! Phase 123 : outils MCP de la fumée, du feu et des explosions simulés.
//!
//! - `fire_create` : « une grosse explosion avec des étincelles » → une entité prête ;
//! - `fire_set` : régler, éteindre, rallumer ;
//! - `fire_measure` : image et mesures physiques de l'effet à l'âge voulu, sans lancer le jeu ;
//! - `fire_check` (phase 191) : le feu face aux lois publiées, tableau et image.
//!
//! Toute modification passe par `Command` (annulable en une fois, notée au journal IA).

use se_command::{Command, EntityId, entity_by_id};
use se_ecs::entity::Entity;
use se_ecs::{
    EffectPreview, FIRE_TRIAL_SECONDS, FireTrials, ParticleEmitter, SmokeFire, SmokeFireReports,
    SparksReport, Transform3d, fire_from_text, flame_height, sparks,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text, screenshot_request};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["fire_create", "fire_set", "fire_measure", "fire_check"];

const SETTINGS: &str = "réglages du composant SmokeFire, tous facultatifs : power (kW ; torche 5, feu de camp 100, voiture 4000), burst (kg de combustible, explosion ; grenade 0,15), smoke (g/s de fumée sans feu), smoke_temperature (°C), smoke_color [r,g,b], soot (0 à 0,4 : fumée du feu), radius (m), size [x,y,z] (m, zone calculée), wind [x,y,z] (m/s ; sinon vent de l'Environment), turbulence (0 à 1), brightness (0 = automatique), on_ground, light, shadows, duration (s), repeat (s), prewarm (s), seed";

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        || json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "fire_create",
            description: "Crée un feu, une fumée ou une explosion simulés (gaz chaud, combustion, suie) à partir d'une phrase : « feu de camp », « torche », « incendie, fumée noire », « voiture en feu », « fumigène rouge », « vapeur », « grosse explosion avec des étincelles ». Les flammes éclairent la scène et leur fumée ; la fumée contourne les objets et suit le vent ; les étincelles rebondissent au sol. Une entité (Transform3d + SmokeFire, et ParticleEmitter pour les étincelles) à `position`, sur le sol. `settings` remplace des valeurs. Vérifier ensuite avec fire_measure. Effets magiques ou stylisés, légers et nombreux : effect_from_text. Annulable en une fois.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "position": vec3(),
                    "name": { "type": "string" },
                    "sparks": { "type": "boolean", "description": "étincelles ; sinon selon la phrase (oui pour une explosion)" },
                    "settings": { "type": "object", "description": SETTINGS }
                }),
                &["text"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "fire_set",
            description: "Règle un feu, une fumée ou une explosion (`id`) : seuls les champs donnés dans `settings` changent (null revient à la valeur automatique). `enabled: false` l'éteint, sa fumée se disperse ; `restart: true` relance l'effet depuis le début. `sparks: true/false` ajoute ou retire les étincelles. Annulable en une fois.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "enabled": { "type": "boolean" },
                    "restart": { "type": "boolean" },
                    "sparks": { "type": "boolean" },
                    "settings": { "type": "object", "description": SETTINGS }
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "fire_measure",
            description: "Montre et mesure un feu, une fumée ou une explosion (`id`) à l'âge `age` (s), sans lancer le jeu ni rien modifier. Renvoie une image et les mesures : chaleur dégagée et rayonnée (kW), température la plus haute (°C), hauteur des flammes et hauteur attendue par la loi de Heskestad (m), vitesse de montée (m/s), fumée présente (g), lumière envoyée à la scène ; `sparks` : étincelles vivantes, la plus basse et la plus haute, celles qui rebondissent et celles posées. Explosion : l'éclair vers 0,1 s, la boule de feu vers 0,5 s, la fumée après 2 s, les rebonds d'étincelles vers 1,6 s. Sans `eye`, la vue cadre l'effet. Si l'effet manque ou paraît coupé, regarder `advice`.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "age": { "type": "number", "minimum": 0, "maximum": 600, "description": "défaut : 5 pour un feu ou une fumée, 0,6 pour une explosion" },
                    "eye": vec3(),
                    "look_at": vec3(),
                    "width": { "type": "integer" },
                    "height": { "type": "integer" },
                    "image": { "type": "boolean", "description": "false : mesures seulement" }
                }),
                &["id"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "fire_check",
            description: "Vérifie qu'un feu (`id`) brûle comme un vrai : il brûle à part, seul et dans l'air calme, pendant `seconds` secondes simulées, puis se compare aux lois mesurées en laboratoire. Renvoie une image du feu dans la scène et `checks` : hauteur de flamme (Heskestad), température et vitesse sur l'axe à cinq hauteurs (McCaffrey), battements par seconde (Cetegen), chacun avec la mesure, la loi, l'écart en %, l'écart admis et `ok`. `profile` donne la courbe tous les 5 cm. Ne modifie rien. Le calcul occupe la carte graphique un court instant, bien plus sur une machine sans carte graphique.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "seconds": { "type": "number", "minimum": 5, "maximum": 120, "description": "durée relevée ; 30 par défaut, le moins pour une moyenne sûre" },
                    "eye": vec3(),
                    "look_at": vec3(),
                    "width": { "type": "integer" },
                    "height": { "type": "integer" },
                    "image": { "type": "boolean", "description": "false : tableau seulement" }
                }),
                &["id"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn flag(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("« {key} » doit être true ou false (reçu {v})")),
    }
}

/// `fire` avec les champs de `settings` ; null = valeur par défaut.
fn merged(fire: &SmokeFire, args: &Map<String, Value>) -> Result<SmokeFire, String> {
    let Some(settings) = args.get("settings").filter(|s| !s.is_null()) else {
        return Ok(*fire);
    };
    let settings = settings
        .as_object()
        .ok_or("« settings » doit être un objet, ex. {\"power\": 300}")?;
    let mut value = serde_json::to_value(fire).map_err(|e| e.to_string())?;
    if let Some(map) = value.as_object_mut() {
        for (k, v) in settings {
            if v.is_null() {
                map.remove(k);
            } else {
                map.insert(k.clone(), v.clone());
            }
        }
    }
    let fire: SmokeFire =
        serde_json::from_value(value).map_err(|e| format!("« settings » : {e}. {SETTINGS}"))?;
    fire.validate()?;
    Ok(fire)
}

fn set<T: serde::Serialize>(id: EntityId, name: &str, value: &T) -> Result<Command, String> {
    Ok(Command::SetComponent {
        id,
        name: name.to_owned(),
        value: serde_json::to_value(value).map_err(|e| e.to_string())?,
    })
}

impl ToolContext<'_> {
    fn fire_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = arg_str(args, "text")?;
        let parsed = fire_from_text(text);
        let Some(fire) = parsed.value.fire else {
            return Err(format!(
                "ni feu, ni fumée, ni explosion dans « {text} ». Exemples : feu de camp, torche, incendie, voiture en feu, fumée, fumigène rouge, vapeur, explosion, grenade ; avec petit, gros, énorme, épais, noir, une couleur, « avec / sans étincelles ». Particules seules : effect_from_text"
            ));
        };
        let fire = merged(&fire, args)?;
        let emitter = match flag(args, "sparks")? {
            Some(wanted) => wanted.then(|| sparks(&fire)),
            None => parsed.value.sparks.map(|_| sparks(&fire)),
        };
        let position = match args.get("position") {
            None | Some(Value::Null) => [0.0; 3],
            Some(v) => serde_json::from_value::<[f32; 3]>(v.clone())
                .map_err(|_| format!("« position » : 3 nombres attendus [x, y, z], reçu {v}"))?,
        };
        let name = args.get("name").and_then(Value::as_str).unwrap_or(text);
        let mut components: std::collections::BTreeMap<String, Value> = [
            ("Name".to_owned(), json!(name)),
            ("Transform3d".to_owned(), json!({ "translation": position })),
            (
                "SmokeFire".to_owned(),
                serde_json::to_value(fire).map_err(|e| e.to_string())?,
            ),
        ]
        .into_iter()
        .collect();
        if let Some(emitter) = &emitter {
            components.insert(
                "ParticleEmitter".to_owned(),
                serde_json::to_value(emitter).map_err(|e| e.to_string())?,
            );
        }
        let res = self.execute(
            client,
            "fire_create",
            Command::CreateEntity {
                id: None,
                components: components.into_iter().collect(),
                scene_order: None,
            },
        )?;
        let mut out = json!({
            "id": res["id"],
            "fire": fire,
            "zone": fire.effective_size(),
            "radius": fire.effective_radius(),
            "sparks": emitter.is_some(),
            "recognized": parsed.recognized,
            "ignored": parsed.ignored,
        });
        if parsed.ignored.iter().any(|w| w == "nuit" || w == "night") {
            out["advice"] = json!("pour la nuit : set_time_of_day");
        }
        let summary = format!("« {text} » créé (entité {})", res["id"]);
        Ok((vec![json_text(&out)], summary))
    }

    fn fire_of(&mut self, args: &Map<String, Value>) -> Result<(EntityId, SmokeFire), String> {
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .map(EntityId)
            .ok_or("argument « id » manquant (entier)")?;
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let fire = self
            .engine
            .world
            .get::<SmokeFire>(entity)
            .copied()
            .ok_or_else(|| format!("l'entité {} n'a pas de SmokeFire (voir fire_create)", id.0))?;
        Ok((id, fire))
    }

    fn fire_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (id, before) = self.fire_of(args)?;
        let mut fire = merged(&before, args)?;
        if let Some(enabled) = flag(args, "enabled")? {
            fire.enabled = enabled;
        }
        let mut commands = Vec::new();
        if flag(args, "restart")? == Some(true) {
            fire.enabled = true;
            let off = SmokeFire {
                enabled: false,
                ..before
            };
            commands.push(set(id, "SmokeFire", &off)?);
        }
        commands.push(set(id, "SmokeFire", &fire)?);
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let emitter = self.engine.world.get::<ParticleEmitter>(entity).cloned();
        let with_sparks = match (flag(args, "sparks")?, emitter) {
            (Some(true), _) => {
                commands.push(set(id, "ParticleEmitter", &sparks(&fire))?);
                true
            }
            (Some(false), Some(_)) => {
                commands.push(Command::RemoveComponent {
                    id,
                    name: "ParticleEmitter".into(),
                });
                false
            }
            (_, Some(mut e)) => {
                // Les étincelles suivent le feu : éteintes et répétées avec lui.
                if e.enabled != fire.enabled || (e.burst > 0 && e.repeat != fire.repeat) {
                    e.enabled = fire.enabled;
                    e.repeat = fire.repeat;
                    commands.push(set(id, "ParticleEmitter", &e)?);
                }
                true
            }
            (_, None) => false,
        };
        let label = format!("feu de l'entité {} réglé", id.0);
        self.execute(
            client,
            "fire_set",
            Command::Batch {
                label: label.clone(),
                commands,
            },
        )?;
        let out = json!({ "id": id.0, "fire": fire, "zone": fire.effective_size(),
                          "radius": fire.effective_radius(), "sparks": with_sparks });
        Ok((vec![json_text(&out)], label))
    }

    fn fire_measure(&mut self, args: &Map<String, Value>) -> Out {
        let (id, fire) = self.fire_of(args)?;
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        #[allow(clippy::cast_possible_truncation)]
        let age = match args.get("age") {
            None | Some(Value::Null) => {
                if fire.burst > 0.0 {
                    0.6
                } else {
                    5.0
                }
            }
            Some(v) => v
                .as_f64()
                .filter(|a| (0.0..=600.0).contains(a))
                .ok_or_else(|| format!("« age » doit être entre 0 et 600 s (reçu {v})"))?
                as f32,
        };
        let (png, sparks) = self.fire_picture(args, (entity, &fire), age)?;
        let report = self
            .engine
            .world
            .get_resource::<SmokeFireReports>()
            .and_then(|r| r.0.iter().find(|(e, _)| *e == entity))
            .map(|(_, r)| *r);
        let size = fire.effective_size();
        let mut advice = Vec::new();
        if report.is_none() {
            advice.push(
                "rien à mesurer à cet âge : effet terminé, ou plus de 12 effets plus proches de la caméra",
            );
        }
        if let Some(r) = &report {
            if fire.on_ground && r.flame_height > 0.85 * size[1] {
                advice.push("flammes coupées en haut de la zone : agrandir « size »");
            }
            if fire.brightness == 0.0 && fire.power + fire.burst > 0.0 {
                advice.push("brightness 0 : l'éclat s'adapte à la lumière du jour");
            }
        }
        let out = json!({
            "id": id.0,
            "age": age,
            "measured": report,
            "sparks": sparks,
            "expected_flame_height": (fire.power > 0.0).then(|| fire.flame_height()),
            "zone": size,
            "advice": advice,
        });
        let summary = report.map_or_else(
            || format!("effet {} : rien à {age} s", id.0),
            |r| {
                format!(
                    "effet {} à {age} s : {:.0} kW, {:.0} °C, flammes {:.1} m, fumée {:.1} g",
                    id.0, r.heat_kw, r.hottest_celsius, r.flame_height, r.smoke_grams
                )
            },
        );
        let mut content = vec![json_text(&out)];
        if flag(args, "image")? != Some(false) {
            content.insert(0, ToolContent::Png(png));
        }
        Ok((content, summary))
    }

    /// Image de `entity` à l'âge `age`, cadrée sur l'effet sauf demande contraire.
    fn fire_picture(
        &mut self,
        args: &Map<String, Value>,
        (entity, fire): (Entity, &SmokeFire),
        age: f32,
    ) -> Result<(Vec<u8>, Option<SparksReport>), String> {
        let mut request = screenshot_request(args)?;
        if !args.contains_key("width") && !args.contains_key("height") {
            (request.width, request.height) = (640, 360);
        }
        let at = self
            .engine
            .world
            .get::<Transform3d>(entity)
            .map_or([0.0; 3], |t| t.translation.to_array());
        let size = fire.effective_size();
        let middle = if fire.on_ground { 0.4 * size[1] } else { 0.0 };
        if request.look_at.is_none() {
            request.look_at = Some([at[0], at[1] + middle, at[2]]);
        }
        if request.eye.is_none() {
            let back = 1.25 * size[0].max(size[1]);
            request.eye = Some([
                at[0] + 0.35 * back,
                at[1] + middle + 0.15 * back,
                at[2] + back,
            ]);
        }
        let Some(capture) = self.screenshot.as_mut() else {
            return Err("mesure indisponible : ce moteur tourne sans rendu (pas de GPU)".into());
        };
        self.engine
            .world
            .insert_resource(EffectPreview { entity, age });
        let png = capture(self.engine, &request);
        self.engine.world.remove_resource::<EffectPreview>();
        let sparks = self.engine.world.remove_resource::<SparksReport>();
        Ok((png?, sparks))
    }

    fn fire_check(&mut self, args: &Map<String, Value>) -> Out {
        let (id, fire) = self.fire_of(args)?;
        if fire.power <= 0.0 {
            return Err(format!(
                "l'entité {} n'a pas de feu entretenu (power = 0) : les lois parlent d'un feu qui dure. Donner une puissance avec fire_set, ou regarder une explosion avec fire_measure",
                id.0
            ));
        }
        #[allow(clippy::cast_possible_truncation)]
        let seconds = match args.get("seconds") {
            None | Some(Value::Null) => FIRE_TRIAL_SECONDS,
            Some(v) => v
                .as_f64()
                .filter(|s| (5.0..=120.0).contains(s))
                .ok_or_else(|| format!("« seconds » doit être entre 5 et 120 (reçu {v})"))?
                as f32,
        };
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        self.engine
            .world
            .get_resource_or_insert_with(FireTrials::default)
            .ask(entity, seconds);
        let picture = self.fire_picture(args, (entity, &fire), 5.0);
        let mut trials = self
            .engine
            .world
            .get_resource_or_insert_with(FireTrials::default);
        trials.asked.retain(|(e, _)| *e != entity);
        let (png, _) = picture?;
        let profile = trials
            .of(entity)
            .cloned()
            .ok_or("essai impossible : la carte graphique n'a pas répondu")?;
        let checks = profile.checks();
        let good = checks.iter().filter(|c| c.ok).count();
        let mut advice = Vec::new();
        if !profile.within_laws() {
            advice.push(
                "foyer trop large ou trop étroit pour sa puissance : ces lois ne parlent plus de lui ; laisser « radius » à null pour un feu ordinaire",
            );
        }
        if seconds < FIRE_TRIAL_SECONDS {
            advice.push("moins de 30 s relevées : écarts de quelques % dus au hasard");
        }
        let summary = format!(
            "feu {} : {good} grandeurs sur {} dans les lois ; flamme {:.2} m (loi {:.2})",
            id.0,
            checks.len(),
            profile.flame_height,
            flame_height(profile.power_kw, profile.diameter),
        );
        let out = json!({
            "id": id.0,
            "ok": good == checks.len(),
            "checks": checks,
            "power_kw": profile.power_kw,
            "heat_kw": profile.heat_kw,
            "diameter": profile.diameter,
            "seconds": profile.seconds,
            "cells": profile.cells,
            "profile": profile.points,
            "conditions": "air calme à 20 °C, sans obstacle",
            "advice": advice,
        });
        let mut content = vec![json_text(&out)];
        if flag(args, "image")? != Some(false) {
            content.insert(0, ToolContent::Png(png));
        }
        Ok((content, summary))
    }

    pub(crate) fn call_fire(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "fire_create" => self.fire_create(client, args),
            "fire_set" => self.fire_set(client, args),
            "fire_measure" => self.fire_measure(args),
            "fire_check" => self.fire_check(args),
            _ => return None,
        })
    }
}
