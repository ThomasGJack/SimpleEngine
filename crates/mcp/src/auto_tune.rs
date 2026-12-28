//! Phase 175 : réglage automatique des graphismes par la mesure.
//!
//! - `auto_tune` : lance la recherche (« fais tourner mon jeu à 60 images par seconde ») ;
//! - `auto_tune_status` : avancement, puis résultat expliqué ;
//! - `auto_tune_stop` : arrête la recherche, ou oublie les réglages trouvés.
//!
//! Le projet ne change pas : les réglages valent pour la machine qui les a mesurés.

use se_ecs::{AutoTune, TuneRequest, TuneView};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module (groupe « qualité du rendu » du catalogue).
pub(crate) const TOOLS: &[&str] = &["auto_tune", "auto_tune_status", "auto_tune_stop"];

pub(crate) fn defs() -> Vec<ToolDef> {
    let point =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "auto_tune",
            description: "« Fais tourner mon jeu à 60 images par seconde » : essaie chaque réglage de rendu sur les scènes du jeu et la machine présente, mesure son temps et l'écart à l'image ultra (à l'arrêt et en mouvement), et garde pour cette machine la plus belle image qui tient `fps` (défaut 60). `seconds` : durée au plus par scène (défaut 90). `scenes` : fichiers à régler, relatifs aux assets, ou [\"all\"] ; sans lui, la scène en cours, ou les scènes 3D du jeu si elle n'en est pas une. `width` et `height` : taille de l'image (défaut : celle de la fenêtre, sinon 1920 × 1080). `views` : points de vue de la scène en cours à la place de sa caméra ; donner les plus chargés. Répond tout de suite ; suivre avec auto_tune_status. La partie est en pause pendant la recherche. Ce que le créateur a fixé dans set_render_effect ne change pas, et le projet non plus : pour changer la qualité du jeu de tous, set_render_quality.",
            schema: object(
                json!({
                    "fps": { "type": "number", "minimum": 10, "maximum": 500 },
                    "seconds": { "type": "number", "minimum": 5, "maximum": 600 },
                    "scenes": { "type": "array", "items": { "type": "string" } },
                    "width": { "type": "integer", "minimum": 64, "maximum": 7680 },
                    "height": { "type": "integer", "minimum": 36, "maximum": 4320 },
                    "views": {
                        "type": "array",
                        "maxItems": TuneRequest::MOST_VIEWS,
                        "items": {
                            "type": "object",
                            "properties": { "eye": point, "look_at": point },
                            "required": ["eye", "look_at"]
                        }
                    }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "auto_tune_status",
            description: "Réglage automatique : `running` (scène, part faite de 0 à 1, réglages mesurés), puis `report` : pour chaque scène, si la cadence est tenue (`holds`), `fps` et `frame_ms` mesurés, `gap_to_ultra` (0 : la même image ; moins de 0.01 : à peine visible), les mesures des quatre préréglages, les réglages choisis et `why`, l'explication en clair à redire à l'utilisateur. `kept` : ce qui est gardé pour cette machine.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "auto_tune_stop",
            description: "Arrête le réglage automatique en cours ; les scènes déjà réglées le restent. `forget` true : oublie aussi tous les réglages trouvés sur cette machine, le jeu reprend sa qualité à lui.",
            schema: object(json!({ "forget": { "type": "boolean" } }), &[]),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

fn request(args: &Map<String, Value>) -> Result<TuneRequest, String> {
    let mut out = TuneRequest::default();
    let number = |key: &str| match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            (v.as_f64().map(Some)).ok_or_else(|| format!("« {key} » : nombre attendu, reçu {v}"))
        }
    };
    if let Some(fps) = number("fps")? {
        out.fps = fps as f32;
    }
    if let Some(seconds) = number("seconds")? {
        out.seconds = seconds as f32;
    }
    out.size = match (number("width")?, number("height")?) {
        (None, None) => None,
        (Some(w), Some(h)) => Some((w as u32, h as u32)),
        _ => return Err("donner `width` et `height` ensemble".to_owned()),
    };
    if let Some(scenes) = args.get("scenes").filter(|v| !v.is_null()) {
        out.scenes = serde_json::from_value(scenes.clone())
            .map_err(|_| format!("« scenes » : liste de fichiers attendue, reçu {scenes}"))?;
    }
    if let Some(views) = args.get("views").filter(|v| !v.is_null()) {
        out.views = serde_json::from_value::<Vec<TuneView>>(views.clone())
            .map_err(|e| format!("« views » : liste de {{eye, look_at}} attendue ({e})"))?;
    }
    Ok(out)
}

impl ToolContext<'_> {
    fn tuning(&mut self) -> se_ecs::prelude::Mut<'_, AutoTune> {
        (self.engine.world).get_resource_or_insert_with(AutoTune::default)
    }

    pub(crate) fn call_auto_tune(&mut self, tool: &str, args: &Map<String, Value>) -> Option<Out> {
        Some(match tool {
            "auto_tune" => self.auto_tune(args),
            "auto_tune_status" => {
                let tune = self.tuning();
                let (report, error) = match &tune.report {
                    None => (None, None),
                    Some(Ok(report)) => (Some(report), None),
                    Some(Err(e)) => (None, Some(e)),
                };
                let value = json!({
                    "running": tune.running,
                    "waiting": tune.wanted.is_some(),
                    "report": report,
                    "error": error,
                    "kept": tune.kept,
                });
                let line = (tune.running.as_ref()).map_or_else(
                    || "aucun réglage en cours".to_owned(),
                    se_ecs::TuneProgress::line,
                );
                Ok((vec![json_text(&value)], line))
            }
            "auto_tune_stop" => {
                let forget = args.get("forget").and_then(Value::as_bool) == Some(true);
                let mut tune = self.tuning();
                if !tune.busy() && !forget {
                    return Some(Err(
                        "aucun réglage en cours ; `forget` true oublie ceux déjà trouvés"
                            .to_owned(),
                    ));
                }
                tune.stop = tune.busy();
                tune.forget = forget;
                let line = if forget {
                    "réglages trouvés oubliés"
                } else {
                    "réglage arrêté"
                };
                Ok((
                    vec![json_text(&json!({ "forgotten": forget }))],
                    line.to_owned(),
                ))
            }
            _ => return None,
        })
    }

    fn auto_tune(&mut self, args: &Map<String, Value>) -> Out {
        let request = request(args)?;
        let value = serde_json::to_value(&request).map_err(|e| e.to_string())?;
        let line = format!("réglage lancé pour {} images par seconde", request.fps);
        self.tuning().ask(request)?;
        let next = "auto_tune_status, dans quelques secondes puis jusqu'à `report`";
        Ok((
            vec![json_text(&json!({ "started": value, "next": next }))],
            line,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: Value) -> Result<TuneRequest, String> {
        request(args.as_object().unwrap())
    }

    #[test]
    fn a_request_is_read_from_the_arguments() {
        assert_eq!(read(json!({})).unwrap(), TuneRequest::default());
        let asked = read(json!({
            "fps": 120, "width": 1280, "height": 720, "scenes": ["all"],
            "views": [{ "eye": [0, 2, 5], "look_at": [0, 1, 0] }]
        }))
        .unwrap();
        assert_eq!((asked.fps, asked.size), (120.0, Some((1280, 720))));
        assert_eq!(asked.views[0].eye, [0.0, 2.0, 5.0]);
        assert!(
            read(json!({ "width": 1280 }))
                .unwrap_err()
                .contains("ensemble")
        );
        assert!(
            read(json!({ "fps": "vite" }))
                .unwrap_err()
                .contains("nombre")
        );
        assert!(
            read(json!({ "views": [[0, 0, 0]] }))
                .unwrap_err()
                .contains("look_at")
        );
    }
}
