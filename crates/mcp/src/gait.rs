//! Outils MCP de la marche (phase 190) : `anim_stride` fait marcher un personnage comme une
//! personne, `gait_check` répond à « ce personnage marche-t-il bien ? » et `gait_watch` le
//! mesure pendant que le jeu tourne.

use glam::{Mat4, Vec3};
use image::{Rgb, RgbImage};
use se_anim::gait::{GaitReport, GaitSummary, Subject, Trial, TrialResult, analyse_clip};
use se_anim::stride::GaitCache;
use se_anim::{AnimGraph, GaitProbe, Skeleton, Stride};
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::{Animator, Transform3d};
use serde_json::{Map, Value, json};

use crate::bridge::ToolContent;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, json_text};
use crate::hints::ToolHints;
use crate::tools::{ToolDef, object};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["anim_stride", "gait_check", "gait_watch"];

/// Définitions des outils.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let id = |what: &str| json!({ "type": "integer", "minimum": 1, "description": what });
    vec![
        ToolDef {
            name: "anim_stride",
            description: "Fait marcher, courir, tourner, s'arrêter et monter les marches à un personnage comme une vraie personne, à toutes les vitesses et à toutes les tailles, sans pied qui glisse. Aucun réglage ni clip : il suffit que le jeu déplace l'entité (touches, script, navigation). Marche avec tout modèle à deux jambes (os cuisse/tibia/pied.G|D ou noms Mixamo). `lean` : inclinaison du corps quand il accélère et tourne (1 naturelle, 0 droit). `enabled: false` : rend la main aux clips. Annulable. Vérifier avec `gait_check`.",
            schema: object(
                json!({ "id": id("Personnage"),
                        "enabled": { "type": "boolean" },
                        "lean": { "type": "number", "minimum": 0, "maximum": 2 } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "gait_check",
            description: "Ce personnage marche-t-il bien ? Le fait marcher, courir, s'arrêter, tourner et monter un escalier dans un lieu d'essai vide, sans toucher à la scène, et compare chaque mesure (vitesse, cadence, foulée, appuis, genoux, forces, glissement) à celles d'une vraie personne de sa taille. Un personnage animé par des clips est jugé sur ses clips de marche et de course. Renvoie le verdict, le tableau, ce qui cloche en clair et une image des poses. `clip` : ne juge que ce clip. `trial` : ne passe qu'un essai et le montre (walk, run, stop, corner, stairs ; image de walk sinon).",
            schema: object(
                json!({ "id": id("Personnage"),
                        "clip": { "type": "string" },
                        "trial": { "type": "string", "enum": ["walk", "run", "stop", "corner", "stairs"] } }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "gait_watch",
            description: "Mesure la marche d'un personnage pendant que le jeu tourne, avec le vrai sol : vitesse, cadence, foulée, appuis, genoux, force du sol, glissement, et ce qui cloche. Le premier appel commence la mesure ; rappeler après quelques secondes de marche pour lire le résultat. `stop: true` arrête : une analyse fermée ne coûte rien. Annulable.",
            schema: object(
                json!({ "id": id("Personnage"),
                        "seconds": { "type": "number", "minimum": 1, "maximum": 60, "description": "Dernières secondes mesurées (défaut 8)" },
                        "stop": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
    ]
}

fn target(args: &Map<String, Value>) -> Result<EntityId, String> {
    args.get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant (personnage, entier ≥ 1)".to_owned())
}

fn trial_named(name: &str) -> Result<Trial, String> {
    serde_json::from_value(json!(name))
        .map_err(|_| format!("essai « {name} » inconnu ; essais : walk, run, stop, corner, stairs"))
}

/// Un nombre lisible, sans fausse précision.
fn round(v: f32) -> Value {
    if v.is_finite() {
        json!((f64::from(v) * 1000.0).round() / 1000.0)
    } else {
        Value::Null
    }
}

impl ToolContext<'_> {
    /// Outils de la marche ; `None` si `tool` n'en est pas un.
    pub(crate) fn call_gait(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "anim_stride" => self.anim_stride(client, args),
            "gait_check" => self.gait_check(args),
            "gait_watch" => self.gait_watch(client, args),
            _ => return None,
        })
    }

    /// Personnage prêt à l'essai, ou ce qui manque à son modèle.
    fn subject(&mut self, entity: Entity, model: &str) -> Result<Subject, String> {
        let assets = self.anim_assets();
        let skeleton = assets.skeleton(model).map_err(|e| e.to_string())?;
        let gait = GaitCache::default()
            .get(&assets, model)
            .map_err(|e| e.to_string())?;
        let scale = self
            .engine
            .world
            .get::<Transform3d>(entity)
            .map_or(1.0, |t| t.scale.y);
        Ok(Subject {
            skeleton,
            gait,
            sole: assets.sole(model),
            scale,
        })
    }

    fn anim_stride(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = target(args)?;
        let (entity, model) = self.anim_entity(id)?;
        let mut stride = self
            .engine
            .world
            .get::<Stride>(entity)
            .cloned()
            .unwrap_or_default();
        stride.enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        if let Some(lean) = args.get("lean").and_then(Value::as_f64) {
            if !(0.0..=2.0).contains(&lean) {
                return Err(format!("lean = {lean} : attendu entre 0 (droit) et 2"));
            }
            stride.lean = lean as f32;
        }
        // Un modèle sans jambes est refusé ici, avec la liste de ses os.
        let size = self.subject(entity, &model)?.size();
        let value = serde_json::to_value(&stride).map_err(|e| e.to_string())?;
        self.set_component_cmd(client, "anim_stride", id, "Stride", value.clone())?;
        let out = json!({
            "id": id.0,
            "stride": value,
            "leg_m": round(size * se_anim::gait::REFERENCE_LEG),
            "next": "déplacer l'entité (touches, script, navigation) ; gait_check pour vérifier sa marche",
        });
        Ok((vec![json_text(&out)], format!("foulée de l'entité {id}")))
    }

    fn gait_check(&mut self, args: &Map<String, Value>) -> Out {
        let id = target(args)?;
        let (entity, model) = self.anim_entity(id)?;
        let world = &self.engine.world;
        let strides = world.get::<Stride>(entity).is_some_and(|s| s.enabled);
        let played = world.get::<Animator>(entity).map(|a| a.clip.clone());
        let by_clips = played.is_some() || world.get::<AnimGraph>(entity).is_some();
        let clip = args.get("clip").and_then(Value::as_str);
        let trial = args
            .get("trial")
            .and_then(Value::as_str)
            .map(trial_named)
            .transpose()?;
        let who = self.subject(entity, &model)?;
        if clip.is_some() || (!strides && by_clips && trial.is_none()) {
            return check_clips(&who.skeleton, &model, clip, played.as_deref(), &who);
        }
        let mut film = Film::new(&who.skeleton);
        let shown = trial.unwrap_or(Trial::Walk);
        let mut results = Vec::new();
        for t in trial.map_or(Trial::ALL.to_vec(), |t| vec![t]) {
            let watched = t == shown;
            let result = who.run(t, &mut |time, bones, ground| {
                if watched {
                    film.see(time, bones, ground);
                }
            });
            results.push(result.ok_or("essai impossible : le modèle n'a pas deux jambes")?);
        }
        let good = results.iter().all(TrialResult::passed);
        let mut wrong: Vec<String> = Vec::new();
        for r in &results {
            for c in r.checks.iter().filter(|c| !c.ok) {
                wrong.push(format!(
                    "{} : {} = {:.2}, attendu de {:.2} à {:.2}",
                    r.trial.label(),
                    c.name,
                    c.value,
                    c.low,
                    c.high
                ));
            }
        }
        let table: Vec<Value> = results.iter().map(row).collect();
        let advice = if strides {
            Value::Null
        } else {
            json!("mesuré avec la foulée du moteur ; l'activer sur ce personnage : anim_stride")
        };
        let out = json!({
            "id": id.0,
            "walks_well": good,
            "stride_enabled": strides,
            "size_m": round(1.75 * who.size()),
            "trials": table,
            "problems": wrong,
            "advice": advice,
        });
        let verdict = if good { "marche bien" } else { "à corriger" };
        Ok((
            vec![ToolContent::Png(film.develop()?), json_text(&out)],
            format!("marche de l'entité {id} : {verdict}"),
        ))
    }

    fn gait_watch(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = target(args)?;
        let (entity, _) = self.anim_entity(id)?;
        let before = self.engine.world.get::<GaitProbe>(entity).cloned();
        if args.get("stop").and_then(Value::as_bool).unwrap_or(false) {
            if before.is_some() {
                self.execute(
                    client,
                    "gait_watch",
                    Command::RemoveComponent {
                        id,
                        name: "GaitProbe".to_owned(),
                    },
                )?;
            }
            let out =
                json!({ "id": id.0, "watching": false, "last": before.and_then(|p| p.result) });
            return Ok((
                vec![json_text(&out)],
                format!("mesure de l'entité {id} arrêtée"),
            ));
        }
        let mut probe = before.clone().unwrap_or_default();
        if let Some(seconds) = args.get("seconds").and_then(Value::as_f64) {
            probe.seconds = seconds.clamp(1.0, 60.0) as f32;
        }
        if before.as_ref() != Some(&probe) {
            let value = serde_json::to_value(&probe).map_err(|e| e.to_string())?;
            self.set_component_cmd(client, "gait_watch", id, "GaitProbe", value)?;
        }
        let next = if probe.result.is_some() {
            Value::Null
        } else {
            json!("faire marcher le personnage quelques secondes, le jeu lancé, puis rappeler")
        };
        let out = json!({ "id": id.0, "watching": true, "result": probe.result, "next": next });
        Ok((vec![json_text(&out)], format!("marche de l'entité {id}")))
    }
}

/// Une ligne du tableau.
fn row(r: &TrialResult) -> Value {
    let checks: Vec<Value> = r
        .checks
        .iter()
        .map(|c| {
            json!({ "name": c.name, "value": round(c.value),
                    "expected": [round(c.low), round(c.high)], "ok": c.ok })
        })
        .collect();
    json!({ "trial": r.trial.label(), "ok": r.passed(), "checks": checks })
}

/// Clips jugés : celui qui est demandé, sinon les clips de marche et de course du modèle.
fn check_clips(
    skeleton: &std::sync::Arc<Skeleton>,
    model: &str,
    asked: Option<&str>,
    played: Option<&str>,
    who: &Subject,
) -> Out {
    let names: Vec<&str> = skeleton.clips.iter().map(|c| c.name.as_str()).collect();
    let moves = |name: &str| {
        let name = name.to_lowercase();
        ["march", "cour", "walk", "run", "jog", "sprint"]
            .iter()
            .any(|word| name.contains(word))
    };
    let chosen: Vec<usize> = match asked {
        Some(name) => vec![skeleton.clip_index(name).ok_or_else(|| {
            format!(
                "clip « {name} » introuvable dans {model} ; clips : {}",
                names.join(", ")
            )
        })?],
        None => (0..names.len()).filter(|&i| moves(names[i])).collect(),
    };
    if chosen.is_empty() {
        return Err(format!(
            "aucun clip de marche ou de course dans {model} (clips : {}) ; donner « clip », ou activer la foulée du moteur avec anim_stride",
            names.join(", ")
        ));
    }
    let mut film = Film::new(skeleton);
    let mut reports: Vec<(String, GaitReport)> = Vec::new();
    for i in chosen {
        let clip = &skeleton.clips[i];
        if reports.is_empty() || played == Some(clip.name.as_str()) {
            film = Film::new(skeleton);
            film.clip(skeleton, clip, who);
        }
        reports.push((clip.name.clone(), analyse_clip(skeleton, clip, who.sole)?));
    }
    let good = reports.iter().all(|(_, r)| r.problems.is_empty());
    let clips: Vec<Value> = reports
        .into_iter()
        .map(|(name, r)| json!({ "clip": name, "measures": GaitSummary::from(r) }))
        .collect();
    let advice = if good {
        Value::Null
    } else {
        json!("anim_stride remplace ces clips par une foulée juste à toutes les vitesses")
    };
    let out =
        json!({ "walks_well": good, "stride_enabled": false, "clips": clips, "advice": advice });
    let verdict = if good { "marche bien" } else { "à corriger" };
    Ok((
        vec![ToolContent::Png(film.develop()?), json_text(&out)],
        format!("clips de {model} : {verdict}"),
    ))
}

/// Taille d'une vignette (pixels) et nombre de vignettes d'une planche.
const CELL: (u32, u32) = (180, 300);
const CELLS: usize = 8;
/// Temps entre deux vignettes (s).
const BETWEEN: f32 = 0.14;

/// Planche de poses vues de côté : jambe et bras gauches en bleu, droits en orange.
struct Film {
    /// Segments : os, parent, couleur, épaisseur (m).
    bones: Vec<(usize, usize, Rgb<u8>, f32)>,
    frames: Vec<(Vec<Vec3>, f32)>,
    next: Option<f32>,
}

impl Film {
    fn new(skeleton: &Skeleton) -> Self {
        let side = |name: &str| {
            let name = name.to_lowercase();
            if name.ends_with(".g") || name.contains("left") || name.ends_with(".l") {
                Rgb([47, 111, 235])
            } else if name.ends_with(".d") || name.contains("right") || name.ends_with(".r") {
                Rgb([232, 116, 38])
            } else {
                Rgb([70, 76, 88])
            }
        };
        let finger = |name: &str| {
            let name = name.to_lowercase();
            [
                "thumb", "index", "middle", "ring", "pinky", "doigt", "pouce",
            ]
            .iter()
            .any(|f| name.contains(f))
        };
        let bones = skeleton
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| !finger(&n.name))
            .filter_map(|(i, n)| {
                let parent = n.parent?;
                // La racine n'est pas un os du corps.
                skeleton.nodes[parent].parent?;
                Some((i, parent, side(&n.name), 0.045))
            })
            .collect();
        Self {
            bones,
            frames: Vec::new(),
            next: None,
        }
    }

    fn see(&mut self, time: f32, bones: &[Mat4], ground: f32) {
        let next = *self.next.get_or_insert(time);
        if time + 1e-4 >= next && self.frames.len() < CELLS {
            self.next = Some(next + BETWEEN);
            let joints = bones.iter().map(|m| m.w_axis.truncate()).collect();
            self.frames.push((joints, ground));
        }
    }

    fn clip(&mut self, skeleton: &Skeleton, clip: &se_anim::AnimationClip, who: &Subject) {
        let root = Mat4::from_scale(Vec3::splat(who.scale));
        for i in 0..CELLS {
            let time = clip.duration * i as f32 / CELLS as f32;
            let pose = se_anim::LocalPose::sample(skeleton, clip, time, true);
            self.see(i as f32 * BETWEEN, &pose.globals(skeleton, root), 0.0);
        }
    }

    fn develop(&self) -> Result<Vec<u8>, String> {
        let (w, h) = CELL;
        let count = self.frames.len().max(1) as u32;
        let mut plate = RgbImage::from_pixel(w * count, h, Rgb([244, 246, 249]));
        let tall = self
            .frames
            .iter()
            .flat_map(|(joints, ground)| {
                self.bones
                    .iter()
                    .filter_map(move |&(b, ..)| joints.get(b).map(|p| p.y - ground))
            })
            .fold(0.5f32, f32::max);
        let zoom = (h as f32 - 60.0) / tall;
        let floor = h as f32 - 30.0;
        for (i, (joints, ground)) in self.frames.iter().enumerate() {
            let cell = i as u32 * w;
            for x in cell..cell + w {
                for y in floor as u32..floor as u32 + 2 {
                    plate.put_pixel(x, y, Rgb([150, 158, 170]));
                }
            }
            let Some(&(hips, ..)) = self.bones.first() else {
                continue;
            };
            let Some(middle) = joints.get(hips) else {
                continue;
            };
            // Il avance vers −Z : vu de sa droite, il va vers la gauche ; on le retourne.
            let to = |p: Vec3| {
                (
                    cell as f32 + w as f32 * 0.5 + (middle.z - p.z) * zoom,
                    floor - (p.y - ground) * zoom,
                )
            };
            for &(a, b, color, thick) in &self.bones {
                if let (Some(a), Some(b)) = (joints.get(a), joints.get(b)) {
                    let cell = (cell as f32, (cell + w) as f32);
                    limb(&mut plate, to(*a), to(*b), thick * zoom * 0.5, color, cell);
                }
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        plate
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|e| format!("encodage PNG impossible : {e}"))?;
        Ok(png.into_inner())
    }
}

/// Trace un segment épais à bouts ronds, sans sortir de sa vignette.
fn limb(
    image: &mut RgbImage,
    (ax, ay): (f32, f32),
    (bx, by): (f32, f32),
    radius: f32,
    color: Rgb<u8>,
    (left, right): (f32, f32),
) {
    let (dx, dy) = (bx - ax, by - ay);
    let long = (dx * dx + dy * dy).max(1e-6);
    let low = |a: f32, b: f32, least: f32| (a.min(b) - radius - 1.0).max(least) as u32;
    let high = |a: f32, b: f32, most: f32| (a.max(b) + radius + 1.0).clamp(0.0, most) as u32;
    for y in low(ay, by, 0.0)..high(ay, by, image.height() as f32) {
        for x in low(ax, bx, left)..high(ax, bx, right) {
            let (px, py) = (x as f32 + 0.5 - ax, y as f32 + 0.5 - ay);
            let t = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
            let far = (px - dx * t).hypot(py - dy * t);
            let cover = (radius + 0.5 - far).clamp(0.0, 1.0);
            if cover > 0.0 {
                let under = image.get_pixel_mut(x, y);
                for c in 0..3 {
                    let mix = f32::from(under.0[c]) * (1.0 - cover) + f32::from(color.0[c]) * cover;
                    under.0[c] = mix as u8;
                }
            }
        }
    }
}
