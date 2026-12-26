//! Phase 206 : outils MCP de l'usure (rouille, poussière, boue, rayures).
//!
//! On raconte ce que l'objet a vécu ; l'état se calcule d'après des lois mesurées, puis continue
//! d'évoluer pendant le jeu.

use std::fs::File;
use std::io::BufReader;

use glam::Vec3;
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d, WearPlace};
use se_wear::authoring::{Plan, Side};
use se_wear::clean::Method;
use se_wear::request;
use se_wear::scratch::Tool;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "wear_age",
    "wear_scratch",
    "wear_clean",
    "wear_dirty",
    "wear_state",
    "wear_settings",
    "wear_trial",
];

/// Taille des images avant et après.
const PICTURE: [u32; 2] = [800, 500];

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1 });
    let ids = json!({ "type": "array", "items": { "type": "integer", "minimum": 1 } });
    let radius = json!({ "type": "number", "minimum": 0, "maximum": 1000 });
    let pictures = json!({ "type": "boolean" });
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let places = WearPlace::ALL.iter().map(|p| p.name()).collect::<Vec<_>>();
    vec![
        ToolDef {
            name: "wear_age",
            description: "Vieillit un objet, un véhicule ou un bâtiment et tout ce qui y est attaché : rouille, bois grisé, peinture qui cloque, poussière, au bon endroit (creux, bas de caisse, dessus). Le plus simple : `text`, une phrase comme « abandonnée depuis vingt ans au bord de la mer », « vieille et couverte de boue ». Sinon `years`, `place` (air du lieu), `shelter` (open, roof, indoor ; deviné sinon) et `scratches`. `radius` vieillit aussi ce qui se trouve à moins de tant de mètres (une grange faite de plusieurs objets). Renvoie l'état avant et après (part rouillée, perte en µm d'après la norme ISO 9223, résistance restante) et, si le rendu est disponible, une image avant et une après (`pictures: false` pour s'en passer). Une tôle rouillée résiste moins aux chocs. Pour créer une voiture déjà vieille : vehicle_design avec « une vieille voiture rouillée ». Annulable.",
            schema: object(
                json!({
                    "id": id, "ids": ids, "radius": radius,
                    "text": { "type": "string" },
                    "years": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "place": { "type": "string", "enum": places },
                    "shelter": { "type": "string", "enum": ["open", "roof", "indoor"] },
                    "scratches": { "type": "integer", "minimum": 0, "maximum": se_ecs::MAX_SCRATCHES },
                    "pictures": pictures
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "wear_scratch",
            description: "Raye un objet avec un `tool` (key, coin, nail, knife, stone, diamond) ou une `hardness_mpa`, appuyé de `force` newtons (20 par défaut). Où : un `side` de l'objet (left, right, front, rear, top, bottom ; l'avant est vers −Z), à `height` (0 en bas, 1 en haut) sur `length` mètres, ou `from` et `to` [x, y, z] dans le monde. La dureté décide : une clé raye la peinture et l'aluminium, pas le verre ; `mark` vaut null si rien ne marque. Une rayure qui traverse la peinture rouille ensuite. En jeu, les chocs et les frottements rayent tout seuls. Tous les joueurs voient la même rayure. Annulable.",
            schema: object(
                json!({
                    "id": id, "ids": ids,
                    "tool": { "type": "string", "enum": Tool::ALL.map(Tool::name) },
                    "hardness_mpa": { "type": "number", "minimum": 1, "maximum": 100_000 },
                    "force": { "type": "number", "minimum": 0.1, "maximum": 1000 },
                    "side": { "type": "string", "enum": Side::ALL.map(Side::name) },
                    "height": { "type": "number", "minimum": 0, "maximum": 1 },
                    "length": { "type": "number", "minimum": 0.01, "maximum": 50 },
                    "from": vec3, "to": vec3,
                    "pictures": pictures
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "wear_clean",
            description: "Nettoie ou remet en état : `jet` (défaut, enlève poussière et boue), `rain` (une averse, surtout le dessus), `cloth` (chiffon : la poussière), `sand` (ponce rouille, rayures et peinture), `paint` (ponce puis repeint : l'objet est comme neuf). En jeu, la pluie et les jets d'eau (heat_spray) lavent tout seuls. Annulable.",
            schema: object(
                json!({
                    "id": id, "ids": ids, "radius": radius,
                    "method": { "type": "string", "enum": Method::ALL.map(Method::name) },
                    "pictures": pictures
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "wear_dirty",
            description: "Salit un objet : `with` vaut `mud` (boue, surtout en bas et dessous ; 400 g/m² par défaut) ou `dust` (poussière, surtout dessus ; 15 g/m²), `amount` en g/m². En jeu, rouler dans la boue ou sur la terre salit tout seul. Annulable.",
            schema: object(
                json!({
                    "id": id, "ids": ids, "radius": radius,
                    "with": { "type": "string", "enum": ["mud", "dust"] },
                    "amount": { "type": "number", "minimum": 0, "maximum": 5000 },
                    "pictures": pictures
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "wear_state",
            description: "Usure d'un objet `id` (et de ce qui y est attaché), ou de tous les objets usés : peinture perdue, part rouillée, perte de matière (µm), poussière et boue (g/m²), rayures, résistance restante, lieu et abri ; `time_runs` dit si le calendrier avance (set_sky ou les saisons le font tourner).",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "wear_settings",
            description: "Réglages de l'usure de toute la scène : `on` (vrai par défaut ; faux : plus rien ne s'use), `speed` (1 = réelle, 365 = un an par jour de jeu), `place` (air du lieu ; `auto` : bord de mer près d'un océan, campagne sinon), `effects` (pièces affaiblies, vitres et phares ternis). Sans argument, renvoie les réglages. Annulable.",
            schema: object(
                json!({
                    "on": { "type": "boolean" },
                    "speed": { "type": "number", "minimum": 0, "maximum": 100_000 },
                    "place": { "type": "string", "enum": places },
                    "effects": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "wear_trial",
            description: "Essai de corrosion mesuré, sans rien changer à la scène : perte d'un métal nu `material` (steel par défaut, zinc, copper, aluminium) après 1, 5, 10, 20 et 50 ans dans chaque lieu, d'après ISO 9223 et 9224, tenue d'une peinture de voiture, et écart entre une usure vécue jour après jour et la même rattrapée d'un coup.",
            schema: object(json!({ "material": { "type": "string" } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

impl ToolContext<'_> {
    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_wear(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "wear_age" | "wear_scratch" | "wear_clean" | "wear_dirty" => {
                self.wear_act(client, tool, args)
            }
            "wear_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                request::describe(&mut self.engine.world, id).map(|state| {
                    let n = state["objects"].as_array().map_or(0, Vec::len);
                    (vec![json_text(&state)], format!("{n} objet(s) usé(s)"))
                })
            }
            "wear_settings" => self.wear_settings(client, args),
            "wear_trial" => {
                let material = args.get("material").and_then(Value::as_str);
                request::trial(&self.engine.world, material)
                    .map(|t| (vec![json_text(&t)], "essai de corrosion".to_owned()))
            }
            _ => return None,
        })
    }

    fn wear_settings(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let asked = Value::Object(args.clone());
        let (command, settings) = request::settings(&mut self.engine.world, asked)?;
        if let Some(command) = command {
            self.execute(client, "wear_settings", command)?;
        }
        let summary = format!(
            "usure {}, vitesse {}",
            if settings.on { "active" } else { "arrêtée" },
            settings.speed
        );
        Ok((vec![json_text(&json!(settings))], summary))
    }

    fn wear_act(&mut self, client: &str, tool: &str, args: &Map<String, Value>) -> Out {
        let mut asked = args.clone();
        let pictures = asked.remove("pictures").and_then(|v| v.as_bool()) != Some(false);
        let root = self.assets_root.to_owned();
        let measure = move |world: &World, entity: Entity| -> Option<(Vec3, Vec3)> {
            let model = &world.get::<Model3d>(entity)?.model;
            let file = File::open(safe_path(&root, model, "glb").ok()?).ok()?;
            let header = se_core::glb_objects::glb_header(BufReader::new(file))?;
            se_core::glb_objects::glb_objects(&header)
                .into_iter()
                .map(|o| (o.low, o.high))
                .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
        };
        let act = tool.strip_prefix("wear_").unwrap_or(tool);
        let plan = request::plan(&mut self.engine.world, act, Value::Object(asked), &measure)?;
        // Une image ratée n'empêche pas de vieillir l'objet.
        let view = (pictures && self.screenshot.is_some())
            .then(|| view_of(&mut self.engine.world, &plan, &measure))
            .flatten();
        let shoot = |s: &mut Self| view.as_ref().and_then(|v| s.capture_png(v).ok());
        let before = shoot(self);
        self.execute(client, tool, plan.command.clone())?;
        let after = shoot(self);
        let mut out = request::outcome(&plan);
        let mut content = Vec::new();
        if let (Some(before), Some(after)) = (before, after) {
            out["pictures"] = json!("la première avant, la seconde après");
            content.extend([ToolContent::Png(before), ToolContent::Png(after)]);
        }
        content.insert(0, json_text(&out));
        let n = plan.changes.iter().filter(|c| c.before != c.after).count();
        let summary = match plan.changes.first() {
            Some(c) if n == 1 && plan.changes.len() == 1 => format!(
                "« {} » : {:.0} % rouillé ou terni, {} rayure(s), résistance {:.0} %",
                c.name,
                c.after.tarnished * 100.0,
                c.after.scratches,
                c.after.strength * 100.0
            ),
            _ if n == 0 => "rien n'a marqué".to_owned(),
            _ => format!("{n} objet(s) changé(s)"),
        };
        Ok((content, summary))
    }
}

/// Mesure la boîte d'un modèle : coins bas et haut, dans son repère.
type Measure<'a> = dyn Fn(&World, Entity) -> Option<(Vec3, Vec3)> + 'a;

/// Point de vue qui cadre tout ce que `plan` change, de trois quarts et un peu d'en haut.
fn view_of(world: &mut World, plan: &Plan, measure: &Measure<'_>) -> Option<Map<String, Value>> {
    let show = |eye: Vec3, center: Vec3| {
        let mut view = Map::new();
        view.insert("eye".into(), json!(eye.to_array()));
        view.insert("look_at".into(), json!(center.to_array()));
        view.insert("width".into(), PICTURE[0].into());
        view.insert("height".into(), PICTURE[1].into());
        view
    };
    // Une rayure fait moins d'un millimètre : elle se regarde de très près, un peu de biais.
    if let Some([from, to, out]) = plan.changes.iter().find_map(|c| c.trace) {
        let center = (from + to) * 0.5;
        let far = (from.distance(to) * 0.9).clamp(0.2, 0.3);
        let aside = (to - from).normalize_or_zero() * 0.35 + Vec3::Y * 0.2;
        return Some(show(
            center + (out + aside).normalize_or(Vec3::Y) * far,
            center,
        ));
    }
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for change in &plan.changes {
        let entity = se_ecs::find_entity(world, change.id)?;
        let Some((a, b)) =
            se_wear::object::bounds(world, entity).or_else(|| measure(world, entity))
        else {
            continue;
        };
        let t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        for i in 0..8 {
            let pick = |bit: usize, a: f32, b: f32| if i & bit == 0 { a } else { b };
            let corner = Vec3::new(pick(1, a.x, b.x), pick(2, a.y, b.y), pick(4, a.z, b.z));
            let at = t.translation + t.quat() * (corner * t.scale);
            low = low.min(at);
            high = high.max(at);
        }
    }
    if !low.is_finite() || !high.is_finite() {
        return None;
    }
    let center = (low + high) * 0.5;
    let far = ((high - low).length() * 0.5).max(0.3) * 2.2;
    // Devant à gauche : le côté rayé par défaut est à gauche.
    let eye = center + Vec3::new(-0.72, 0.36, -0.6).normalize() * far;
    Some(show(eye.with_y(eye.y.max(low.y + 0.3)), center))
}
