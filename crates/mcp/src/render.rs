//! Outils MCP du rendu HDR et du post-traitement (phase 19) : `get_render_settings`,
//! `set_render_quality`, `set_render_effect` ; ombres / GI / reflets (effets de la phase 20) ;
//! éclairage global dynamique Lueur (effet `lueur`, état par `get_lueur`, phase 70) ;
//! milliers de lumières ombrées Myriade (effet `myriade`, état par `get_myriade`, ajout en
//! lot par `lights_add`, phase 71).
//! L'heure (cycle jour / nuit) se règle avec `set_time_of_day` (composant `Environment`,
//! phase 22).
//!
//! Les réglages vivent dans le composant `RenderSettings` d'une entité de la scène : chaque
//! changement passe par `Command::SetComponent` (ou `CreateEntity` la première fois), il est
//! donc annulable, journalisé et sauvegardé avec la scène.

use se_command::{Command, EntityId, entity_by_id, existing_ids};
use se_ecs::{
    ColorGradingOverride, RenderInfo, RenderQuality, RenderSettings, SerializedComponents,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, json_text};
use crate::tools::{ToolDef, object};
use crate::{Permission, ToolContext, ToolHints};

/// Effets réglables par `set_render_effect` (clés du composant `RenderSettings`).
pub(crate) const EFFECTS: [&str; 32] = [
    "light_scale",
    "display_effects",
    "render_scale",
    "anti_aliasing",
    "msaa",
    "sharpen",
    "tonemap",
    "exposure",
    "bloom",
    "color_grading",
    "vignette",
    "grain",
    "chromatic_aberration",
    "depth_of_field",
    "motion_blur",
    "ssao",
    "ssr",
    "shadows",
    "contact_shadows",
    "gi",
    "reflections",
    "lueur",
    "transparency",
    "culling",
    "streaming",
    "budget",
    "cadence",
    "myriade",
    "baked_light",
    "sky",
    "relief",
    "ray_tracing",
];

