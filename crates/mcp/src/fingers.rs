//! `touch_play` (phase 132) : l'IA joue avec des doigts, comme sur un téléphone.
//!
//! Les doigts passent par la disposition du jeu ([`TouchControls`]) : ils tiennent le manche, la
//! zone de visée ou le bouton qui se trouve sous eux, ou font un geste. Un doigt gardé posé le
//! reste d'un appel à l'autre, pour corriger une trajectoire en regardant le jeu.

use bevy_ecs::prelude::Resource;
use se_core::{FixedStep, PressedKeys};
use se_input::{InputMap, InputState, Motion, TouchControls, TouchLayout, TouchShape};
use se_script::{ScriptActions, ScriptHost};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::mobile::current_layout;
use crate::play::{MAX_PLAY_TICKS, opt_id, opt_u64, position};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Largeur sur hauteur d'un téléphone courant, couché.
const PHONE_ASPECT: f32 = 20.0 / 9.0;
/// Durée d'un appel sans `ticks` : un toucher bref.
const TAP_TICKS: u64 = 2;
/// Ticks joués après le lever d'un doigt.
const LIFT_TICKS: u64 = 3;

pub(crate) fn def() -> ToolDef {
    let point =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
    ToolDef {
        name: "touch_play",
        description: "Joue avec des doigts, comme sur un téléphone, sans téléphone. `fingers` : liste de {at: [x, y], to: [x, y], id, keep} ; positions de 0 à 1 depuis le coin en haut à gauche. Chaque doigt se pose en `at`, glisse jusqu'à `to` pendant `ticks` ticks (défaut 2, un toucher bref ; 20 = 1 s), puis se lève, sauf avec `keep: true` : il reste posé et l'appel suivant le reprend par son `id` (défaut : son rang dans la liste) avec un nouveau `to`. Un doigt tient ce qui est sous lui (manche, zone de visée, bouton de touch.toml) ; ailleurs, il fait un geste (« Touch:SwipeLeft »). `gyro` : [droite, haut], degrés dont le téléphone tourne pendant l'appel (sans effet si le réglage gyro est off). `aspect` : largeur sur hauteur de l'écran (défaut 2,22). La simulation est mise en pause et avance de ces ticks, plus 3 quand un doigt se lève. Renvoie ce que tient chaque doigt, les commandes affichées et leur place, les actions déclenchées, la position de `watch` avant et après, et les nouveaux logs.",
        schema: object(
            json!({
                "fingers": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": { "type": "integer", "minimum": 1 },
                            "at": point,
                            "to": point,
                            "keep": { "type": "boolean" }
                        }
                    }
                },
                "ticks": { "type": "integer", "minimum": 1, "maximum": MAX_PLAY_TICKS },
                "gyro": point,
                "aspect": { "type": "number", "minimum": 0.3, "maximum": 4 },
                "watch": { "type": "integer", "minimum": 1, "description": "ID stable de l'entité à suivre" }
            }),
            &[],
        ),
        permission: Permission::Run,
        hints: ToolHints::CHANGE,
    }
}

