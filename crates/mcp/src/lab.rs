//! Phase 204 : outils MCP du laboratoire. « Casse cette planche au banc et montre la courbe » :
//! `test_bench` pose la machine et rend la courbe, l'écart et l'image ; `material_test` ne fait
//! que le calcul.

use glam::{DVec3, Quat, Vec3};
use se_destruction::lab::{BenchRequest, Layout, Report, Trial, bench_command, moment, run};
use se_ecs::Transform3d;
use serde_json::{Map, Value, json};

use crate::destruction::request;
use crate::dispatch::{Out, ScreenshotRequest, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &["material_test", "test_bench"];

/// Points de la courbe rendus à l'IA.
const POINTS: usize = 60;

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let id = json!({ "type": "integer", "minimum": 1 });
    let positive = json!({ "type": "number", "exclusiveMinimum": 0 });
    let test = json!({
        "of": id,
        "material": { "type": "string" },
        "trial": { "type": "string", "enum": ["tension", "compression", "bending", "impact"] },
        "size": vec3,
        "notch": { "type": "number", "minimum": 0 },
        "rebar": { "type": "number", "minimum": 0 },
        "grain": { "type": "number", "minimum": 0, "maximum": 90 },
        "mass": positive,
        "speed": positive
    });
    let mut bench = test.clone();
    if let Some(fields) = bench.as_object_mut() {
        fields.insert("id".into(), id);
        fields.insert("name".into(), json!({ "type": "string" }));
        fields.insert("position".into(), vec3);
        fields.insert("yaw".into(), json!({ "type": "number" }));
        fields.insert(
            "duration".into(),
            json!({ "type": "number", "minimum": 0.5, "maximum": 600 }),
        );
        fields.insert("run".into(), json!({ "type": "boolean" }));
        fields.insert(
            "progress".into(),
            json!({ "type": "number", "minimum": 0, "maximum": 1 }),
        );
        fields.insert("image".into(), json!({ "type": "boolean" }));
    }
    vec![
        ToolDef {
            name: "material_test",
            description: "Essaie une matière comme en laboratoire, par le calcul seul, sans rien poser dans la scène : `trial` tension (traction), compression, bending (flexion trois points) ou impact (choc). Renvoie la courbe [course en mm, force en N, part fissurée], la force et la contrainte maximales, l'énergie, ce qu'on verrait (`verdict`) et l'écart en % avec la valeur mesurée et publiée (`expected`). `material` : matière réelle (« pin », « béton », « verre trempé », « acier »…), ou `of` : un objet de la scène, dont la matière et la taille sont reprises. Le reste est facultatif : `size` (longueur entre appuis, largeur, hauteur en mètres), `notch` (entaille en mètres), `rebar` (part d'acier dans la section, 0.01 = 1 %), `grain` (degrés entre l'effort et les fibres du bois, 90 = en travers), `mass` et `speed` (choc). Pour voir l'essai : test_bench.",
            schema: object(test, &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "test_bench",
            description: "Casse une matière sur une vraie machine d'essai posée dans la scène, avec sa courbe qui se trace en direct à côté de la valeur mesurée. Sans `id`, pose une machine à `position` (milieu du dessous) ; avec `id`, change l'essai de cette machine et le relance. Mêmes champs que material_test ; `of` essaie la matière et la taille d'un objet de la scène, qui reste intact. `duration` : secondes de l'essai (défaut 8) ; `run: false` l'arrête ; `progress` (0 à 1) montre un moment précis sans attendre. Renvoie la courbe, l'écart, puis une image de l'éprouvette au moment demandé, ou à la force maximale (`image: false` pour s'en passer). L'essai avance avec le jeu (step ou play) ; destruction_state dit où il en est. Annulable en une fois.",
            schema: object(bench, &[]),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
    ]
}

/// Résultat, avec une courbe assez courte pour être lue.
fn shorten(report: &Report) -> Result<Value, String> {
    let mut out = serde_json::to_value(report).map_err(|e| e.to_string())?;
    let n = report.curve.len();
    if n > POINTS {
        // Le sommet reste toujours dans la courbe.
        let top = (0..n).find(|i| report.curve[*i][1] >= report.force);
        let mut kept: Vec<usize> = (0..POINTS).map(|i| i * (n - 1) / (POINTS - 1)).collect();
        kept.extend(top);
        kept.sort_unstable();
        kept.dedup();
        out["curve"] = kept.iter().map(|i| json!(report.curve[*i])).collect();
    }
    out["curve_columns"] = json!(["travel_mm", "force_newtons", "cracked"]);
    Ok(out)
}

/// Avancement le plus parlant : la force maximale, ou l'instant du choc.
fn peak(report: &Report) -> f32 {
    if report.trial == Trial::Impact {
        // Juste avant que la masse touche.
        return 0.48;
    }
    let top = report.curve.iter().position(|p| p[1] >= report.force);
    top.map_or(1.0, |i| moment(report, i))
}

impl ToolContext<'_> {
    fn material_test(&mut self, args: &Map<String, Value>) -> Out {
        let request: BenchRequest = request(args)?;
        let test = request.test(&mut self.engine.world)?;
        let library = se_destruction::library(&self.engine.world)?;
        let report = run(&library, &test)?;
        Ok((vec![json_text(&shorten(&report)?)], report.verdict))
    }

    fn test_bench(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut args = args.clone();
        let image = args.remove("image").is_none_or(|v| v != json!(false));
        let request: BenchRequest = request(&args)?;
        let registry = self.engine.registry.clone();
        let (plan, report) = bench_command(&mut self.engine.world, &registry, &request)?;
        self.execute(client, "test_bench", plan.command)?;
        let mut out =
            json!({ "id": plan.id, "summary": plan.summary, "result": shorten(&report)? });
        let mut content = Vec::new();
        if image && self.screenshot.is_some() {
            match self.bench_image(plan.id, &report, request.progress) {
                Ok(png) => content.push(ToolContent::Png(png)),
                Err(e) => out["image"] = json!(e),
            }
        }
        content.insert(0, json_text(&out));
        Ok((content, plan.summary))
    }

    /// Vue de face de la machine, à un moment de l'essai. L'essai lui-même n'avance pas.
    fn bench_image(
        &mut self,
        id: se_command::EntityId,
        report: &Report,
        progress: Option<f32>,
    ) -> Result<Vec<u8>, String> {
        use se_destruction::lab::TestBench;
        let world = &mut self.engine.world;
        let entity = se_command::entity_by_id(world, id).map_err(|e| e.to_string())?;
        let place = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        let mut was = None;
        if let Some(mut bench) = world.get_mut::<TestBench>(entity) {
            was = Some(bench.progress);
            bench.progress = progress.unwrap_or_else(|| peak(report));
        }
        let frame = Layout::new(report.trial, report.size);
        let turn = Quat::from_rotation_y(place.rotation.y.to_radians());
        // L'éprouvette et le tableau, vus ensemble.
        let wide = 2.0 * frame.half_width + 1.6;
        let middle = Vec3::new(0.62, 0.5 * (frame.top + 0.6), 0.0);
        let back = (0.75 * wide).max(1.25 * (frame.top - 0.4)).max(1.9);
        let at = |p: Vec3| {
            (place.position() + DVec3::from(turn * p))
                .as_vec3()
                .to_array()
        };
        let shot = ScreenshotRequest {
            width: 1280,
            height: 720,
            center: None,
            view_height: None,
            eye: Some(at(middle + Vec3::new(-0.12 * back, 0.16 * back, back))),
            look_at: Some(at(middle)),
        };
        let png = match self.screenshot.as_mut() {
            Some(capture) => capture(self.engine, &shot),
            None => Err("capture indisponible : ce moteur tourne sans rendu".to_owned()),
        };
        if let Some(mut bench) = self.engine.world.get_mut::<TestBench>(entity)
            && let Some(was) = was
        {
            bench.progress = was;
        }
        png
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_lab(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "material_test" => self.material_test(args),
            "test_bench" => self.test_bench(client, args),
            _ => return None,
        })
    }
}