/// Champs de chaque effet. Trop long pour une description d'outil ([`crate::TEXT_LIMIT`]) :
/// `get_render_settings` les donne, comme les erreurs de `set_render_effect`.
const EFFECT_FIELDS: [(&str, &str); EFFECTS.len()] = [
    (
        "light_scale",
        "\"real\"|\"classic\" (real : soleil, ciel, lampes et écrans à la même échelle, en lux et cd/m², réglage des scènes neuves ; classic : ancienne échelle, où une lampe paraît 294 fois trop forte à côté du soleil)",
    ),
    (
        "display_effects",
        "true|false (false coupe d'un coup lueur, vignettage, grain, étalonnage et netteté, pour comparer à une photo)",
    ),
    (
        "exposure",
        "{auto, compensation (EV), min_ev, max_ev, speed}",
    ),
    (
        "bloom",
        "{enabled, intensity, threshold, radius, levels 2-7}",
    ),
    (
        "color_grading",
        "{enabled, contrast, saturation, temperature -1..1, tint -1..1, shadows / midtones / highlights ([r, g, b] ajoutés à chaque zone de luminosité, -1..1), vibrance -1..1 (sature les couleurs ternes), hue (degrés, -180..180), lut (PNG bande N tuiles N×N relative aux assets), lut_strength} (ambiances toutes prêtes : apply_color_look)",
    ),
    ("vignette", "{enabled, intensity, smoothness}"),
    ("grain", "{enabled, intensity}"),
    ("chromatic_aberration", "{enabled, intensity}"),
    (
        "depth_of_field",
        "{enabled, focus_distance (m), focus_range (m), max_blur (px)}",
    ),
    (
        "motion_blur",
        "{enabled, intensity (part de l'image où l'obturateur est ouvert), samples} (caméra et objets en mouvement)",
    ),
    ("ssao", "{enabled, radius (m), intensity, samples}"),
    ("ssr", "{enabled, intensity, max_distance (m), steps}"),
    ("anti_aliasing", "\"none\"|\"fxaa\"|\"smaa\"|\"taa\""),
    ("msaa", "1|2|4"),
    ("render_scale", "0.25-2"),
    ("sharpen", "0-1"),
    ("tonemap", "\"none\"|\"reinhard\"|\"aces\"|\"agx\""),
    (
        "shadows",
        "{enabled, cascades 1-4, resolution (px), distance (m), filter \"pcf\"|\"pcss\", softness 0-1, point_shadows, point_resolution (px), cache (ombres inchangées non redessinées), far_cascade_interval 1-8 (cascades lointaines redessinées une image sur N), point_faces_per_frame 0-24 (budget de faces ponctuelles, 0 = sans limite)}",
    ),
    ("contact_shadows", "{enabled, length (m), intensity 0-1}"),
    (
        "gi",
        "{enabled, intensity, probe_spacing (m), probes_per_frame, hysteresis 0-0.98}",
    ),
    ("reflections", "{enabled, intensity, resolution (px)}"),
    (
        "lueur",
        "{enabled, mode \"auto\"|\"software\"|\"hardware\", intensity, cascades 1-3, voxel_size (m, 0.1-1), rays_per_probe 16-64, response (s), reflections} (éclairage global dynamique : remplace gi quand il est actif ; état par get_lueur)",
    ),
    (
        "myriade",
        "{enabled, shadow_rays 0-4, ray_steps 8-64, stochastic, shadow_maps 0-16 (lumières les plus proches ombrées par cubemap), half_res} (milliers de lumières ponctuelles en grappes, ombres par lancer de rayons dans le champ de Lueur ; état par get_myriade)",
    ),
    (
        "baked_light",
        "true|false (lit la lumière précalculée du décor fixe, si la scène en a une ; vrai en low et medium ; la calculer : light_bake)",
    ),
    (
        "ray_tracing",
        "{enabled, shadows, shadow_softness (degrés, 0 = net), shadow_samples 1-8, shadow_memory (reprend de l'image d'avant les ombres du décor immobile : même image, moins de rayons ; coupé par défaut, utile quand beaucoup de lampes font des ombres ; Vulkan seulement), reflections, reflection_roughness 0-1, ao, ao_radius (m), ao_samples 1-8, bounce_light (lumière des rebonds calculée pour chaque pixel au lieu d'être lue dans les sondes de Lueur : ni taches, ni objets sans ombre douce), half_resolution, denoise, path_lighting (éclairage de chaque pixel calculé comme l'image de référence puis débruité, préréglage ultra), path_skip_covered (éclairage ordinaire coupé quand les rayons couvrent toute la scène), path_stratified (tirages de lumière répartis entre images et pixels voisins : moins de grain au même coût), path_adaptive (n'éclaire à chaque image que les pixels mal connus et une part des autres à tour de rôle), path_cache (garde la lumière des rebonds dans le monde : chemins plus courts), path_reuse (un pixel bruité réemploie les tirages de ses voisins et des images précédentes), path_guided (tire en priorité les lampes qui éclairent le plus l'endroit regardé, utile avec des milliers de lampes), path_aimed (tire une partie des rebonds vers la fenêtre ou la tache de soleil déjà trouvées : moins de grain dans une pièce éclairée de loin, rayons plus chers ailleurs), path_fitted (compile à côté du jeu un programme qui ne contient que ce que montre la scène : même image, rayons moins chers ; get_ray_tracing dit s'il sert déjà), caustics (lumière concentrée par le verre courbe, l'eau et le métal poli : fond de piscine, tache derrière un verre, arc-en-ciel d'un prisme ; ne coûte rien si aucun n'est visible), caustic_photons 16384-4194304 (photons par image ; plus = taches plus nettes), path_tracing, path_bounces 0-8, path_max_samples} (ray tracing matériel, préréglages high/ultra ; ignoré sans GPU RT, repli carte d'ombre/SSAO/SSR ; état par get_ray_tracing)",
    ),
    (
        "culling",
        "{enabled, min_screen_px (diamètre minimal à l'écran, 0-64), shadow_min_texels (diamètre minimal dans une carte d'ombre, 0-64), lod_error_px (écart toléré à l'écran avant un niveau de détail plus simple, 0 = modèle complet), shadow_lod_scale (tolérance des ombres, 1-16), hlod_distance (m : au-delà, objets immobiles fusionnés par carrés de 64 m, 0 = jamais), occlusion (Hi-Z sur le GPU : objets cachés derrière les gros objets non dessinés), depth_first (profondeur dessinée d'abord : ni lumière ni rayon d'ombre pour les pixels cachés)} (Tamis : objets hors champ, trop petits ou cachés non dessinés, niveaux de détail automatiques ; effet mesuré par get_render_profile)",
    ),
    (
        "streaming",
        "{enabled, budget_mb (mémoire vidéo des modèles), upload_mb (Mo envoyés par image), keep_seconds, prefetch_m} (modèles non vus déchargés sous budget puis renvoyés à l'approche, textures plus fines selon la taille à l'écran)",
    ),
    (
        "budget",
        "{enabled, target_ms, min_render_scale 0.25-1, far_update_m (0 = coupé)} (qualité baissée automatiquement si l'image dépasse target_ms ; animations et particules lointaines mises à jour moins souvent)",
    ),
    (
        "cadence",
        "{early_submit (Lueur soumis au GPU avant le tri des vues), spread_lueur (cascades lointaines de Lueur une image sur 2 ou 4)} (Tamis : travail du GPU réparti dans le temps ; rythme des images par set_frame_pacing)",
    ),
    (
        "transparency",
        "{mode \"exact\"|\"weighted\", max_layers 4-32, fragments_per_pixel 1-16} (Vitrail : transparence sans tri ; exact = listes de fragments par pixel triées, weighted = une passe approchée, préréglage bas)",
    ),
    (
        "sky",
        "{enabled, resolution 1-4 (finesse des nuages : 1 = un point par pixel, 2 = un pour quatre), refresh 1|4|16 (images pour refaire tous les nuages)} (Voûte : ciel et nuages repris d'une image à l'autre ; coupé, tout est recalculé à chaque image, comme dans une capture ; coût par get_render_profile)",
    ),
    (
        "relief",
        "{enabled, steps 4-128 (pas de recherche au plus par pixel), shadows (ombre du soleil dans le creux)} (relief creusé des matières qui ont une carte de hauteur : on voit dans les joints ; ne travaille que de près ; coupé en préréglage bas)",
    ),
];

