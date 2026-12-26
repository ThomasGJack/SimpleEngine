//! Outils MCP de la chair, des muscles et des chutes de référence (phase 181) : monter et lancer
//! une chute (`body_fall`), régler un corps (`body_flesh`), choisir ce qu'il montre
//! (`body_study`), lire ses mesures (`body_measure`) et le photographier sous plusieurs vues au
//! même instant (`body_views`) ou le filmer au ralenti (`body_film`). Phase 213 : comparer sa
//! chair exacte et sa chair apprise (`body_compare`).

use glam::{DVec3, Vec3};
use image::{RgbaImage, imageops};
use se_anim::active_ragdoll::ActiveRagdoll;
use se_anim::falls::{FallOrder, PERSON_NAME};
use se_anim::flesh::field::{LEARNED_FROM, compare, network};
use se_anim::flesh::{BodyGauges, BodyStudy, Flesh, FleshCalc, StudyView};
use se_anim::{REFERENCE_MASS, ReferenceFall};
use se_command::{Command, EntityId};
use se_ecs::Name;
use se_ecs::entity::Entity;
use se_physics::{Physics3d, QueryFilter3d};
use serde_json::{Map, Value, json};

use crate::ScreenshotRequest;
use crate::ToolContent;
use crate::ToolHints;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, json_text, safe_path, screenshot_request};
use crate::nav_levels::cube_if_missing;
use crate::play::opt_id;
use crate::tools::{ToolDef, object};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "body_fall",
    "body_flesh",
    "body_study",
    "body_measure",
    "body_views",
    "body_film",
    "body_compare",
];

/// Personnage du moteur, copié dans le projet la première fois qu'une chute en demande un.
const PERSON: &str = "models/corps_reference.glb";
const PERSON_GLB: &[u8] = include_bytes!("../../../assets/models/corps_reference.glb");

fn views() -> Vec<&'static str> {
    StudyView::ALL.iter().map(|v| v.name()).collect()
}

fn view_of(name: &str) -> Result<StudyView, String> {
    (StudyView::ALL.into_iter())
        .find(|v| v.name() == name)
        .ok_or_else(|| format!("vue « {name} » inconnue ; vues : {}", views().join(", ")))
}

