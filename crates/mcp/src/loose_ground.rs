//! Phases 176 et 188 : outils MCP du sable, de la neige et de la boue. « Fais marcher ce personnage
//! dans la neige et donne la force du sol » : `soil_walk`.

use std::time::Duration;

use glam::{DVec3, Quat, Vec3};
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::{SoilBench, SoilTrial, Transform3d};
use se_grains::GroundFelt;
use se_grains::authoring::{Plan, describe, ground_command, shape_command};
use se_grains::bench::{Asked, BenchRequest, Recording, SoilTest, bench_command, wait};
use se_physics::CharacterController;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ScreenshotRequest, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "loose_ground",
    "loose_shape",
    "loose_state",
    "soil_walk",
    "soil_trial",
    "soil_bench",
];

/// Attente d'un essai, au plus : au-delà, on rend où en est le calcul.
const PATIENCE: Duration = Duration::from_millis(250);
/// Marche la plus longue de `soil_walk` (s).
const WALK: f32 = 60.0;
/// Lignes du relevé d'une marche, au plus.
const LINES: usize = 40;

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let vec2 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
    let soil = json!({ "type": "string", "enum": ["sand", "snow", "mud"] });
    let entity = json!({ "type": "integer", "minimum": 1 });
    let test = json!({
        "trial": { "type": "string", "enum": ["cylinder", "step", "wheel", "slope"] },
        "soil": soil,
        "load": { "type": "number", "exclusiveMinimum": 0 },
        "of": entity,
        "slope": { "type": "number", "minimum": 0, "maximum": 60 }
    });
    let mut bench = test.clone();
    if let Some(fields) = bench.as_object_mut() {
        fields.insert("id".into(), entity);
        fields.insert("name".into(), json!({ "type": "string" }));
        fields.insert("position".into(), vec3.clone());
        fields.insert("yaw".into(), json!({ "type": "number" }));
        fields.insert(
            "speed".into(),
            json!({ "type": "number", "minimum": 0.01, "maximum": 10 }),
        );
        fields.insert("at".into(), json!({ "type": "number" }));
        fields.insert("image".into(), json!({ "type": "boolean" }));
    }
    vec![
        ToolDef {
            name: "loose_ground",
            description: "Pose une étendue de sable, de neige ou de boue où l'on s'enfonce vraiment (sans `id`), ou la modifie (`id`) : roues, pieds et objets y laissent leur trace, les talus s'éboulent, une voiture s'enlise dans la neige profonde. `position` : centre ; la matière se pose sur le terrain ou la dalle dessous. `size` : X et Z en mètres (défaut 20 × 20) ; `soil` : sand (défaut), snow, mud ; `depth` : épaisseur en mètres (défaut 0,4 sable, 0,3 neige, 0,15 boue) ; `cell` : finesse du relief (défaut 0,05 à 1,6 m selon la taille ; 0,1 montre une roue et un pied). `mounds` : dunes et creux du départ (`at` : X, Z depuis le centre ; `radius` : demi-longueurs ; `height`, négative pour un creux ; `yaw` en degrés). `reset` efface traces et trous. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec2,
                    "soil": soil,
                    "depth": { "type": "number", "minimum": 0, "maximum": 20 },
                    "cell": { "type": "number", "minimum": 0.02, "maximum": 2 },
                    "mounds": { "type": "array", "items": {
                        "type": "object",
                        "properties": { "at": vec2, "radius": vec2,
                            "height": { "type": "number" }, "yaw": { "type": "number" } },
                        "required": ["at", "radius", "height"], "additionalProperties": false } },
                    "reset": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "loose_shape",
            description: "Façonne un sol meuble à cet endroit. `shape` : `dune` (« mets une dune » : `position` suffit), `hole` (une pelle creuse un trou et jette la matière à côté ; `leave: false` l'emporte), `heap` (verse `liters` litres en tas). `radius` : demi-largeurs X, Z en mètres (défaut 5 × 3,5 pour une dune, 0,4 pour un trou, 0,3 pour un tas) ; `height` : hauteur d'une dune ou profondeur d'un trou ; `yaw` : rotation d'une dune en degrés. Sans sol meuble à cet endroit, dune et tas créent le leur (`soil`, sable par défaut) ; un trou demande un `loose_ground`. Les bords trop raides s'éboulent ensuite tout seuls (sable : 34°), sans rien perdre. Annulable.",
            schema: object(
                json!({
                    "shape": { "type": "string", "enum": ["dune", "hole", "heap"] },
                    "position": vec3,
                    "soil": soil,
                    "radius": vec2,
                    "height": { "type": "number", "exclusiveMinimum": 0, "maximum": 50 },
                    "liters": { "type": "number", "minimum": 0 },
                    "yaw": { "type": "number" },
                    "leave": { "type": "boolean" }
                }),
                &["shape", "position"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "loose_state",
            description: "Mesure les sables, neiges et boues : masse (kg, elle ne change que si on en verse ou en retire), surface couverte, point le plus haut et le plus bas, empreinte la plus profonde (`deepest_print`, m), `moving` tant que la matière glisse. `points` : à chaque endroit, hauteur de la surface, épaisseur (`deep`), enfoncement subi (`pressed`) et pente en degrés. `felt` : ce que le sol rend à chaque personnage, objet et véhicule qui le touche : force en newtons (`force`, `peak_force` quand le pied se pose, `drag` qui retient les roues), enfoncement en mètres (`sink`), vitesse et part de l'allure gardée (`pace`). `id` : un seul sol. Avancez le jeu avec `step` avant de mesurer.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "points": { "type": "array", "items": vec3, "maxItems": 1024 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "soil_walk",
            description: "Fait marcher un personnage (`CharacterController`) dans le sable, la neige ou la boue et rend la force du sol. En pause seulement, comme `step` : le jeu avance le temps de la marche. `id` : le personnage ; `meters` : distance (défaut 3) ; `direction` : X, Z (défaut : devant lui) ; `speed` : vitesse voulue en m/s (défaut 1,4). Renvoie la force moyenne et la plus forte (N), l'enfoncement (m), la vitesse vraiment tenue, la part de l'allure gardée, le relevé dans le temps et une image des empreintes (`image: false` pour s'en passer). Pose d'abord un sol avec `loose_ground`. La courbe exacte d'un seul pas : `soil_trial` avec `of`.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "meters": { "type": "number", "exclusiveMinimum": 0, "maximum": 50 },
                    "direction": vec2,
                    "speed": { "type": "number", "exclusiveMinimum": 0, "maximum": 10 },
                    "image": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "soil_trial",
            description: "Calcule un essai de sable, de neige ou de boue en vrais grains, sans rien poser dans la scène, et le compare aux lois et aux mesures publiées. `trial` : `cylinder` (un cylindre de matière lâché, défaut), `step` (le pas d'une personne dans 10 cm : `load` en kg, 80 par défaut, ou `of` : un personnage de la scène dont on prend la masse), `wheel` (une roue de 64 cm : `load` en newtons, 3300 par défaut), `slope` (une couche sur une pente, `slope` en degrés). `soil` : sand (défaut), snow, mud. Renvoie `verdict`, chaque mesure (force, enfoncement, rayon, hauteur, vitesse) avec sa valeur attendue s'il y en a une, et la courbe dans le temps. Le premier appel lance le calcul (quelques secondes à une minute) et renvoie `progress` : rappelle le même outil jusqu'au `verdict`. Pour le voir : soil_bench.",
            schema: object(test, &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "soil_bench",
            description: "Pose dans la scène un bac où un essai de sable, de neige ou de boue se rejoue en vrais grains (sans `id`), ou change ce banc (`id`). Mêmes champs que soil_trial. `position` : milieu du dessous ; `yaw` en degrés ; `speed` : vitesse de lecture (défaut 0.5, deux fois plus lent que le vrai) ; `at` : arrête sur cet instant en secondes (négatif : relance). Renvoie les mesures et une image (`image: false` pour s'en passer) ; tant que le calcul tourne, renvoie `progress` : rappelle avec le même `id`. Plusieurs bancs côte à côte partent ensemble, pratique pour comparer trois matières. Annulable.",
            schema: object(bench, &[]),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn request<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

/// Marche demandée à un personnage.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WalkRequest {
    id: EntityId,
    #[serde(default = "WalkRequest::meters")]
    meters: f32,
    direction: Option<[f32; 2]>,
    #[serde(default = "WalkRequest::speed")]
    speed: f32,
    #[serde(default = "WalkRequest::image")]
    image: bool,
}

impl WalkRequest {
    fn meters() -> f32 {
        3.0
    }

    fn speed() -> f32 {
        1.4
    }

    fn image() -> bool {
        true
    }
}

fn round(v: f32) -> Value {
    json!((f64::from(v) * 1000.0).round() / 1000.0)
}

fn place_of(world: &se_ecs::world::World, entity: Entity) -> Transform3d {
    world
        .get::<Transform3d>(entity)
        .copied()
        .unwrap_or_default()
}

impl ToolContext<'_> {
    /// Fait marcher un personnage et relève la force du sol à chaque pas de la partie.
    fn soil_walk(&mut self, args: &Map<String, Value>) -> Out {
        let ask: WalkRequest = request(args)?;
        if !self.run.paused {
            return Err("soil_walk n'est possible qu'en pause : appelez d'abord pause".to_owned());
        }
        if !(ask.meters > 0.0 && ask.meters <= 50.0 && ask.speed > 0.0 && ask.speed <= 10.0) {
            return Err("« meters » va de 0 à 50 et « speed » de 0 à 10".to_owned());
        }
        let world = &mut self.engine.world;
        let entity = se_command::entity_by_id(world, ask.id).map_err(|e| e.to_string())?;
        let start = place_of(world, entity);
        let ahead = Quat::from_rotation_y(start.rotation.y.to_radians()) * Vec3::NEG_Z;
        let way = ask
            .direction
            .map_or(ahead, |[x, z]| Vec3::new(x, 0.0, z))
            .normalize_or(Vec3::NEG_Z);
        let Some(mut who) = world.get_mut::<CharacterController>(entity) else {
            return Err(format!(
                "l'entité {} n'est pas un personnage : il lui faut un composant `CharacterController`",
                ask.id
            ));
        };
        let was = who.input;
        who.input.wish = way * ask.speed;
        who.input.facing = None;
        let dt = (self.engine.world.get_resource::<se_core::FixedStep>()).map_or(0.05, |s| s.0);
        let (mut time, mut gone) = (0.0, 0.0);
        let mut seen = Vec::new();
        while gone < ask.meters && time < WALK {
            self.engine.run_ticks(1);
            time += dt;
            let world = &self.engine.world;
            let moved = place_of(world, entity).position() - start.position();
            gone = moved.as_vec3().dot(way);
            if let Some(felt) = world
                .get_resource::<GroundFelt>()
                .and_then(|g| g.of(entity))
            {
                seen.push((time, gone, *felt));
            }
        }
        // L'image se prend en marche ; il ne s'arrête qu'ensuite.
        let picture = (ask.image && self.screenshot.is_some())
            .then(|| self.walk_image(entity, start.position(), way));
        if let Some(mut who) = self.engine.world.get_mut::<CharacterController>(entity) {
            who.input = was;
        }
        if seen.is_empty() {
            return Err(format!(
                "l'entité {} a avancé de {gone:.1} m sans toucher de sable, de neige ni de boue : posez un sol sous elle avec `loose_ground`",
                ask.id
            ));
        }
        let count = seen.len() as f32;
        let mean =
            |f: fn(&se_grains::Felt) -> f32| seen.iter().map(|s| f(&s.2)).sum::<f32>() / count;
        let most =
            |f: fn(&se_grains::Felt) -> f32| seen.iter().map(|s| f(&s.2)).fold(0.0, f32::max);
        // Parti de l'arrêt, il lui faut un instant pour prendre son allure.
        let settled = &seen[seen.len() / 3..];
        let held = settled.iter().map(|s| s.2.speed).sum::<f32>() / settled.len() as f32;
        let every = seen.len().div_ceil(LINES);
        let curve: Vec<Value> = (seen.iter().step_by(every))
            .map(|(t, d, f)| {
                json!([
                    round(*t),
                    round(*d),
                    round(f.force),
                    round(f.peak),
                    round(f.sink),
                    round(f.speed)
                ])
            })
            .collect();
        let soil = seen[seen.len() - 1].2.soil;
        let force = mean(|f| f.force);
        let mut out = json!({
            "id": ask.id,
            "soil": soil,
            "meters": round(gone),
            "seconds": round(time),
            "force": force.round(),
            "peak_force": most(|f| f.peak).round(),
            "sink": round(most(|f| f.sink)),
            "speed": round(held),
            "wanted_speed": round(ask.speed),
            "pace": round(mean(|f| f.pace)),
            "curve_columns": ["seconds", "meters", "force", "peak_force", "sink", "speed"],
            "curve": curve,
        });
        let mut content = Vec::new();
        match picture {
            Some(Ok(png)) => content.push(ToolContent::Png(png)),
            Some(Err(e)) => out["image"] = json!(e),
            None => {}
        }
        content.insert(0, json_text(&out));
        let summary = format!(
            "{gone:.1} m de marche : le sol porte {force:.0} N, enfoncement {:.0} cm",
            most(|f| f.sink) * 100.0
        );
        Ok((content, summary))
    }

    /// Le marcheur et ses empreintes, de trois quarts.
    fn walk_image(&mut self, entity: Entity, start: DVec3, way: Vec3) -> Result<Vec<u8>, String> {
        let now = place_of(&self.engine.world, entity).position();
        let long = (now - start).length().min(6.0) as f32;
        let side = Vec3::new(-way.z, 0.0, way.x);
        let middle = now - DVec3::from(way * 0.4 * long);
        let eye = middle + DVec3::from(side * (1.6 + 0.45 * long) + way * (1.4 + 0.3 * long));
        self.soil_shot(eye + DVec3::Y * 1.9, middle + DVec3::Y * 0.45)
    }

    fn soil_shot(&mut self, eye: DVec3, look_at: DVec3) -> Result<Vec<u8>, String> {
        let shot = ScreenshotRequest {
            width: 1280,
            height: 720,
            center: None,
            view_height: None,
            eye: Some(eye.as_vec3().to_array()),
            look_at: Some(look_at.as_vec3().to_array()),
        };
        match self.screenshot.as_mut() {
            Some(capture) => capture(self.engine, &shot),
            None => Err("capture indisponible : ce moteur tourne sans rendu".to_owned()),
        }
    }

    fn soil_trial(&mut self, args: &Map<String, Value>) -> Out {
        let request: BenchRequest = request(args)?;
        let mut from = SoilBench::default();
        if request.of.is_some() {
            from.trial = SoilTrial::Step;
        }
        let test = SoilTest::of(&request.bench(&mut self.engine.world, from)?)?;
        Ok(match wait(test, PATIENCE) {
            Asked::Ready(recording) => (vec![json_text(&recording.report())], recording.verdict()),
            Asked::Working(done) => {
                let out = json!({ "progress": round(done),
                    "note": "calcul en cours : rappelez soil_trial avec les mêmes réglages" });
                (vec![json_text(&out)], "essai en cours de calcul".to_owned())
            }
        })
    }

    fn soil_bench(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut args = args.clone();
        let image = args.remove("image").is_none_or(|v| v != json!(false));
        let request: BenchRequest = request(&args)?;
        // Rappelé avec son seul `id` : on ne fait que regarder.
        let looks = args.len() == 1 && request.id.is_some();
        let (plan, bench) = bench_command(&mut self.engine.world, &request)?;
        if !looks {
            self.execute(client, "soil_bench", plan.command)?;
        }
        let mut out = json!({ "id": plan.id, "summary": plan.summary });
        let mut content = Vec::new();
        let test = SoilTest::of(&bench)?;
        match wait(test, PATIENCE) {
            Asked::Ready(recording) => {
                out["result"] = recording.report();
                if image && self.screenshot.is_some() {
                    match self.bench_picture(plan.id, &recording, bench.at) {
                        Ok(png) => content.push(ToolContent::Png(png)),
                        Err(e) => out["image"] = json!(e),
                    }
                }
            }
            Asked::Working(done) => {
                out["progress"] = round(done);
                out["note"] = json!("calcul en cours : rappelez soil_bench avec cet `id`");
            }
        }
        content.insert(0, json_text(&out));
        Ok((content, plan.summary))
    }

    /// Le bac à l'instant `at`, ou au plus parlant. L'essai lui-même n'avance pas.
    fn bench_picture(
        &mut self,
        id: EntityId,
        recording: &Recording,
        at: Option<f32>,
    ) -> Result<Vec<u8>, String> {
        let world = &mut self.engine.world;
        let entity = se_command::entity_by_id(world, id).map_err(|e| e.to_string())?;
        let place = place_of(world, entity);
        let whole = recording.test.seconds();
        let telling = match recording.test.trial {
            SoilTrial::Step => 0.45,
            SoilTrial::Slope => 0.5,
            SoilTrial::Wheel => 0.8,
            SoilTrial::Cylinder => 1.0,
        };
        if let Some(mut bench) = world.get_mut::<SoilBench>(entity) {
            bench.at = Some(at.unwrap_or(telling * whole));
        }
        let size = recording.test.size();
        let turn = Quat::from_rotation_y(place.rotation.y.to_radians());
        // Un cylindre s'étale sur les deux tiers de son bac.
        let share = if recording.test.trial == SoilTrial::Cylinder {
            0.66
        } else {
            1.0
        };
        let wide = (share * size.x.max(size.z)).max(0.4);
        let middle = Vec3::Y * (0.5 * size.y).max(0.06);
        let eye = middle + Vec3::new(0.35, 0.55, 0.95) * wide * 1.15;
        let put = |p: Vec3| place.position() + DVec3::from(turn * p);
        let png = self.soil_shot(put(eye), put(middle));
        if let Some(mut bench) = self.engine.world.get_mut::<SoilBench>(entity) {
            bench.at = at;
        }
        png
    }

    fn run_loose(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let out = json!({ "id": plan.id, "done": plan.summary });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_loose(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "loose_ground" => request(args)
                .and_then(|r| ground_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_loose(client, tool, plan)),
            "loose_shape" => request(args)
                .and_then(|r| shape_command(&mut self.engine.world, &r))
                .and_then(|plan| self.run_loose(client, tool, plan)),
            "loose_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let points = args.get("points").cloned().unwrap_or(json!([]));
                let points: Vec<[f64; 3]> = match serde_json::from_value(points) {
                    Ok(points) => points,
                    Err(e) => return Some(Err(format!("« points » : {e}"))),
                };
                let state = describe(&mut self.engine.world, id, &points);
                let count = state["grounds"].as_array().map_or(0, Vec::len);
                Ok((vec![json_text(&state)], format!("{count} sol(s) meuble(s)")))
            }
            "soil_walk" => self.soil_walk(args),
            "soil_trial" => self.soil_trial(args),
            "soil_bench" => self.soil_bench(client, args),
            _ => return None,
        })
    }
}
