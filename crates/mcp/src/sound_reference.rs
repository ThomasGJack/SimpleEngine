//! Outils MCP des sons de référence (phase 195) : `sound_reference` compare un son calculé à un
//! objet réel mesuré ou à un enregistrement du projet, `sound_blind_test` prépare l'essai
//! « lequel est le vrai ? ».

use std::path::Path;

use se_audio::contact::RATE;
use se_audio::real::{
    BlindTrial, Clip, Comparison, REFERENCE_FOLDER, check_object, check_recording, compare,
    find_pairs, measured_objects,
};
use se_audio::write_wav;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Dossier des sons écrits, sous les assets.
const FOLDER: &str = "captures/reference";

/// Définitions des outils des sons de référence.
#[must_use]
pub fn sound_reference_tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "sound_reference",
            description: "Compare le bruit d'un objet à la réalité, sans toucher au jeu. Sans argument : juge le calcul contre des objets réels frappés en laboratoire (hauteur et durée de chaque note publiée). `object` : un seul d'entre eux, par son nom ou un mot (« verre », « acier ») ; rend l'écart note par note, les deux spectres et deux fichiers WAV à écouter dans captures/reference ; le son « mesuré » est refait à partir des nombres de l'article, ce n'est pas un enregistrement. `recording` : un enregistrement du projet, décrit par references/sons/<nom>.toml (name, sound, source avec sa licence, distance en m, keep = secondes gardées après le choc pour écarter les rebonds, kind = \"impact\" | \"step\" | \"engine\" ; impact : [object] material, size ou radius et height, wall, mass, puis floor ou [hammer], drop ou speed ; step : floor, sole, weight, speed ; engine : preset, cylinders, rpm, load) ; rend notes, durées, niveau, attaque, enveloppe, distance spectrale et, pour un moteur, l'écart rapport par rapport.",
            schema: object(
                json!({
                    "object": { "type": "string" },
                    "recording": { "type": "string" }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "sound_blind_test",
            description: "Prépare l'essai « lequel est le vrai ? » pour une personne : `count` paires (10 par défaut) tirées des enregistrements de references/sons, écrites en WAV A et B dans captures/reference, au même niveau et de même durée. Les réponses sont dans le résultat : ne les donnez qu'après. Réussi si le vrai n'est pas reconnu plus de 7 fois sur 10. Le même essai se fait dans l'éditeur, panneau Fidélité.",
            schema: object(
                json!({
                    "count": { "type": "integer", "minimum": 1, "maximum": 50 },
                    "seed": { "type": "integer", "minimum": 0 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn answer(value: &Value, summary: String) -> Out {
    Ok((
        vec![json_text(value), ToolContent::Text(summary.clone())],
        summary,
    ))
}

/// Écrit un son dans le dossier des captures ; renvoie son chemin sous les assets.
fn write(assets: &Path, name: &str, clip: &Clip) -> Result<String, String> {
    let folder = assets.join(FOLDER);
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("dossier « {} » : {e}", folder.display()))?;
    // Les fichiers sont à 48 kHz : un enregistrement à une autre fréquence y est ramené.
    let step = f64::from(clip.rate) / f64::from(RATE);
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let resampled: Vec<f32> = (0..(clip.samples.len() as f64 / step) as usize)
        .map(|i| {
            let at = i as f64 * step;
            let (k, t) = (at as usize, at.fract() as f32);
            let get = |k: usize| clip.samples.get(k).copied().unwrap_or(0.0);
            get(k) * (1.0 - t) + get(k + 1) * t
        })
        .collect();
    let peak = resampled.iter().fold(1e-9_f32, |m, s| m.max(s.abs()));
    let side: Vec<f32> = resampled.iter().map(|s| 0.8 * s / peak).collect();
    let path = folder.join(format!("{name}.wav"));
    write_wav(&path, &[side.clone(), side])
        .map_err(|e| format!("écriture de « {} » impossible : {e}", path.display()))?;
    Ok(format!("{FOLDER}/{name}.wav"))
}

/// Enveloppe à part : 400 nombres par son n'aident pas une IA.
fn brief(c: &Comparison) -> Value {
    json!({
        "notes": c.notes,
        "attack_ms": c.attack_ms,
        "envelope_db": c.envelope_db,
        "spectral_db": c.spectral_db,
        "real": { "notes": c.real.notes, "attack_ms": c.real.attack_ms, "spectrum": c.real.spectrum },
        "computed": { "notes": c.computed.notes, "attack_ms": c.computed.attack_ms, "spectrum": c.computed.spectrum },
    })
}

impl ToolContext<'_> {
    /// Outils des sons de référence ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_sound_reference(
        &mut self,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        let text = |name: &str| args.get(name).and_then(Value::as_str);
        Some(match tool {
            "sound_reference" => match (text("object"), text("recording")) {
                (Some(_), Some(_)) => {
                    Err("donnez `object` ou `recording`, pas les deux".to_owned())
                }
                (Some(wanted), None) => self.one_object(wanted),
                (None, Some(name)) => self.one_recording(name),
                (None, None) => self.all_objects(),
            },
            "sound_blind_test" => self.sound_blind_test(args),
            _ => return None,
        })
    }

    fn records(&self) -> Vec<std::path::PathBuf> {
        find_pairs(&self.assets_root.join(REFERENCE_FOLDER))
    }

    fn all_objects(&self) -> Out {
        let mut rows = Vec::new();
        let mut proofs = Vec::new();
        for o in measured_objects().map_err(|e| e.to_string())? {
            let c = check_object(o).map_err(|e| e.to_string())?;
            if !o.tuned {
                proofs.push(c.pitch_percent);
            }
            rows.push(json!({
                "object": o.id,
                "name": o.name,
                "notes": c.notes.len(),
                "pitch_percent": c.pitch_percent,
                "duration_percent": c.duration_percent,
                "tuned": o.tuned,
                "source": o.source,
            }));
        }
        let names: Vec<String> = self
            .records()
            .iter()
            .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
            .collect();
        let worst = proofs.iter().copied().fold(0.0, f32::max);
        let summary = format!(
            "{} objets réels mesurés ; hauteurs à {worst:.1} % près au pire en moyenne sur ceux qui n'ont pas servi au réglage ; {} enregistrement(s) dans {REFERENCE_FOLDER}",
            rows.len(),
            names.len()
        );
        answer(&json!({ "objects": rows, "recordings": names }), summary)
    }

    fn one_object(&self, wanted: &str) -> Out {
        let all = measured_objects().map_err(|e| e.to_string())?;
        let low = wanted.to_lowercase();
        let found = all
            .iter()
            .find(|o| o.id == low)
            .or_else(|| all.iter().find(|o| o.name.to_lowercase().contains(&low)))
            .ok_or_else(|| {
                let known: Vec<&str> = all.iter().map(|o| o.id.as_str()).collect();
                format!(
                    "objet « {wanted} » introuvable, objets mesurés : {}",
                    known.join(", ")
                )
            })?;
        let check = check_object(found).map_err(|e| e.to_string())?;
        let [measured, computed] = check.sounds().map(|s| Clip {
            rate: RATE,
            samples: s.samples,
        });
        let files = [
            write(self.assets_root, &format!("{}_mesure", found.id), &measured)?,
            write(self.assets_root, &format!("{}_calcul", found.id), &computed)?,
        ];
        let duration = check
            .duration_percent
            .map_or("durées non publiées".to_owned(), |d| {
                format!("durées à {d:.0} % près")
            });
        let summary = format!(
            "{} : hauteurs à {:.1} % près, {duration} en moyenne sur {} notes{}",
            found.name,
            check.pitch_percent,
            check.notes.len(),
            if found.tuned {
                " ; il a servi au réglage"
            } else {
                ""
            }
        );
        answer(
            &json!({
                "check": check,
                "comparison": brief(&compare(&measured, &computed)),
                "measured_sound": files[0],
                "computed_sound": files[1],
                "measured_sound_is_rebuilt_from_published_numbers": true,
            }),
            summary,
        )
    }

    fn one_recording(&self, name: &str) -> Out {
        let records = self.records();
        let stem = |p: &std::path::PathBuf| {
            p.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let wanted = name.trim_end_matches(".toml");
        let path = records.iter().find(|p| stem(p) == wanted).ok_or_else(|| {
            let known: Vec<String> = records.iter().map(stem).collect();
            if known.is_empty() {
                format!(
                    "aucun enregistrement : posez un son et sa fiche dans {REFERENCE_FOLDER}, champs dans la description de sound_reference"
                )
            } else {
                format!("enregistrement « {name} » introuvable, existants : {}", known.join(", "))
            }
        })?;
        let (check, [real, computed]) = check_recording(path).map_err(|e| e.to_string())?;
        let files = [
            write(self.assets_root, &format!("{wanted}_vrai"), &real)?,
            write(self.assets_root, &format!("{wanted}_calcul"), &computed)?,
        ];
        let c = &check.comparison;
        let mut value = json!({
            "recording": check.recording,
            "comparison": brief(c),
            "real_sound": files[0],
            "computed_sound": files[1],
        });
        if check.calibrated {
            value["level_db"] = json!(c.level_db);
        } else {
            value["level"] =
                json!("non comparé : `full_scale` absent, le micro n'est pas étalonné");
        }
        let mut summary = format!(
            "{} : distance spectrale {:.1} dB, attaque {:+.1} ms",
            check.recording.name, c.spectral_db, c.attack_ms
        );
        if let Some(orders) = check.orders_db {
            value["orders"] = json!(check.orders);
            value["orders_db"] = json!(orders);
            summary += &format!(", rapports du moteur à {orders:.1} dB près");
        } else if let Some(worst) = c
            .notes
            .iter()
            .map(|n| n.pitch_percent.abs())
            .max_by(f32::total_cmp)
        {
            summary += &format!(", trois notes les plus fortes à {worst:.1} % près");
        }
        answer(&value, summary)
    }

    fn sound_blind_test(&self, args: &Map<String, Value>) -> Out {
        let whole = |name: &str| args.get(name).and_then(Value::as_u64);
        let count = usize::try_from(whole("count").unwrap_or(10).clamp(1, 50)).unwrap_or(10);
        let seed = u32::try_from(whole("seed").unwrap_or(195) & 0xffff_ffff).unwrap_or(195);
        let (trial, problems) =
            BlindTrial::draw(&self.records(), count, seed).map_err(|e| e.to_string())?;
        let mut pairs = Vec::new();
        for (i, pair) in trial.pairs.iter().enumerate() {
            let a = write(
                self.assets_root,
                &format!("paire_{:02}_a", i + 1),
                &pair.sounds[0],
            )?;
            let b = write(
                self.assets_root,
                &format!("paire_{:02}_b", i + 1),
                &pair.sounds[1],
            )?;
            pairs.push(json!({ "a": a, "b": b, "real": pair.real, "name": pair.name }));
        }
        let summary = format!(
            "{} paire(s) dans {FOLDER} ; réussi si le vrai n'est pas reconnu plus de 7 fois sur 10",
            pairs.len()
        );
        answer(&json!({ "pairs": pairs, "problems": problems }), summary)
    }
}
