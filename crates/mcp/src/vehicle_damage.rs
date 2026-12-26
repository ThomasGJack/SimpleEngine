//! Casse des voitures par MCP : `vehicle_damage` lit la carrosserie, `vehicle_damage_settings`
//! règle sa tenue, `vehicle_crash` frappe pour essai, `vehicle_black_box` rend les mesures des
//! chocs. `vehicle_repair` redresse la tôle.

use glam::{Quat, Vec3};
use se_command::EntityId;
use se_vehicle::damage::black_box::CURVE_STEP_MS;
use se_vehicle::damage::tools::{
    CrashWish, News, SIDES, black_box, crash_command, report, shell_command, tell,
};
use se_vehicle::damage::trials::Trial;
use se_vehicle::seats::vehicle_of;
use se_vehicle::{EngineTrouble, damage::Role};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_entity, leak, rounded, to_value};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Définitions des outils.
#[must_use]
pub fn damage_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let sides = SIDES.map(|s| s.0);
    vec![
        ToolDef {
            name: "vehicle_damage",
            description: "État de la carrosserie du véhicule `id` : enfoncements (`dents` : face et profondeur en cm), vitres et feux cassés (`broken`), pièces qui pendent (`hanging`), pièces tombées (`fallen`) et celles encore au sol (`on_ground`), moteur (none, smoke, fire, burnt), effet sur la conduite en % (`driving_percent`), pièces que le modèle nomme (`known_parts` ; vide : un seul bloc, qui se plie sans perdre de pièce) et réglages (`shell`). `unbreakable` dit pourquoi un véhicule ne se casse pas.",
            schema: object(
                json!({ "id": { "type": "integer", "minimum": 1 } }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "vehicle_damage_settings",
            description: "Règle la casse du véhicule `id`, ou de tous les véhicules de la scène sans `id`. `enabled` : il se déforme ; `material` : matière de la carrosserie (steel, aluminium_alloy, titanium_grade_5… voir matter_list), sa limite élastique donne la raideur ; `stiffness` : 1 voiture de série, 3 blindée, 0,3 tôle de cinéma ; `hold` : tenue des pièces, 2 deux fois plus dures à arracher ; `glass` : vitres et feux cassables ; `fire` : le moteur peut fumer et brûler ; `fire_seconds` : durée du feu ; `debris_seconds` : temps que les pièces tombées restent au sol. Les réglages absents ne changent pas. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "enabled": { "type": "boolean" },
                    "material": { "type": "string" },
                    "stiffness": { "type": "number", "minimum": 0.05, "maximum": 50 },
                    "hold": { "type": "number", "minimum": 0.05, "maximum": 50 },
                    "glass": { "type": "boolean" },
                    "fire": { "type": "boolean" },
                    "fire_seconds": { "type": "number", "minimum": 0, "maximum": 3600 },
                    "debris_seconds": { "type": "number", "minimum": 0, "maximum": 3600 }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "vehicle_crash",
            description: leak(format!(
                "Frappe le véhicule `id` pour essai, sans le conduire ni le déplacer, avec la loi des vrais chocs, et dit ce qui a cassé. `side` : {} (défaut front) ; ou `point` frappé et `direction` de la poussée, dans le repère du véhicule (x à droite, y en haut, −z devant). `speed_kmh` : vitesse contre un obstacle fixe (défaut 50), ou `energy_kj` : énergie absorbée par la tôle. `width` : largeur de l'obstacle en mètres (4 un mur, défaut ; 0.3 un poteau, qui enfonce plus). `trial`, à la place de tout le reste : essai normalisé sur une voiture neuve ({}), dont le tableau compare la voiture à de vrais essais (valeur, attendu, bornes, `ok`). `black_box` : ce que la voiture a mesuré (vehicle_black_box pour les courbes). `picture` : joindre une image de la voiture après le choc (défaut true si l'éditeur ou le jeu a un rendu). La conduite s'abîme aussi. Régler avec vehicle_damage_settings, réparer avec vehicle_repair. Annulable.",
                sides.join(", "),
                Trial::ALL
                    .map(|t| format!("{} : {}", t.name(), t.about()))
                    .join(" ; ")
            )),
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "side": { "type": "string", "enum": sides },
                    "point": vec3,
                    "direction": vec3,
                    "speed_kmh": { "type": "number", "minimum": 1, "maximum": 400 },
                    "energy_kj": { "type": "number", "minimum": 0.1 },
                    "width": { "type": "number", "minimum": 0.05, "maximum": 20 },
                    "trial": { "type": "string", "enum": Trial::ALL.map(Trial::name) },
                    "picture": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "vehicle_black_box",
            description: "Boîte noire du véhicule `id` : ses quatre derniers chocs, vrais ou d'essai, le plus violent toujours gardé. Pour chacun : vitesse d'approche et changement de vitesse (km/h), pic de décélération (g) et son moment (ms), durée de l'impulsion, moment de l'arrêt, rebond, force (kN), enfoncement le plus grand puis restant (cm), énergie perdue et sa part dans la tôle, les pièces et le frottement (kJ). `curves` : ajoute la décélération et l'enfoncement tous les 2 ms. Vide après une réparation complète.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "curves": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Enlève les courbes, longues à lire.
fn without_curves(shock: &mut Value) {
    if let Some(shock) = shock.as_object_mut() {
        shock.remove("decel_g");
        shock.remove("crush_cm");
    }
}

fn names(roles: &[Role]) -> String {
    let names: Vec<&str> = roles.iter().map(|r| r.name()).collect();
    names.join(", ")
}

/// Ce qui a cassé, en une phrase.
fn told(news: &News) -> String {
    let mut parts = Vec::new();
    for (what, roles) in [
        ("cassé", &news.broken),
        ("pend", &news.hanging),
        ("tombé", &news.fallen),
    ] {
        if !roles.is_empty() {
            parts.push(format!("{what} : {}", names(roles)));
        }
    }
    match news.engine {
        EngineTrouble::None => {}
        EngineTrouble::Smoke => parts.push("le moteur fume".into()),
        EngineTrouble::Fire => parts.push("le moteur brûle".into()),
        EngineTrouble::Burnt => parts.push("le moteur a brûlé".into()),
    }
    if parts.is_empty() {
        "aucune pièce cassée".into()
    } else {
        parts.join(" ; ")
    }
}

impl ToolContext<'_> {
    pub(crate) fn vehicle_damage(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let body = report(&mut self.engine.world, id)?;
        let summary = if body.intact {
            format!("véhicule {id} : carrosserie intacte")
        } else {
            format!(
                "véhicule {id} : {} enfoncements, {} pièces tombées",
                body.dents.len(),
                body.fallen.len()
            )
        };
        let mut value = rounded(to_value(&body)?);
        value["id"] = json!(id.0);
        Ok((vec![json_text(&value)], summary))
    }

    pub(crate) fn vehicle_damage_settings(
        &mut self,
        client: &str,
        args: &Map<String, Value>,
    ) -> Out {
        let id = match args.get("id") {
            Some(_) => Some(arg_entity(args, "id")?),
            None => None,
        };
        let mut patch = args.clone();
        patch.remove("id");
        let (command, done) = shell_command(&mut self.engine.world, id, &patch)?;
        let out = self.execute(client, "vehicle_damage_settings", command)?;
        let rows = done
            .iter()
            .take(100)
            .map(|(id, shell)| Ok(json!({ "id": id.0, "shell": rounded(to_value(shell)?) })))
            .collect::<Result<Vec<_>, String>>()?;
        let value = json!({ "changed": done.len(), "vehicles": rows, "summary": out["summary"] });
        let summary = format!("casse réglée sur {} véhicules", done.len());
        Ok((vec![json_text(&value)], summary))
    }

    pub(crate) fn vehicle_crash(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let mut wish = args.clone();
        wish.remove("id");
        let picture = match wish.remove("picture") {
            None => true,
            Some(Value::Bool(b)) => b,
            Some(other) => return Err(format!("« picture » vaut {other} : true ou false attendu")),
        };
        let wish: CrashWish = serde_json::from_value(Value::Object(wish))
            .map_err(|e| format!("choc demandé : {e}"))?;
        let (command, crash) = crash_command(&mut self.engine.world, id, &wish)?;
        self.execute(client, "vehicle_crash", command)?;
        tell(&mut self.engine.world, id, &crash.news);
        let summary = format!(
            "véhicule {id} frappé à {:.0} km/h, tôle enfoncée de {:.0} cm ; {}",
            crash.speed_kmh,
            crash.depth_cm,
            told(&crash.news)
        );
        let mut value = rounded(to_value(&crash)?);
        value["id"] = json!(id.0);
        value["summary"] = json!(summary);
        without_curves(&mut value["black_box"]);
        let mut content = vec![json_text(&value)];
        if picture && self.screenshot.is_some() {
            content.extend(self.crash_picture(id, crash.face)?);
        }
        Ok((content, summary))
    }

    /// Image de la face `face` du véhicule, de trois quarts.
    fn crash_picture(&mut self, id: EntityId, face: &str) -> Result<Vec<ToolContent>, String> {
        let world = &mut self.engine.world;
        let (_, vehicle, state, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
        let (long, wide) = (vehicle.params.length(), vehicle.params.width());
        let side = match face {
            "rear" => Vec3::new(-0.8, 0.0, 1.0),
            "right" => Vec3::new(1.0, 0.0, -0.5),
            "left" => Vec3::new(-1.0, 0.0, -0.5),
            _ => Vec3::new(-0.8, 0.0, -1.0),
        };
        let turn = Quat::from_rotation_y(state.yaw);
        let eye = state.position + turn * side.normalize() * (long + wide) + Vec3::Y * 0.35 * long;
        let args = json!({ "eye": eye.to_array(), "look_at": state.position.to_array() });
        let args = args.as_object().cloned().unwrap_or_default();
        Ok(self.screenshot(&args)?.0)
    }

    pub(crate) fn vehicle_black_box(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_entity(args, "id")?;
        let shocks = black_box(&mut self.engine.world, id)?;
        let curves = args.get("curves").and_then(Value::as_bool) == Some(true);
        let summary = match shocks.last() {
            None => format!("véhicule {id} : aucun choc noté"),
            Some(s) => format!(
                "véhicule {id} : {} chocs notés ; le dernier à {:.0} km/h, {:.0} g",
                shocks.len(),
                s.speed_kmh,
                s.peak_g
            ),
        };
        let mut rows = Vec::new();
        for shock in &shocks {
            let mut row = rounded(to_value(shock)?);
            if curves {
                row["curve_step_ms"] = json!(CURVE_STEP_MS);
            } else {
                without_curves(&mut row);
            }
            rows.push(row);
        }
        let value = json!({ "id": id.0, "shocks": rows });
        Ok((vec![json_text(&value)], summary))
    }
}