/// Écran et doigts de l'IA, gardés d'un appel à l'autre.
#[derive(Resource)]
struct Hand {
    layout: TouchLayout,
    controls: TouchControls,
    input: InputState,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FingerArg {
    id: Option<u64>,
    at: Option<[f32; 2]>,
    to: Option<[f32; 2]>,
    #[serde(default)]
    keep: bool,
}

/// Doigt pendant l'appel : départ, arrivée.
struct Stroke {
    id: u64,
    from: [f32; 2],
    to: [f32; 2],
    keep: bool,
}

/// Doigts demandés, complétés par ceux déjà posés.
fn strokes(args: &Map<String, Value>, held: &[(u64, [f32; 2])]) -> Result<Vec<Stroke>, String> {
    let fingers: Vec<FingerArg> = match args.get("fingers") {
        Some(list) => serde_json::from_value(list.clone())
            .map_err(|e| format!("« fingers » invalide : {e} ; attendu : [{{\"at\": [x, y], \"to\": [x, y], \"id\": 1, \"keep\": false}}]"))?,
        None => Vec::new(),
    };
    let mut out: Vec<Stroke> = Vec::new();
    for (rank, finger) in (1..).zip(fingers) {
        let id = finger.id.unwrap_or(rank);
        if out.iter().any(|s| s.id == id) {
            return Err(format!("doigt {id} donné deux fois : un `id` par doigt"));
        }
        let posed = held.iter().find(|(h, _)| *h == id).map(|(_, at)| *at);
        let from = posed.or(finger.at).ok_or_else(|| {
            let ids: Vec<String> = held.iter().map(|(h, _)| h.to_string()).collect();
            format!(
                "doigt {id} : donner `at`, où il se pose ; doigts déjà posés : {}",
                if ids.is_empty() {
                    "aucun".to_owned()
                } else {
                    ids.join(", ")
                }
            )
        })?;
        // Un doigt déjà posé glisse vers `to`, ou vers `at` si c'est tout ce qui est donné.
        let to = finger.to.or(finger.at).unwrap_or(from);
        if [from, to]
            .iter()
            .flatten()
            .any(|v| !(0.0..=1.0).contains(v))
        {
            return Err(format!("doigt {id} hors de l'écran : positions de 0 à 1"));
        }
        out.push(Stroke {
            id,
            from,
            to,
            keep: finger.keep,
        });
    }
    Ok(out)
}

/// Commandes affichées, avec leur place.
fn shown(controls: &TouchControls, aspect: f32) -> Vec<Value> {
    controls
        .shapes(aspect)
        .into_iter()
        .map(|shape| match shape {
            TouchShape::Button {
                at,
                size,
                label,
                held,
            } => {
                json!({ "kind": "button", "label": label, "at": at, "size": size, "held": held })
            }
            TouchShape::Stick {
                center,
                thumb,
                radius,
            } => json!({ "kind": "stick", "at": center, "thumb": thumb, "radius": radius }),
        })
        .collect()
}

impl ToolContext<'_> {
    /// Écran de l'IA pour la disposition et les liaisons actuelles du jeu.
    fn take_hand(&mut self, map: &InputMap) -> Result<Hand, String> {
        let layout = current_layout(self.assets_root)?.1.ok_or(
            "aucune commande tactile : écrire touch.toml avec set_touch_controls, ou donner au jeu des liaisons de manette ou de gestes (set_input_action)",
        )?;
        let old = self.engine.world.remove_resource::<Hand>();
        Ok(old
            .filter(|h| h.layout == layout && h.input.map() == map)
            .unwrap_or_else(|| Hand {
                controls: TouchControls::new(layout.clone()),
                input: InputState::new(map.clone()),
                layout,
            }))
    }

    pub(crate) fn touch_play(&mut self, args: &Map<String, Value>) -> Out {
        let ticks = opt_u64(args, "ticks", TAP_TICKS, MAX_PLAY_TICKS)?;
        let watch = opt_id(args, "watch")?;
        let before = watch.map(|id| position(self, id)).transpose()?;
        #[allow(clippy::cast_possible_truncation)]
        let aspect = args
            .get("aspect")
            .and_then(Value::as_f64)
            .map_or(PHONE_ASPECT, |a| a as f32);
        let gyro: Option<[f32; 2]> = args
            .get("gyro")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|_| "« gyro » : [degrés vers la droite, degrés vers le haut] attendu")?;
        // Sans input.toml, les commandes enfoncent des touches que les scripts lisent.
        let map = self.sync_input_map()?.unwrap_or_default();
        let mut hand = self.take_hand(&map)?;
        let result = strokes(args, &hand.controls.touches());
        let strokes = match result {
            Ok(strokes) => strokes,
            Err(err) => {
                self.engine.world.insert_resource(hand);
                return Err(err);
            }
        };
        let step = self
            .engine
            .world
            .get_resource::<FixedStep>()
            .map_or(0.05, |s| s.0);
        // Téléphone debout : tourner à droite est une rotation négative autour de la verticale.
        let motion = gyro.map(|[right, up]| Motion {
            turned: [up, -right, 0.0].map(|v| (v / ticks as f32).to_radians()),
            up: [0.0, 1.0, 0.0],
        });
        let log_seq = self.last_log();
        self.run.paused = true;

