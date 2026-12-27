//! Outil MCP `action_object_add` (phase 141) : pose un objet que le joueur ramasse ou porte.
//! Le geste se voit chez lui dès l'image suivante, puis le serveur confirme.

use glam::Vec3;
use se_action::Pickup;
use se_command::{Command, EntityId};
use se_ecs::query::{Or, With};
use se_xr::Grabbable;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext};
use crate::nav_levels::{box_entity, create, cube_if_missing, position_schema, reply, text_arg};
use crate::populate::arg_f32;
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "action_object_add",
        description: "Pose un objet avec lequel les joueurs agissent (touche E), sans script. `kind` « pickup » (défaut) : il va dans l'inventaire (`item` = id d'un objet du jeu, `count`) et disparaît du sol ; « carry » : on le porte à bout de bras, on le pose ou on le donne à un voisin. `position` [x, y, z] : le bas de l'objet. `size` (m, défaut 0,3), `color` [r, g, b], `model` (.glb, sinon un cube), `reach` (portée en m). En multijoueur, le joueur voit l'effet à l'image suivante et le serveur vérifie (portée, mur, place, objet déjà pris). Portes : nav_door_add. Essai sur le serveur : action_perform, action_probe. Annulable.",
        schema: object(
            json!({
                "position": position_schema(),
                "kind": { "type": "string", "enum": ["pickup", "carry"] },
                "item": { "type": "string" },
                "count": { "type": "integer", "minimum": 1 },
                "size": { "type": "number", "exclusiveMinimum": 0 },
                "color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                "model": { "type": "string" },
                "reach": { "type": "number", "exclusiveMinimum": 0 },
                "name": { "type": "string" }
            }),
            &["position"],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::CHANGE,
    }]
}

impl ToolContext<'_> {
    pub(crate) fn call_action(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        (tool == "action_object_add").then(|| self.action_object_add(client, args))
    }

    fn action_object_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_levels()?;
        se_action::register_action_components(&mut self.engine.registry)
            .map_err(|e| e.to_string())?;
        let base = self.required_position(args, "position")?;
        let size = arg_f32(args, "size", 0.3);
        if !(0.02..=5.0).contains(&size) {
            return Err(format!("« size » = {size} : entre 0,02 et 5 m attendu"));
        }
        let reach = |default: f32| {
            let reach = arg_f32(args, "reach", default);
            if (0.1..=10.0).contains(&reach) {
                Ok(reach)
            } else {
                Err(format!("« reach » = {reach} : entre 0,1 et 10 m attendu"))
            }
        };
        let kind = text_arg(args, "kind", "pickup");
        let (component, value, what) = match kind {
            "pickup" => {
                let item = text_arg(args, "item", "");
                self.known_item(item)?;
                let count = args.get("count").and_then(Value::as_u64).unwrap_or(1);
                let pickup = Pickup {
                    item: item.to_owned(),
                    count: u32::try_from(count)
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or("argument « count » : entier ≥ 1 attendu")?,
                    reach: reach(Pickup::default().reach)?,
                };
                let what = format!("{} × « {item} » à ramasser", pickup.count);
                ("Pickup", json!(pickup), what)
            }
            "carry" => {
                let grab = Grabbable {
                    reach: reach(Grabbable::default().reach)?,
                };
                ("Grabbable", json!(grab), "objet à porter".to_owned())
            }
            other => {
                return Err(format!(
                    "argument « kind » : « pickup » ou « carry » attendu, reçu « {other} »"
                ));
            }
        };
        let tint = match args.get("color").filter(|v| !v.is_null()) {
            None => [0.9, 0.6, 0.2, 1.0],
            Some(v) => {
                let [r, g, b]: [f32; 3] = serde_json::from_value(v.clone())
                    .map_err(|e| format!("argument « color » : [r, g, b] attendu ({e})"))?;
                [r, g, b, 1.0]
            }
        };
        let name = text_arg(
            args,
            "name",
            if kind == "pickup" { "objet" } else { "caisse" },
        );
        let mut components = box_entity(
            name,
            base + Vec3::Y * size * 0.5,
            0.0,
            Vec3::splat(size),
            tint,
        );
        let mut commands = Vec::new();
        match args.get("model").and_then(Value::as_str) {
            None => commands.extend(cube_if_missing(self.assets_root)),
            Some(model) => {
                if !self.assets_root.join(model).is_file() {
                    return Err(format!(
                        "modèle « {model} » introuvable dans {} (search_assets donne les modèles, dans l'éditeur)",
                        self.assets_root.display()
                    ));
                }
                // Un modèle a déjà sa taille et ses pieds à l'origine.
                components.insert("Model3d".into(), json!({ "model": model }));
                components.insert("Transform3d".into(), json!({ "translation": base }));
            }
        }
        components.insert(component.into(), value);
        commands.push(create(components));
        self.execute(
            client,
            "action_object_add",
            Command::Batch {
                label: what.clone(),
                commands,
            },
        )?;
        let world = &mut self.engine.world;
        let id = world
            .query_filtered::<&EntityId, Or<(With<Pickup>, With<Grabbable>)>>()
            .iter(world)
            .map(|id| id.0)
            .max();
        reply(
            &json!({ "id": id, "kind": kind }),
            format!("{what}, posé en {base}"),
        )
    }

    /// Un objet inconnu serait refusé au joueur : l'IA l'apprend tout de suite.
    fn known_item(&self, item: &str) -> Result<(), String> {
        let items = self
            .engine
            .world
            .get_resource::<se_gameplay::GameData>()
            .map(|d| d.items.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        if items.iter().any(|i| i == item) {
            return Ok(());
        }
        Err(if items.is_empty() {
            "argument « item » : aucun objet n'existe dans ce jeu ; en créer un avec \
             data_define_item, ou poser un objet `kind` « carry »"
                .to_owned()
        } else {
            format!("argument « item » : « {item} » inconnu ; objets : {items:?}")
        })
    }
}
