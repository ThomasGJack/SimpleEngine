//! Outils MCP de l'audio avancé (phase 55) : `audio_probe`, `audio_map`,
//! `list_audio_options`, `set_music_state`, `request_music`.
//!
//! Les sources, pièces et murs sont des composants ECS (`AudioEmitter`, `ReverbZone`,
//! `AudioOccluder`, `AudioListener`, `MusicTrigger`) posés avec `create_entity` /
//! `set_component` ; ces outils permettent à l'IA de **vérifier** ce qu'on entend sans écouter.

use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::{
    AudioEmitter, AudioMapOptions, BAND_HZ, HearOptions, MUSIC_CONFIG_FILE, MapPlane, MusicConfig,
    MusicDirector, MusicState, OCCLUDER_MATERIALS, REVERB_PRESETS, Surface, collect_acoustics,
    emitter_source, entity_pose, find_listener, load_music_director, render_audio_map,
};
use se_command::{Command, id_of};
use se_ecs::{Name, root_of};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Définitions des outils audio.
#[must_use]
pub fn audio_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scripts};
    vec![
        ToolDef {
            name: "audio_probe",
            description: "Ce que l'auditeur entend de chaque source sonore (AudioEmitter), sans carte son : distance, volume (gain 0-1), panoramique, nombre d'obstacles traversés, coupure des aigus (cutoff_hz, 20000 = clair, < 2000 = étouffé par un mur), envoi en réverbération, pièce de la source, et `arrivals`, les trajets du son (direct, à travers le mur, par une ouverture) avec leur longueur, leur retard et leurs gains par bande (`bands_hz`) ; plus la pièce de l'auditeur (`room` : durée de réverbération par bande, volume, surface) et l'état de la musique. `listener` [x, y, z] simule l'auditeur ailleurs (défaut : entité AudioListener, sinon caméra) ; `id` limite à une source.",
            schema: object(
                json!({
                    "listener": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "id": { "type": "integer", "minimum": 1 }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "audio_map",
            description: "Image PNG vue de dessus de la propagation du son : en chaque point, ce qu'entendrait l'auditeur. Noir = rien, jaune = fort et clair, bleu = étouffé par un mur, gris/blanc = obstacles (plus clair = plus absorbant), vert = contours des pièces (ReverbZone), rouge = sources. Sert à vérifier murs, portes et pièces. `plane` : « xz » (3D, défaut si Transform3d) ou « xy » (2D).",
            schema: object(
                json!({
                    "plane": { "type": "string", "enum": ["xz", "xy"] },
                    "pixels_per_meter": { "type": "number", "minimum": 1, "maximum": 64 },
                    "ear_height": { "type": "number" }
                }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "list_audio_options",
            description: "Liste les préréglages de réverbération (ReverbZone.preset ; « auto » ou pas de zone = calculée depuis les murs), les matériaux d'obstacles (AudioOccluder.material) et les états de musique dynamique (audio/music.toml), avec des exemples de composants à poser via create_entity.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_music_state",
            description: "Crée ou remplace un état de musique dynamique dans audio/music.toml (créé s'il manque) : `name` (ex. « combat »), `track` (.ogg relatif aux assets, \"\" = silence), `priority` (le plus haut gagne), `hold_secs` (durée après le dernier déclencheur), `fade_secs` (fondu enchaîné). `default: true` en fait l'état par défaut. Remplacer un état existant demande `confirm: true`. Annulable.",
            schema: object(
                json!({
                    "name": { "type": "string" },
                    "track": { "type": "string" },
                    "priority": { "type": "integer" },
                    "hold_secs": { "type": "number", "minimum": 0 },
                    "fade_secs": { "type": "number", "minimum": 0 },
                    "default": { "type": "boolean" },
                    "confirm": { "type": "boolean" }
                }),
                &["name", "track"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "request_music",
            description: "Demande un état musical pendant le jeu (ex. « combat ») : pendant `hold_secs` secondes, ou jusqu'à `release: true`. L'état demandé le plus prioritaire est joué avec un fondu enchaîné. Les ennemis peuvent aussi porter un composant MusicTrigger {\"state\": \"combat\", \"radius\": 15}.",
            schema: object(
                json!({
                    "state": { "type": "string" },
                    "hold_secs": { "type": "number", "minimum": 0 },
                    "release": { "type": "boolean" }
                }),
                &["state"],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
    ]
}

pub(crate) fn vec3_arg(args: &Map<String, Value>, name: &str) -> Result<Option<Vec3>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value::<[f32; 3]>(v.clone())
            .map(|a| Some(Vec3::from_array(a)))
            .map_err(|_| format!("argument « {name} » : [x, y, z] attendu (nombres)")),
    }
}

fn music_json(world: &World) -> Value {
    world
        .get_resource::<MusicDirector>()
        .map_or(Value::Null, |d| {
            let requests: Map<String, Value> = d
                .requests()
                .iter()
                .map(|(k, v)| {
                    let left = if v.is_finite() {
                        json!(v)
                    } else {
                        json!("jusqu'à release")
                    };
                    (k.clone(), left)
                })
                .collect();
            json!({
                "current": d.current(),
                "desired": d.desired().map(|s| s.name.clone()),
                "requests": requests,
                "states": d.config().states.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
            })
        })
}

fn probe(world: &mut World, args: &Map<String, Value>) -> Out {
    let only = args.get("id").and_then(Value::as_u64);
    let mut listener = find_listener(world);
    if let Some(p) = vec3_arg(args, "listener")? {
        listener.position = p;
    }
    let (acoustics, warnings) = collect_acoustics(world);
    let ambience = acoustics.ambience(listener.position);
    let mut emitters = Vec::new();
    let mut known = Vec::new();
    for e in world.iter_entities() {
        let (Some(em), Some((pos, _))) = (e.get::<AudioEmitter>(), entity_pose(&e)) else {
            continue;
        };
        let id = id_of(world, e.id()).map(|i| i.0);
        known.push(id.unwrap_or(0).to_string());
        if only.is_some() && id != only {
            continue;
        }
        let options = HearOptions {
            ignore: [Some(root_of(world, e.id())), None],
            ..HearOptions::default()
        };
        let hearing = acoustics.hear_with(&listener, &emitter_source(em, pos), &options);
        emitters.push(json!({
            "id": id,
            "name": e.get::<Name>().map(|n| n.0.clone()),
            "sound": em.sound,
            "playing": em.playing,
            "position": pos.to_array(),
            "hearing": hearing,
        }));
    }
    if let Some(id) = only
        && emitters.is_empty()
    {
        return Err(format!(
            "entité {id} : aucune source AudioEmitter avec cet ID ; sources existantes : {}",
            if known.is_empty() {
                "(aucune)".to_owned()
            } else {
                known.join(", ")
            }
        ));
    }
    let summary = format!(
        "auditeur en {:?} ({}), {} source(s)",
        listener.position.to_array(),
        ambience.zone.as_deref().unwrap_or("dehors"),
        emitters.len()
    );
    let value = json!({
        "listener": { "position": listener.position.to_array(), "zone": ambience.zone, "reverb": ambience.reverb, "room": ambience.room },
        "emitters": emitters,
        "bands_hz": BAND_HZ,
        "zones": acoustics.zones().len(),
        "obstacles": acoustics.obstacles().len(),
        "music": music_json(world),
        "warnings": warnings,
    });
    Ok((
        vec![json_text(&value), ToolContent::Text(summary.clone())],
        summary,
    ))
}

fn map(world: &World, args: &Map<String, Value>) -> Out {
    let plane = match args.get("plane").and_then(Value::as_str) {
        None => None,
        Some("xz") => Some(MapPlane::Xz),
        Some("xy") => Some(MapPlane::Xy),
        Some(other) => return Err(format!("plan « {other} » inconnu ; plans : xz, xy")),
    };
    let mut options = AudioMapOptions::default();
    if let Some(p) = args.get("pixels_per_meter").and_then(Value::as_f64) {
        options.pixels_per_meter = (p as f32).clamp(1.0, 64.0);
    }
    if let Some(h) = args.get("ear_height").and_then(Value::as_f64) {
        options.ear_height = h as f32;
    }
    let map = render_audio_map(world, plane, &options)?;
    let summary = format!(
        "carte du son {}×{} px, {} source(s)",
        map.size[0], map.size[1], map.emitters
    );
    let info = serde_json::to_value(&map).unwrap_or_default();
    Ok((vec![ToolContent::Png(map.png), json_text(&info)], summary))
}

fn options(assets: &std::path::Path) -> Out {
    let music = MusicConfig::load(&assets.join(MUSIC_CONFIG_FILE));
    let value = json!({
        "reverb_presets": REVERB_PRESETS.iter().map(|(n, p)| json!({ "name": n, "params": p })).collect::<Vec<_>>(),
        "occluder_materials": OCCLUDER_MATERIALS.iter().map(|n| {
            let s = Surface::named(n, 0.2);
            json!({ "name": n, "loss_db_20cm": s.map(|s| s.loss_db), "absorption": s.map(|s| s.absorption) })
        }).collect::<Vec<_>>(),
        "bands_hz": BAND_HZ,
        "music": match &music {
            Ok(c) => serde_json::to_value(c).unwrap_or_default(),
            Err(e) => json!(e.to_string()),
        },
        "examples": {
            "source": { "Transform3d": { "translation": [0, 1, 0] }, "AudioEmitter": { "sound": "audio/radio.ogg", "volume": 0.9, "max_distance": 25 } },
            "piece": { "Transform3d": { "translation": [0, 1.5, 0] }, "ReverbZone": { "size": [6, 3, 8], "preset": "auto" } },
            "mur": { "Transform3d": { "translation": [3, 1.5, 0] }, "AudioOccluder": { "size": [0.2, 3, 8], "material": "brick" } },
            "auditeur": { "Transform3d": { "translation": [0, 1.7, 0] }, "AudioListener": { "enabled": true } },
            "ennemi": { "Transform3d": { "translation": [10, 0, 0] }, "MusicTrigger": { "state": "combat", "radius": 15 } }
        }
    });
    let summary = format!(
        "{} préréglages de réverbération, {} matériaux",
        REVERB_PRESETS.len(),
        OCCLUDER_MATERIALS.len()
    );
    Ok((
        vec![json_text(&value), ToolContent::Text(summary.clone())],
        summary,
    ))
}

impl ToolContext<'_> {
    /// Outils audio ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_audio(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "audio_probe" => probe(&mut self.engine.world, args),
            "audio_map" => map(&self.engine.world, args),
            "list_audio_options" => options(self.assets_root),
            "set_music_state" => self.set_music_state(client, args),
            "request_music" => self.request_music(args),
            _ => return None,
        })
    }

    fn set_music_state(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "name")?.trim().to_owned();
        let track = arg_str(args, "track")?.to_owned();
        if !track.is_empty() {
            let ext = if track.ends_with(".wav") {
                "wav"
            } else {
                "ogg"
            };
            safe_path(self.assets_root, &track, ext)?;
            if !self.assets_root.join(&track).exists() {
                return Err(format!(
                    "musique « {track} » introuvable dans les assets (vérifier avec check_sound)"
                ));
            }
        }
        let path = safe_path(self.assets_root, MUSIC_CONFIG_FILE, "toml")?;
        let mut config = if path.exists() {
            MusicConfig::load(&path).map_err(|e| e.to_string())?
        } else {
            MusicConfig {
                default: name.clone(),
                states: Vec::new(),
                ..MusicConfig::default()
            }
        };
        let state = MusicState {
            name: name.clone(),
            track,
            priority: args
                .get("priority")
                .and_then(Value::as_i64)
                .map_or(0, |p| p.clamp(-1000, 1000) as i32),
            hold_secs: args
                .get("hold_secs")
                .and_then(Value::as_f64)
                .map_or(0.0, |s| s as f32),
            fade_secs: args
                .get("fade_secs")
                .and_then(Value::as_f64)
                .map(|s| s as f32),
        };
        if let Some(old) = config.state(&name)
            && *old != state
            && !confirmed(args)
        {
            return Err(format!(
                "confirmation requise : l'état « {name} » existe déjà (musique « {} », priorité {}). Rappelez set_music_state avec \"confirm\": true pour le remplacer",
                old.track, old.priority
            ));
        }
        config.upsert(state);
        if args.get("default").and_then(Value::as_bool) == Some(true) {
            config.default.clone_from(&name);
        }
        config.validate()?;
        let text = toml::to_string_pretty(&config).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "set_music_state",
            Command::WriteFile {
                path: path.to_string_lossy().into_owned(),
                contents: Some(text.into_bytes()),
            },
        )?;
        load_music_director(&mut self.engine.world, self.assets_root).map_err(|e| e.to_string())?;
        let summary = format!(
            "état musical « {name} » enregistré ; états : {} (défaut « {} »)",
            config.names(),
            config.default
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn request_music(&mut self, args: &Map<String, Value>) -> Out {
        let state = arg_str(args, "state")?;
        let world = &mut self.engine.world;
        if !world.contains_resource::<MusicDirector>()
            && !load_music_director(world, self.assets_root).map_err(|e| e.to_string())?
        {
            return Err(format!(
                "pas de musique dynamique : « {MUSIC_CONFIG_FILE} » absent des assets ; créez des états avec set_music_state"
            ));
        }
        let mut director = world.resource_mut::<MusicDirector>();
        let summary = if args.get("release").and_then(Value::as_bool) == Some(true) {
            director.release(state);
            format!("état musical « {state} » relâché")
        } else {
            let hold = args
                .get("hold_secs")
                .and_then(Value::as_f64)
                .map(|s| s as f32);
            director.request(state, hold).map_err(|e| e.to_string())?;
            match hold {
                Some(s) => format!("état musical « {state} » demandé pour {s} s"),
                None => format!("état musical « {state} » demandé jusqu'à release"),
            }
        };
        let value = music_json(world);
        Ok((
            vec![json_text(&value), ToolContent::Text(summary.clone())],
            summary,
        ))
    }
}
