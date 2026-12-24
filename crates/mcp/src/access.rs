//! Outils MCP de l'accessibilité complète (phase 165) : vérifier un projet et ses flashs, lire
//! l'écran comme un lecteur d'écran, voir les sons, régler les commandes adaptées.

use se_access::{FlashAnalyzer, Severity, SoundRadar, audit_project, hold_actions, repeat_actions};
use se_ecs::UiLabel;
use se_input::{Hand, InputAssist, InputMap};
use se_script::ScriptI18n;
use se_ui::UiFlow;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::inputs::INPUT_FILE;
use crate::tools::{ToolDef, object};
use crate::{Permission, ScreenshotRequest, ToolContext, ToolHints};

/// Durée la plus longue d'une recherche de flashs (s).
const MAX_SECONDS: f64 = 30.0;
/// Taille des images analysées : l'analyse les réduit de toute façon à une grille.
const FRAME: (u32, u32) = (192, 108);

/// Définitions des outils de ce module.
#[must_use]
pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "check_accessibility",
            description: "Vérifie l'accessibilité de tout le projet et liste ses défauts, du plus grave au plus léger, avec leur correction : textes trop peu contrastés ou trop petits, écrans impossibles à parcourir ou illisibles au lecteur d'écran, texte agrandi qui déborde, actions sans touche ou sans bouton de manette, sons sans légende, options d'accessibilité absentes. À relancer après chaque correction. Pour les flashs dangereux : check_flashes.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "check_flashes",
            description: "Cherche les flashs dangereux pour l'épilepsie (plus de trois par seconde sur une grande zone, ou rouges) : fait avancer le jeu de `seconds` secondes et regarde chaque image, interface comprise. Place d'abord le jeu juste avant l'effet à vérifier. Le jeu a avancé après l'appel, comme avec step.",
            schema: object(
                json!({
                    "seconds": { "type": "number", "minimum": 1, "maximum": MAX_SECONDS, "description": "Défaut 3" }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "read_screen_aloud",
            description: "Ce qu'un lecteur d'écran (Narrateur, NVDA, VoiceOver, Orca) dit de l'écran ouvert : titre, élément qui a le focus, puis tout dans l'ordre de lecture, et les contrôles que rien ne nomme. Sert à vérifier qu'un joueur aveugle peut utiliser un menu : naviguer avec ui_input et relire. `screen` lit un autre écran sans l'ouvrir.",
            schema: object(
                json!({
                    "screen": { "type": "string", "description": "Écran à lire (défaut : celui qui est ouvert)" }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_visible_sounds",
            description: "Sons montrés en ce moment à un joueur sourd (option « Sons montrés à l'écran ») : texte, direction en degrés (0 devant, 90 à droite, -90 à gauche, 180 derrière), distance et volume. Le texte vient de `caption` dans AudioEmitter, sinon de la clé de traduction sound.<fichier>, sinon du nom du fichier ; caption vide cache le son.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_input_assist",
            description: "Commandes adaptées par défaut du projet ([assist] d'input.toml), et ce que devient la carte des touches pour une seule main : premier et second jeu de commandes, touche qui passe de l'un à l'autre, actions sans place.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_input_assist",
            description: "Change les commandes adaptées par défaut du projet ([assist] d'input.toml) ; chaque joueur les règle ensuite dans l'écran options.assist. `values` ne contient que les champs à changer : one_hand (both, left, right), toggle (actions qui basculent d'un appui), auto_repeat (actions répétées tant qu'on les tient), repeat_rate (1 à 20 par seconde), hold_delay et ignore_repeat (0 à 2 s), aim_assist (0 à 1, sur les entités qui ont AimTarget), game_speed (0,3 à 1, en solo). Annulable.",
            schema: object(
                json!({
                    "values": { "type": "object", "description": "Ex. {\"one_hand\": \"left\", \"toggle\": [\"sprint\"], \"aim_assist\": 0.5}" }
                }),
                &["values"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
    ]
}

fn bindings(map: &InputMap) -> Value {
    let mut actions: Vec<&str> = map.actions().collect();
    actions.sort_unstable();
    actions.dedup();
    actions
        .into_iter()
        .map(|a| {
            let keys: Vec<String> = map.bindings(a).iter().map(ToString::to_string).collect();
            (a.to_owned(), json!(keys))
        })
        .collect::<Map<String, Value>>()
        .into()
}

fn describe(map: &InputMap) -> Value {
    let names: Vec<String> = map.actions().map(str::to_owned).collect();
    let mut hands = Map::new();
    for hand in [Hand::Left, Hand::Right] {
        if let Some(layout) = map.one_handed(hand) {
            let mut out = json!({ "first": bindings(&layout.first), "left_out": layout.left_out });
            if !layout.switch.is_empty() {
                let switch: Vec<String> = layout.switch.iter().map(ToString::to_string).collect();
                out["second"] = bindings(&layout.second);
                out["switch"] = json!(switch);
            }
            hands.insert(hand.name().to_owned(), out);
        }
    }
    json!({
        "assist": map.assist(),
        "one_hand_layouts": hands,
        "suggested_toggle": hold_actions(&names),
        "suggested_auto_repeat": repeat_actions(&names),
    })
}

impl ToolContext<'_> {
    fn check_accessibility(&self) -> Out {
        let found = audit_project(self.assets_root);
        let count = |s: Severity| found.iter().filter(|f| f.severity == s).count();
        let (errors, warnings, advice) = (
            count(Severity::Error),
            count(Severity::Warning),
            count(Severity::Advice),
        );
        let summary = format!(
            "accessibilité : {errors} défaut(s) grave(s), {warnings} à corriger, {advice} conseil(s)"
        );
        Ok((
            vec![json_text(&json!({
                "ok": errors + warnings == 0,
                "errors": errors,
                "warnings": warnings,
                "advice": advice,
                "findings": found,
                "next": "check_flashes sur les passages avec éclairs, explosions ou alarmes"
            }))],
            summary,
        ))
    }

    fn check_flashes(&mut self, args: &Map<String, Value>) -> Out {
        let seconds = match args.get("seconds") {
            None | Some(Value::Null) => 3.0,
            Some(v) => v
                .as_f64()
                .filter(|s| (1.0..=MAX_SECONDS).contains(s))
                .ok_or_else(|| {
                    format!("« seconds » = {v} : nombre de 1 à {MAX_SECONDS} attendu")
                })?,
        };
        let tick = self.engine.step().as_secs_f64();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ticks = (seconds / tick).ceil() as u32;
        let request = ScreenshotRequest {
            width: FRAME.0,
            height: FRAME.1,
            ..crate::dispatch::screenshot_request(&Map::new())?
        };
        let paused = std::mem::replace(&mut self.run.paused, true);
        let mut analyzer = FlashAnalyzer::new();
        let mut result = Ok(());
        for i in 0..=ticks {
            if i > 0 {
                self.engine.tick();
            }
            let image = self.capture(&request).and_then(|png| {
                image::load_from_memory(&png)
                    .map(|i| i.to_rgba8())
                    .map_err(|e| format!("image capturée illisible : {e}"))
            });
            match image {
                Ok(img) => {
                    #[allow(clippy::cast_possible_truncation)]
                    let time = (f64::from(i) * tick) as f32;
                    analyzer.push(time, img.width(), img.height(), img.as_raw());
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        self.run.paused = paused;
        result?;
        let report = analyzer.report();
        let finding = se_access::audit::flash_finding(report, "jeu lancé");
        let summary = if report.dangerous {
            format!(
                "FLASH DANGEREUX : {:.1} par seconde",
                report.flashes_per_second
            )
        } else {
            format!("aucun flash dangereux en {seconds} s")
        };
        Ok((
            vec![json_text(&json!({ "report": report, "finding": finding }))],
            summary,
        ))
    }

    fn read_screen_aloud(&mut self, args: &Map<String, Value>) -> Out {
        let wanted = args.get("screen").and_then(Value::as_str);
        let screen = {
            let flow = self.engine.world.get_non_send::<UiFlow>();
            match (flow, wanted) {
                (Some(flow), Some(name)) => {
                    let layer = flow
                        .build_panel(name, glam::Vec2::new(1280.0, 720.0))
                        .map_err(|e| e.to_string())?;
                    Some(se_access::speech(name, &layer.ui))
                }
                (Some(flow), None) => flow
                    .current()
                    .zip(flow.top())
                    .map(|(name, ui)| se_access::speech(name, ui)),
                (None, Some(name)) => {
                    return Err(format!(
                        "écran « {name} » : aucun écran chargé ; en créer un avec ui_import_template ou ui_write_screen, puis ui_open"
                    ));
                }
                (None, None) => None,
            }
        };
        let labels: Vec<String> =
            se_core::scene_entities(&mut self.engine.world, &self.engine.registry)
                .into_iter()
                .filter_map(|e| self.engine.world.get::<UiLabel>(e))
                .filter(|l| l.visible && !l.text.is_empty())
                .map(|l| {
                    if l.rich {
                        se_ui::RichText::parse(&l.text).to_plain()
                    } else {
                        l.text.clone()
                    }
                })
                .collect();
        let summary = match &screen {
            Some(s) => format!(
                "« {} » : {} élément(s) lus, {} sans nom",
                s.title,
                s.lines.len(),
                s.unnamed.len()
            ),
            None => format!("aucun écran ouvert ; {} texte(s) du jeu", labels.len()),
        };
        Ok((
            vec![json_text(
                &json!({ "screen": screen, "game_texts": labels }),
            )],
            summary,
        ))
    }

    fn get_visible_sounds(&self) -> Out {
        let world = &self.engine.world;
        let i18n = world.get_resource::<ScriptI18n>();
        let mut radar = SoundRadar::default();
        radar.update(
            world,
            &|key| i18n.and_then(|t| t.0.get(key)).map(str::to_owned),
            0.0,
        );
        let signs = radar.signs();
        let shown = world
            .get_resource::<se_ui::AccessibilitySettings>()
            .is_some_and(|s| s.sound_captions);
        Ok((
            vec![json_text(&json!({
                "sounds": signs,
                "option_enabled": shown,
            }))],
            format!("{} son(s) à montrer", signs.len()),
        ))
    }

    fn input_map(&self) -> Result<InputMap, String> {
        let path = self.assets_root.join(INPUT_FILE);
        if !path.exists() {
            return Err(format!(
                "pas de {INPUT_FILE} : créer d'abord les actions du jeu avec set_input_action"
            ));
        }
        InputMap::load(&path).map_err(|e| e.to_string())
    }

    fn set_input_assist(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let Some(values) = args.get("values").and_then(Value::as_object) else {
            return Err("argument « values » manquant (objet attendu)".to_owned());
        };
        let mut map = self.input_map()?;
        let mut current = serde_json::to_value(map.assist()).map_err(|e| e.to_string())?;
        if let Some(fields) = current.as_object_mut() {
            for (key, value) in values {
                if !fields.contains_key(key) {
                    let known: Vec<&str> = fields.keys().map(String::as_str).collect();
                    return Err(format!(
                        "réglage « {key} » inconnu ; réglages : {}",
                        known.join(", ")
                    ));
                }
                fields.insert(key.clone(), value.clone());
            }
        }
        let assist: InputAssist =
            serde_json::from_value(current).map_err(|e| format!("valeur refusée : {e}"))?;
        map.set_assist(assist)?;
        let path = self.assets_root.join(INPUT_FILE);
        self.execute(
            client,
            "set_input_assist",
            crate::inputs::write(&path, &map)?,
        )?;
        self.sync_input_map()?;
        Ok((
            vec![json_text(&describe(&map))],
            "commandes adaptées du projet réglées".to_owned(),
        ))
    }

    pub(crate) fn call_access(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "check_accessibility" => self.check_accessibility(),
            "check_flashes" => self.check_flashes(args),
            "read_screen_aloud" => self.read_screen_aloud(args),
            "get_visible_sounds" => self.get_visible_sounds(),
            "get_input_assist" => self.input_map().map(|map| {
                (
                    vec![json_text(&describe(&map))],
                    "commandes adaptées".to_owned(),
                )
            }),
            "set_input_assist" => self.set_input_assist(client, args),
            _ => return None,
        })
    }
}
