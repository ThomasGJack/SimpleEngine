//! Outils MCP des mini vies livrées dans le jeu (phase 69) : `brain_bench` (banc d'essai
//! de la machine), `brain_learning_status`, `brain_learning_set` et `brain_learning_reset`
//! (apprentissage pendant la partie, borné, retour au cerveau gelé en un clic).

use se_brain::bench::{BenchOptions, run_bench};
use se_brain::online::{OnlineLearning, OnlineState, install_online_learning, revert_to_frozen};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "brain_bench",
            description: "Banc d'essai de cette machine pour les mini vies : simule `npcs` mini vies (défaut 200 ; cerveau `brain` ou cerveau intégré, navigation, besoins) pendant `ticks` ticks (défaut 200) sur `threads` fils, mesure la vitesse des modèles de dialogue `petit_model` / `micro_model` (chemins .setalk, facultatifs), détecte une machine faible (cœurs, mémoire) et recommande : nombre de mini vies tenables, niveau de dialogue (petit, micro ou écrit). Lecture seule.",
            schema: object(
                json!({
                    "npcs": { "type": "integer", "minimum": 1, "maximum": 5000 },
                    "ticks": { "type": "integer", "minimum": 1, "maximum": 2000 },
                    "threads": { "type": "integer", "minimum": 1, "maximum": 64 },
                    "batch": { "type": "integer", "minimum": 1, "maximum": 1024, "description": "PNJ calculés ensemble (inférence groupée, défaut 1 ; utile pour les gros réseaux)" },
                    "brain": { "type": "string" },
                    "petit_model": { "type": "string" },
                    "micro_model": { "type": "string" }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "brain_learning_status",
            description: "État de l'apprentissage des mini IA Instinct pendant la partie : réglages (actif, cerveaux autorisés, budget CPU, écart maximal), pause éventuelle (budget dépassé, retour automatique), et pour chaque cerveau : fenêtres jouées, écart au cerveau gelé, satisfaction des groupes « plus » et « moins ». Lecture seule.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "brain_learning_set",
            description: "Règle l'apprentissage pendant la partie (désactivé par défaut) : `enabled`, `brains` (chemins .sebrain autorisés ; aucun autre n'apprend), `cpu_budget_ms` (budget moyen par tick, pause au-delà), `max_change` (écart maximal des poids au cerveau gelé, ex. 0.15), `window_s` (durée d'un essai). Les PNJ doivent avoir le composant Living (ressource mini-vie). Le fichier .sebrain n'est jamais modifié. Annuler : brain_learning_reset.",
            schema: object(
                json!({
                    "enabled": { "type": "boolean" },
                    "brains": { "type": "array", "items": { "type": "string" } },
                    "cpu_budget_ms": { "type": "number", "exclusiveMinimum": 0 },
                    "max_change": { "type": "number", "minimum": 0, "maximum": 1 },
                    "window_s": { "type": "number", "minimum": 1 }
                }),
                &["enabled"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "brain_learning_reset",
            description: "Retour au cerveau gelé en un clic : tous les PNJ reprennent le fichier .sebrain, ce qui a été appris pendant la partie est oublié et l'apprentissage reprend de zéro s'il reste actif (le désactiver avec brain_learning_set enabled=false). Renvoie le nombre de PNJ remis.",
            schema: object(json!({}), &[]),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn usize_arg(args: &Map<String, Value>, k: &str, default: usize) -> usize {
    args.get(k)
        .and_then(Value::as_u64)
        .map_or(default, |v| v as usize)
}

fn str_arg(args: &Map<String, Value>, k: &str) -> String {
    args.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

impl ToolContext<'_> {
    fn brain_bench(&mut self, args: &Map<String, Value>) -> Out {
        let opts = BenchOptions {
            npcs: usize_arg(args, "npcs", 200),
            ticks: usize_arg(args, "ticks", 200) as u64,
            threads: usize_arg(args, "threads", 1),
            batch: usize_arg(args, "batch", 1),
            root: self.assets_root.to_path_buf(),
            brain: str_arg(args, "brain"),
            petit_model: str_arg(args, "petit_model"),
            micro_model: str_arg(args, "micro_model"),
        };
        let r = run_bench(&opts)?;
        let summary = format!(
            "{} mini vies : {:.2} ms par tick, ≈ {} tenables, dialogues « {} »",
            r.npcs,
            r.tick_ms,
            r.max_npcs,
            r.tier.as_str()
        );
        Ok((vec![json_text(&json!(r))], summary))
    }

    fn learning_install(&mut self) {
        if self.engine.world.get_resource::<OnlineLearning>().is_none() {
            install_online_learning(self.engine, OnlineLearning::default());
        }
    }

    fn brain_learning_status(&mut self) -> Out {
        self.learning_install();
        let world = &self.engine.world;
        let settings = world
            .get_resource::<OnlineLearning>()
            .cloned()
            .unwrap_or_default();
        let (paused, reverts, avg_ms, brains) = world
            .get_resource::<OnlineState>()
            .map_or((None, 0, 0.0, Vec::new()), |s| {
                (s.paused.clone(), s.reverts, s.avg_ms, s.status())
            });
        let out = json!({
            "settings": settings,
            "paused": paused,
            "reverts": reverts,
            "avg_ms": avg_ms,
            "brains": brains,
        });
        let summary = if settings.enabled {
            format!(
                "apprentissage actif sur {} cerveau(x)",
                settings.brains.len()
            )
        } else {
            "apprentissage désactivé".to_owned()
        };
        Ok((vec![json_text(&out)], summary))
    }

    fn brain_learning_set(&mut self, args: &Map<String, Value>) -> Out {
        self.learning_install();
        let mut s = self
            .engine
            .world
            .get_resource::<OnlineLearning>()
            .cloned()
            .unwrap_or_default();
        s.enabled = args
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(b) = args.get("brains").and_then(Value::as_array) {
            s.brains = b
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        for (k, field) in [
            ("cpu_budget_ms", &mut s.cpu_budget_ms),
            ("max_change", &mut s.max_change),
            ("window_s", &mut s.window_s),
        ] {
            if let Some(v) = args.get(k).and_then(Value::as_f64) {
                *field = v as f32;
            }
        }
        if s.enabled && s.brains.is_empty() {
            return Err(
                "brains vide : listez les cerveaux autorisés à apprendre (ex. [\"mini-vie/data/villageois.sebrain\"])"
                    .to_owned(),
            );
        }
        let out = json!(s);
        let enabled = s.enabled;
        self.engine.world.insert_resource(s);
        if let Some(mut st) = self.engine.world.get_resource_mut::<OnlineState>() {
            st.paused = None;
        }
        Ok((
            vec![json_text(&out)],
            if enabled {
                "apprentissage pendant la partie activé".to_owned()
            } else {
                "apprentissage pendant la partie désactivé".to_owned()
            },
        ))
    }

    fn brain_learning_reset(&mut self) -> Out {
        self.learning_install();
        let n = revert_to_frozen(&mut self.engine.world);
        Ok((
            vec![json_text(&json!({ "npcs_reset": n }))],
            format!("{n} PNJ revenus au cerveau gelé"),
        ))
    }

    pub(crate) fn call_brain_live(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "brain_bench" => self.brain_bench(args),
            "brain_learning_status" => self.brain_learning_status(),
            "brain_learning_set" => self.brain_learning_set(args),
            "brain_learning_reset" => self.brain_learning_reset(),
            _ => return None,
        })
    }
}
