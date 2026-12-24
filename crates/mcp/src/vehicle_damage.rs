//! Casse des voitures par MCP : `vehicle_damage` lit la carrosserie, `vehicle_damage_settings`
//! règle sa tenue, `vehicle_crash` frappe pour essai. `vehicle_repair` redresse la tôle.

use se_vehicle::damage::tools::{
    CrashWish, News, SIDES, crash_command, report, shell_command, tell,
};
use se_vehicle::{EngineTrouble, damage::Role};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_entity, leak, rounded, to_value};
use crate::{Permission, ToolContext, ToolHints};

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
                "Frappe le véhicule `id` pour essai, sans le conduire ni le déplacer, avec la loi des vrais chocs, et dit ce qui a cassé. `side` : {} (défaut front) ; ou `point` frappé et `direction` de la poussée, dans le repère du véhicule (x à droite, y en haut, −z devant). `speed_kmh` : vitesse contre un obstacle fixe (défaut 50), ou `energy_kj` : énergie absorbée par la tôle. `width` : largeur de l'obstacle en mètres (4 un mur, défaut ; 0.3 un poteau, qui enfonce plus). La conduite s'abîme aussi. Régler avec vehicle_damage_settings, réparer avec vehicle_repair. Annulable.",
                sides.join(", ")
            )),
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "side": { "type": "string", "enum": sides },
                    "point": vec3,
                    "direction": vec3,
                    "speed_kmh": { "type": "number", "minimum": 1, "maximum": 400 },
                    "energy_kj": { "type": "number", "minimum": 0.1 },
                    "width": { "type": "number", "minimum": 0.05, "maximum": 20 }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
    ]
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
        Ok((vec![json_text(&value)], summary))
    }
}
