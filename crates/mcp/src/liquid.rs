//! Phase 153 : outils MCP des liquides réels.
//!
//! Une cuve ou une étendue se crée en une phrase ; densité, viscosité, reflet et couleur
//! viennent de la bibliothèque de matériaux, jamais d'un réglage.

use se_command::{Command, EntityId};
use se_liquid::{
    Plan, SeaRequest, SpillRequest, describe_cost, describe_drops, describe_flows, describe_optics,
    describe_sea, describe_state, flow_command, gate_command, sea_command, source_command,
    spill_command, surface_command, tank_command,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "liquid_tank",
    "liquid_surface",
    "liquid_state",
    "liquid_optics",
    "liquid_flow",
    "liquid_source",
    "liquid_gate",
    "liquid_pour",
    "sea_create",
    "sea_check",
];

pub(crate) fn defs() -> Vec<ToolDef> {
    let vec3 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let vec2 =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 });
    let edge = json!({ "anyOf": [
        { "type": "string", "enum": ["open", "wall"] },
        { "type": "object", "properties": { "level": { "type": "number" } },
          "required": ["level"], "additionalProperties": false },
        { "type": "object", "properties": { "swell": { "type": "object", "properties": {
              "level": { "type": "number" }, "height": { "type": "number", "minimum": 0 },
              "period": { "type": "number", "minimum": 1, "maximum": 30 } },
            "additionalProperties": false } },
          "required": ["swell"], "additionalProperties": false } ] });
    let pours = json!({ "type": "array", "items": {
        "type": "object",
        "properties": { "liquid": { "type": "string" }, "liters": { "type": "number", "minimum": 0 } },
        "required": ["liquid", "liters"], "additionalProperties": false } });
    vec![
        ToolDef {
            name: "liquid_tank",
            description: "Crée une cuve, un verre ou un aquarium rempli de vrais liquides (sans `id`), ou modifie une cuve (`id`) : seuls les champs donnés changent. `position` : centre du fond ; `size` : largeur, hauteur, profondeur intérieures en mètres (défaut 1 × 1 × 1) ; `contents` remplace le contenu, `add` en ajoute, en litres (« eau », « huile de tournesol », « miel », « mercure »…). Les liquides se rangent par densité, les objets flottent ou coulent selon la leur (`matter_apply`), et le trop-plein déborde. `outlet` : tube de sortie (mètres), dont le débit suit la viscosité ; `into` : cuve où il se verse ; `open: false` ferme. Les parois sont solides ; `glass: false` les cache. Annulable en une fois.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec3,
                    "contents": pours,
                    "add": pours,
                    "outlet": { "type": "object", "additionalProperties": false, "properties": {
                        "diameter": { "type": "number", "exclusiveMinimum": 0 },
                        "length": { "type": "number", "exclusiveMinimum": 0 },
                        "height": { "type": "number", "minimum": 0 },
                        "open": { "type": "boolean" },
                        "into": { "type": "integer", "minimum": 1 } } },
                    "glass": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "liquid_surface",
            description: "Crée un lac, une mer, une rivière ou une nappe de n'importe quel liquide (sans `id`), ou modifie une étendue (`id`) : seuls les champs donnés changent. `position` : centre, la hauteur est le niveau ; `size` : X et Z en mètres ; `depth` : profondeur (défaut 50 m) ; `liquid` : « eau de mer », « pétrole »… (défaut eau douce) ; `wave_height` : vagues en mètres (défaut 0) ; `flow` : courant X, Z en m/s, qui entraîne les objets. Le fond n'est pas créé : mettez un sol dessous. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec2,
                    "depth": { "type": "number", "exclusiveMinimum": 0 },
                    "liquid": { "type": "string" },
                    "wave_height": { "type": "number", "minimum": 0 },
                    "flow": vec2
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "liquid_state",
            description: "Mesure les liquides au dernier tick : litres et hauteur de chaque couche d'une cuve, débit du tube (L/min, vitesse, nombre de Reynolds, régime), et pour chaque objet plongé la part immergée, la poussée d'Archimède et la vitesse. Pour chaque étendue qui coule (`flows`) : volume, surface mouillée, profondeur et vitesse les plus fortes, entrées, sorties et pertes (toujours nulles). `worn_grounds` : volume creusé et déposé de chaque terrain que l'eau use. `points` : profondeur et courant à ces endroits. `cost` : temps du calcul des liquides versés ou qui tombent dans toute la scène, par tick et ramené à une image à 60 images par seconde (`late` : le calcul ne tient plus dans le tick) ; il tourne à côté de l'image. `id` : une seule cuve, étendue ou objet. Avancez le jeu avec `step` avant de mesurer.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "points": { "type": "array", "items": vec3, "maxItems": 256 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "liquid_optics",
            description: "Aspect calculé d'un liquide : part de lumière reflétée selon l'angle (équations de Fresnel ; 0° = regard à la verticale) et couleur selon l'épaisseur traversée (`transmission` : ce qui passe, `glow` : ce qui est renvoyé, RGB linéaire). `angles` en degrés, `meters` : épaisseurs.",
            schema: object(
                json!({
                    "liquid": { "type": "string" },
                    "angles": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 90 }, "maxItems": 91 },
                    "meters": { "type": "array", "items": { "type": "number", "minimum": 0 }, "maxItems": 64 }
                }),
                &["liquid"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "liquid_flow",
            description: "Crée une étendue où un liquide coule vraiment (sans `id`), ou la modifie (`id`) : il suit le terrain, contourne les maisons, passe sous les ponts, remplit les creux, déborde et inonde. Barrages et murs sont les objets solides de la scène : enlevez-en un, l'eau passe. `position` : centre ; `size` : X et Z en mètres (défaut 100 × 100) ; `cell` : finesse du calcul en mètres (défaut selon la taille : 0,25 pour 100 m, 2 pour 1 km). `pools` : liquide présent au départ, sous l'altitude `level`, entre les coins `min` et `max` (X, Z du monde). `edges` : `open` (l'eau s'en va, défaut), `wall`, `{\"level\": 0}` (mer à niveau fixe) ou `{\"swell\": {\"level\": 0, \"height\": 1, \"period\": 8}}` (mer avec sa houle : les vagues entrent par ce bord, montent sur la plage et se brisent ; la mer est remplie d'elle-même), le même partout ou un par côté (−X, +X, −Z, +Z). `ground` : smooth, concrete, earth (défaut), stones, grass. `liquid` : « eau », « boue », « lave », « pétrole », « miel »… ; `yield_stress` (Pa) : contrainte sous laquelle rien ne coule, celle du liquide par défaut (38 pour la boue) ; 80 pour une lave qui refroidit, 1000 pour une boue épaisse. `rain` et `absorption` en mm/h (la pluie de la météo tombe déjà). `erosion` : le courant creuse le terrain (`terrain_create`) et dépose ce qu'il a pris ; 0 jamais (défaut), 1 comme dans la réalité, 60 pour une heure en une minute ; les berges s'éboulent, une digue de sable débordée se rompt, la carte d'origine n'est pas modifiée. `soil` : dirt, sand, gravel, clay, grass, rock ou auto (défaut : la couche peinte du terrain). `reset` : revenir à l'eau et au terrain de départ. Les objets flottent, les personnages nagent et sont emportés. Mesurez avec `liquid_state`.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec2,
                    "cell": { "type": "number", "minimum": 0.01, "maximum": 100 },
                    "liquid": { "type": "string" },
                    "pools": { "type": "array", "items": {
                        "type": "object",
                        "properties": { "level": { "type": "number" }, "min": vec2, "max": vec2 },
                        "required": ["level", "min", "max"], "additionalProperties": false } },
                    "edges": { "anyOf": [edge, { "type": "array", "items": edge, "minItems": 4, "maxItems": 4 }] },
                    "ground": { "type": "string", "enum": ["smooth", "concrete", "earth", "stones", "grass"] },
                    "yield_stress": { "type": "number", "minimum": 0 },
                    "rain": { "type": "number", "minimum": 0 },
                    "absorption": { "type": "number", "minimum": 0 },
                    "erosion": { "type": "number", "minimum": 0, "maximum": 10000 },
                    "soil": { "type": "string", "enum": ["auto", "dirt", "sand", "gravel", "clay", "grass", "rock"] },
                    "reset": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "liquid_source",
            description: "Crée une source, un tuyau percé ou une pompe dans une étendue `liquid_flow` (sans `id`), ou la modifie (`id`). `liters_per_second` : débit (défaut 10), négatif pour pomper ; `into` : cuve que la pompe remplit, ou entité près de laquelle elle rejette ; `radius` en mètres ; `open: false` arrête. `jet` : vitesse de sortie en m/s ([X, Y, Z]) ; le liquide tombe alors en gouttes (robinet, tuyau percé, gouttière), remplit un seau ou une cuve, s'étale au sol ; `radius` est celui du trou (défaut 0,01). `from` : cuve percée ; le débit et la vitesse viennent de la hauteur du liquide au-dessus du trou, `jet` donne la direction, et la cuve se vide. `liquid` : liquide du jet (défaut eau) ; donné sans `jet`, le filet tombe tout droit, avec un débit et une grosseur qui vont ensemble (« verse du miel » : `position` et `liquid` suffisent) ; `celsius` : sa température, qui change sa viscosité (miel : 4 fois plus fluide à 30 °C qu'à 20 °C).",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "liters_per_second": { "type": "number" },
                    "radius": { "type": "number", "minimum": 0 },
                    "open": { "type": "boolean" },
                    "into": { "type": "integer", "minimum": 1 },
                    "jet": vec3,
                    "from": { "type": "integer", "minimum": 1 },
                    "liquid": { "type": "string" },
                    "celsius": { "type": "number" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "liquid_gate",
            description: "Crée une vanne solide et visible (sans `id`), ou la modifie (`id`) : fermée, elle retient l'eau ; levée, l'eau passe dessous avec le débit réel. `position` : milieu du bas ; `yaw` : rotation en degrés (0 : la plaque suit l'axe X) ; `width` et `height` en mètres (défaut 4 × 3) ; `opening` : de 0 (fermée) à 1.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "yaw": { "type": "number" },
                    "width": { "type": "number", "exclusiveMinimum": 0 },
                    "height": { "type": "number", "exclusiveMinimum": 0 },
                    "opening": { "type": "number", "minimum": 0, "maximum": 1 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "liquid_pour",
            description: "Verse un seau d'un coup à cet endroit, ou en retire (`liters` négatif). Sur un sol sec, une petite étendue fine est créée toute seule ; `liquid` choisit alors le liquide (défaut eau). `radius` en mètres (défaut 0,5). Un verre d'eau (5 L au plus) ou un liquide épais (miel, boue, lave), tenu à plus de 30 cm du sol, au-dessus d'une cuve, ou lancé (`velocity`, en m/s), le seau (60 L au plus) tombe en vraies gouttes qui éclaboussent, puis s'étalent. Annulable.",
            schema: object(
                json!({
                    "position": vec3,
                    "liters": { "type": "number" },
                    "radius": { "type": "number", "minimum": 0 },
                    "liquid": { "type": "string" },
                    "velocity": vec3
                }),
                &["position", "liters"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "sea_create",
            description: "Crée une vraie mer (sans `id`), ou modifie une mer ou une étendue (`id`) : seuls les champs donnés changent. Seul le vent lève les vagues : leur hauteur ne se règle pas, demandez plus ou moins de `wind` (m/s : 4 petite brise, 9 vagues de plage, 15 mer formée de 5 m, 20 grosse tempête de 9 m) ; c'est le vent de toute la scène (`set_wind`). `toward` : direction [X, Z] où il va. Une mer créée ou réglée ici est déjà établie ; en jeu, elle grossit et se calme avec le vent, en heures de jeu. `beach` : crée aussi une plage de sable du côté +X (`true`, ou sa pente : 0,02 vagues qui moussent de loin, 0,05 défaut, 0,1 rouleaux près du bord) ; les vagues y ralentissent, tournent, se brisent et mouillent le sable. Sans `beach`, le fond est celui de vos terrains et objets solides. `fetch_km` : largeur d'eau libre devant le vent (lac ou baie : petites vagues). `wind_hours` : heures depuis lesquelles il souffle. `swells` : houles venues de loin, d'après un bulletin. Les bateaux, les objets et les nageurs suivent la même surface que l'image, et tous les joueurs voient la même vague. Vérifiez avec `sea_check`. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "position": vec3,
                    "size": vec2,
                    "depth": { "type": "number", "exclusiveMinimum": 0 },
                    "wind": { "type": "number", "minimum": 0, "maximum": 70 },
                    "toward": vec2,
                    "beach": { "anyOf": [
                        { "type": "boolean" },
                        { "type": "number", "minimum": 0.01, "maximum": 0.3 }
                    ] },
                    "fetch_km": { "type": "number", "exclusiveMinimum": 0 },
                    "wind_hours": { "type": "number", "exclusiveMinimum": 0 },
                    "swells": { "type": "array", "maxItems": 4, "items": {
                        "type": "object", "properties": {
                            "height": { "type": "number", "minimum": 0, "maximum": 30 },
                            "period": { "type": "number", "minimum": 1, "maximum": 30 },
                            "toward": vec2 },
                        "required": ["height", "period"], "additionalProperties": false } },
                    "confirm": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "sea_check",
            description: "Vérifie une mer (`id`, sinon la première) : hauteur, période et longueur des vagues, part de mer blanche, puis `table` qui compare une bouée virtuelle de dix minutes aux lois publiées (attendu, mesuré, écart, `ok`). `shore` : au bord, façon dont les vagues se brisent (glissant, plongeant, gonflant), profondeur où elles cèdent, hauteur atteinte sur le sable. `points` : surface, profondeur, courant et déferlement à ces endroits. Joint une image : choisissez la vue avec `eye` et `look_at`, `image: false` pour s'en passer.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "points": { "type": "array", "items": vec3, "maxItems": 256 },
                    "image": { "type": "boolean" },
                    "eye": vec3,
                    "look_at": vec3
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn request<T: serde::de::DeserializeOwned>(args: &Map<String, Value>) -> Result<T, String> {
    serde_json::from_value(Value::Object(args.clone())).map_err(|e| e.to_string())
}

fn numbers(args: &Map<String, Value>, key: &str, default: &[f64]) -> Vec<f64> {
    args.get(key).and_then(Value::as_array).map_or_else(
        || default.to_vec(),
        |v| v.iter().filter_map(Value::as_f64).collect(),
    )
}

impl ToolContext<'_> {
    fn run_liquid(&mut self, client: &str, tool: &str, plan: Plan) -> Out {
        self.execute(client, tool, plan.command)?;
        let state = describe_state(&mut self.engine.world, Some(plan.id));
        let out = json!({ "id": plan.id, "tanks": state["tanks"] });
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_liquid(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "liquid_tank" => request(args)
                .and_then(|r| tank_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_surface" => request(args)
                .and_then(|r| surface_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_flow" => request(args)
                .and_then(|r| flow_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_source" => request(args)
                .and_then(|r| source_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_gate" => request(args)
                .and_then(|r| gate_command(&mut self.engine.world, r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_pour" => request::<SpillRequest>(args)
                .and_then(|r| spill_command(&mut self.engine.world, &r))
                .and_then(|plan| self.run_liquid(client, tool, plan)),
            "liquid_state" => {
                let id = args.get("id").and_then(Value::as_u64).map(EntityId);
                let mut state = describe_state(&mut self.engine.world, id);
                let points = args.get("points").cloned().unwrap_or(json!([]));
                let points: Vec<[f32; 3]> = match serde_json::from_value(points) {
                    Ok(points) => points,
                    Err(e) => return Some(Err(format!("« points » : {e}"))),
                };
                let flows = describe_flows(&mut self.engine.world, id, &points);
                state["flows"] = flows["flows"].clone();
                state["worn_grounds"] = flows["worn_grounds"].clone();
                state["drops"] = describe_drops(&mut self.engine.world, id);
                let tick = self.engine.step().as_secs_f32();
                state["cost"] = describe_cost(&mut self.engine.world, tick);
                state["points"] = flows["points"].clone();
                let count = |key: &str| state[key].as_array().map_or(0, Vec::len);
                let summary = format!(
                    "{} cuve(s), {} étendue(s) qui coule(nt), {} objet(s) plongé(s)",
                    count("tanks"),
                    count("flows"),
                    count("bodies")
                );
                Ok((vec![json_text(&state)], summary))
            }
            "liquid_optics" => arg_str(args, "liquid").and_then(|liquid| {
                let angles = numbers(args, "angles", &[0.0, 30.0, 45.0, 60.0, 75.0, 85.0]);
                let meters = numbers(args, "meters", &[0.001, 0.01, 0.1, 1.0, 10.0, 100.0]);
                let out = describe_optics(&self.engine.world, liquid, &angles, &meters)?;
                Ok((
                    vec![json_text(&out)],
                    format!("aspect de « {} »", out["name"].as_str().unwrap_or(liquid)),
                ))
            }),
            "sea_create" => self.sea_create(client, args),
            "sea_check" => self.sea_check(args),
            _ => return None,
        })
    }

    fn sea_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut args = args.clone();
        let confirm = args.remove("confirm").unwrap_or(json!(false));
        let slope = match args.remove("beach") {
            None | Some(Value::Bool(false) | Value::Null) => None,
            Some(Value::Bool(true)) => Some(0.05),
            Some(slope) => Some(
                (slope.as_f64())
                    .filter(|s| (0.01..=0.3).contains(s))
                    .ok_or_else(|| {
                        format!(
                            "« beach » : true ou une pente de 0,01 à 0,3 attendue, reçu {slope}"
                        )
                    })?,
            ),
        };
        let request: SeaRequest = request(&args)?;
        let level = request.position.map_or(0.0, |p| p[1]);
        // Le vent pousse les vagues vers la plage si personne n'en décide.
        let request = SeaRequest {
            toward: request.toward.or(slope.map(|_| [1.0, 0.15])),
            ..request
        };
        let plan = sea_command(&mut self.engine.world, request)?;
        if let Some(slope) = slope {
            self.beach(client, slope, level, &confirm)?;
        }
        // La plage a pris des identifiants : la mer est préparée après elle.
        let plan = if slope.is_some() {
            let request: SeaRequest = self::request(&args)?;
            let toward = request.toward.or(Some([1.0, 0.15]));
            sea_command(&mut self.engine.world, SeaRequest { toward, ..request })?
        } else {
            plan
        };
        // L'eau plate d'un terrain, au même niveau, cacherait le creux des vagues.
        let (flat, again) = if args.contains_key("id") {
            (Vec::new(), Vec::new())
        } else {
            self.water_under_sea(level as f32)
        };
        let mut commands: Vec<Command> = (flat.iter())
            .map(|id| Command::DeleteEntity { id: *id })
            .collect();
        commands.push(plan.command);
        self.execute(
            client,
            "sea_create",
            Command::Batch {
                label: "sea_create".to_owned(),
                commands,
            },
        )?;
        let mut out = describe_sea(&mut self.engine.world, Some(plan.id), &[])?;
        if let Some(out) = out.as_object_mut() {
            out.remove("points");
            out.insert("beach".to_owned(), json!(slope));
            if !flat.is_empty() {
                out.insert("flat_water_removed".to_owned(), json!(flat));
            }
            if !again.is_empty() {
                out.insert(
                    "terrains_to_bake_again".to_owned(),
                    json!({ "paths": again, "why": "leur eau plate cache le creux des vagues : terrain_bake avec « sea » et « confirm » à true ne garde que leurs rivières" }),
                );
            }
            out.insert(
                "next".to_owned(),
                json!("« sea_check » compare la mer aux lois et joint une image ; « step » la fait avancer"),
            );
        }
        Ok((vec![json_text(&out)], plan.summary))
    }

    /// Plage de sable : la mer du côté −X, l'eau au niveau `level` en X = 0.
    fn beach(
        &mut self,
        client: &str,
        slope: f64,
        level: f64,
        confirm: &Value,
    ) -> Result<(), String> {
        const PATH: &str = "terrains/plage.seterrain";
        const SIDE: f64 = 800.0;
        let recipe = json!({
            "size": [SIDE, SIDE], "resolution": 2, "base_height": level + 5.0, "roughness": 1.5,
            "water_level": level,
            "features": [{ "type": "coast", "side": "west", "width": SIDE / 2.0, "slope": slope }],
        });
        let of = |value: Value| value.as_object().cloned().unwrap_or_default();
        let create = of(json!({ "path": PATH, "recipe": recipe, "confirm": confirm }));
        self.terrain_create(client, &create)?;
        self.terrain_bake(
            client,
            &of(json!({ "path": PATH, "sea": true, "confirm": confirm })),
        )?;
        Ok(())
    }

    fn sea_check(&mut self, args: &Map<String, Value>) -> Out {
        let id = args.get("id").and_then(Value::as_u64).map(EntityId);
        let points = args.get("points").cloned().unwrap_or(json!([]));
        let points: Vec<[f64; 3]> =
            serde_json::from_value(points).map_err(|e| format!("« points » : {e}"))?;
        let mut out = describe_sea(&mut self.engine.world, id, &points)?;
        let summary = format!(
            "mer : vent {} m/s, vagues de {} m, {}",
            out["wind"]["speed"],
            out["height"],
            if out["all_ok"] == true {
                "conforme aux lois"
            } else {
                "à revoir, voir « table »"
            }
        );
        let mut content = Vec::new();
        if args.get("image") != Some(&json!(false)) {
            let view: Map<String, Value> = (args.iter())
                .filter(|(key, _)| matches!(key.as_str(), "eye" | "look_at"))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            match self.screenshot(&view) {
                Ok((image, _)) => content = image,
                // Un serveur sans écran donne quand même le tableau.
                Err(why) => out["image"] = json!(why),
            }
        }
        content.insert(0, json_text(&out));
        Ok((content, summary))
    }
}
