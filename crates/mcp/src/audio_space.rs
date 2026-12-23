//! Outils MCP du son en relief (phase 129) : `audio_space_check` refait le critère de la phase,
//! `audio_record` enregistre ce qu'on entend à un endroit, `audio_blind_test` prépare l'essai
//! à l'aveugle, `set_audio_listening` choisit casque ou enceintes.

use glam::Vec3;
use se_audio::{
    AudioEngine, AudioMonitor, Listener, Listening, ListeningChoice, SpatialAudio, check_relief,
    find_listener, write_blind_test, write_wav,
};
use se_core::FixedStep;
use serde_json::{Map, Value, json};

use crate::audio::vec3_arg;
use crate::dispatch::{Out, arg_str, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Fréquence des enregistrements (Hz) et images par bloc du moteur muet.
const RATE: usize = 48_000;
const BLOCK: usize = 128;

/// Définitions des outils du son en relief.
#[must_use]
pub fn audio_space_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Run};
    let vector =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    vec![
        ToolDef {
            name: "audio_space_check",
            description: "Vérifie le son en relief par la mesure, sans écouter et sans toucher au jeu : écart de temps et de niveau entre les oreilles comparés aux formules publiées, devant/derrière/dessus reconnus par un modèle d'auditeur, réverbération d'une pièce rectangulaire comparée à Sabine (`size` [largeur, hauteur, profondeur] en mètres, `material` d'AudioOccluder), porte en bois qu'on ferme, retard et effet Doppler. Quelques secondes de calcul.",
            schema: object(
                json!({ "size": vector, "material": { "type": "string" } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "audio_record",
            description: "Enregistre dans un fichier WAV ce qu'on entend dans la scène pendant `secs` secondes (3 par défaut, 30 au plus), à l'endroit `listener` [x, y, z] en regardant vers `look_at` (défaut : l'auditeur de la scène). Son en relief pour casque, ou stéréo simple avec `speakers: true`. Fait avancer la simulation et la laisse en pause. Renvoie le niveau de chaque oreille par demi-seconde : à droite plus fort = la source est à droite. `path` : défaut captures/ecoute.wav.",
            schema: object(
                json!({
                    "secs": { "type": "number", "minimum": 0.1, "maximum": 30 },
                    "listener": vector,
                    "look_at": vector,
                    "speakers": { "type": "boolean" },
                    "path": { "type": "string" }
                }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "audio_blind_test",
            description: "Prépare un essai d'écoute à l'aveugle pour une personne au casque : `count` fichiers WAV (10 par défaut) dans captures/ecoute, chacun venu de devant, de derrière ou de dessus. Les réponses sont dans le résultat, pas à côté des sons : ne les donnez qu'après. Une tête immobile se trompe plus souvent devant/derrière que dans le jeu, où tourner la vue lève le doute.",
            schema: object(
                json!({
                    "count": { "type": "integer", "minimum": 1, "maximum": 50 },
                    "seed": { "type": "integer", "minimum": 0 }
                }),
                &[],
            ),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "set_audio_listening",
            description: "Façon d'écouter du joueur : « headphones » (son en relief tout autour de la tête), « speakers » (gauche et droite seulement) ou « auto » (défaut : d'après le nom du périphérique branché). Ce que donne le jeu en cours : audio_status. Dans un menu d'options, en Luau : audio.set_listening(\"headphones\").",
            schema: object(
                json!({ "mode": { "type": "string", "enum": ["auto", "headphones", "speakers"] } }),
                &["mode"],
            ),
            permission: Run,
            hints: ToolHints::SET,
        },
    ]
}

fn answer(value: &Value, summary: String) -> Out {
    Ok((
        vec![json_text(value), ToolContent::Text(summary.clone())],
        summary,
    ))
}

/// Niveau efficace (dB) de chaque demi-seconde.
fn levels(samples: &[f32]) -> Vec<f32> {
    samples
        .chunks(RATE / 2)
        .map(|c| {
            #[allow(clippy::cast_precision_loss)]
            let power = c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32;
            (100.0 * power.max(1e-12).log10()).round() / 10.0
        })
        .collect()
}

impl ToolContext<'_> {
    /// Outils du son en relief ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_audio_space(
        &mut self,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "audio_space_check" => space_check(args),
            "audio_record" => self.audio_record(args),
            "audio_blind_test" => self.audio_blind_test(args),
            "set_audio_listening" => self.set_audio_listening(args),
            _ => return None,
        })
    }

    fn audio_record(&mut self, args: &Map<String, Value>) -> Out {
        #[allow(clippy::cast_possible_truncation)]
        let secs = args
            .get("secs")
            .and_then(Value::as_f64)
            .map_or(3.0, |s| s.clamp(0.1, 30.0) as f32);
        let rel = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("captures/ecoute.wav");
        let path = safe_path(self.assets_root, rel, "wav")?;
        let mut ear = None;
        let (at, look) = (vec3_arg(args, "listener")?, vec3_arg(args, "look_at")?);
        if at.is_some() || look.is_some() {
            let mut listener = find_listener(&self.engine.world);
            if let Some(p) = at {
                listener.position = p;
            }
            if let Some(target) = look {
                let forward = (target - listener.position)
                    .try_normalize()
                    .ok_or("« look_at » est au même endroit que l'auditeur")?;
                let right = forward.cross(Vec3::Y).normalize_or(listener.right);
                listener = Listener {
                    forward,
                    right,
                    ..listener
                };
            }
            ear = Some(listener);
        }
        let speakers = args.get("speakers").and_then(Value::as_bool) == Some(true);
        let mut audio = AudioEngine::new_silent().map_err(|e| e.to_string())?;
        audio.set_listening(if speakers {
            Listening::Speakers
        } else {
            Listening::Headphones
        });
        // L'enregistrement a son propre moteur : il ne touche ni au son du jeu ni à ses mesures.
        let monitor = self.engine.world.remove_resource::<AudioMonitor>();
        let choice = self.engine.world.remove_resource::<ListeningChoice>();
        self.run.paused = true;
        let mut spatial = SpatialAudio::new();
        spatial.listen_from(ear);
        let dt = self
            .engine
            .world
            .get_resource::<FixedStep>()
            .map_or(0.05, |s| s.0);
        let mut ears = [Vec::new(), Vec::new()];
        let mut warnings: Vec<String> = Vec::new();
        let mut heard = 0;
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let ticks = (secs / dt).ceil() as usize;
        for tick in 0..ticks {
            if tick > 0 {
                self.engine.run_ticks(1);
            }
            se_vehicle::update_vehicle_sounds(&mut self.engine.world, dt, None);
            let report = spatial.sync(&mut self.engine.world, &mut audio, self.assets_root, dt);
            heard = heard.max(report.voices + report.virtual_voices);
            for w in report.warnings {
                if !warnings.contains(&w) {
                    warnings.push(w);
                }
            }
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss
            )]
            let until = ((tick + 1) as f32 * dt * RATE as f32) as usize;
            audio.render_offline(
                until.saturating_sub(ears[0].len()).div_ceil(BLOCK),
                |block| {
                    for [left, right] in block.as_chunks::<2>().0 {
                        ears[0].push(*left);
                        ears[1].push(*right);
                    }
                },
            );
        }
        self.engine.world.remove_resource::<AudioMonitor>();
        if let Some(m) = monitor {
            self.engine.world.insert_resource(m);
        }
        if let Some(c) = choice {
            self.engine.world.insert_resource(c);
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)
                .map_err(|e| format!("dossier « {} » : {e}", folder.display()))?;
        }
        write_wav(&path, &ears).map_err(|e| format!("écriture de « {rel} » impossible : {e}"))?;
        let [left, right] = [levels(&ears[0]), levels(&ears[1])];
        let summary = if heard == 0 {
            format!("« {rel} » : silence, aucun AudioEmitter ni moteur en marche dans la scène")
        } else {
            format!("« {rel} » : {secs:.1} s, {heard} source(s), à écouter au casque")
        };
        answer(
            &json!({
                "path": rel,
                "seconds": secs,
                "sources": heard,
                "left_db": left,
                "right_db": right,
                "headphones": !speakers,
                "warnings": warnings,
            }),
            summary,
        )
    }

    fn audio_blind_test(&self, args: &Map<String, Value>) -> Out {
        let count = args
            .get("count")
            .and_then(Value::as_u64)
            .map_or(10, |n| usize::try_from(n.clamp(1, 50)).unwrap_or(50));
        let seed = args
            .get("seed")
            .and_then(Value::as_u64)
            .map_or(129, |n| u32::try_from(n & 0xffff_ffff).unwrap_or(129));
        let folder = self.assets_root.join("captures/ecoute");
        let sounds = write_blind_test(&folder, count, seed).map_err(|e| e.to_string())?;
        answer(
            &json!({ "folder": "captures/ecoute", "sounds": sounds, "pass_mark": 0.8 }),
            format!(
                "{count} sons dans captures/ecoute ; essai réussi à partir de 8 bonnes réponses sur 10"
            ),
        )
    }

    fn set_audio_listening(&mut self, args: &Map<String, Value>) -> Out {
        let mode = arg_str(args, "mode")?;
        let choice = Listening::parse(mode).map_err(|e| e.to_string())?;
        self.engine.world.insert_resource(ListeningChoice(choice));
        answer(&json!({ "listening": choice }), format!("écoute : {mode}"))
    }
}

fn space_check(args: &Map<String, Value>) -> Out {
    let size = vec3_arg(args, "size")?.unwrap_or(Vec3::new(8.0, 3.0, 6.0));
    if size.min_element() < 1.0 || size.max_element() > 100.0 {
        return Err(format!(
            "pièce de {size} m : chaque côté doit faire de 1 à 100 m"
        ));
    }
    let material = args
        .get("material")
        .and_then(Value::as_str)
        .unwrap_or("brick");
    let check = check_relief(size, material).map_err(|e| e.to_string())?;
    let failed: Vec<&str> = check
        .verdicts
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(what, _)| what.as_str())
        .collect();
    let summary = if failed.is_empty() {
        format!(
            "son en relief conforme : réverbération à {:.0} % de Sabine, position reconnue {:.0} fois sur 100 en tournant la tête ({:.0} tête immobile)",
            check.room.worst * 100.0,
            check.localization.turning * 100.0,
            check.localization.correct * 100.0
        )
    } else {
        format!("son en relief : hors tolérance : {}", failed.join(" ; "))
    };
    answer(
        &serde_json::to_value(&check).map_err(|e| e.to_string())?,
        summary,
    )
}
