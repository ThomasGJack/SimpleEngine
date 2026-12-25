//! Outils MCP de la console de mixage (phase 128) : bus, atténuations, mixages par état du
//! jeu, limiteur, et vérification par la mesure (saturation, voix, casque débranché).
//!
//! Tout s'écrit dans `audio/mixer.toml` par une commande annulable ; un jeu en cours relit le
//! fichier tout seul.

use std::path::PathBuf;

use se_audio::contact::{WorldSounds, check_drop, check_world_sounds};
use se_audio::{
    AudioMonitor, Bus, BusConfig, DuckingConfig, MAX_BUS_GAIN, MIXER_CONFIG_FILE, MixCheckOptions,
    MixConfig, MixDirector, MixerConfig, check_device_recovery, check_ducking, check_mix,
    load_mix_director,
};
use se_command::Command;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Définitions des outils de mixage.
#[must_use]
pub fn mixer_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scripts};
    let gain = json!({ "type": "number", "minimum": 0, "maximum": MAX_BUS_GAIN });
    let secs = json!({ "type": "number", "minimum": 0, "maximum": 30 });
    vec![
        ToolDef {
            name: "audio_console",
            description: "Console de mixage du jeu : bus (music, effects, ui, voice, ambience, radio + ceux du projet), atténuations (« la musique baisse sous la voix »), mixages par état du jeu (game, menu, pause, cinematic…), limiteur. Fonctionne sans aucun réglage : ces valeurs par défaut existent déjà. Ce que donne le jeu en cours : audio_status ; vérifier : audio_mix_check.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_audio_bus",
            description: "Crée ou règle un bus audio (« un volume à part pour les pas » → name: footsteps, parent: effects). Seuls les champs donnés changent. `volume` 1 = normal ; `parent` : son volume s'applique aussi (\"\" = aucun) ; `low_cut_hz` / `high_cut_hz` coupent graves et aigus (radio, téléphone : 300 et 4000 ; 0 = rien). `remove: true` + `confirm: true` retire un bus du projet, ou remet un bus standard par défaut. Le bus s'utilise ensuite dans AudioEmitter.bus et audio.play(bus, son). Annulable.",
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "volume": gain,
                    "parent": { "type": "string" },
                    "low_cut_hz": { "type": "number", "minimum": 0, "maximum": 20000 },
                    "high_cut_hz": { "type": "number", "minimum": 0, "maximum": 20000 },
                    "remove": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["name"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "set_audio_ducking",
            description: "Fait baisser des bus audio pendant qu'un autre s'entend (« la musique baisse quand quelqu'un parle » : déjà actif par défaut pour voice → music, ambience). Une règle par `trigger` ; seuls les champs donnés changent. `amount_db` : baisse (−10 par défaut, −60 à 0) ; `attack_secs`, `hold_secs`, `release_secs` : descente, maintien, remontée ; `threshold_db` : niveau du déclencheur. `remove: true` + `confirm: true` retire la règle. Annulable.",
            schema: object(
                json!({
                    "trigger": { "type": "string" },
                    "targets": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    "amount_db": { "type": "number", "minimum": -60, "maximum": 0 },
                    "threshold_db": { "type": "number", "minimum": -90, "maximum": 0 },
                    "attack_secs": secs,
                    "hold_secs": secs,
                    "release_secs": secs,
                    "remove": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["trigger"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "set_audio_mix",
            description: "Crée ou règle un mixage audio, les volumes d'un état du jeu (« en combat, baisse l'ambiance » → name: combat, volumes: {\"ambience\": 0.3}). `volumes` : bus → volume, fusionnés avec ceux en place (1 = normal). `fade_secs` : fondu. `music_state` : état de musique dynamique qui l'active tout seul (\"\" = aucun) ; sinon audio.set_mix(\"combat\") en Luau ou request_audio_mix. `default: true` : mixage de départ. `remove: true` + `confirm: true` le retire. Annulable.",
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "volumes": { "type": "object", "additionalProperties": gain },
                    "fade_secs": { "type": "number", "minimum": 0, "maximum": 60 },
                    "music_state": { "type": "string" },
                    "default": { "type": "boolean" },
                    "remove": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["name"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "set_audio_limiter",
            description: "Règle le limiteur de sortie audio, qui empêche le son de saturer quel que soit le nombre de sons (actif par défaut, plafond −1 dBFS). `ceiling_db` : plafond (−24 à 0) ; `release_secs` : retour au volume normal ; `enabled: false` le coupe (déconseillé). Annulable.",
            schema: object(
                json!({
                    "enabled": { "type": "boolean" },
                    "ceiling_db": { "type": "number", "minimum": -24, "maximum": 0 },
                    "release_secs": { "type": "number", "minimum": 0.01, "maximum": 5 }
                }),
                &[],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "request_audio_mix",
            description: "Passe le jeu en cours à un mixage audio (menu, pause, combat…), en fondu. Sans `mix`, revient au mixage par défaut. `fade_secs` remplace le fondu de la console.",
            schema: object(
                json!({
                    "mix": { "type": "string" },
                    "fade_secs": { "type": "number", "minimum": 0, "maximum": 60 }
                }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "audio_status",
            description: "Son du jeu en cours : carte son en service (ou aucune : le son arrive dès qu'un casque est branché), nombre de reprises après coupure, mixage appliqué, niveau de chaque bus sur la dernière demi-seconde (peak_db, −120 = silence ; ducking_db = baisse en cours), limiteur, voix spatiales.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "audio_mix_check",
            description: "Vérifie le mixage audio par la mesure, sans écouter et sans toucher au jeu : lance `sounds` sons en même temps (200 par défaut) avec la console du projet et dit si la sortie sature ; mesure chaque atténuation (« la musique baisse de 10 dB sous la voix »). `bus` : tout sur un bus ; `sound` : un fichier .ogg/.wav du projet (défaut : notes à pleine échelle, le pire cas) ; `mix` : mixage testé. `unplug: true` débranche puis rebranche un casque simulé et vérifie que le son revient seul (une seconde de plus).",
            schema: object(
                json!({
                    "sounds": { "type": "integer", "minimum": 1, "maximum": 1000 },
                    "bus": { "type": "string" },
                    "sound": { "type": "string" },
                    "secs": { "type": "number", "minimum": 0.1, "maximum": 10 },
                    "mix": { "type": "string" },
                    "unplug": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "world_sounds",
            description: "Sons du monde du jeu en cours : derniers chocs, pas et casses (matières, vitesse, niveau en dB à 1 m, objet qui l'a fait), frottements qui durent, volumes en place. Tout objet physique sonne sans script ni fichier, d'après son RealMaterial, sa forme et son poids ; composant ContactSound pour changer ou couper un objet (volume, material, wall, fill pour un verre ou une bouteille plus ou moins pleins ; sur un personnage : material pour la semelle, weight en kg).",
            schema: object(
                json!({ "limit": { "type": "integer", "minimum": 1, "maximum": 64 } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_world_sounds",
            description: "Volumes des sons du monde (1 = normal, 0 = muet) : `impacts` (objets qui se cognent), `frictions` (qui glissent ou roulent), `steps` (pas des personnages), `breaks` (vitres, murs et objets qui cassent). Seuls les champs donnés changent. Annulable. Un seul objet : composant ContactSound.",
            schema: object(
                json!({ "impacts": gain, "frictions": gain, "steps": gain, "breaks": gain }),
                &[],
            ),
            permission: Scripts,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "world_sound_check",
            description: "Vérifie les sons du monde par la mesure, sans écouter et sans toucher au jeu. Sans réglage : fait tomber une caisse en bois sur un sol en acier et compare hauteur, durée et vitesse aux formules de la physique (`ok`). Avec `object` et `floor` (matières de la bibliothèque : oak, steel, glass…), fait tomber une caisse de `side` mètres depuis `height` mètres et renvoie chaque choc entendu.",
            schema: object(
                json!({
                    "object": { "type": "string" },
                    "floor": { "type": "string" },
                    "side": { "type": "number", "minimum": 0.05, "maximum": 5 },
                    "height": { "type": "number", "minimum": 0.05, "maximum": 20 },
                    "tilt": { "type": "number", "minimum": 0, "maximum": 45 }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn world_sound_check(args: &Map<String, Value>) -> Out {
    let text = |name: &str| args.get(name).and_then(Value::as_str);
    let (object, floor) = (text("object"), text("floor"));
    let sized = ["side", "height", "tilt"]
        .iter()
        .any(|k| args.contains_key(*k));
    if object.is_none() && floor.is_none() && !sized {
        let check = check_world_sounds().map_err(|e| e.to_string())?;
        let summary = format!(
            "caisse en bois sur métal : {} choc(s), {}",
            check.drop.knocks.len(),
            if check.ok {
                "conforme aux formules"
            } else {
                "écart avec les formules, voir measures"
            }
        );
        return answer(
            &serde_json::to_value(&check).map_err(|e| e.to_string())?,
            summary,
        );
    }
    let drop = check_drop(
        object.unwrap_or("oak"),
        floor.unwrap_or("steel"),
        number(args, "side").unwrap_or(0.5).clamp(0.05, 5.0),
        number(args, "height").unwrap_or(1.0).clamp(0.05, 20.0),
        number(args, "tilt").unwrap_or(0.0).clamp(0.0, 45.0),
    )
    .map_err(|e| e.to_string())?;
    let loudest = drop.knocks.iter().map(|k| k.level).fold(0.0, f32::max);
    let summary = format!(
        "{} sur {} : {} choc(s), le plus fort {loudest:.0} dB à 1 m",
        drop.materials[0],
        drop.materials[1],
        drop.knocks.len()
    );
    answer(
        &serde_json::to_value(&drop).map_err(|e| e.to_string())?,
        summary,
    )
}

fn number(args: &Map<String, Value>, name: &str) -> Option<f32> {
    #[allow(clippy::cast_possible_truncation)]
    args.get(name).and_then(Value::as_f64).map(|v| v as f32)
}

fn set(args: &Map<String, Value>, name: &str, field: &mut f32) {
    if let Some(v) = number(args, name) {
        *field = v;
    }
}

/// `true` s'il faut retirer l'élément ; erreur si la confirmation manque.
fn removal(args: &Map<String, Value>, tool: &str, what: &str) -> Result<bool, String> {
    if args.get("remove").and_then(Value::as_bool) != Some(true) {
        return Ok(false);
    }
    if confirmed(args) {
        Ok(true)
    } else {
        Err(format!(
            "confirmation requise pour retirer {what} : rappelez {tool} avec \"confirm\": true"
        ))
    }
}

fn answer(value: &Value, summary: String) -> Out {
    Ok((
        vec![json_text(value), ToolContent::Text(summary.clone())],
        summary,
    ))
}

impl ToolContext<'_> {
    /// Outils de mixage ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_mixer(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "audio_console" => self.audio_console(),
            "set_audio_bus" => self.edit_console(client, "set_audio_bus", |c| edit_bus(c, args)),
            "set_audio_ducking" => {
                self.edit_console(client, "set_audio_ducking", |c| edit_ducking(c, args))
            }
            "set_audio_mix" => self.edit_console(client, "set_audio_mix", |c| edit_mix(c, args)),
            "set_audio_limiter" => self.edit_console(client, "set_audio_limiter", |c| {
                if let Some(on) = args.get("enabled").and_then(Value::as_bool) {
                    c.limiter.enabled = on;
                }
                set(args, "ceiling_db", &mut c.limiter.ceiling_db);
                set(args, "release_secs", &mut c.limiter.release_secs);
                Ok(if c.limiter.enabled {
                    format!("limiteur : plafond {} dBFS", c.limiter.ceiling_db)
                } else {
                    "limiteur coupé : le son peut saturer".to_owned()
                })
            }),
            "request_audio_mix" => self.request_audio_mix(args),
            "audio_status" => self.audio_status(),
            "audio_mix_check" => self.audio_mix_check(args),
            "world_sounds" => self.world_sounds(args),
            "set_world_sounds" => self.edit_console(client, "set_world_sounds", |c| {
                set(args, "impacts", &mut c.world.impacts);
                set(args, "frictions", &mut c.world.frictions);
                set(args, "steps", &mut c.world.steps);
                set(args, "breaks", &mut c.world.breaks);
                Ok(format!(
                    "sons du monde : chocs {}, frottements {}, pas {}, casses {}",
                    c.world.impacts, c.world.frictions, c.world.steps, c.world.breaks
                ))
            }),
            "world_sound_check" => world_sound_check(args),
            _ => return None,
        })
    }

    fn console(&self) -> Result<MixerConfig, String> {
        MixerConfig::load_or_default(self.assets_root).map_err(|e| e.to_string())
    }

    fn audio_console(&self) -> Out {
        let config = self.console()?;
        let summary = format!(
            "{} bus ({}), {} atténuation(s), mixages : {}, {}",
            config.buses.len(),
            config.bus_names(),
            config.ducking.len(),
            config.mix_names(),
            if self.assets_root.join(MIXER_CONFIG_FILE).exists() {
                "fichier audio/mixer.toml"
            } else {
                "réglages par défaut (pas encore de fichier)"
            }
        );
        answer(
            &serde_json::to_value(&config).map_err(|e| e.to_string())?,
            summary,
        )
    }

    /// Modifie la console, la vérifie et l'écrit par une commande annulable.
    fn edit_console(
        &mut self,
        client: &str,
        tool: &'static str,
        edit: impl FnOnce(&mut MixerConfig) -> Result<String, String>,
    ) -> Out {
        let mut config = self.console()?;
        let summary = edit(&mut config)?;
        let text = config.to_toml()?;
        let path = safe_path(self.assets_root, MIXER_CONFIG_FILE, "toml")?;
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(text.into_bytes()),
            },
        )?;
        load_mix_director(&mut self.engine.world, self.assets_root).map_err(|e| e.to_string())?;
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn request_audio_mix(&mut self, args: &Map<String, Value>) -> Out {
        if !self.engine.world.contains_resource::<MixDirector>() {
            load_mix_director(&mut self.engine.world, self.assets_root)
                .map_err(|e| e.to_string())?;
        }
        let fade = number(args, "fade_secs");
        let mut director = self.engine.world.resource_mut::<MixDirector>();
        let summary = match args.get("mix").and_then(Value::as_str) {
            Some(mix) => {
                director.request(mix, fade).map_err(|e| e.to_string())?;
                format!("mixage « {mix} » demandé")
            }
            None => {
                director.release(fade);
                format!(
                    "retour au mixage par défaut « {} »",
                    director.config().default_mix
                )
            }
        };
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn audio_status(&self) -> Out {
        let Some(monitor) = self.engine.world.get_resource::<AudioMonitor>() else {
            return Err(
                "aucun son joué pour l'instant : la sortie audio s'ouvre au premier son du jeu (lancez-le avec play) ; pour vérifier sans jouer : audio_mix_check"
                    .to_owned(),
            );
        };
        let device = match &monitor.device {
            Some(d) => match &d.device {
                Some(info) => format!("carte son « {} »", info.name),
                None => "aucune carte son branchée, reprise automatique".to_owned(),
            },
            None => "moteur muet".to_owned(),
        };
        let summary = format!("{device}, mixage « {} »", monitor.levels.mix);
        answer(
            &serde_json::to_value(monitor).map_err(|e| e.to_string())?,
            summary,
        )
    }

    fn world_sounds(&self, args: &Map<String, Value>) -> Out {
        let volumes = self.console()?.world;
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20);
        let limit = usize::try_from(limit.clamp(1, 64)).unwrap_or(64);
        let Some(sounds) = self.engine.world.get_resource::<WorldSounds>() else {
            return Err(
                "les sons du monde démarrent avec le jeu : lancez-le avec play ; pour vérifier sans jouer : world_sound_check"
                    .to_owned(),
            );
        };
        let latest: Vec<_> = sounds.recent().rev().take(limit).collect();
        let summary = format!(
            "{} son(s) récent(s), {} frottement(s) en cours",
            latest.len(),
            sounds.rubs().len()
        );
        answer(
            &json!({ "latest_first": latest, "rubs": sounds.rubs(), "volumes": volumes }),
            summary,
        )
    }

    fn audio_mix_check(&self, args: &Map<String, Value>) -> Out {
        let config = self.console()?;
        let mut options = MixCheckOptions {
            bus: args.get("bus").and_then(Value::as_str).map(str::to_owned),
            mix: args.get("mix").and_then(Value::as_str).map(str::to_owned),
            ..MixCheckOptions::default()
        };
        if let Some(n) = args.get("sounds").and_then(Value::as_u64) {
            options.sounds = usize::try_from(n.clamp(1, 1000)).unwrap_or(1000);
        }
        if let Some(s) = number(args, "secs") {
            options.secs = s.clamp(0.1, 10.0);
        }
        let sound: Option<PathBuf> = match args.get("sound").and_then(Value::as_str) {
            Some(sound) => {
                let ext = if sound.ends_with(".wav") {
                    "wav"
                } else {
                    "ogg"
                };
                Some(safe_path(self.assets_root, sound, ext)?)
            }
            None => None,
        };
        options.files.extend(sound.clone());
        let mix = check_mix(&config, &options).map_err(|e| e.to_string())?;
        let mut ducking = Vec::new();
        for rule in &config.ducking {
            for target in &rule.targets {
                ducking.push(
                    check_ducking(&config, &rule.trigger, target).map_err(|e| e.to_string())?,
                );
            }
        }
        let device = if args.get("unplug").and_then(Value::as_bool) == Some(true) {
            Some(check_device_recovery(&config, sound.as_deref()).map_err(|e| e.to_string())?)
        } else {
            None
        };
        let mut summary = format!(
            "{} sons : crête {:.1} dBFS ({})",
            mix.sounds,
            mix.peak_out_db,
            if mix.saturated > 0 {
                "SATURE : activez le limiteur avec set_audio_limiter"
            } else if mix.ok {
                "ne sature pas"
            } else {
                "aucun son : volume du bus ou du mixage à zéro ?"
            }
        );
        for d in &ducking {
            summary += &format!(" ; {} {:+.1} dB sous {}", d.target, d.during_db, d.trigger);
        }
        if let Some(d) = &device {
            summary += match d.back_after_ms {
                Some(_) if d.ok => " ; casque débranché puis rebranché : le son revient seul",
                _ => " ; casque débranché puis rebranché : ÉCHEC, le son ne revient pas",
            };
        }
        answer(
            &json!({ "mix": mix, "ducking": ducking, "device": device }),
            summary,
        )
    }
}

fn edit_bus(config: &mut MixerConfig, args: &Map<String, Value>) -> Result<String, String> {
    let name = arg_str(args, "name")?.trim().to_owned();
    let index = config.buses.iter().position(|b| b.name == name);
    if removal(args, "set_audio_bus", &format!("le bus « {name} »"))? {
        let Some(index) = index else {
            return Err(format!(
                "bus « {name} » inconnu ; bus : {}",
                config.bus_names()
            ));
        };
        if let Some(standard) = MixerConfig::default().bus(&name) {
            config.buses[index] = standard.clone();
            return Ok(format!("bus standard « {name} » remis par défaut"));
        }
        config.buses.remove(index);
        for mix in &mut config.mixes {
            mix.volumes.remove(&name);
        }
        for d in &mut config.ducking {
            d.targets.retain(|t| *t != name);
        }
        config
            .ducking
            .retain(|d| d.trigger != name && !d.targets.is_empty());
        for bus in &mut config.buses {
            if bus.parent.as_deref() == Some(name.as_str()) {
                bus.parent = None;
            }
        }
        return Ok(format!(
            "bus « {name} » retiré ; bus : {}",
            config.bus_names()
        ));
    }
    let index = index.unwrap_or_else(|| {
        config.buses.push(BusConfig::new(&name));
        config.buses.len() - 1
    });
    let bus = &mut config.buses[index];
    set(args, "volume", &mut bus.volume);
    set(args, "low_cut_hz", &mut bus.low_cut_hz);
    set(args, "high_cut_hz", &mut bus.high_cut_hz);
    if let Some(parent) = args.get("parent").and_then(Value::as_str) {
        bus.parent = (!parent.is_empty()).then(|| parent.to_owned());
    }
    Ok(format!(
        "bus « {name} » : volume {}{}{}",
        bus.volume,
        bus.parent
            .as_ref()
            .map_or(String::new(), |p| format!(", suit « {p} »")),
        if name.parse::<Bus>().is_ok() {
            String::new()
        } else {
            format!(" ; à utiliser avec AudioEmitter.bus ou audio.play(\"{name}\", son)")
        }
    ))
}

fn edit_ducking(config: &mut MixerConfig, args: &Map<String, Value>) -> Result<String, String> {
    let trigger = arg_str(args, "trigger")?.trim().to_owned();
    let index = config.ducking.iter().position(|d| d.trigger == trigger);
    if removal(
        args,
        "set_audio_ducking",
        &format!("l'atténuation sous « {trigger} »"),
    )? {
        let Some(index) = index else {
            let known: Vec<&str> = config.ducking.iter().map(|d| d.trigger.as_str()).collect();
            return Err(format!(
                "aucune atténuation sous « {trigger} » ; déclencheurs : {}",
                known.join(", ")
            ));
        };
        config.ducking.remove(index);
        return Ok(format!("plus d'atténuation sous « {trigger} »"));
    }
    let index = index.unwrap_or_else(|| {
        // Par défaut : la musique, sauf si c'est elle qui déclenche (refusé à la vérification).
        config
            .ducking
            .push(DuckingConfig::new(&trigger, vec!["music".to_owned()]));
        config.ducking.len() - 1
    });
    let rule = &mut config.ducking[index];
    if let Some(targets) = args.get("targets") {
        rule.targets = serde_json::from_value(targets.clone())
            .map_err(|_| "argument « targets » : liste de noms de bus attendue".to_owned())?;
    }
    set(args, "amount_db", &mut rule.amount_db);
    set(args, "threshold_db", &mut rule.threshold_db);
    set(args, "attack_secs", &mut rule.attack_secs);
    set(args, "hold_secs", &mut rule.hold_secs);
    set(args, "release_secs", &mut rule.release_secs);
    Ok(format!(
        "{} : {} dB pendant « {trigger} »",
        rule.targets.join(", "),
        rule.amount_db
    ))
}

fn edit_mix(config: &mut MixerConfig, args: &Map<String, Value>) -> Result<String, String> {
    let name = arg_str(args, "name")?.trim().to_owned();
    let index = config.mixes.iter().position(|m| m.name == name);
    if removal(args, "set_audio_mix", &format!("le mixage « {name} »"))? {
        let Some(index) = index else {
            return Err(format!(
                "mixage « {name} » inconnu ; mixages : {}",
                config.mix_names()
            ));
        };
        if config.default_mix == name {
            return Err(format!(
                "« {name} » est le mixage par défaut : choisissez-en d'abord un autre avec set_audio_mix et \"default\": true ; mixages : {}",
                config.mix_names()
            ));
        }
        config.mixes.remove(index);
        return Ok(format!(
            "mixage « {name} » retiré ; mixages : {}",
            config.mix_names()
        ));
    }
    let index = index.unwrap_or_else(|| {
        config.mixes.push(MixConfig::new(&name, &[]));
        config.mixes.len() - 1
    });
    let mix = &mut config.mixes[index];
    if let Some(volumes) = args.get("volumes") {
        let volumes: std::collections::BTreeMap<String, f32> =
            serde_json::from_value(volumes.clone())
                .map_err(|_| "argument « volumes » : {\"bus\": volume} attendu".to_owned())?;
        mix.volumes.extend(volumes);
    }
    set(args, "fade_secs", &mut mix.fade_secs);
    if let Some(state) = args.get("music_state").and_then(Value::as_str) {
        mix.music_state = (!state.is_empty()).then(|| state.to_owned());
    }
    let how = mix.music_state.as_ref().map_or_else(
        || format!("audio.set_mix(\"{name}\")"),
        |s| format!("l'état musical « {s} »"),
    );
    if args.get("default").and_then(Value::as_bool) == Some(true) {
        config.default_mix.clone_from(&name);
    }
    Ok(format!("mixage « {name} » enregistré, activé par {how}"))
}