/// Argument `effect`, s'il existe.
fn known_effect(args: &Map<String, Value>) -> Result<&str, String> {
    let effect = arg_str(args, "effect")?;
    if EFFECTS.contains(&effect) {
        return Ok(effect);
    }
    Err(format!(
        "effet « {effect} » inconnu ; effets : {}",
        EFFECTS.join(", ")
    ))
}

/// Champs d'un effet, en texte.
fn effect_fields(effect: &str) -> &'static str {
    EFFECT_FIELDS
        .iter()
        .find(|(name, _)| *name == effect)
        .map_or("", |(_, fields)| fields)
}

/// Définitions des outils de rendu.
#[must_use]
pub(crate) fn render_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "get_render_settings",
            description: "Réglages de rendu 3D (HDR, post-traitement) : préréglage et surcharges de la scène (composant RenderSettings), réglages effectifs complets appliqués à la dernière image, GPU détecté et préréglage conseillé. `editor_quality` présent : « effective » décrit la vue de l'éditeur, à la qualité choisie par set_view_quality, pas le jeu. Faire une capture (screenshot) d'abord si « effective » est absent. `effect` : seulement cet effet, avec ses champs, leurs bornes et leur rôle, à lire avant set_render_effect.",
            schema: object(
                json!({ "effect": { "type": "string", "enum": EFFECTS } }),
                &[],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_lueur",
            description: "État de Lueur (éclairage global dynamique) après la dernière image : actif ou non, rayons « matériel » (RT, TLAS) ou « logiciel » (champ de distance) et pourquoi, volumes (origine, taille d'un voxel), sondes, rayons par image, reconstructions du champ, réglages effectifs et surcharge de la scène. Faire une capture (screenshot) d'abord. Régler avec set_render_effect {\"effect\": \"lueur\", ...}.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_render_profile",
            description: "Profil de la dernière image 3D (Tamis) : temps CPU de préparation, temps GPU par passe (ombres, sondes, Lueur, pré-passe et occlusion Hi-Z, scène, transparents, post-traitement ; si le GPU fournit des horodatages), objets reçus, dessinés par la caméra, écartés hors champ, trop petits ou cachés derrière d'autres objets (occlusion Hi-Z), dessinés avec un niveau de détail simplifié, dessinés et écartés dans les ombres et les sondes, appels de dessin et triangles, mémoire vidéo des modèles (budget, occupation, déchargés, en attente), palier de qualité automatique et la cadence à l'écran (FPS, médiane, 95ᵉ et 99ᵉ centiles, saccades, mode de présentation ; fenêtre seulement). Faire une capture (screenshot) d'abord. Pour savoir ce qui coûte dans une scène lente ; régler le tri avec set_render_effect {\"effect\": \"culling\", ...}.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "test_gpu_loss",
            description: "Essai de solidité : provoque une vraie perte du GPU, comme un pilote qui redémarre, à la prochaine image du jeu (ou à la prochaine capture sans fenêtre). Le rendu est recréé et la partie continue. Attendre une seconde ou faire une capture (screenshot), puis lire get_gpu_recovery.",
            schema: object(json!({}), &[]),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "get_gpu_recovery",
            description: "Reprises du rendu après une perte du GPU : nombre depuis le lancement, durée de la dernière de la perte à la première image revenue, raison, et essai encore en attente.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "get_myriade",
            description: "État de Myriade (milliers de lumières ombrées) après la dernière image : lumières reçues, rangées en grappes, visibles, ombrées par cubemap (4 au plus) ou par lancer de rayons, rayons par pixel, tirage au sort (avec TAA), grappes utilisées et pleines, réglages effectifs et surcharge de la scène. Faire une capture (screenshot) d'abord. Régler avec set_render_effect {\"effect\": \"myriade\", ...} ; ajouter des lumières avec lights_add.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "lights_add",
            description: "Ajoute des lampes en une commande annulable (jusqu'à 4096) : une entité par lumière avec Transform3d + PointLight. `lights` : [{\"position\": [x, y, z], \"color\": [r, g, b] (défaut blanc chaud), \"intensity\" (défaut 8), \"range\" (m, défaut 8), \"shadows\" (défaut true), \"name\", et comme light_add : \"kind\" (point, spot, panel, tube), \"lumens\", \"angle\", \"blend\", \"size\", \"ies\", \"visible\", \"direction\"}]. Myriade les affiche toutes : les 4 plus importantes ombrées par cubemap, les autres par rayons. Vérifier avec screenshot puis get_myriade.",
            schema: object(
                json!({
                    "lights": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "position": { "type": "array", "items": { "type": "number" } },
                                "color": { "type": "array", "items": { "type": "number" } },
                                "intensity": { "type": "number" },
                                "range": { "type": "number" },
                                "shadows": { "type": "boolean" },
                                "name": { "type": "string" },
                                "kind": { "type": "string", "enum": ["point", "spot", "panel", "tube"] },
                                "lumens": { "type": "number", "minimum": 0 },
                                "angle": { "type": "number" },
                                "blend": { "type": "number" },
                                "size": { "type": "array", "items": { "type": "number" } },
                                "ies": { "type": "string" },
                                "visible": { "type": "boolean" },
                                "direction": { "type": "array", "items": { "type": "number" } }
                            },
                            "required": ["position"]
                        }
                    }
                }),
                &["lights"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "get_ray_tracing",
            description: "État du ray tracing matériel après la dernière image : GPU compatible ou non et pourquoi, effets réellement tracés (ombres, reflets, occlusion, path tracing), débruitage, taille tracée, instances de la TLAS, échantillons du path tracing, replis utilisés (carte d'ombre, SSAO, SSR), réglages effectifs et surcharge de la scène. Faire une capture (screenshot) d'abord. Régler avec set_raytracing (mode) ou set_render_effect {\"effect\": \"ray_tracing\", ...}.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_render_quality",
            description: "Choisit le préréglage de qualité du rendu : \"auto\" (selon le GPU : iGPU → low, GPU dédié → high), \"low\", \"medium\", \"high\", \"ultra\". Par défaut efface les surcharges d'effets ; `keep_overrides: true` les garde. Annulable. Vérifier avec screenshot.",
            schema: object(
                json!({
                    "quality": { "type": "string", "enum": ["auto", "low", "medium", "high", "ultra"] },
                    "keep_overrides": { "type": "boolean" }
                }),
                &["quality"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "set_render_effect",
            description: "Règle un effet de rendu par-dessus le préréglage : lumière et exposition (light_scale, exposure, tonemap), ombres (shadows, contact_shadows, ssao), lumière indirecte (lueur, gi, myriade), reflets (ssr, reflections, ray_tracing), couleurs (color_grading ; ambiances toutes prêtes : apply_color_look), effets d'objectif (bloom, vignette, grain, depth_of_field, motion_blur…), netteté (anti_aliasing, msaa, render_scale, sharpen), vitesse (culling, streaming, budget, cadence), ciel, transparence, relief. `settings` : objet des seuls champs à changer (les autres restent ; un champ à null revient au préréglage), une valeur simple pour light_scale, display_effects, anti_aliasing, msaa, render_scale, sharpen et tonemap, ou null pour tout remettre au préréglage. Les champs d'un effet, leurs bornes et leur rôle : get_render_settings {\"effect\": \"shadows\"}. Ex. {\"effect\": \"bloom\", \"settings\": {\"enabled\": true, \"intensity\": 0.3}}. Annulable. Vérifier avec screenshot.",
            schema: object(
                json!({
                    "effect": { "type": "string", "enum": EFFECTS },
                    "settings": { "description": "Objet partiel, valeur simple, ou null. Champs : get_render_settings {effect}" }
                }),
                &["effect", "settings"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "apply_color_look",
            description: "Donne une ambiance de couleurs à toute l'image 3D en un appel : neutral (retire l'étalonnage), cinema (ombres bleutées, hautes lumières chaudes), warm (fin de journée), cold (hiver), vivid (couleurs franches), noir (noir et blanc contrasté), night (nuit américaine), vintage (film ancien), horror (terne et verdâtre). `strength` 0-1 dose l'effet (défaut 1). Remplace les valeurs d'étalonnage et garde la LUT ; ajuster ensuite chaque valeur par set_render_effect {\"effect\": \"color_grading\", ...}. Annulable. Vérifier avec screenshot.",
            schema: object(
                json!({
                    "look": { "type": "string", "enum": LOOKS.iter().map(|l| l.name).collect::<Vec<_>>() },
                    "strength": { "type": "number", "minimum": 0, "maximum": 1 }
                }),
                &["look"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
    ]
}

/// Ambiance de couleurs toute prête (outil `apply_color_look`).
struct Look {
    name: &'static str,
    contrast: f32,
    saturation: f32,
    temperature: f32,
    tint: f32,
    shadows: [f32; 3],
    midtones: [f32; 3],
    highlights: [f32; 3],
    vibrance: f32,
}

const NEUTRAL: Look = Look {
    name: "neutral",
    contrast: 1.0,
    saturation: 1.0,
    temperature: 0.0,
    tint: 0.0,
    shadows: [0.0; 3],
    midtones: [0.0; 3],
    highlights: [0.0; 3],
    vibrance: 0.0,
};

const LOOKS: [Look; 9] = [
    NEUTRAL,
    Look {
        name: "cinema",
        contrast: 1.08,
        shadows: [-0.08, 0.02, 0.14],
        highlights: [0.12, 0.03, -0.1],
        vibrance: 0.1,
        ..NEUTRAL
    },
    Look {
        name: "warm",
        temperature: 0.6,
        midtones: [0.06, 0.02, -0.04],
        highlights: [0.1, 0.05, -0.06],
        vibrance: 0.15,
        ..NEUTRAL
    },
    Look {
        name: "cold",
        temperature: -0.6,
        saturation: 0.88,
        shadows: [-0.04, 0.0, 0.08],
        ..NEUTRAL
    },
    Look {
        name: "vivid",
        contrast: 1.12,
        saturation: 1.1,
        vibrance: 0.5,
        ..NEUTRAL
    },
    Look {
        name: "noir",
        contrast: 1.3,
        saturation: 0.0,
        ..NEUTRAL
    },
    Look {
        name: "night",
        contrast: 1.05,
        saturation: 0.6,
        temperature: -0.8,
        shadows: [-0.2, -0.12, 0.05],
        midtones: [-0.8, -0.65, -0.3],
        highlights: [-1.0, -0.95, -0.65],
        ..NEUTRAL
    },
    Look {
        name: "vintage",
        contrast: 0.92,
        saturation: 0.8,
        temperature: 0.35,
        shadows: [0.14, 0.08, 0.1],
        highlights: [0.02, -0.02, -0.18],
        ..NEUTRAL
    },
    Look {
        name: "horror",
        contrast: 1.18,
        saturation: 0.55,
        tint: -0.35,
        shadows: [-0.08, -0.02, -0.04],
        midtones: [-0.4, -0.25, -0.4],
        highlights: [-0.7, -0.5, -0.7],
        ..NEUTRAL
    },
];

impl Look {
    /// Valeurs d'étalonnage, dosées par `strength` (0 = neutre).
    fn write(&self, strength: f32, grading: &mut ColorGradingOverride) {
        let around = |v: f32, neutral: f32| Some(neutral + (v - neutral) * strength);
        let tones = |t: [f32; 3]| Some(t.map(|v| v * strength));
        grading.enabled = Some(true);
        grading.contrast = around(self.contrast, 1.0);
        grading.saturation = around(self.saturation, 1.0);
        grading.temperature = around(self.temperature, 0.0);
        grading.tint = around(self.tint, 0.0);
        grading.shadows = tones(self.shadows);
        grading.midtones = tones(self.midtones);
        grading.highlights = tones(self.highlights);
        grading.vibrance = around(self.vibrance, 0.0);
        grading.hue = Some(0.0);
    }
}

impl ToolContext<'_> {
    /// Entité qui porte `RenderSettings` (la première), avec sa valeur.
    fn render_settings_entity(&mut self) -> Option<(EntityId, RenderSettings)> {
        let world = &mut self.engine.world;
        existing_ids(world).into_iter().find_map(|id| {
            let entity = entity_by_id(world, id).ok()?;
            world.get::<RenderSettings>(entity).map(|s| (id, s.clone()))
        })
    }

    /// Écrit le composant (création d'une entité « Rendu » s'il n'existe pas encore).
    fn write_render_settings(
        &mut self,
        client: &str,
        tool: &str,
        settings: &RenderSettings,
        summary: &str,
    ) -> Result<Value, String> {
        let value = serde_json::to_value(settings).map_err(|e| e.to_string())?;
        let mut out = match self.render_settings_entity() {
            Some((id, _)) => self.execute(
                client,
                tool,
                Command::SetComponent {
                    id,
                    name: "RenderSettings".to_owned(),
                    value,
                },
            ),
            None => {
                let mut components = SerializedComponents::new();
                components.insert("Name".to_owned(), json!("Rendu"));
                components.insert("RenderSettings".to_owned(), value);
                self.execute(
                    client,
                    tool,
                    Command::CreateEntity {
                        id: None,
                        components,
                        scene_order: None,
                    },
                )
            }
        }?;
        // La réponse décrit le réglage, pas la commande qui l'a porté (« entité 4 créée »
        // quand le composant n'existait pas encore) ; `id` reste celui de la commande.
        out["summary"] = json!(summary);
        Ok(out)
    }

    fn get_render_settings(&mut self, args: &Map<String, Value>) -> Out {
        let current = self.render_settings_entity();
        let info = self.engine.world.get_resource::<RenderInfo>().cloned();
        if args.contains_key("effect") {
            let effect = known_effect(args)?;
            let scene = current
                .as_ref()
                .and_then(|(_, s)| serde_json::to_value(s).ok())
                .and_then(|s| s.get(effect).cloned());
            let value = json!({
                "effect": effect,
                "fields": effect_fields(effect),
                "scene_settings": scene,
                "effective": info.as_ref().and_then(|i| i.effective.get(effect)),
            });
            return Ok((vec![json_text(&value)], format!("effet {effect}")));
        }
        let value = json!({
            "entity": current.as_ref().map(|(id, _)| id.0),
            "scene_settings": current.as_ref().map(|(_, s)| serde_json::to_value(s).unwrap_or_default()),
            "effective": info.as_ref().map(|i| i.effective.clone()),
            "gpu": info.as_ref().map(|i| i.gpu.clone()),
            "detected_quality": info.as_ref().map(|i| i.detected_quality.clone()),
            "baked_light": info.as_ref().map(|i| i.baked_light.clone()),
            "editor_quality": info.as_ref().and_then(|i| i.editor_quality.clone()),
            "error": info.as_ref().and_then(|i| i.error.clone()),
            "effects": EFFECTS,
        });
        let quality = current.as_ref().and_then(|(_, s)| s.quality).map_or(
            "auto (aucun composant)".to_owned(),
            |q| {
                serde_json::to_value(q)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default()
            },
        );
        let summary = format!(
            "préréglage {quality}{}",
            info.map_or(String::new(), |i| format!(
                ", GPU {} (conseillé : {})",
                i.gpu, i.detected_quality
            ))
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn test_gpu_loss(&mut self) -> Out {
        self.engine.world.insert_resource(se_ecs::GpuLossRequest);
        let summary = "perte du GPU demandée : elle aura lieu à la prochaine image ; lire ensuite get_gpu_recovery".to_owned();
        Ok((vec![json_text(&json!({ "requested": true }))], summary))
    }

    fn get_gpu_recovery(&mut self) -> Out {
        let world = &self.engine.world;
        let pending = world.contains_resource::<se_ecs::GpuLossRequest>();
        let r = world
            .get_resource::<se_ecs::GpuRecoveries>()
            .cloned()
            .unwrap_or_default();
        let mut summary = if r.count == 0 {
            "aucune perte du GPU depuis le lancement".to_owned()
        } else {
            format!(
                "{} reprise(s), la dernière en {:.2} s ({})",
                r.count, r.last_seconds, r.last_reason
            )
        };
        if pending {
            summary.push_str(" ; un essai attend la prochaine image");
        }
        let value = json!({
            "count": r.count,
            "last_seconds": r.last_seconds,
            "last_reason": r.last_reason,
            "last_steps": r.last_steps,
            "pending": pending,
        });
        Ok((vec![json_text(&value)], summary))
    }

    fn get_render_profile(&mut self) -> Out {
        let Some(info) = self.engine.world.get_resource::<RenderInfo>().cloned() else {
            return Err(
                "aucune image 3D rendue : faire une capture (screenshot) d'une scène 3D d'abord"
                    .to_owned(),
            );
        };
        let p = &info.profile;
        if p.is_null() {
            return Err("aucun profil : la dernière image n'était pas en 3D".to_owned());
        }
        let num = |k: &str| p.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let slowest = p
            .get("passes")
            .and_then(Value::as_array)
            .and_then(|passes| {
                passes.iter().max_by(|a, b| {
                    let ms = |v: &Value| v.get("ms").and_then(Value::as_f64).unwrap_or(0.0);
                    ms(a).total_cmp(&ms(b))
                })
            })
            .map(|pass| {
                format!(
                    ", passe la plus lente : {} ({:.2} ms)",
                    pass.get("name").and_then(Value::as_str).unwrap_or("?"),
                    pass.get("ms").and_then(Value::as_f64).unwrap_or(0.0)
                )
            })
            .unwrap_or_default();
        let summary = format!(
            "{} objets, {} dessinés par la caméra ({} hors champ, {} trop petits, {} simplifiés, {} cachés), CPU {:.2} ms (dont envoi au GPU {:.2}), GPU {}{slowest}",
            num("instances"),
            num("main_drawn"),
            num("main_outside"),
            num("main_small"),
            num("main_lod"),
            num("main_occluded"),
            num("cpu_ms"),
            num("submit_ms"),
            if p.get("gpu_timing").and_then(Value::as_bool) == Some(true) {
                format!("{:.2} ms", num("gpu_ms"))
            } else {
                "non mesuré (pas d'horodatage sur ce GPU)".to_owned()
            },
        );
        let streaming = p
            .get("streaming")
            .filter(|st| st.get("enabled").and_then(Value::as_bool) == Some(true))
            .map(|st| {
                let n = |k: &str| st.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                format!(
                    ", mémoire vidéo des modèles {:.0}/{:.0} Mo ({} déchargés, {} en attente)",
                    n("resident_mb"),
                    n("budget_mb"),
                    n("evicted_models"),
                    n("pending_models")
                )
            })
            .unwrap_or_default();
        let budget = p
            .get("budget")
            .filter(|b| b.get("enabled").and_then(Value::as_bool) == Some(true))
            .map(|b| {
                format!(
                    ", qualité automatique palier {}",
                    b.get("level").and_then(Value::as_u64).unwrap_or(0)
                )
            })
            .unwrap_or_default();
        let summary = format!("{summary}{streaming}{budget}");
        let cadence = &info.cadence;
        let summary = match cadence.get("p99_ms").and_then(Value::as_f64) {
            Some(p99) if cadence.get("frames").and_then(Value::as_u64).unwrap_or(0) > 0 => {
                format!(
                    "{summary} ; cadence {:.1} FPS, médiane {:.2} ms, 99ᵉ centile {p99:.2} ms, {} saccades",
                    cadence.get("fps").and_then(Value::as_f64).unwrap_or(0.0),
                    cadence.get("p50_ms").and_then(Value::as_f64).unwrap_or(0.0),
                    cadence.get("stutters").and_then(Value::as_u64).unwrap_or(0),
                )
            }
            _ => summary,
        };
        let value = json!({
            "streaming": info.effective.get("streaming").cloned(),
            "budget": info.effective.get("budget").cloned(),
            "profile": p,
            "culling": info.effective.get("culling").cloned(),
            "render_cadence": info.effective.get("cadence").cloned(),
            "cadence": cadence,
            "gpu": info.gpu,
        });
        Ok((vec![json_text(&value)], summary))
    }

    fn get_lueur(&mut self) -> Out {
        let current = self.render_settings_entity();
        let info = self.engine.world.get_resource::<RenderInfo>().cloned();
        let Some(info) = info else {
            return Err(
                "aucune image 3D rendue : faire une capture (screenshot) d'une scène 3D d'abord"
                    .to_owned(),
            );
        };
        let state = info.lueur.clone();
        let value = json!({
            "state": state,
            "effective": info.effective.get("lueur").cloned(),
            "scene_override": current
                .as_ref()
                .and_then(|(_, s)| s.lueur.as_ref())
                .map(|l| serde_json::to_value(l).unwrap_or_default()),
            "gpu": info.gpu,
        });
        let active = state.get("active").and_then(Value::as_bool) == Some(true);
        let summary = if active {
            format!(
                "Lueur active, rayons {} ({} sondes, {} rayons par image)",
                state.get("tracing").and_then(Value::as_str).unwrap_or("?"),
                state.get("probes").and_then(Value::as_u64).unwrap_or(0),
                state
                    .get("rays_per_frame")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
            )
        } else {
            format!(
                "Lueur coupée : {}",
                state
                    .get("reason")
                    .and_then(Value::as_str)
                    .filter(|r| !r.is_empty())
                    .unwrap_or(
                        "désactivée dans les réglages (préréglage bas ou lueur.enabled = false)"
                    )
            )
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn get_myriade(&mut self) -> Out {
        let current = self.render_settings_entity();
        let Some(info) = self.engine.world.get_resource::<RenderInfo>().cloned() else {
            return Err(
                "aucune image 3D rendue : faire une capture (screenshot) d'une scène 3D d'abord"
                    .to_owned(),
            );
        };
        let state = info.myriade.clone();
        let value = json!({
            "state": state,
            "effective": info.effective.get("myriade").cloned(),
            "scene_override": current
                .as_ref()
                .and_then(|(_, s)| s.myriade.as_ref())
                .map(|m| serde_json::to_value(m).unwrap_or_default()),
            "gpu": info.gpu,
        });
        let num = |k: &str| state.get(k).and_then(Value::as_u64).unwrap_or(0);
        let summary = if state.get("active").and_then(Value::as_bool) == Some(true) {
            format!(
                "Myriade active : {} lumières ({} visibles), {} ombrées par cubemap, {} par rayons ({} rayon(s) par pixel)",
                num("lights"),
                num("visible"),
                num("shadow_mapped"),
                num("ray_shadowed"),
                num("shadow_rays"),
            )
        } else {
            "Myriade coupée (myriade.enabled = false ou scène vide) : 8 lumières au plus".to_owned()
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn lights_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let list = args
            .get("lights")
            .and_then(Value::as_array)
            .ok_or("argument « lights » manquant : liste de {position: [x, y, z], ...}")?;
        if list.is_empty() || list.len() > 4096 {
            return Err(format!(
                "{} lumières : entre 1 et 4096 par appel",
                list.len()
            ));
        }
        let vec3 = |v: Option<&Value>| -> Option<[f64; 3]> {
            let a = v?.as_array()?;
            if a.len() != 3 {
                return None;
            }
            let x = [a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?];
            x.iter().all(|c| c.is_finite()).then_some(x)
        };
        let real = self.real_light();
        let mut commands = Vec::with_capacity(list.len());
        for (i, light) in list.iter().enumerate() {
            let position = vec3(light.get("position")).ok_or_else(|| {
                format!("lumière {i} : « position » doit être [x, y, z] (nombres finis)")
            })?;
            let color = match light.get("color") {
                None => [1.0, 0.85, 0.65],
                some => vec3(some)
                    .ok_or_else(|| format!("lumière {i} : « color » doit être [r, g, b]"))?,
            };
            let mut fields = light.as_object().cloned().unwrap_or_default();
            fields.insert("color".into(), json!(color));
            for key in ["intensity", "range", "lumens"] {
                if fields
                    .get(key)
                    .is_some_and(|v| !v.as_f64().is_some_and(|x| x.is_finite() && x >= 0.0))
                {
                    return Err(format!("lumière {i} : « {key} » doit être un nombre ≥ 0"));
                }
            }
            let kind = light.get("kind").and_then(Value::as_str).unwrap_or("point");
            if !["point", "spot", "panel", "tube"].contains(&kind) {
                return Err(format!(
                    "lumière {i} : « kind » {kind} inconnu ; valeurs : point, spot, panel, tube"
                ));
            }
            let (lamp, transform) =
                crate::lights::lamp_components(self.assets_root, kind, position, &fields, real)
                    .map_err(|e| format!("lumière {i} : {e}"))?;
            let mut c = SerializedComponents::new();
            let name = light
                .get("name")
                .and_then(Value::as_str)
                .map_or_else(|| format!("lumière {i}"), str::to_owned);
            c.insert("Name".into(), json!(name));
            c.insert("Transform3d".into(), transform);
            c.insert("PointLight".into(), lamp);
            commands.push(Command::CreateEntity {
                id: None,
                components: c,
                scene_order: None,
            });
        }
        let count = commands.len();
        let out = self.execute(
            client,
            "lights_add",
            Command::Batch {
                label: format!("ajout de {count} lumières"),
                commands,
            },
        )?;
        Ok((
            vec![json_text(&json!({ "result": out, "created": count }))],
            format!("{count} lumières ajoutées"),
        ))
    }

    fn get_ray_tracing(&mut self) -> Out {
        let current = self.render_settings_entity();
        let Some(info) = self.engine.world.get_resource::<RenderInfo>().cloned() else {
            return Err(
                "aucune image 3D rendue : faire une capture (screenshot) d'une scène 3D d'abord"
                    .to_owned(),
            );
        };
        let state = info.ray_tracing.clone();
        let value = json!({
            "state": state,
            "effective": info.effective.get("ray_tracing").cloned(),
            "scene_override": current
                .as_ref()
                .and_then(|(_, s)| s.ray_tracing.as_ref())
                .map(|r| serde_json::to_value(r).unwrap_or_default()),
            "gpu": info.gpu,
        });
        let flag = |k: &str| state.get(k).and_then(Value::as_bool) == Some(true);
        let traced: Vec<&str> = [
            ("shadows", "ombres"),
            ("reflections", "reflets"),
            ("ao", "occlusion"),
            ("caustics", "lumière à travers le verre et l'eau"),
            ("path_tracing", "path tracing"),
        ]
        .into_iter()
        .filter(|(k, _)| flag(k))
        .map(|(_, name)| name)
        .collect();
        let status = state
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("état inconnu");
        let summary = if traced.is_empty() {
            format!("rien n'est ray tracé : {status}")
        } else {
            format!("{status} : {} sur {}", traced.join(", "), info.gpu)
        };
        Ok((vec![json_text(&value)], summary))
    }

    fn set_render_quality(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = arg_str(args, "quality")?;
        let quality = RenderQuality::parse(text).ok_or_else(|| {
            format!(
                "préréglage « {text} » inconnu ; préréglages : {}",
                RenderQuality::NAMES
            )
        })?;
        let keep = args.get("keep_overrides").and_then(Value::as_bool) == Some(true);
        let mut settings = match (keep, self.render_settings_entity()) {
            (true, Some((_, s))) => s,
            _ => RenderSettings::default(),
        };
        settings.quality = Some(quality);
        let summary = format!("préréglage de rendu : {text}");
        let out = self.write_render_settings(client, "set_render_quality", &settings, &summary)?;
        Ok((vec![json_text(&out)], summary))
    }

    fn apply_color_look(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = arg_str(args, "look")?;
        let look = LOOKS.iter().find(|l| l.name == name).ok_or_else(|| {
            format!(
                "ambiance « {name} » inconnue ; existantes : {}",
                LOOKS.map(|l| l.name).join(", ")
            )
        })?;
        let strength = match args.get("strength") {
            None | Some(Value::Null) => 1.0,
            Some(v) => v
                .as_f64()
                .filter(|s| (0.0..=1.0).contains(s))
                .ok_or_else(|| format!("« strength » doit être entre 0 et 1 (reçu {v})"))?
                as f32,
        };
        let mut settings = self
            .render_settings_entity()
            .map(|(_, s)| s)
            .unwrap_or_default();
        let grading = settings.color_grading.get_or_insert_default();
        look.write(strength, grading);
        let now = serde_json::to_value(&*grading).map_err(|e| e.to_string())?;
        let summary = format!("ambiance {name}, force {strength}");
        let out = self.write_render_settings(client, "apply_color_look", &settings, &summary)?;
        Ok((
            vec![json_text(&json!({ "result": out, "color_grading": now }))],
            summary,
        ))
    }

    fn set_render_effect(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let effect = known_effect(args)?;
        let fields = effect_fields(effect);
        let patch = args.get("settings").cloned().ok_or_else(|| {
            format!(
                "argument « settings » manquant (objet partiel, valeur simple ou null). {effect} : {fields}"
            )
        })?;
        let current = self
            .render_settings_entity()
            .map(|(_, s)| s)
            .unwrap_or_default();
        let mut value = serde_json::to_value(&current).map_err(|e| e.to_string())?;
        let Some(map) = value.as_object_mut() else {
            return Err("composant RenderSettings illisible".to_owned());
        };
        match (map.get_mut(effect), patch) {
            (_, Value::Null) => {
                map.remove(effect);
            }
            (Some(Value::Object(existing)), Value::Object(fields)) => {
                for (k, v) in fields {
                    if v.is_null() {
                        existing.remove(&k);
                    } else {
                        existing.insert(k, v);
                    }
                }
            }
            (_, patch) => {
                map.insert(effect.to_owned(), patch);
            }
        }
        let settings: RenderSettings = serde_json::from_value(value)
            .map_err(|e| format!("réglage « {effect} » refusé : {e}. {effect} : {fields}"))?;
        let now = serde_json::to_value(&settings)
            .ok()
            .and_then(|v| v.get(effect).cloned())
            .unwrap_or(Value::Null);
        let summary = format!("effet {effect} : {now}");
        let out = self.write_render_settings(client, "set_render_effect", &settings, &summary)?;
        Ok((
            vec![json_text(&json!({ "result": out, effect: now }))],
            summary,
        ))
    }

    pub(crate) fn call_render(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "get_render_settings" => self.get_render_settings(args),
            "get_lueur" => self.get_lueur(),
            "get_ray_tracing" => self.get_ray_tracing(),
            "get_render_profile" => self.get_render_profile(),
            "test_gpu_loss" => self.test_gpu_loss(),
            "get_gpu_recovery" => self.get_gpu_recovery(),
            "get_myriade" => self.get_myriade(),
            "lights_add" => self.lights_add(client, args),
            "set_render_quality" => self.set_render_quality(client, args),
            "set_render_effect" => self.set_render_effect(client, args),
            "apply_color_look" => self.apply_color_look(client, args),
            _ => return None,
        })
    }
}