        self.show_useful(&mut hand);
        let held = hand.controls.touches();
        let mut on = Map::new();
        for s in &strokes {
            if !held.iter().any(|(id, _)| *id == s.id) {
                hand.controls.start(s.id, s.from, aspect);
            }
            let what = hand.controls.held_by(s.id).map_or_else(
                || "rien : geste, ou clic sur l'interface".to_owned(),
                ToOwned::to_owned,
            );
            on.insert(s.id.to_string(), json!(what));
        }
        let mut fired = Vec::new();
        for tick in 1..=ticks {
            let done = tick as f32 / ticks as f32;
            for s in &strokes {
                let at = [0, 1].map(|i| s.from[i] + (s.to[i] - s.from[i]) * done);
                hand.controls.moved(s.id, at, aspect);
            }
            self.touch_tick(&mut hand, aspect, step, motion, &mut fired);
        }
        let screen = shown(&hand.controls, aspect);
        for s in strokes.iter().filter(|s| !s.keep) {
            hand.controls.end(s.id, aspect);
        }
        // Un toucher bref appuie quand le doigt se lève, puis relâche.
        let lifted = strokes.iter().any(|s| !s.keep);
        for _ in 0..if lifted { LIFT_TICKS } else { 0 } {
            self.touch_tick(&mut hand, aspect, step, None, &mut fired);
        }
        let posed: Vec<u64> = hand.controls.touches().iter().map(|(id, _)| *id).collect();
        self.engine.world.insert_resource(hand);

        let after = watch.map(|id| position(self, id)).transpose()?;
        let logs: Vec<String> = self
            .engine
            .world
            .get_non_send::<ScriptHost>()
            .map(|h| h.logs.since(log_seq).map(ToString::to_string).collect())
            .unwrap_or_default();
        let summary = format!(
            "{} doigt(s), {ticks} tick(s), actions : {}",
            strokes.len(),
            if fired.is_empty() {
                "aucune".to_owned()
            } else {
                fired.join(", ")
            }
        );
        Ok((
            vec![json_text(&json!({
                "fingers": on,
                "still_down": posed,
                "controls": screen,
                "actions": fired,
                "before": before.map(|p| p.0),
                "after": after.map(|p| p.0),
                "logs": logs,
            }))],
            summary,
        ))
    }

    /// Cache les commandes qui ne servent pas dans le contexte du joueur, comme à l'écran.
    fn show_useful(&self, hand: &mut Hand) {
        let context = self
            .engine
            .world
            .get_resource::<ScriptActions>()
            .and_then(|a| a.player(1).ok()?.context.clone());
        if let Some(context) = context
            && hand.input.context() != Some(context.as_str())
        {
            // Un contexte retiré de la carte laisse le précédent.
            let _ = hand.input.set_context(&context);
        }
        let map = hand.input.map();
        let context = hand.input.context();
        hand.controls.show_only(|b| map.may_serve(b, context));
    }

    /// Un tick de jeu avec les doigts dans leur état actuel.
    fn touch_tick(
        &mut self,
        hand: &mut Hand,
        aspect: f32,
        dt: f32,
        motion: Option<Motion>,
        fired: &mut Vec<String>,
    ) {
        self.show_useful(hand);
        let turned = motion.and_then(|m| hand.controls.gyro_aim(&m, dt));
        let mut outputs = hand.controls.outputs(aspect, dt);
        outputs.extend(turned);
        let world = &mut self.engine.world;
        for output in &outputs {
            output.apply(&mut hand.input);
            if let Some((key, pressed)) = output.key() {
                let mut keys = world.get_resource_or_insert_with(PressedKeys::default);
                if pressed {
                    keys.0.insert(key);
                } else {
                    keys.0.remove(&key);
                }
            }
        }
        hand.input.advance(dt);
        if let Some(mut actions) = world.get_resource_mut::<ScriptActions>() {
            actions.touch.fingers = hand.controls.touches();
            actions.touch.gyro = motion.is_some();
            let names: Vec<String> = actions.known().map(str::to_owned).collect();
            if let Ok(player) = actions.player_mut(1) {
                "touch".clone_into(&mut player.device);
                for name in names {
                    let (pressed, turn) = (hand.input.pressed(&name), hand.input.motion(&name));
                    player.record(&name, pressed, hand.input.value(&name));
                    player.record_motion(&name, turn);
                    if (pressed || turn != 0.0) && !fired.contains(&name) {
                        fired.push(name);
                    }
                }
            }
        }
        self.engine.run_ticks(1);
    }

    /// Numéro du dernier message des scripts.
    fn last_log(&self) -> u64 {
        self.engine
            .world
            .get_non_send::<ScriptHost>()
            .and_then(|h| h.logs.since(0).last().map(|l| l.seq))
            .unwrap_or(0)
    }
}
