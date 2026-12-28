//! Phase 155 : outils MCP de l'électricité.
//!
//! On pose des appareils et on les relie ; courants, échauffements, pannes et chocs suivent les
//! lois d'Ohm et de Kirchhoff, jamais un réglage d'effet.

use se_command::EntityId;
use se_electric::{
    KINDS, Plan, cable_command, describe_circuit, device_command, magnet_command, strike_command,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "electric_device",
    "electric_cable",
    "electric_magnet",
    "electric_strike",
    "electric_state",
];

/// Lignes rendues au plus par `electric_state` avant de se limiter aux totaux.
const MOST: usize = 200;

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1 });
    let name = json!({ "type": "string" });
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let positive = json!({ "type": "number", "exclusiveMinimum": 0 });
    let pole = json!({ "type": "string", "enum": ["+", "-", "out"] });
    vec![
        ToolDef {
            name: "electric_device",
            description: "Crée un appareil électrique visible et prêt à brancher (sans `id`), le règle, ou transforme l'objet `id` en appareil. `kind` : battery (12 V), generator (230 V, 3 kW : le secteur ou un groupe électrogène), lamp, motor (entraîne la charnière motorisée de l'objet, voir `add_joint`), heater (chauffe l'objet ou la cuve qui le porte), resistor, appliance (télévision, ordinateur), switch, fuse, breaker, transformer, electromagnet, socket (dérivation). Réglages du genre : `volts`, `watts` ; battery : `watt_hours`, `charge` (0 à 1), `rechargeable`, `ohms` ; generator : `on`, `earthed` ; lamp : `lamp` = led ou filament ; motor : `rpm`, `load` (part de la charge prévue), `blocked` ; resistor : `ohms` ; switch et breaker : `closed` ; fuse et breaker : `amps` ; breaker : `differential` (mA, 30 protège les personnes) ; transformer : `primary`, `secondary` ; electromagnet : `turns`, `pole` (cm²). `sealed` : étanche ; `repair` : change le fusible, réarme le disjoncteur, remplace un appareil grillé. Reliez ensuite avec `electric_cable`. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "name": name,
                    "position": vec3,
                    "kind": { "type": "string", "enum": KINDS },
                    "sealed": { "type": "boolean" },
                    "repair": { "type": "boolean" },
                    "volts": positive,
                    "watts": positive,
                    "watt_hours": positive,
                    "charge": { "type": "number", "minimum": 0, "maximum": 1 },
                    "rechargeable": { "type": "boolean" },
                    "ohms": positive,
                    "on": { "type": "boolean" },
                    "earthed": { "type": "boolean" },
                    "lamp": { "type": "string", "enum": ["led", "filament"] },
                    "rpm": positive,
                    "load": { "type": "number", "minimum": 0 },
                    "blocked": { "type": "boolean" },
                    "closed": { "type": "boolean" },
                    "amps": positive,
                    "differential": { "type": ["number", "null"] },
                    "primary": positive,
                    "secondary": positive,
                    "turns": positive,
                    "pole": positive
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "electric_cable",
            description: "Relie deux appareils, ou un appareil et un objet en métal (clôture, rail). Un câble a deux fils par défaut (aller et retour) : un seul appel branche une lampe. `from` et `to` : identifiants ; `from_pole` / `to_pole` : borne (`+`, `-`, `out` ; par défaut la sortie d'un interrupteur, fusible, disjoncteur ou transformateur, sinon `+`) ; `wires` 1 : fil simple d'une borne à l'autre. `section` en mm² (1,5 pour l'éclairage, 2,5 pour des prises, 6 pour une plaque) : trop fine, la gaine fond, les fils se touchent et le feu peut prendre. `material` : cuivre par défaut, tout métal de `matter_list` ; `length` : sinon la distance ; `path` : points de passage ; `insulated: false` : fil nu, dangereux à toucher ; `cut` : coupe ou rebranche. `flexible: true` : cordon souple qui casse s'il est trop court ou si un appareil tire dessus ; ses brins (`strands`, 20 par mm² par défaut) lâchent un à un dès 10 % d'allongement, tous à 20 %, plus tôt après des tractions répétées ; là où il en manque (`broken`, à la sortie de `from`), il chauffe, puis peut fondre et mettre le feu. Sans `length`, il a 10 % de mou. `electric_state` donne brins cassés, allongement et force. `repair` : remplace par un câble neuf. Avec `id`, règle un câble posé. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "name": name,
                    "from": id,
                    "to": id,
                    "from_pole": pole,
                    "to_pole": pole,
                    "material": { "type": "string" },
                    "section": positive,
                    "wires": { "type": "integer", "minimum": 1, "maximum": 2 },
                    "length": positive,
                    "path": { "type": "array", "items": vec3, "maxItems": 256 },
                    "insulated": { "type": "boolean" },
                    "cut": { "type": "boolean" },
                    "flexible": { "type": "boolean" },
                    "strands": { "type": "integer", "minimum": 0, "maximum": 5000 },
                    "broken": { "type": "integer", "minimum": 0, "maximum": 5000 },
                    "repair": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "electric_magnet",
            description: "Crée un aimant permanent (sans `id`) ou aimante l'objet `id`. Il tire le fer, la fonte et l'acier (pas l'inox 304, l'aluminium ni le cuivre) et les autres aimants selon leurs pôles ; son nord est vers le haut de l'objet. `tesla` : 0,4 pour une ferrite, 1,3 pour un néodyme ; `size` : diamètre et épaisseur en mètres. Pour couper la force, prenez plutôt un `electromagnet` avec `electric_device`. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "name": name,
                    "position": vec3,
                    "tesla": { "type": "number", "exclusiveMinimum": 0, "maximum": 1.6 },
                    "size": { "type": "array", "items": positive, "minItems": 2, "maxItems": 2 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "electric_strike",
            description: "Fait tomber la foudre autour de `position` : elle frappe ce qui dépasse le plus, allume ce qui brûle, blesse les personnes proches et grille les appareils branchés sur ce qu'elle touche. `kiloamps` : courant (30 par défaut, le coup courant ; 200 : rare). Le résultat est dans `last_strike` de `electric_state` après un `step`.",
            schema: object(
                json!({ "position": vec3, "kiloamps": positive }),
                &["position"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "electric_state",
            description: "Multimètre : pour chaque appareil et chaque câble (ou `id` et ce qui y est relié), tension (V), courant (A), puissance (W, négative : fournie), niveau (`level` : lumière, vitesse ou charge, 0 à 1), température (°C) et panne avec sa raison (`why`) ; totaux fournis, reçus et perdus dans les câbles ; personnes électrisées ; dernier coup de foudre ; branchements impossibles (`problems`). Au-delà de 200 lignes, seuls les totaux et les pannes sont rendus : précisez `id`.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn request<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    fn run_electric(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let out = json!({ "id": plan.id, "done": plan.summary });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_electric(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        // Lit l'échelle de lumière du projet : une lampe neuve la suit.
        self.real_light();
        let world = &mut self.engine.world;
        let plan = match tool {
            "electric_device" => request(args).and_then(|r| device_command(world, &r)),
            "electric_cable" => request(args).and_then(|r| cable_command(world, &r)),
            "electric_magnet" => request(args).and_then(|r| magnet_command(world, &r)),
            "electric_strike" => request(args).and_then(|r| strike_command(world, &r)),
            "electric_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let state = describe_circuit(world, id, MOST);
                let faults = state["faults"].as_array().map_or(0, Vec::len);
                let summary = format!(
                    "{} appareil(s), {} câble(s), {faults} panne(s)",
                    state["total"]["devices"], state["total"]["cables"]
                );
                return Some(Ok((vec![json_text(&state)], summary)));
            }
            _ => return None,
        };
        Some(plan.and_then(|plan| self.run_electric(client, tool, plan)))
    }
}
