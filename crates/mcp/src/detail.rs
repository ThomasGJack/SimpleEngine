//! Phase 184 : outils MCP du budget de temps et du détail variable.
//!
//! « Garde la physique sous 3 ms » se dit `{system: "physics", ms: 3}` ; la réponse donne ce qui a
//! été allégé et l'erreur que cela coûte.

use se_detail::{Detail, DetailRequest, DetailView, describe, settings_command, settle};
use serde_json::{Map, Value, json};

use crate::destruction::request;
use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["detail_state", "detail_settings", "detail_show"];

/// Zones listées au plus, les plus chères d'abord.
const MAX_ZONES: usize = 200;

pub(crate) fn defs() -> Vec<ToolDef> {
    let ms = |text: &str| json!({ "type": "number", "minimum": 0, "maximum": 1000, "description": text });
    vec![
        ToolDef {
            name: "detail_state",
            description: "Où passe le temps des simulations à détail variable, et ce qui a été allégé faute de temps. Pour chaque système : `zones`, `by_level` (zones du plus grossier au plus fin), `planned_ms`, `measured_ms`, `full_ms` (coût du calcul complet), `worst_error` (1 = un pixel, ou le seuil physique que personne ne remarque). `eased` dit en une phrase ce qui est allégé et l'erreur que cela coûte ; `missed`, les limites que même le calcul le plus grossier dépasse. `zones: true` ajoute la liste des zones (place, niveau, erreur, coût), les plus chères d'abord, 200 au plus. Une scène à l'arrêt n'a pas de zone : lancer la partie d'abord.",
            schema: object(json!({ "zones": { "type": "boolean" } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "detail_settings",
            description: "Budget de temps de la scène, partagé entre toutes les simulations ; la réponse dit ce qui est allégé pour le tenir et l'erreur que cela coûte. « Garde la physique sous 3 ms » : `system: \"physics\"`, `ms: 3` (un système ou une famille, voir `detail_state`). `frame_ms` : temps d'une image (sans lui, la cadence de l'écran) ; `game_ms` : temps des règles du jeu par tick, compté sur la machine de référence, pour que le résultat reste le même partout. 0 retire une limite. `everything: true` calcule tout au plus fin, pour comparer à la référence. Annulable.",
            schema: object(
                json!({
                    "frame_ms": ms("Temps d'une image, en ms"),
                    "game_ms": ms("Temps des règles du jeu par tick, en ms de référence"),
                    "system": { "type": "string", "description": "Système ou famille visé par `ms`" },
                    "ms": ms("Temps au plus de `system`"),
                    "everything": { "type": "boolean", "description": "Tout calculer au plus fin" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "detail_show",
            description: "Dessine la boîte de chaque zone à détail variable par-dessus l'image, ou les cache : bleu au plus grossier, vert au plus fin, rouge ce qui est allégé faute de temps. Prendre ensuite un `screenshot`. Sans `on` : bascule. Ne change rien à la scène.",
            schema: object(
                json!({ "on": { "type": "boolean", "description": "true : montrer, false : cacher" } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn sentence(state: &Value) -> String {
    let lines = |key: &str| {
        let lines = state[key].as_array().into_iter().flatten();
        lines.filter_map(Value::as_str).collect::<Vec<_>>()
    };
    let mut parts = lines("eased");
    if parts.is_empty() {
        parts.push("rien d'allégé");
    }
    let missed = lines("missed");
    if !missed.is_empty() {
        parts.push("limite impossible à tenir");
        parts.extend(missed);
    }
    parts.join(" ; ")
}

impl ToolContext<'_> {
    fn detail_settings(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let asked: DetailRequest = request(args)?;
        let plan = settings_command(&mut self.engine.world, asked)?;
        self.execute(client, "detail_settings", plan.command)?;
        let mut state = settle(&mut self.engine.world);
        state["id"] = json!(plan.id);
        state["summary"] = json!(plan.summary);
        let empty = state["systems"]
            .as_array()
            .is_none_or(|all| all.iter().all(|s| s["zones"] == json!(0)));
        if empty {
            state["note"] = json!(
                "aucune zone à calculer pour l'instant : la limite s'appliquera dès que la partie tournera"
            );
        }
        let summary = format!("{} ; {}", plan.summary, sentence(&state));
        Ok((vec![json_text(&state)], summary))
    }

    fn detail_state(&mut self, args: &Map<String, Value>) -> Out {
        let mut state = describe(&self.engine.world);
        if args.get("zones").and_then(Value::as_bool) == Some(true) {
            let mut marks = self
                .engine
                .world
                .get_resource::<Detail>()
                .map(Detail::marks)
                .unwrap_or_default();
            marks.sort_by(|a, b| b.ms.total_cmp(&a.ms));
            state["zones_total"] = json!(marks.len());
            marks.truncate(MAX_ZONES);
            state["zones"] = json!(marks);
        }
        let summary = sentence(&state);
        Ok((vec![json_text(&state)], summary))
    }

    fn detail_show(&mut self, args: &Map<String, Value>) -> Out {
        let on = match args.get("on").filter(|v| !v.is_null()) {
            Some(v) => v
                .as_bool()
                .ok_or("argument « on » invalide : true ou false attendu")?,
            None => !DetailView::is_on(&self.engine.world),
        };
        self.engine.world.insert_resource(DetailView(on));
        let what = if on { "affichées" } else { "cachées" };
        Ok((
            vec![json_text(&json!({ "on": on }))],
            format!("zones de détail {what}"),
        ))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_detail(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "detail_state" => self.detail_state(args),
            "detail_settings" => self.detail_settings(client, args),
            "detail_show" => self.detail_show(args),
            _ => return None,
        })
    }
}
