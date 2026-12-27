//! Phase 200 : outils du visage. `lipsync_say` fait dire une réplique avec le jeu demandé,
//! `face_feel` règle ce que ressent un personnage, `face_muscles` chaque muscle, et `face_film` filme la
//! réplique en gros plan avec son son et mesure l'accord entre la voix et les lèvres.

use se_character::face::{Activity, Muscle, read_emotions};
use se_character::speech::{Language, Phone, Voice, align, sync, trial_voice};
use se_character::{
    Character, CharacterFilmer, Emotion, Expression, Figure, FilmAsk, LipSync, express, world_time,
};
use se_cine::{AviWriter, encode_jpeg, find_ffmpeg, transcode_mp4};
use se_command::{Command, EntityId, entity_by_id};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Outils de ce module (pour le catalogue).
pub(crate) const TOOLS: &[&str] = &["lipsync_say", "face_feel", "face_muscles", "face_film"];

/// Durée d'un film (s) : au-delà, il se découpe en répliques.
const LONGEST: f32 = 30.0;
/// Images de la planche rendue avec le film.
const SHOWN: usize = 8;
/// Fréquence de la voix d'essai (Hz).
const TRIAL_RATE: u32 = 24_000;

/// Définitions des outils de la phase 200.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::Scenes;
    let line = json!({
        "id": { "type": "integer", "minimum": 1 },
        "text": { "type": "string" },
        "emotion": { "type": "string" },
        "lang": { "type": "string" },
        "speed": { "type": "number" },
        "sound": { "type": "string" }
    });
    let mut film = line.clone();
    for (key, kind) in [
        ("description", "string"),
        ("save", "string"),
        ("width", "integer"),
        ("height", "integer"),
        ("fps", "integer"),
        ("turn", "number"),
        ("confirm", "boolean"),
    ] {
        film[key] = json!({ "type": kind });
    }
    vec![
        ToolDef {
            name: "lipsync_say",
            description: "Fait dire une réplique à un personnage : la bouche suit `text` son par son (treize langues, reconnues d'après le texte ou données par `lang`), sourcils, regard et émotion suivent les mots. `emotion` : le jeu voulu, « avec colère puis regrette », « un peu triste » ; absent, il vient des mots, phrase par phrase. `sound` (.ogg/.wav) : voix enregistrée ; avec son `text`, les lèvres se calent dessus et l'accord est mesuré, sans texte la bouche suit seulement le volume. `speed` : débit. Annulable.",
            schema: object(line, &["id"]),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "face_feel",
            description: "Donne une émotion au visage d'un personnage : `emotions` en toutes lettres (joie, tristesse, peur, colère, surprise, dégoût, gêne, fatigue ; « un peu », « très », « et » pour mélanger, « puis » pour enchaîner). `seconds` : durée du tout ; `keep` : garde la dernière jusqu'à nouvel ordre ; `calm` : tout retombe. Elles montent et retombent d'elles-mêmes, avec les plis et le sang aux joues. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "emotions": { "type": "string" },
                    "seconds": { "type": "number" },
                    "keep": { "type": "boolean" },
                    "calm": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "face_muscles",
            description: "Règle à la main les muscles du visage d'un personnage, ajoutés à ses émotions : `muscles` = { nom : 0 à 1 }, « _g » ou « _d » pour un seul côté (sourire_g), 0 pour relâcher ; `clear` relâche tout d'abord. `activity` règle regard et clignements : auto, repos, lecture ou parole. Sans réglage, renvoie les muscles existants et l'état du visage. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "muscles": { "type": "object" },
                    "activity": { "type": "string", "enum": ["auto", "repos", "lecture", "parole"] },
                    "clear": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "face_film",
            description: "Filme en gros plan un personnage qui dit une réplique et mesure l'accord du son et des lèvres : `text` et `emotion` comme `lipsync_say`, sur le personnage `id` ou sur un visage tiré d'une `description` (« femme de 50 ans aux cheveux gris »). `sound` : sa voix ; sinon une voix d'essai du moteur, faite pour juger les lèvres et non pour un jeu. `save` : vidéo .avi avec le son (et .mp4 si ffmpeg est là). Renvoie une planche d'images, les sons datés et l'écart sur chaque p, b, m (limites UIT-R BT.1359 : son en avance de 45 ms au plus, en retard de 125 ms). Ne change pas la scène.",
            schema: object(film, &["text"]),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

/// Réplique prête, sa voix s'il y en a une, et la confiance du calage.
struct Spoken {
    lip: LipSync,
    voice: Option<(Vec<f32>, u32)>,
    confidence: Option<f32>,
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 1000.0).round() / 1000.0
}

/// Écarts entre la voix et les lèvres vues à `fps` images par seconde.
fn agreement(lip: &LipSync, voice: &(Vec<f32>, u32), fps: f32) -> Value {
    let Some(speech) = lip.speech() else {
        return Value::Null;
    };
    let all = sync::offsets(speech, &voice.0, voice.1, fps, |t| lip.weights_at(t)[3]);
    if all.is_empty() {
        return json!({ "note": "aucun p, b ou m audible à mesurer dans cette réplique" });
    }
    let ms = |v: f32| (v * 1000.0).round();
    let late =
        |f: fn(f32, f32) -> f32, from: f32| all.iter().map(sync::Offset::sound_late).fold(from, f);
    json!({
        "sounds_measured": all.len(),
        "sound_ahead_max_ms": ms((-late(f32::min, 0.0)).max(0.0)),
        "sound_late_max_ms": ms(late(f32::max, 0.0)),
        "mean_ms": ms(all.iter().map(sync::Offset::sound_late).sum::<f32>() / all.len() as f32),
        "limits_ms": { "sound_ahead": ms(sync::SOUND_AHEAD), "sound_late": ms(sync::SOUND_LATE) },
        "holds": all.iter().all(sync::Offset::holds),
        "each": all.iter().map(|o| json!({
            "sound": o.phone.code(), "heard_s": round(o.heard), "seen_s": round(o.seen),
            "sound_late_ms": ms(o.sound_late()),
        })).collect::<Vec<_>>(),
    })
}

impl ToolContext<'_> {
    pub(crate) fn call_face(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        if !TOOLS.contains(&tool) {
            return None;
        }
        if !self.engine.registry.contains("Character") {
            let _ = se_character::register_character_components(&mut self.engine.registry);
        }
        Some(match tool {
            "lipsync_say" => self.lipsync_say(client, args),
            "face_feel" => self.face_feel(client, args),
            "face_muscles" => self.face_muscles(client, args),
            _ => self.face_film(client, args),
        })
    }

    /// Le personnage `id` et son visage.
    fn face_of(&mut self, args: &Map<String, Value>) -> Result<(EntityId, Expression), String> {
        let id = Self::entity_id(args)?;
        let _: Character = self.component(id, "Character")?;
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        Ok((
            id,
            world.get::<Expression>(entity).cloned().unwrap_or_default(),
        ))
    }

    /// Réplique demandée par `text`, `lang`, `speed` et `sound`.
    fn spoken(&self, args: &Map<String, Value>) -> Result<Spoken, String> {
        let text = args
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let sound = args.get("sound").and_then(Value::as_str);
        let language = match args.get("lang").and_then(Value::as_str) {
            None | Some("") => None,
            Some(code) => Some(Language::from_code(code).ok_or_else(|| {
                format!(
                    "langue « {code} » inconnue ; langues : {}",
                    Language::codes()
                )
            })?),
        };
        #[allow(clippy::cast_possible_truncation)]
        let speed = args.get("speed").and_then(Value::as_f64).unwrap_or(1.0) as f32;
        if !(0.25..=4.0).contains(&speed) {
            return Err(format!("« speed » à {speed} : le débit va de 0,25 à 4"));
        }
        let mut lip = LipSync::from_text(text, speed);
        if let Some(language) = language {
            lip = lip.in_language(language);
        }
        let Some(rel) = sound else {
            if text.is_empty() {
                return Err(
                    "donner « text » (la réplique) ou « sound » (une voix .ogg ou .wav)".into(),
                );
            }
            if lip.duration() <= 0.0 {
                return Err(format!("rien à prononcer dans « {text} »"));
            }
            return Ok(Spoken {
                lip,
                voice: None,
                confidence: None,
            });
        };
        let ext = rel.rsplit('.').next().unwrap_or("ogg");
        let path = safe_path(self.assets_root, rel, ext)?;
        let (samples, rate) = se_audio::sound_samples(&path).map_err(|e| e.to_string())?;
        let mut confidence = None;
        let mut lip = if text.is_empty() {
            let envelope = se_audio::sound_envelope(&path, 30.0).map_err(|e| e.to_string())?;
            LipSync::from_amplitude(&envelope, 30.0)
        } else {
            let speech = lip.speech().cloned().unwrap_or_default();
            let aligned = align(speech.said(), &samples, rate)?;
            confidence = Some(aligned.confidence);
            let fitted = LipSync::from_speech(text, &aligned.speech);
            match language {
                Some(language) => fitted.in_language(language),
                None => fitted,
            }
        };
        rel.clone_into(&mut lip.voice);
        Ok(Spoken {
            lip,
            voice: Some((samples, rate)),
            confidence,
        })
    }

    fn lipsync_say(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (id, before) = self.face_of(args)?;
        let mut spoken = self.spoken(args)?;
        let now = world_time(&self.engine.world);
        spoken.lip.start = now;
        let tone = args.get("emotion").and_then(Value::as_str);
        let face = express(&spoken.lip, tone, before, now)?;
        let set = |name: &str, value: Result<Value, serde_json::Error>| {
            value
                .map_err(|e| e.to_string())
                .map(|value| Command::SetComponent {
                    id,
                    name: name.to_owned(),
                    value,
                })
        };
        let commands = vec![
            set("LipSync", serde_json::to_value(&spoken.lip))?,
            set("Expression", serde_json::to_value(&face))?,
        ];
        self.execute(
            client,
            "lipsync_say",
            Command::Batch {
                label: format!("réplique de l'entité {}", id.0),
                commands,
            },
        )?;
        let duration = spoken.lip.duration();
        let feelings: Vec<Value> = (face.feelings.iter())
            .filter(|f| f.start >= now)
            .map(|f| json!({ "emotion": f.emotion.key(), "strength": round(f.strength), "at_s": round((f.start - now) as f32) }))
            .collect();
        let out = json!({
            "id": id.0,
            "duration": round(duration),
            "language": spoken.lip.language().code(),
            "sounds": spoken.lip.speech().map(se_character::speech::Speech::write),
            "feelings": feelings,
            "alignment_confidence": spoken.confidence.map(round),
            "sync": spoken.voice.as_ref().map(|v| agreement(&spoken.lip, v, 60.0)),
        });
        let summary = format!("le personnage {} parle pendant {duration:.2} s", id.0);
        Ok((
            vec![json_text(&out), ToolContent::Text(summary.clone())],
            summary,
        ))
    }

    fn face_feel(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (id, mut face) = self.face_of(args)?;
        let now = world_time(&self.engine.world);
        let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
        let asked = args
            .get("emotions")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if flag("calm") {
            face.calm(now);
        } else if asked.is_empty() {
            return Err(format!(
                "donner « emotions » ({}) ou « calm »: true",
                Emotion::ALL.map(Emotion::key).join(", ")
            ));
        }
        if !asked.is_empty() {
            let steps = read_emotions(asked)?;
            #[allow(clippy::cast_possible_truncation)]
            let seconds = args
                .get("seconds")
                .and_then(Value::as_f64)
                .map_or(4.0 * steps.len() as f32, |s| s as f32);
            if !(seconds > 0.0 && seconds <= 3600.0) {
                return Err(format!("« seconds » à {seconds} : entre 0 et 3600"));
            }
            face.play(&steps, now, seconds);
            if flag("keep")
                && let Some(last) = steps.last()
            {
                let count = face.feelings.len();
                for f in &mut face.feelings[count.saturating_sub(last.len())..] {
                    f.hold = None;
                }
            }
        }
        face.validate().map_err(|e| e.to_string())?;
        let value = serde_json::to_value(&face).map_err(|e| e.to_string())?;
        self.set(client, "face_feel", id, "Expression", value)
    }

    fn face_muscles(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (id, mut face) = self.face_of(args)?;
        let muscles = args.get("muscles").and_then(Value::as_object);
        let activity = args.get("activity").and_then(Value::as_str);
        let clear = args.get("clear").and_then(Value::as_bool).unwrap_or(false);
        if muscles.is_none() && activity.is_none() && !clear {
            let now = world_time(&self.engine.world);
            let levels = face.levels(now);
            let felt: Map<String, Value> = (Emotion::ALL.iter().zip(levels))
                .filter(|(_, v)| *v > 0.001)
                .map(|(e, v)| (e.key().to_owned(), json!(round(v))))
                .collect();
            let out = json!({
                "id": id.0, "available": Muscle::names(), "muscles": face.muscles,
                "activity": face.activity, "felt_now": felt,
            });
            return Ok((
                vec![json_text(&out)],
                format!("visage de l'entité {}", id.0),
            ));
        }
        if clear {
            face.muscles.clear();
        }
        for (name, value) in muscles.into_iter().flatten() {
            #[allow(clippy::cast_possible_truncation)]
            let v = value
                .as_f64()
                .ok_or_else(|| format!("muscle « {name} » : un nombre de 0 à 1 est attendu"))?
                as f32;
            if v == 0.0 && !Muscle::named(name).is_empty() {
                face.muscles.remove(name);
            } else {
                face.muscles.insert(name.clone(), v);
            }
        }
        if let Some(activity) = activity {
            face.activity = serde_json::from_value::<Activity>(json!(activity)).map_err(|_| {
                format!(
                    "activité « {activity} » inconnue ; activités : auto, repos, lecture, parole"
                )
            })?;
        }
        face.validate().map_err(|e| e.to_string())?;
        let value = serde_json::to_value(&face).map_err(|e| e.to_string())?;
        self.set(client, "face_muscles", id, "Expression", value)
    }

    /// Le personnage filmé : celui de la scène, ou un visage tiré d'une description.
    fn filmed(
        &mut self,
        args: &Map<String, Value>,
    ) -> Result<(Character, Option<Figure>, Expression), String> {
        if args.contains_key("id") {
            let (id, face) = self.face_of(args)?;
            let character = self.component(id, "Character")?;
            // Le film commence sur un visage au repos, mais garde ses réglages.
            let face = Expression {
                feelings: Vec::new(),
                ..face
            };
            return Ok((character, self.component(id, "Figure").ok(), face));
        }
        let catalog = self.catalog()?;
        let who = args
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("femme de 30 ans aux cheveux bruns");
        let (figure, _) = Figure::from_description(who, 1, &catalog);
        let character = figure.to_character(&catalog);
        Ok((character, Some(figure), Expression::default()))
    }

    fn face_film(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let _ = arg_str(args, "text")?;
        let number = |key: &str, usual: u32, range: std::ops::RangeInclusive<u32>| {
            let v = args
                .get(key)
                .and_then(Value::as_u64)
                .map_or(usual, |v| u32::try_from(v).unwrap_or(u32::MAX));
            if range.contains(&v) {
                Ok(v)
            } else {
                Err(format!(
                    "« {key} » à {v} : entre {} et {}",
                    range.start(),
                    range.end()
                ))
            }
        };
        let size = (
            number("width", 480, 64..=1920)? & !1,
            number("height", 600, 64..=1920)? & !1,
        );
        let fps = number("fps", 30, 10..=60)?;
        #[allow(clippy::cast_possible_truncation)]
        let turn = args.get("turn").and_then(Value::as_f64).unwrap_or(15.0) as f32;
        let save = args.get("save").and_then(Value::as_str);
        if let Some(rel) = save
            && safe_path(self.assets_root, rel, "avi")?.exists()
            && !confirmed(args)
        {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez face_film avec \"confirm\": true pour l'écraser"
            ));
        }
        let (character, figure, before) = self.filmed(args)?;
        let mut spoken = self.spoken(args)?;
        let duration = spoken.lip.duration();
        if duration > LONGEST {
            return Err(format!(
                "réplique de {duration:.0} s : {LONGEST} s au plus par film, la découper"
            ));
        }
        // Le monde du film commence à 1 s : l'instant 0 veut dire « inconnu » pour une réplique.
        let start = 1.0;
        spoken.lip.start = start;
        let tone = args.get("emotion").and_then(Value::as_str);
        let expression = express(&spoken.lip, tone, before, start)?;
        let voice = spoken.voice.take().unwrap_or_else(|| {
            let speech = spoken.lip.speech().cloned().unwrap_or_default();
            (
                trial_voice(&speech, Voice::default(), TRIAL_RATE),
                TRIAL_RATE,
            )
        });
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let frames = ((duration + 0.8) * fps as f32).ceil() as usize;
        // Sans film à enregistrer, seules les images de la planche sont dessinées.
        let shown: Vec<usize> = (0..SHOWN).map(|k| k * (frames - 1) / (SHOWN - 1)).collect();
        let drawn: Vec<usize> = if save.is_some() {
            (0..frames).collect()
        } else {
            shown.clone()
        };
        let ask = FilmAsk {
            speech: Some(spoken.lip.clone()),
            expression: expression.clone(),
            size,
            turn,
            instants: (drawn.iter())
                .map(|i| start + *i as f64 / f64::from(fps))
                .collect(),
        };
        let world = &mut self.engine.world;
        let Some(mut filmer) = world.remove_non_send::<CharacterFilmer>() else {
            return Err("film indisponible : ce moteur tourne sans rendu (pas de GPU)".into());
        };
        let images = (filmer.0)(&character, figure.as_ref(), &ask);
        world.insert_non_send(filmer);
        let images = images?;
        let board = board(&images, &drawn, &shown, size)?;
        let mut out = json!({
            "duration": round(duration),
            "language": spoken.lip.language().code(),
            "sounds": (spoken.lip.speech().into_iter()).flat_map(|s| s.timed())
                .filter(|(said, ..)| said.phone != Phone::Pause)
                .map(|(said, a, b)| json!([said.phone.code(), round(a), round(b)]))
                .collect::<Vec<_>>(),
            "feelings": expression.feelings.iter().map(|f| json!({
                "emotion": f.emotion.key(), "strength": round(f.strength),
                "at_s": round((f.start - start) as f32),
            })).collect::<Vec<_>>(),
            "voice": if spoken.confidence.is_some() || !spoken.lip.voice.is_empty() { "donnée" } else { "voix d'essai du moteur" },
            "alignment_confidence": spoken.confidence.map(round),
            "sync": agreement(&spoken.lip, &voice, fps as f32),
        });
        let mut summary = format!("réplique de {duration:.1} s filmée");
        if let Some(rel) = save {
            let mut avi = AviWriter::new(size.0, size.1, fps).with_sound(&voice.0, voice.1);
            for rgba in &images {
                avi.push_jpeg(encode_jpeg(rgba, size.0, size.1, 90).map_err(|e| e.to_string())?);
            }
            let written = self.write_file(client, "face_film", rel, "avi", avi.finish(), true)?;
            out["saved"] = json!(rel);
            let path = std::path::Path::new(&written);
            if find_ffmpeg().is_some() {
                out["mp4"] = match transcode_mp4(path, &path.with_extension("mp4")) {
                    Ok(()) => json!(format!("{}.mp4", rel.trim_end_matches(".avi"))),
                    Err(e) => json!(format!("échec : {e}")),
                };
            }
            summary = format!("{summary} dans « {rel} »");
        }
        Ok((
            vec![
                ToolContent::Png(board),
                json_text(&out),
                ToolContent::Text(summary.clone()),
            ],
            summary,
        ))
    }
}

/// Planche des images `shown`, en deux rangées, chacune ramenée à 240 pixels de large au plus.
fn board(
    images: &[Vec<u8>],
    drawn: &[usize],
    shown: &[usize],
    size: (u32, u32),
) -> Result<Vec<u8>, String> {
    let scale = (240.0 / size.0 as f32).min(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cell = [size.0, size.1].map(|v| ((v as f32 * scale) as u32).max(1));
    let columns = u32::try_from(shown.len().div_ceil(2)).unwrap_or(1);
    let mut out = image::RgbaImage::new(cell[0] * columns, cell[1] * 2);
    for (k, i) in (0u32..).zip(shown) {
        let picture = (drawn.iter().position(|d| d == i))
            .and_then(|at| images.get(at))
            .and_then(|rgba| image::RgbaImage::from_raw(size.0, size.1, rgba.clone()))
            .ok_or("image du film absente ou de mauvaise taille")?;
        let small = image::imageops::resize(
            &picture,
            cell[0],
            cell[1],
            image::imageops::FilterType::Triangle,
        );
        let at = [k % columns * cell[0], k / columns * cell[1]].map(i64::from);
        image::imageops::replace(&mut out, &small, at[0], at[1]);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    out.write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}
