//! Pneus par MCP : `vehicle_tyres` règle le bruit, la fumée, la poussière et les traces d'un
//! véhicule qui dérape, montre ce que fait chaque roue et mesure le son sol par sol.

use se_audio::{TyreGround, check_skid, demo_skid, write_wav};
use se_command::Command;
use se_race::RaceCar;
use se_vehicle::{TyreEffects, Tyres, WHEEL_LABELS, seats::vehicle_of};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_between, arg_entity, rounded, to_value};
use crate::{Permission, ToolContext, ToolHints};

/// Définitions des outils.
#[must_use]
pub fn tyre_tool_defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "vehicle_tyres",
        description: "Pneus du véhicule `id` quand ils glissent : `sound` (volume du crissement, des graviers, de l'herbe, 0 à 2), `smoke` (fumée de gomme sur sol dur et sec, 0 à 3), `dust` (poussière, cailloux, mottes, brins d'herbe et eau arrachés, 0 à 3), `marks` (traces au sol, 0 à 1). Tout vaut 1 au départ et suit déjà le sol, la charge et la vitesse de glissement de chaque roue : il n'y a rien à régler pour que ça marche. `auto: true` revient à ces valeurs. Sans rien changer, renvoie les réglages, ce que fait chaque roue (sol, glissement en m/s, part de gomme décrochée, chaleur en kW, eau) et, pour chaque sol, les mesures du son d'un dérapage : note du crissement, de combien elle sort du bruit (dB), niveau, clarté. Le sol vient du matériau réel ou de la couche de terrain sous la roue : asphalt, concrete, granite, gravel, earth, grass, sand, snow, ice, wood, steel… `preview` : fichier .wav (dans les assets) d'un dérapage au frein à main sur `ground`, sol mouillé avec `wet` (0 à 1). audio_record enregistre la scène. Annulable.",
        schema: object(
            json!({
                "id": { "type": "integer", "minimum": 1 },
                "sound": { "type": "number", "minimum": 0, "maximum": 2 },
                "smoke": { "type": "number", "minimum": 0, "maximum": 3 },
                "dust": { "type": "number", "minimum": 0, "maximum": 3 },
                "marks": { "type": "number", "minimum": 0, "maximum": 1 },
                "auto": { "type": "boolean" },
                "preview": { "type": "string" },
                "ground": { "type": "string", "enum": TyreGround::ALL.map(|g| g.0) },
                "wet": { "type": "number", "minimum": 0, "maximum": 1 }
            }),
            &["id"],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::SET,
    }]
}

/// Réglages demandés, posés sur `base`.
pub(crate) fn wanted_effects(
    args: &Map<String, Value>,
    base: &TyreEffects,
) -> Result<TyreEffects, String> {
    Ok(TyreEffects {
        sound: arg_between(args, "sound", base.sound, 0.0..=2.0)?,
        smoke: arg_between(args, "smoke", base.smoke, 0.0..=3.0)?,
        dust: arg_between(args, "dust", base.dust, 0.0..=3.0)?,
        marks: arg_between(args, "marks", base.marks, 0.0..=1.0)?,
    })
}

impl ToolContext<'_> {
    pub(crate) fn vehicle_tyres(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let world = &mut self.engine.world;
        let (entity, vehicle, _, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
        let own = world.get::<TyreEffects>(entity).copied();
        let car = world.get::<RaceCar>(entity).cloned();
        let before = own.unwrap_or_default().safe();
        let auto = args.get("auto").and_then(Value::as_bool) == Some(true);
        let change = ["sound", "smoke", "dust", "marks"]
            .iter()
            .any(|k| args.contains_key(*k));
        if auto && change {
            return Err("`auto` ne va pas avec `sound`, `smoke`, `dust` ni `marks`".into());
        }
        let wet = arg_between(args, "wet", 0.0, 0.0..=1.0)?;
        let ground = match args.get("ground").and_then(Value::as_str) {
            None => TyreGround::Asphalt,
            Some(name) => TyreGround::ALL
                .into_iter()
                .find(|g| g.0 == name)
                .map(|g| g.1)
                .ok_or_else(|| {
                    format!(
                        "sol « {name} » inconnu ; sols : {}",
                        TyreGround::ALL.map(|g| g.0).join(", ")
                    )
                })?,
        };
        let effects = if auto {
            TyreEffects::default()
        } else {
            wanted_effects(args, &before)?
        };
        se_vehicle::refresh_tyres(world);
        let wheels: Vec<Value> = world
            .get::<Tyres>(entity)
            .map(|t| {
                (WHEEL_LABELS.iter().zip(&t.wheels))
                    .map(|(name, w)| {
                        json!({
                            "wheel": name,
                            "touches": w.touches,
                            "ground": w.ground().name(),
                            "slide_ms": w.slide.length(),
                            "sliding_percent": w.loose * 100.0,
                            "heat_kw": w.heat() / 1000.0,
                            "wet": w.wet,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Redemander ce qui est déjà réglé ne change rien, et n'est pas une erreur.
        let change = change && own != Some(effects);
        let auto = auto && own.is_some();
        if let Some(car) = car.filter(|c| !c.traffic && (change || auto)) {
            // La voiture d'une course est refaite d'après ses réglages : ils portent les pneus.
            let tyres = if auto {
                json!("auto")
            } else {
                to_value(&effects)?
            };
            let mut race = Map::new();
            race.insert("car".into(), json!(car.slot));
            race.insert("tyres".into(), tyres);
            self.race_cars(client, &race)?;
        } else if change {
            self.execute(
                client,
                "vehicle_tyres",
                Command::SetComponent {
                    id,
                    name: "TyreEffects".into(),
                    value: to_value(&effects)?,
                },
            )?;
        } else if auto {
            self.execute(
                client,
                "vehicle_tyres",
                Command::RemoveComponent {
                    id,
                    name: "TyreEffects".into(),
                },
            )?;
        }
        let checks = TyreGround::ALL
            .into_iter()
            .map(|(name, ground)| {
                let c = check_skid(ground, 7.0, wet);
                json!({
                    "ground": name,
                    "squeals": ground.squeals() && wet < 0.5,
                    "note_hz": c.note.hz,
                    "note_above_noise_db": c.tone_db,
                    "level_db": c.level_db,
                    "brightness_hz": c.brightness_hz,
                })
            })
            .collect::<Vec<_>>();
        let mut value = json!({
            "id": id.0,
            "effects": rounded(to_value(&effects)?),
            "wheels": rounded(wheels.into()),
            "checks": rounded(checks.into()),
        });
        let mut summary = format!(
            "pneus du véhicule {id} : son {}, fumée {}, poussière {}, traces {}",
            effects.sound, effects.smoke, effects.dust, effects.marks
        );
        if let Some(rel) = args.get("preview").and_then(Value::as_str) {
            let path = safe_path(self.assets_root, rel, "wav")?;
            let engine = se_vehicle::engine_sound_of(&vehicle).unwrap_or_default();
            let samples = demo_skid(&engine, ground, wet);
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)
                    .map_err(|e| format!("dossier « {} » : {e}", folder.display()))?;
            }
            write_wav(&path, &[samples.clone(), samples])
                .map_err(|e| format!("écriture de « {rel} » impossible : {e}"))?;
            value["preview"] = json!(rel);
            summary.push_str(&format!(" ; essai dans « {rel} »"));
        }
        Ok((vec![json_text(&value)], summary))
    }
}
