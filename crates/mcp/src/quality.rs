//! Phase 24 : outils MCP de qualité du rendu.
//!
//! - `get_render_capabilities` : GPU, ray tracing disponible ou pourquoi pas, réglage actuel ;
//! - `set_upscaling` : upscaling temporel / FSR 1 / bilinéaire / aucun, échelle, netteté, résolution dynamique ;
//! - `set_raytracing` : mode de ray tracing (`auto`, `off`, `shadows`, `full`,
//!   `path_tracing`), coupé proprement sur un GPU sans RT ;
//! - `screenshot_path_traced` : capture en path tracing (GPU à RT matériel) ;
//! - `compare_with_reference` (phase 149) : écart entre le temps réel et l'image de référence ;
//! - `set_frame_pacing` (phase 97) : limite de FPS, mode de présentation, latence.
//!
//! Le réglage vit dans le composant `AdvancedRendering` d'une seule entité, modifié par
//! `Command` (annulable, journal IA).

use se_command::{Command, EntityId, assign_ids, id_of};
use se_ecs::{
    AdvancedRendering, GpuCapabilities, HdrMode, HdrOutput, PathTraceRequest, PresentMode,
    RayTracing, ReferenceComparison, Upscaler,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Noms des outils de ce module (groupe « qualité du rendu » du catalogue).
pub(crate) const TOOLS: &[&str] = &[
    "get_render_capabilities",
    "set_upscaling",
    "set_raytracing",
    "screenshot_path_traced",
    "compare_with_reference",
    "set_frame_pacing",
    "set_hdr_output",
    "get_hdr_output",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let upscalers: Vec<&str> = Upscaler::ALL.iter().map(|u| u.name()).collect();
    let rt: Vec<&str> = RayTracing::ALL.iter().map(|r| r.name()).collect();
    vec![
        ToolDef {
            name: "get_render_capabilities",
            description: "Dit ce que le GPU sait faire : nom, ray tracing matériel (ombres RT, path tracing) ou la raison de son absence, agrandisseurs disponibles, et le réglage de qualité actuel (AdvancedRendering).",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_upscaling",
            description: "Règle l'agrandissement : `upscaler` temporal (TAAU maison, le plus fidèle, active la TAA), fsr (AMD FSR 1), bilinear ou off ; `render_scale` 0.25-1 (0.67 qualité, 0.5 performance) ; `sharpness` 0-1 ; `target_fps` > 0 active la résolution dynamique (échelle ajustée entre `min_scale` et 1). Annulable.",
            schema: object(
                json!({
                    "upscaler": { "type": "string", "enum": upscalers },
                    "render_scale": { "type": "number", "minimum": 0.25, "maximum": 1 },
                    "sharpness": { "type": "number", "minimum": 0, "maximum": 1 },
                    "target_fps": { "type": "number", "minimum": 0 },
                    "min_scale": { "type": "number", "minimum": 0.25, "maximum": 1 }
                }),
                &["upscaler"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "set_raytracing",
            description: "Mode de ray tracing matériel : `auto` (le préréglage décide : high/ultra = tout en RT si le GPU le permet), `off` (rendu classique), `shadows` (ombres seulement), `full` (ombres douces + reflets + occlusion, débruités), `path_tracing` (image entière path tracée, référence très lourde). Sur un GPU sans ray tracing matériel, le réglage est gardé mais le rendu se replie (carte d'ombre, SSAO, SSR) ; la réponse le dit. Détails par get_ray_tracing. Annulable.",
            schema: object(
                json!({ "mode": { "type": "string", "enum": rt } }),
                &["mode"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "set_frame_pacing",
            description: "Rythme des images à l'écran : `fps_limit` (0 = aucune limite, sinon 10-1000 ; limiteur à échéances fixes, sans rafale), `present` vsync (pas de déchirure), fast (mailbox : pas de déchirure, moins de latence ; repli vsync) ou immediate (latence minimale, déchirure possible ; repli fast puis vsync), `frame_latency` 1-3 (images en attente d'affichage : 1 = latence minimale, 2 = défaut, 3 = débit maximal), `render_thread` (défaut true : pendant un tick long, le rendu continue sur son propre fil avec des images interpolées ; false : tout sur un fil), `created_frames` (défaut false : ajoute une image calculée entre deux vraies, à partir du mouvement ; plus fluide sur un écran rapide, mais l'image suit la souris avec jusqu'à une image de retard en plus ; 3D en vue unique ; active seulement si l'écran a la place de deux images par vraie image, ex. 60 FPS sur 144 Hz ; jamais comptée dans les FPS). Seuls les champs donnés changent ; `present` à null revient au réglage du joueur. Résultat mesuré par get_render_profile (champ cadence : médiane, 99ᵉ centile, saccades). Annulable.",
            schema: object(
                json!({
                    "fps_limit": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "present": { "type": ["string", "null"], "enum": ["vsync", "fast", "immediate", null] },
                    "frame_latency": { "type": "integer", "minimum": 1, "maximum": 3 },
                    "render_thread": { "type": "boolean" },
                    "created_frames": { "type": "boolean", "default": false }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "set_hdr_output",
            description: "Sortie HDR de la fenêtre du jeu : hautes lumières plus fortes que le blanc sur un écran HDR ; l'interface et les tons moyens ne changent pas. `mode` : off (défaut), auto (HDR si le système dit que l'écran est en mode HDR), on (même s'il ne dit rien). `paper_white` : luminance du blanc de l'interface en cd/m² (0 = réglage du système, sinon 80-1000). `peak` : luminance la plus forte (0 = celle de l'écran, sinon 100-10000). Seuls les champs donnés changent. La fenêtre rouvre son rendu en changeant de mode (moins d'une seconde). Les captures restent en sRGB. Vérifier avec get_hdr_output. Annulable.",
            schema: object(
                json!({
                    "mode": { "type": "string", "enum": HdrMode::ALL.iter().map(|m| m.name()).collect::<Vec<_>>() },
                    "paper_white": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "peak": { "type": "number", "minimum": 0, "maximum": 10000 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "get_hdr_output",
            description: "État de la sortie HDR de la fenêtre : active ou non et pourquoi, blanc de l'interface et pointe en cd/m², marge des hautes lumières (multiple du blanc), pointe annoncée par l'écran, réglage de la scène. L'état suit un changement en moins d'une seconde.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "screenshot_path_traced",
            description: "Image de référence PNG, calculée en path tracing complet (rebonds, textures, verre, lampes, objets lumineux, ciel) : mêmes paramètres que screenshot (`width`, `height`, `eye`, `look_at`) plus `samples` (1-4096, défaut 64 ; plus = moins de grain) et `bounces` (0-32, défaut 32 ; moins = trop sombre dans une pièce claire). Erreur explicite sur un GPU sans ray tracing matériel.",
            schema: object(
                json!({
                    "width": { "type": "integer" },
                    "height": { "type": "integer" },
                    "eye": { "type": "array", "items": { "type": "number" } },
                    "look_at": { "type": "array", "items": { "type": "number" } },
                    "samples": { "type": "integer", "minimum": 1, "maximum": 4096 },
                    "bounces": { "type": "integer", "minimum": 0, "maximum": 32 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "compare_with_reference",
            description: "Vérifie que la lumière d'une scène 3D est juste : rend la même vue en temps réel et en image de référence (path tracing), à la même exposition, et mesure l'écart. Renvoie trois images dans cet ordre (temps réel, référence, carte des écarts : noir = juste, jaune clair = faux) et un JSON : `difference` (écart perceptuel moyen, 0 = identique ; au-dessous de 0.05 l'image est très proche, au-dessus de 0.15 elle est nettement différente), `luminance_ratio` (1 = même luminosité), `regions` (zones les plus fausses, en pixels, « trop clair » ou « trop sombre »), objets absents ou simplifiés. Paramètres de screenshot (`width`, `height`, `eye`, `look_at`), `samples` (1-4096, défaut 256), `bounces` (0-32, défaut 32), `images` (false = JSON seul). Scènes d'essai prêtes : assets/scenes/lumiere/. Causes connues des écarts : docs/lumiere.md. Erreur explicite sur un GPU sans ray tracing matériel.",
            schema: object(
                json!({
                    "width": { "type": "integer" },
                    "height": { "type": "integer" },
                    "eye": { "type": "array", "items": { "type": "number" } },
                    "look_at": { "type": "array", "items": { "type": "number" } },
                    "samples": { "type": "integer", "minimum": 1, "maximum": 4096 },
                    "bounces": { "type": "integer", "minimum": 0, "maximum": 32 },
                    "images": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::READ,
        },
    ]
}

fn number(args: &Map<String, Value>, key: &str) -> Result<Option<f32>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(|n| Some(n as f32))
            .ok_or_else(|| format!("argument « {key} » : nombre attendu, reçu {v}")),
    }
}

impl ToolContext<'_> {
    /// Entité qui porte `AdvancedRendering`, s'il y en a une.
    fn render_quality(&mut self) -> Option<(EntityId, AdvancedRendering)> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        let mut query = world.query::<(se_ecs::entity::Entity, &AdvancedRendering)>();
        let (entity, q) = query.iter(world).next().map(|(e, q)| (e, *q))?;
        id_of(world, entity).map(|id| (id, q))
    }

    /// Capacités du GPU : posées par la capture ; une petite capture les obtient sinon.
    fn gpu_capabilities(&mut self) -> Option<GpuCapabilities> {
        if !self.engine.world.contains_resource::<GpuCapabilities>()
            && let Some(capture) = self.screenshot.as_mut()
        {
            let request = crate::ScreenshotRequest {
                width: 16,
                height: 16,
                center: None,
                view_height: None,
                eye: None,
                look_at: None,
            };
            let _ = capture(self.engine, &request);
        }
        self.engine.world.get_resource::<GpuCapabilities>().cloned()
    }

    fn edit_quality(
        &mut self,
        client: &str,
        tool: &str,
        change: impl FnOnce(&mut AdvancedRendering),
    ) -> Result<(Value, AdvancedRendering), String> {
        let existing = self.render_quality();
        let mut value = existing.map(|(_, q)| q).unwrap_or_default();
        change(&mut value);
        value.validate()?;
        let json_value = serde_json::to_value(value).map_err(|e| e.to_string())?;
        let command = match existing {
            Some((id, _)) => Command::SetComponent {
                id,
                name: "AdvancedRendering".into(),
                value: json_value.clone(),
            },
            None => Command::CreateEntity {
                id: None,
                components: [
                    ("Name".to_owned(), json!("qualité du rendu")),
                    ("AdvancedRendering".to_owned(), json_value.clone()),
                ]
                .into_iter()
                .collect(),
                scene_order: None,
            },
        };
        let res = self.execute(client, tool, command)?;
        let id = existing.map_or(res["id"].clone(), |(id, _)| json!(id.0));
        Ok((json!({ "id": id, "render_quality": json_value }), value))
    }

    fn get_render_capabilities(&mut self) -> Out {
        let caps = self.gpu_capabilities();
        let quality = self.render_quality();
        let value = json!({
            "gpu": caps.as_ref().map(|c| c.adapter.clone()),
            "ray_traced_shadows": caps.as_ref().is_some_and(|c| c.ray_query),
            "path_tracing": caps.as_ref().is_some_and(|c| c.path_tracing),
            "ray_tracing_status": caps.as_ref().map_or_else(
                || "inconnu : ce moteur tourne sans rendu (pas de GPU)".to_owned(),
                |c| c.reason.clone(),
            ),
            "upscalers": Upscaler::ALL.iter().map(|u| u.name()).collect::<Vec<_>>(),
            "render_quality": quality.map(|(_, q)| serde_json::to_value(q).unwrap_or_default()),
        });
        let summary = match &caps {
            Some(c) => format!("GPU {} ; ray tracing : {}", c.adapter, c.reason),
            None => "capacités GPU inconnues (pas de rendu)".to_owned(),
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn set_upscaling(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let upscaler = Upscaler::parse(arg_str(args, "upscaler")?)?;
        let scale = number(args, "render_scale")?;
        let sharpness = number(args, "sharpness")?;
        let fps = number(args, "target_fps")?;
        let min_scale = number(args, "min_scale")?;
        let (value, q) = self.edit_quality(client, "set_upscaling", |q| {
            q.upscaler = upscaler;
            if let Some(v) = scale {
                q.render_scale = v;
            }
            if let Some(v) = sharpness {
                q.sharpness = v;
            }
            if let Some(v) = fps {
                q.target_fps = v;
            }
            if let Some(v) = min_scale {
                q.min_scale = v;
            }
        })?;
        let summary = if q.upscaler == Upscaler::Off {
            "agrandissement coupé : rendu à pleine résolution".to_owned()
        } else if q.target_fps > 0.0 {
            format!(
                "{} avec résolution dynamique visant {} FPS (échelle {} à 1)",
                q.upscaler.name(),
                q.target_fps,
                q.min_scale
            )
        } else {
            format!(
                "{} à l'échelle {} (netteté {})",
                q.upscaler.name(),
                q.render_scale,
                q.sharpness
            )
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn set_raytracing(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mode = RayTracing::parse(arg_str(args, "mode")?)?;
        let caps = self.gpu_capabilities();
        let (mut value, _) =
            self.edit_quality(client, "set_raytracing", |q| q.raytracing = mode)?;
        let traced = !matches!(mode, RayTracing::Off | RayTracing::Auto);
        let possible = caps.as_ref().is_some_and(|c| {
            if mode == RayTracing::PathTracing {
                c.path_tracing
            } else {
                c.ray_query
            }
        });
        value["active"] = json!(traced && possible);
        let what = match mode {
            RayTracing::Auto => "selon le préréglage (high / ultra : ray tracing complet)",
            RayTracing::Off => "coupé (carte d'ombre, SSAO, SSR)",
            RayTracing::Shadows => "ombres ray tracées",
            RayTracing::Full => "ombres douces, reflets et occlusion ray tracés",
            RayTracing::PathTracing => "path tracing de toute l'image",
        };
        let summary = match (&caps, traced) {
            (_, false) => format!("ray tracing {what}"),
            (Some(c), true) if possible => format!("{what} actif sur {}", c.adapter),
            (Some(c), true) => format!(
                "{what} demandé mais impossible ici : {} ; le rendu se replie (carte d'ombre, SSAO, SSR)",
                c.reason
            ),
            (None, true) => {
                format!("{what} demandé ; pas de GPU ici, il s'activera sur un GPU compatible")
            }
        };
        value["status"] = json!(summary);
        Ok((vec![json_text(&value)], summary))
    }

    fn set_frame_pacing(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let fps = number(args, "fps_limit")?;
        let present = match args.get("present") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(Value::String(name)) => Some(Some(PresentMode::parse(name)?)),
            Some(v) => {
                return Err(format!(
                    "argument « present » : vsync, fast, immediate ou null attendu, reçu {v}"
                ));
            }
        };
        let latency =
            match args.get("frame_latency") {
                None | Some(Value::Null) => None,
                Some(v) => Some(v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(
                    || format!("argument « frame_latency » : 1, 2 ou 3 attendu, reçu {v}"),
                )?),
            };
        let switch = |name: &str| match args.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bool(on)) => Ok(Some(*on)),
            Some(v) => Err(format!(
                "argument « {name} » : true ou false attendu, reçu {v}"
            )),
        };
        let thread = switch("render_thread")?;
        let created = switch("created_frames")?;
        if fps.is_none()
            && present.is_none()
            && latency.is_none()
            && thread.is_none()
            && created.is_none()
        {
            return Err(
                "rien à changer : donner fps_limit, present, frame_latency, render_thread et/ou created_frames"
                    .to_owned(),
            );
        }
        let (value, q) = self.edit_quality(client, "set_frame_pacing", |q| {
            if let Some(v) = fps {
                q.fps_limit = v;
            }
            if let Some(p) = present {
                q.present = p;
            }
            if let Some(n) = latency {
                q.frame_latency = n;
            }
            if let Some(on) = thread {
                q.render_thread = on;
            }
            if let Some(on) = created {
                q.created_frames = on;
            }
        })?;
        let summary = format!(
            "présentation {}, {} image(s) en attente au plus, {}, rendu {}{}",
            q.present.map_or("du joueur", |p| p.name()),
            q.frame_latency,
            if q.fps_limit > 0.0 {
                format!("limite {} FPS", q.fps_limit)
            } else {
                "sans limite de FPS".to_owned()
            },
            if q.render_thread {
                "sur son propre fil"
            } else {
                "sur le fil de la logique"
            },
            if q.created_frames {
                ", une image créée entre deux vraies"
            } else {
                ""
            }
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn set_hdr_output(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mode = match args.get("mode") {
            None | Some(Value::Null) => None,
            Some(_) => Some(HdrMode::parse(arg_str(args, "mode")?)?),
        };
        let paper = number(args, "paper_white")?;
        let peak = number(args, "peak")?;
        if mode.is_none() && paper.is_none() && peak.is_none() {
            return Err("rien à changer : donner mode, paper_white et/ou peak".to_owned());
        }
        let (value, q) = self.edit_quality(client, "set_hdr_output", |q| {
            if let Some(m) = mode {
                q.hdr = m;
            }
            if let Some(v) = paper {
                q.hdr_paper_white = v;
            }
            if let Some(v) = peak {
                q.hdr_peak = v;
            }
        })?;
        let nits = |v: f32, auto: &str| {
            if v > 0.0 {
                format!("{v} cd/m²")
            } else {
                auto.to_owned()
            }
        };
        let summary = format!(
            "sortie HDR {} ; blanc de l'interface {}, pointe {}",
            q.hdr.name(),
            nits(q.hdr_paper_white, "du système"),
            nits(q.hdr_peak, "de l'écran"),
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn get_hdr_output(&mut self) -> Out {
        let setting = self.render_quality().map(|(_, q)| q).unwrap_or_default();
        let output = self.engine.world.get_resource::<HdrOutput>().cloned();
        let summary = match &output {
            Some(HdrOutput(state)) => format!(
                "sortie HDR : {}",
                state["reason"].as_str().unwrap_or("état inconnu")
            ),
            None => "pas de fenêtre ici : l'image reste en sRGB".to_owned(),
        };
        let value = json!({
            "output": output.map(|o| o.0),
            "status": summary,
            "settings": {
                "mode": setting.hdr.name(),
                "paper_white": setting.hdr_paper_white,
                "peak": setting.hdr_peak,
            },
        });
        Ok((vec![json_text(&value)], summary))
    }

    /// Capture avec path tracing : échantillons et rebonds lus dans `args`, requête posée pour
    /// la capture puis retirée si elle n'a pas été consommée (scène 2D, erreur).
    fn capture_reference(
        &mut self,
        args: &Map<String, Value>,
        (samples, bounces): (u32, u32),
        compare: bool,
    ) -> Result<(Vec<ToolContent>, String, PathTraceRequest), String> {
        let int = |key: &str, default: u32, min: u32, max: u32| -> Result<u32, String> {
            match args.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(v) => v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| (min..=max).contains(n))
                    .ok_or_else(|| {
                        format!("« {key} » doit être un entier entre {min} et {max} (reçu {v})")
                    }),
            }
        };
        let request = PathTraceRequest {
            samples: int("samples", samples, 1, 4096)?,
            bounces: int("bounces", bounces, 0, 32)?,
            compare,
        };
        if let Some(caps) = self.gpu_capabilities()
            && !caps.path_tracing
        {
            return Err(format!(
                "path tracing indisponible : {}. Utilisez screenshot (rendu classique)",
                caps.reason
            ));
        }
        self.engine.world.insert_resource(request);
        let out = self.call_screenshot(args);
        let unused = self
            .engine
            .world
            .remove_resource::<PathTraceRequest>()
            .is_some();
        let (content, summary) = out?;
        if unused {
            return Err(
                "aucune image de référence : la scène n'a pas d'objet 3D (Model3d) à éclairer"
                    .to_owned(),
            );
        }
        Ok((content, summary, request))
    }

    fn screenshot_path_traced(&mut self, args: &Map<String, Value>) -> Out {
        let (content, summary, r) = self.capture_reference(args, (64, 32), false)?;
        Ok((
            content,
            format!(
                "{summary} ; path tracing {} échantillons, {} rebonds",
                r.samples, r.bounces
            ),
        ))
    }

    /// Phase 149 : temps réel et référence côte à côte, avec la mesure de l'écart.
    fn compare_with_reference(&mut self, args: &Map<String, Value>) -> Out {
        let images = match args.get("images") {
            None | Some(Value::Null) => true,
            Some(v) => v
                .as_bool()
                .ok_or_else(|| format!("« images » doit être true ou false (reçu {v})"))?,
        };
        let (captured, _, _) = self.capture_reference(args, (256, 32), true)?;
        let report = self
            .engine
            .world
            .remove_resource::<ReferenceComparison>()
            .ok_or("comparaison absente : ce moteur ne sait pas rendre d'image de référence")?;
        let verdict = match report.difference {
            d if d < 0.05 => "très proche de la référence",
            d if d < 0.15 => "écarts visibles",
            _ => "nettement différent de la référence",
        };
        let worst = report.regions.first().map_or(String::new(), |r| {
            format!(
                ", zone la plus fausse à ({}, {}) : {}",
                r.rect[0], r.rect[1], r.direction
            )
        });
        let summary = format!(
            "{verdict} : écart moyen {:.3}, luminosité ×{:.2}{worst}",
            report.difference, report.luminance_ratio
        );
        let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        if let Some(map) = value.as_object_mut() {
            map.insert("verdict".to_owned(), json!(verdict));
        }
        let mut content = Vec::new();
        if images {
            content.extend(
                captured
                    .into_iter()
                    .filter(|c| matches!(c, ToolContent::Png(_))),
            );
            content.push(ToolContent::Png(report.reference_png));
            content.push(ToolContent::Png(report.heatmap_png));
        }
        content.push(json_text(&value));
        Ok((content, summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_quality(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "get_render_capabilities" => self.get_render_capabilities(),
            "set_upscaling" => self.set_upscaling(client, args),
            "set_raytracing" => self.set_raytracing(client, args),
            "screenshot_path_traced" => self.screenshot_path_traced(args),
            "compare_with_reference" => self.compare_with_reference(args),
            "set_frame_pacing" => self.set_frame_pacing(client, args),
            "set_hdr_output" => self.set_hdr_output(client, args),
            "get_hdr_output" => self.get_hdr_output(),
            _ => return None,
        })
    }
}