/// Définitions des outils.
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    let id = |what: &str| json!({ "type": "integer", "minimum": 1, "description": what });
    let falls: Vec<&str> = ReferenceFall::ALL.iter().map(|f| f.id()).collect();
    let view = json!({ "type": "string", "enum": views(), "description": "skin : la peau ; muscles : muscles colorés du rouge sombre (relâché) à l'orange (tendu) ; bones : os et articulations du vert (libre) au rouge (butée) ; strain : déformation de la chair de 0 à 35 mm ; inside : muscles et os sous une peau transparente" });
    vec![
        ToolDef {
            name: "body_fall",
            description: "Fait tomber un personnage dans une des sept chutes de référence : trip (trébuche sur une poutre), push (poussée dans le dos), faint (malaise), stairs (escalier), flat (à plat, de 1,9 m), jump_roll (saut et roulade), slope (pente). Monte le décor, place le personnage et lance la chute, calculée par la physique : elle commence une demi-seconde plus tard, quand la simulation avance (`step`, 20 ticks par seconde). Sans `id` : crée un corps de 80 kg ; avec `id` : le personnage donné, à sa place. `view` : ce qu'il montre (voir body_study). Un nouvel appel remplace le décor du précédent. Renvoie l'identifiant du personnage, la durée utile et un point de vue pour `screenshot`. Ensuite : body_measure, body_views et body_film. Annulable.",
            schema: object(
                json!({ "fall": { "type": "string", "enum": falls },
                        "id": id("Personnage à faire tomber ; absent : un nouveau"),
                        "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3, "description": "Point du sol où monter la scène (défaut : sous le personnage, ou l'origine)" },
                        "yaw": { "type": "number", "description": "Direction de la chute (degrés, 0 = vers −Z)" },
                        "view": view }),
                &["fall"],
            ),
            permission: Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "body_flesh",
            description: "Règle le corps d'un personnage : `corpulence` (épaisseur de la chair, 1 = moyenne, 0,3 à 2,5), `firmness` (fermeté, 1 = moyenne, 0,3 à 4 : plus haut, la chair s'écrase et ballotte moins), `tone` (tonus des muscles pendant une chute : 0 pantin, 1 normal, 2 très solide), `mass` (kg), `visible: false` (la peau ne se déforme plus), `calc` (qui calcule la chair : `auto`, le défaut, laisse le moteur prendre le plus rapide ; `exact` : le calcul exact seul ; `learned` : une nappe légère complétée par un petit réseau). Ce qui n'est pas donné reste. Aucun réglage n'est nécessaire : tout personnage a une chair moyenne, déduite de son modèle. Annulable.",
            schema: object(
                json!({ "id": id("Personnage"),
                        "corpulence": { "type": "number", "minimum": 0.3, "maximum": 2.5 },
                        "firmness": { "type": "number", "minimum": 0.3, "maximum": 4 },
                        "tone": { "type": "number", "minimum": 0, "maximum": 2 },
                        "mass": { "type": "number", "minimum": 20, "maximum": 250 },
                        "visible": { "type": "boolean" },
                        "calc": { "type": "string", "enum": FleshCalc::ALL.map(FleshCalc::name) } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "body_study",
            description: "Choisit ce qu'un personnage montre : sa peau, ses muscles, son squelette, la carte de déformation de sa chair, ou l'intérieur sous une peau transparente. Active aussi ses mesures (body_measure). `off: true` : revient au personnage ordinaire. Annulable.",
            schema: object(
                json!({ "id": id("Personnage"), "view": view, "off": { "type": "boolean" } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "body_measure",
            description: "Mesures d'un personnage étudié (après body_fall ou body_study, et au moins un tick) : force reçue du sol et vitesse du bassin, maintenant et au plus fort de la chute ; déformation de la chair de chaque membre (mm) ; tension de chaque muscle (0 à 1, à droite et à gauche) ; articulations (0 libre, 1 en butée). `muscles` : combien en renvoyer, les plus tendus d'abord (défaut 8).",
            schema: object(
                json!({ "id": id("Personnage"), "muscles": { "type": "integer", "minimum": 0, "maximum": 26 } }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "body_views",
            description: "Photographie un personnage sous plusieurs vues au même instant, dans une seule image : la première en grand, les autres empilées à droite ; deux vues sont mises côte à côte. `views` : 1 à 4 vues (défaut skin, muscles, bones). `eye` et `look_at` : point de vue (défaut : de côté, tout le corps). Ne change pas la scène.",
            schema: object(
                json!({ "id": id("Personnage"),
                        "views": { "type": "array", "items": { "type": "string", "enum": views() }, "minItems": 1, "maxItems": 4 },
                        "eye": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "look_at": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "width": { "type": "integer", "minimum": 320, "maximum": 1920 },
                        "height": { "type": "integer", "minimum": 180, "maximum": 1080 } }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "body_film",
            description: "Filme un personnage au ralenti sous une à quatre vues côte à côte (défaut : strain et inside), dans un GIF animé, et renvoie l'image du milieu. Fait avancer la simulation de `seconds` (défaut 1) ; `slow` : ralenti (défaut 5, 1 = vitesse réelle). À appeler juste après body_fall, ou après quelques ticks pour filmer le choc. La vue suit le corps ; `eye` et `look_at` la fixent.",
            schema: object(
                json!({ "id": id("Personnage"),
                        "views": { "type": "array", "items": { "type": "string", "enum": views() }, "minItems": 1, "maxItems": 4 },
                        "seconds": { "type": "number", "minimum": 0.1, "maximum": 8 },
                        "slow": { "type": "number", "minimum": 1, "maximum": 20 },
                        "path": { "type": "string", "description": "Fichier .gif dans les assets (défaut captures/corps.gif)" },
                        "eye": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "look_at": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "width": { "type": "integer", "minimum": 320, "maximum": 1280 },
                        "height": { "type": "integer", "minimum": 180, "maximum": 720 } }),
                &["id"],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "body_compare",
            description: "Compare la chair exacte et la chair apprise (petit réseau) d'un personnage, dans sa pose du moment : écart entre les deux peaux (mm), temps de processeur de chacune (µs par image ; le réseau, lui, tourne sur la carte graphique), part de la situation que le réseau connaît, membres rendus au calcul exact, et deux captures côte à côte, l'exacte à gauche. Un corps qui touche quelque chose montre le mieux la différence : body_fall puis `step` d'abord. `eye` et `look_at` : point de vue. Ne change pas la scène.",
            schema: object(
                json!({ "id": id("Personnage"),
                        "eye": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "look_at": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "width": { "type": "integer", "minimum": 320, "maximum": 1920 },
                        "height": { "type": "integer", "minimum": 180, "maximum": 1080 } }),
                &["id"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Images par seconde d'un film, et leur nombre au plus.
const FILM_RATE: f32 = 20.0;
const FILM_MOST: usize = 200;

fn png_of(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png)
}

fn number(
    args: &Map<String, Value>,
    key: &str,
    low: f32,
    high: f32,
) -> Result<Option<f32>, String> {
    match args.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|x| x as f32)
            .filter(|x| (low..=high).contains(x))
            .map(Some)
            .ok_or_else(|| format!("« {key} » doit être un nombre entre {low} et {high}")),
    }
}

fn text<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn required_id(args: &Map<String, Value>) -> Result<EntityId, String> {
    opt_id(args, "id")?.ok_or_else(|| "argument « id » manquant (personnage, entier ≥ 1)".into())
}

fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn round(x: f32) -> f64 {
    (f64::from(x) * 100.0).round() / 100.0
}

/// Assemble les vues : la première en grand, les autres à droite.
fn montage(images: &[RgbaImage], (width, height): (u32, u32)) -> RgbaImage {
    const GAP: u32 = 2;
    let mut out = RgbaImage::from_pixel(width, height, image::Rgba([14, 16, 19, 255]));
    let others = images.len().saturating_sub(1) as u32;
    let big = match others {
        0 => width,
        1 => width / 2 - GAP / 2,
        _ => width * 2 / 3 - GAP / 2,
    };
    let small = (height + GAP) / others.max(1) - GAP;
    for (i, img) in images.iter().enumerate() {
        let (w, h, x, y) = match i as u32 {
            0 => (big, height, 0, 0),
            i => (width - big - GAP, small, big + GAP, (i - 1) * (small + GAP)),
        };
        // Même cadrage partout : la vue est coupée sur les bords, jamais étirée.
        let scale = (w as f32 / img.width() as f32).max(h as f32 / img.height() as f32);
        let size = |n: u32| ((n as f32 * scale).ceil() as u32).max(1);
        let (sw, sh) = (size(img.width()), size(img.height()));
        let fit = imageops::resize(img, sw, sh, imageops::FilterType::Triangle);
        let (cx, cy) = (sw.saturating_sub(w) / 2, sh.saturating_sub(h) / 2);
        let part = imageops::crop_imm(&fit, cx, cy, w, h).to_image();
        imageops::replace(&mut out, &part, i64::from(x), i64::from(y));
    }
    out
}

impl ToolContext<'_> {
    /// Outils de la chair ; `None` si `tool` n'en est pas un.
    pub(crate) fn call_flesh(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "body_fall" => self.body_fall(client, args),
            "body_flesh" => self.body_flesh(client, args),
            "body_study" => self.body_study(client, args),
            "body_measure" => self.body_measure(args),
            "body_views" => self.body_views(args),
            "body_film" => self.body_film(args),
            "body_compare" => self.body_compare(args),
            _ => return None,
        })
    }

    /// Vérifie que `id` est un personnage à corps humain.
    fn human(&mut self, id: EntityId) -> Result<Entity, String> {
        let (entity, model) = self.anim_entity(id)?;
        let skeleton = (self.anim_assets().skeleton(&model)).map_err(|e| e.to_string())?;
        if skeleton.body.is_none() {
            return Err(format!(
                "« {model} » n'a pas de corps humain reconnu : il faut des os nommés comme ceux du moteur (bassin, torse, tete, cuisse.G…) ou de Mixamo. Sans modèle à soi : body_fall sans « id »"
            ));
        }
        Ok(entity)
    }

    fn body_fall(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let known = || {
            let ids: Vec<&str> = ReferenceFall::ALL.iter().map(|f| f.id()).collect();
            ids.join(", ")
        };
        let name = text(args, "fall")
            .ok_or_else(|| format!("argument « fall » manquant ; chutes : {}", known()))?;
        let fall = ReferenceFall::from_id(name)
            .ok_or_else(|| format!("chute « {name} » inconnue ; chutes : {}", known()))?;
        let view = text(args, "view").map(view_of).transpose()?;
        let id = opt_id(args, "id")?;
        let entity = id.map(|id| self.human(id)).transpose()?;
        let place = match args.get("position").filter(|v| !v.is_null()) {
            Some(v) => Some(
                serde_json::from_value::<DVec3>(v.clone())
                    .ok()
                    .filter(|p| p.is_finite())
                    .ok_or("argument « position » invalide : [x, y, z] attendu")?,
            ),
            None => None,
        };
        let yaw = number(args, "yaw", -360.0, 360.0)?;
        let mut commands: Vec<Command> = cube_if_missing(self.assets_root).into_iter().collect();
        let stride = if let Some(entity) = entity {
            se_anim::falls::stride_of(&self.engine.world, entity)
        } else {
            let path = self.assets_root.join(PERSON);
            if !path.exists() {
                commands.push(Command::WriteFile {
                    path: path.display().to_string(),
                    contents: Some(PERSON_GLB.to_vec()),
                });
            }
            let own = se_anim::skeleton::skeleton_from_glb_bytes(PERSON_GLB).ok();
            own.and_then(|s| Some(s.clips.get(s.clip_index("marche")?)?.duration))
        };
        let scene = fall.scene();
        let order = FallOrder {
            id,
            model: PERSON,
            cube: se_building::CUBE_MODEL,
            place,
            yaw,
            view,
            stride,
        };
        let (camera, staged) = order.commands(&scene, &mut self.engine.world)?;
        commands.extend(staged);
        self.execute(
            client,
            "body_fall",
            Command::Batch {
                label: format!("chute : {}", fall.label()),
                commands,
            },
        )?;
        let id = match id {
            Some(id) => id,
            None => {
                let world = &mut self.engine.world;
                let mut query = world.query::<(&EntityId, &Name)>();
                (query.iter(world))
                    .filter(|(_, n)| n.0 == PERSON_NAME)
                    .map(|(id, _)| *id)
                    .max()
                    .ok_or("personnage de la chute introuvable")?
            }
        };
        let ticks = (scene.seconds / 0.05).ceil() as u32;
        let summary = format!(
            "{} : l'entité {id} tombera dans {} s de simulation",
            fall.label(),
            scene.at
        );
        let value = json!({
            "summary": summary,
            "id": id.0,
            "fall": fall.id(),
            "starts_after": scene.at,
            "ticks": ticks,
            "camera": { "eye": camera.0, "look_at": camera.1 },
            "reference": { "pelvis_speed": round(scene.pelvis_speed), "ground_force_n": scene.ground_force, "mass": REFERENCE_MASS },
        });
        Ok((vec![json_text(&value)], summary))
    }

    fn body_flesh(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let entity = self.human(id)?;
        let world = &self.engine.world;
        let mut flesh = world.get::<Flesh>(entity).copied().unwrap_or_default();
        if let Some(x) = number(args, "corpulence", 0.3, 2.5)? {
            flesh.fat = x;
        }
        if let Some(x) = number(args, "firmness", 0.3, 4.0)? {
            flesh.firm = x;
        }
        if let Some(b) = args.get("visible").and_then(Value::as_bool) {
            flesh.shown = b;
        }
        if let Some(name) = text(args, "calc") {
            flesh.calc = FleshCalc::from_name(name)?;
        }
        let (tone, mass) = (
            number(args, "tone", 0.0, 2.0)?,
            number(args, "mass", 20.0, 250.0)?,
        );
        let mut commands = vec![Command::SetComponent {
            id,
            name: "Flesh".into(),
            value: json_of(&flesh)?,
        }];
        let mut ragdoll = world.get::<ActiveRagdoll>(entity).cloned();
        if tone.is_some() || mass.is_some() {
            let mut next = ragdoll.unwrap_or_default();
            next.strength = tone.unwrap_or(next.strength);
            next.mass = mass.unwrap_or(next.mass);
            commands.push(Command::SetComponent {
                id,
                name: "ActiveRagdoll".into(),
                value: json_of(&next)?,
            });
            ragdoll = Some(next);
        }
        let label = format!("corps de l'entité {id}");
        self.execute(client, "body_flesh", Command::Batch { label, commands })?;
        let ragdoll = ragdoll.unwrap_or_default();
        let summary = format!(
            "entité {id} : corpulence {}, fermeté {}, tonus {}, {} kg{}",
            round(flesh.fat),
            round(flesh.firm),
            round(ragdoll.strength),
            round(ragdoll.mass),
            if flesh.shown { "" } else { ", peau rigide" }
        );
        let value = json!({ "summary": summary, "corpulence": round(flesh.fat), "firmness": round(flesh.firm), "tone": round(ragdoll.strength), "mass": round(ragdoll.mass), "visible": flesh.shown, "calc": flesh.calc.name() });
        Ok((vec![json_text(&value)], summary))
    }

    fn body_study(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let entity = self.human(id)?;
        let name = "BodyStudy".to_owned();
        let known = self.engine.world.get::<BodyStudy>(entity).copied();
        let (command, summary) = if args.get("off").and_then(Value::as_bool) == Some(true) {
            if known.is_none() {
                return Err(format!("l'entité {id} n'est pas étudiée"));
            }
            (
                Command::RemoveComponent { id, name },
                format!("entité {id} : personnage ordinaire"),
            )
        } else {
            let view = match text(args, "view") {
                Some(v) => view_of(v)?,
                None => known.map_or(StudyView::Skin, |s| s.view),
            };
            (
                Command::SetComponent {
                    id,
                    name,
                    value: json_of(&BodyStudy { view })?,
                },
                format!("entité {id} : vue « {} »", view.name()),
            )
        };
        self.execute(client, "body_study", command)?;
        // Les mesures se font sur le corps physique.
        if known.is_none() && self.engine.world.get::<ActiveRagdoll>(entity).is_none() {
            let value = json_of(&ActiveRagdoll::default())?;
            self.set_component_cmd(client, "body_study", id, "ActiveRagdoll", value)?;
        }
        Ok((vec![json_text(&json!({ "summary": summary }))], summary))
    }

    fn body_measure(&mut self, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let entity = self.human(id)?;
        let shown = args.get("muscles").and_then(Value::as_u64).unwrap_or(8) as usize;
        let world = &self.engine.world;
        if world.get::<BodyStudy>(entity).is_none() {
            return Err(format!(
                "l'entité {id} n'est pas étudiée ; appeler body_study {{\"id\": {id}}} puis step"
            ));
        }
        let report = (world.get_resource::<BodyGauges>())
            .and_then(|g| g.0.get(&entity))
            .map(|g| g.report.clone())
            .ok_or_else(|| {
                format!(
                    "aucune mesure de l'entité {id} pour l'instant : avancer d'un tick avec step"
                )
            })?;
        let state = world.get::<ActiveRagdoll>(entity).map(|r| r.state.name());
        let mut muscles = report.muscles.clone();
        muscles.sort_by(|a, b| {
            let most = |m: &(_, _, [f32; 2])| m.2[0].max(m.2[1]);
            most(b).total_cmp(&most(a))
        });
        let muscles: Vec<Value> = (muscles.iter().take(shown))
            .map(|(key, name, [right, left])| {
                json!({ "id": key, "name": name, "right": round(*right), "left": round(*left) })
            })
            .collect();
        let limbs: Vec<Value> = (report.limbs.iter())
            .map(|l| json!({ "limb": l.limb, "deformation_mm": round(l.deformation_mm), "peak_mm": round(l.peak_mm), "joint": round(l.joint) }))
            .collect();
        let value = json!({
            "id": id.0,
            "state": state,
            "seconds": round(report.seconds),
            "ground_force_n": report.ground_force.round(),
            "peak_ground_force_n": report.peak_ground_force.round(),
            "pelvis_speed": round(report.pelvis_speed),
            "peak_pelvis_speed": round(report.peak_pelvis_speed),
            "peak_deformation_mm": round(report.peak_deformation()),
            "limbs": limbs,
            "muscles": muscles,
        });
        let summary = format!(
            "entité {id} : {:.1} kN au plus fort, bassin à {:.1} m/s, chair écrasée de {:.0} mm",
            report.peak_ground_force * 1e-3,
            report.peak_pelvis_speed,
            report.peak_deformation()
        );
        Ok((vec![json_text(&value)], summary))
    }

    /// Vues demandées par `views`.
    fn wanted_views(
        args: &Map<String, Value>,
        usual: &[StudyView],
    ) -> Result<Vec<StudyView>, String> {
        match args.get("views").and_then(Value::as_array) {
            Some(list) if !list.is_empty() && list.len() <= 4 => (list.iter())
                .map(|v| view_of(v.as_str().unwrap_or_default()))
                .collect(),
            Some(_) => Err("« views » : 1 à 4 vues".into()),
            None => Ok(usual.to_vec()),
        }
    }

    /// Point de vue de côté, tout le corps dans l'image, pour ce que `request` ne dit pas.
    fn frame_body(&self, entity: Entity, request: &mut ScreenshotRequest) {
        let (middle, reach) = self.body_extent(entity);
        let at = Vec3::from(request.look_at.unwrap_or(middle.to_array()));
        let away = Vec3::new(0.885, 0.244, -0.397) * (reach * 2.3).max(1.5);
        request.look_at = Some(at.to_array());
        request.eye = request.eye.or(Some((at + away).to_array()));
    }

    /// Le personnage sous chaque vue, au même instant, dans une seule image.
    fn study_image(
        &mut self,
        entity: Entity,
        views: &[StudyView],
        request: &ScreenshotRequest,
    ) -> Result<RgbaImage, String> {
        let before = self.engine.world.get::<BodyStudy>(entity).copied();
        let mut images = Vec::new();
        let mut failed = None;
        for view in views {
            if let Ok(mut e) = self.engine.world.get_entity_mut(entity) {
                e.insert(BodyStudy { view: *view });
            }
            let shot = self.capture(request).and_then(|png| {
                image::load_from_memory(&png)
                    .map(|i| i.to_rgba8())
                    .map_err(|e| e.to_string())
            });
            match shot {
                Ok(image) => images.push(image),
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        // La scène n'a pas changé : l'état d'avant revient, même après un échec.
        if let Ok(mut e) = self.engine.world.get_entity_mut(entity) {
            match before {
                Some(study) => e.insert(study),
                None => e.remove::<BodyStudy>(),
            };
        }
        match failed {
            Some(e) => Err(e),
            None => Ok(montage(&images, (request.width, request.height))),
        }
    }

    fn body_views(&mut self, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let entity = self.human(id)?;
        let usual = [StudyView::Skin, StudyView::Muscles, StudyView::Bones];
        let wanted = Self::wanted_views(args, &usual)?;
        let mut request = screenshot_request(args)?;
        self.frame_body(entity, &mut request);
        let png = png_of(&self.study_image(entity, &wanted, &request)?)?;
        let names: Vec<&str> = wanted.iter().map(|v| v.name()).collect();
        let summary = format!("entité {id} : vues {}", names.join(", "));
        Ok((
            vec![ToolContent::Text(summary.clone()), ToolContent::Png(png)],
            summary,
        ))
    }

    fn body_film(&mut self, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let entity = self.human(id)?;
        let wanted = Self::wanted_views(args, &[StudyView::Strain, StudyView::Inside])?;
        let seconds = number(args, "seconds", 0.1, 8.0)?.unwrap_or(1.0);
        let slow = number(args, "slow", 1.0, 20.0)?.unwrap_or(5.0);
        let count = (seconds * slow * FILM_RATE).round().max(2.0) as usize;
        if count > FILM_MOST {
            return Err(format!(
                "{count} images, {FILM_MOST} au plus : réduire « seconds » ou « slow »"
            ));
        }
        let rel = text(args, "path").unwrap_or("captures/corps.gif");
        let path = safe_path(self.assets_root, rel, "gif")?;
        let mut asked = screenshot_request(args)?;
        if args.get("width").is_none_or(Value::is_null) {
            (asked.width, asked.height) = (640, 360);
        }
        self.run.paused = true;
        let step = std::time::Duration::from_secs_f32(1.0 / (FILM_RATE * slow));
        let mut request = asked;
        self.frame_body(entity, &mut request);
        let mut images = Vec::with_capacity(count);
        for k in 0..count {
            if k > 0 {
                self.engine.advance(step);
                // La vue suit le corps sans à-coup.
                let mut next = asked;
                self.frame_body(entity, &mut next);
                let follow = |from: Option<[f32; 3]>, to: Option<[f32; 3]>| {
                    from.zip(to)
                        .map(|(a, b)| Vec3::from(a).lerp(Vec3::from(b), 0.15).to_array())
                };
                next.eye = follow(request.eye, next.eye);
                next.look_at = follow(request.look_at, next.look_at);
                request = next;
            }
            images.push(self.study_image(entity, &wanted, &request)?);
        }
        let mut gif = Vec::new();
        {
            let fail = |e: image::ImageError| format!("GIF : {e}");
            let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut gif, 10);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .map_err(fail)?;
            let delay = image::Delay::from_numer_denom_ms(1000, FILM_RATE as u32);
            for image in &images {
                let frame = image::Frame::from_parts(image.clone(), 0, 0, delay);
                encoder.encode_frame(frame).map_err(fail)?;
            }
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("dossier impossible : {e}"))?;
        }
        std::fs::write(&path, &gif).map_err(|e| format!("« {rel} » impossible à écrire : {e}"))?;
        let summary = format!(
            "entité {id} : {} s filmées, ralenti ×{}, {count} images dans « {rel} »",
            round(seconds),
            round(slow)
        );
        let value = json!({ "summary": summary, "gif": rel, "frames": count, "seconds": round(seconds), "slow": round(slow) });
        // L'image du milieu suffit à vérifier le cadrage.
        let png = png_of(&images[count / 2])?;
        Ok((vec![json_text(&value), ToolContent::Png(png)], summary))
    }

    fn body_compare(&mut self, args: &Map<String, Value>) -> Out {
        let id = required_id(args)?;
        let entity = self.human(id)?;
        let learned =
            network().ok_or("le réseau de la chair livré avec le moteur est illisible")?;
        let (_, model) = self.anim_entity(id)?;
        let mesh = se_render::ModelData::from_glb_file(self.assets_root.join(&model))
            .map_err(|e| e.to_string())?;
        let world = &self.engine.world;
        let posed = se_anim::evaluate_entity(world, entity, 0.0, None).ok_or_else(|| {
            format!("l'entité {id} n'a pas de pose : avancer d'un tick avec step")
        })?;
        let physics = (world.get_resource::<Physics3d>())
            .ok_or("aucun décor physique : avancer d'un tick avec step")?;
        let filter = QueryFilter3d::solid_ground()
            .excluding(entity)
            .measured_from(posed.origin);
        let skin = mesh
            .meshes
            .iter()
            .flat_map(|m| m.vertices.iter().zip(&m.skin));
        let flesh = world.get::<Flesh>(entity).copied().unwrap_or_default();
        let found = compare(
            &posed.skeleton,
            flesh.build(),
            (&posed.root, &posed.palette()),
            (physics.rapier(), &filter),
            skin.map(|(v, s)| (Vec3::from(v.position), s.joints, s.weights)),
            &learned,
        )
        .ok_or("ce personnage n'a pas de chair")?;
        let mut request = screenshot_request(args)?;
        self.frame_body(entity, &mut request);
        let shots = self.flesh_shots(entity, flesh, &request);
        let [near, far] = found.gap_mm;
        let [exact, light] = found.spent_us;
        let summary = format!(
            "entité {id} : 95 % de la peau à moins de {near:.1} mm de la chair exacte ; processeur {exact:.0} µs par image pour l'exacte, {light:.0} µs pour l'apprise"
        );
        let mut value = json!({
            "summary": summary,
            "gap_mm": { "95_percent": round(near), "99_percent": round(far) },
            "cpu_us": { "exact": exact.round(), "learned": light.round() },
            "known": round(found.known),
            "limbs_given_back_to_exact": found.foreign,
            "learned_from_bodies": LEARNED_FROM,
            "network": { "data": learned.card.data, "knows": learned.card.knows, "error_mm": learned.card.error },
        });
        let mut reply = Vec::new();
        match shots {
            Ok(image) => reply.push(ToolContent::Png(png_of(&image)?)),
            // Les mesures restent utiles sans carte graphique.
            Err(e) => value["captures"] = json!(e),
        }
        reply.insert(0, json_text(&value));
        Ok((reply, summary))
    }

    /// La chair exacte à gauche, l'apprise à droite, tassées dans la même pose.
    fn flesh_shots(
        &mut self,
        entity: Entity,
        before: Flesh,
        request: &ScreenshotRequest,
    ) -> Result<RgbaImage, String> {
        let world = &mut self.engine.world;
        let had = world.get::<Flesh>(entity).is_some();
        let study = world.get::<BodyStudy>(entity).copied();
        // La chair mesurée par le jeu remplacerait celle qu'on compare.
        let gauge = (world.get_resource_mut::<BodyGauges>()).and_then(|mut g| g.0.remove(&entity));
        let mut shots = Vec::new();
        for calc in [FleshCalc::Exact, FleshCalc::Learned] {
            if let Ok(mut e) = self.engine.world.get_entity_mut(entity) {
                e.remove::<BodyStudy>();
                e.insert(Flesh { calc, ..before });
            }
            shots.push(self.capture(request).and_then(|png| {
                let image = image::load_from_memory(&png).map_err(|e| e.to_string())?;
                Ok(image.to_rgba8())
            }));
        }
        let world = &mut self.engine.world;
        if let Ok(mut e) = world.get_entity_mut(entity) {
            if had {
                e.insert(before);
            } else {
                e.remove::<Flesh>();
            }
            if let Some(study) = study {
                e.insert(study);
            }
        }
        if let (Some(gauge), Some(mut all)) = (gauge, world.get_resource_mut::<BodyGauges>()) {
            all.0.insert(entity, gauge);
        }
        let shots: Vec<RgbaImage> = shots.into_iter().collect::<Result<_, _>>()?;
        Ok(montage(&shots, (request.width, request.height)))
    }

    /// Milieu du corps et rayon de la boule qui le contient (m).
    fn body_extent(&self, entity: Entity) -> (Vec3, f32) {
        let joints = se_anim::entity_joint_positions(&self.engine.world, entity);
        let points: Vec<Vec3> = joints.into_iter().flatten().map(|(_, p)| p).collect();
        let start = (Vec3::MAX, Vec3::MIN);
        let (low, high) = (points.iter()).fold(start, |(a, b), p| (a.min(*p), b.max(*p)));
        if low.x > high.x {
            return (Vec3::Y, 1.0);
        }
        // Les os s'arrêtent avant le bout des membres.
        ((low + high) * 0.5, (high - low).length() * 0.5 + 0.08)
    }
}
