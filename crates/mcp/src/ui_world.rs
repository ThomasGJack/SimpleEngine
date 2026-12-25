//! Outils MCP de l'interface vivante (phase 144) : thème, transitions, minimap et carte reliées
//! au monde, écrans posés dans la scène 3D, sous-titres.
//!
//! Les fichiers passent par `Command::WriteFile` et les entités par les commandes habituelles :
//! tout s'annule, et le jeu lancé montre le changement tout de suite.

use std::collections::BTreeMap;

use se_command::{Command, entity_by_id};
use se_ecs::EntityId;
use se_ecs::{MapMarker, WorldPanel};
use se_ui::{
    Node, NodeType, SEUI_EXTENSION, ScreenDoc, Subtitles, THEME_FILE, Theme, ThemeFile, Transition,
    TransitionKind, UiFlow,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, json_text};
use crate::tools::{ToolDef, object};
use crate::ui::UI_DIR;
use crate::{Permission, ToolContext, ToolHints};

/// Coins d'une minimap.
const CORNERS: [&str; 4] = ["top_right", "top_left", "bottom_right", "bottom_left"];
/// Portée d'une minimap (m).
const RANGE: (f64, f64) = (5.0, 5000.0);
/// Côté d'une minimap (unités virtuelles).
const SIDE: (f64, f64) = (80.0, 480.0);

fn screen_prop(what: &str) -> Value {
    json!({ "type": "string", "description": what })
}

/// Définitions des outils de ce module.
#[must_use]
#[allow(clippy::too_many_lines)]
pub(crate) fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes};
    vec![
        ToolDef {
            name: "ui_get_theme",
            description: "Thème des écrans du jeu : base, couleurs changées, rayons, thèmes livrés (forge, light, midnight, parchment, arcade), noms des couleurs, et textes trop peu lisibles sur leur fond.",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "ui_set_theme",
            description: "Change l'allure de tous les écrans du jeu d'un coup (assets/ui/theme.toml), visible tout de suite. `base` : forge, light, midnight, parchment, arcade (en changer efface les couleurs et rayons réglés). `colors` : couleurs à remplacer, ex. {\"accent\": \"#4fd1c5\"} (null rend celle de la base). Renvoie les textes devenus trop peu lisibles. Annulable.",
            schema: object(
                json!({
                    "base": { "type": "string", "enum": Theme::PRESETS },
                    "colors": { "type": "object", "description": "Nom de couleur (accent, panel, text, border… voir ui_get_theme) → #rrggbb, ou #rrggbb@0.9 pour une opacité" },
                    "panel_radius": { "type": "number", "minimum": 0, "maximum": 40 },
                    "control_radius": { "type": "number", "minimum": 0, "maximum": 40 }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "ui_set_transition",
            description: "Choisit comment un écran apparaît et disparaît : fade (défaut), none, slide_up, slide_down, slide_left, slide_right, zoom. Coupé tout seul pour un joueur qui a demandé moins de mouvement. Annulable.",
            schema: object(
                json!({
                    "screen": screen_prop("Nom de l'écran (voir ui_list)"),
                    "kind": { "type": "string", "enum": TransitionKind::NAMES },
                    "seconds": { "type": "number", "minimum": 0, "maximum": se_ui::MAX_TRANSITION_SECONDS, "description": "Durée (défaut 0,16 s)" }
                }),
                &["screen", "kind"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "ui_add_minimap",
            description: "Ajoute au jeu une minimap qui suit le joueur, sans autre réglage : fond dessiné d'après la scène, flèche du joueur, repères (add_map_marker). Placée dans `screen` (défaut hud, créé et ouvert s'il manque). `full_map: true` crée aussi la grande carte (écran « carte », ouvert par ui.open(\"carte\") ou un bouton open:carte), avec légende, zoom et repère du joueur. Rappeler l'outil règle la minimap existante. Annulable.",
            schema: object(
                json!({
                    "screen": screen_prop("Écran qui reçoit la minimap (défaut hud)"),
                    "corner": { "type": "string", "enum": CORNERS, "description": "Défaut top_right" },
                    "range": { "type": "number", "description": "Mètres montrés du centre au bord (défaut 60)" },
                    "size": { "type": "number", "description": "Côté en unités virtuelles (défaut 180)" },
                    "shape": { "type": "string", "enum": ["round", "square"] },
                    "rotate": { "type": "boolean", "description": "Tourne avec la caméra (défaut oui) ; false : nord en haut" },
                    "follow": { "type": "string", "description": "Nom de l'entité suivie (défaut : le joueur)" },
                    "full_map": { "type": "boolean" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "add_map_marker",
            description: "Montre une entité sur la minimap et la carte (composant MapMarker), et suit ses déplacements : magasin, objectif, ennemi. `edge: true` garde le repère au bord quand l'entité est loin (objectif de quête). `category` (shops, quests…) la relie à un interrupteur de la légende. Annulable ; pour l'enlever : remove_component MapMarker.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "label": { "type": "string" },
                    "color": { "type": "string", "description": "#rrggbb (défaut orange)" },
                    "shape": { "type": "string", "enum": ["dot", "square", "diamond", "arrow"] },
                    "size": { "type": "number", "minimum": 4, "maximum": 40 },
                    "edge": { "type": "boolean" },
                    "category": { "type": "string" }
                }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "add_world_panel",
            description: "Pose un écran d'interface dans la scène 3D : panneau, enseigne, écran d'ordinateur cliquable, nom au-dessus d'un personnage. Donner `text` (crée un écran simple) ou `screen` (écran .seui existant). Le placer avec `position` + `yaw` en degrés (0 = face vers +Z), ou sur une entité avec `on` (id) et `above` (m), auquel cas il la suit et regarde le joueur. `camera` : nom d'une entité dont la vue (vers son −Z) s'affiche en direct derrière le contenu : rétroviseur, caméra de recul, vidéosurveillance. Annulable.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "screen": screen_prop("Écran à montrer (voir ui_list)"),
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "yaw": { "type": "number" },
                    "on": { "type": "integer", "minimum": 1, "description": "Entité portant le panneau" },
                    "above": { "type": "number", "description": "Hauteur au-dessus de l'origine de l'entité (défaut 2,2 m)" },
                    "size": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2, "description": "Largeur et hauteur en mètres (défaut [1.6, 0.9] ; [1.2, 0.3] avec `on`)" },
                    "billboard": { "type": "boolean", "description": "Tourné vers la caméra" },
                    "range": { "type": "number", "description": "Distance d'affichage en mètres (défaut 40)" },
                    "camera": { "type": "string", "description": "Entité dont la vue est montrée ; suffit sans `text` ni `screen`" },
                    "camera_fov": { "type": "number", "description": "Champ de vision vertical en degrés, de 5 à 150 (défaut 60)" },
                    "mirror": { "type": "boolean", "description": "Image retournée, comme dans un rétroviseur" }
                }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "get_map_view",
            description: "Ce que montrent la minimap et les cartes de l'écran ouvert : point au centre, cap, portée en mètres et repères avec leur position. Sert à vérifier que la minimap suit le joueur (la vue est remise à jour à chaque image ou capture).",
            schema: object(json!({}), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "show_subtitle",
            description: "Affiche un sous-titre (réplique, avec `speaker`) ou, avec `sound: true`, la légende d'un son important. Respecte les réglages du joueur. Équivaut à ui.subtitle et ui.caption dans un script.",
            schema: object(
                json!({
                    "text": { "type": "string" },
                    "speaker": { "type": "string" },
                    "seconds": { "type": "number", "minimum": 0.5, "maximum": 60, "description": "Défaut : le temps de lire" },
                    "sound": { "type": "boolean" }
                }),
                &["text"],
            ),
            permission: Run,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn parse<T: serde::de::DeserializeOwned>(what: &str, value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("{what} illisible : {e}"))
}

/// Nombre facultatif, vérifié.
fn number(
    args: &Map<String, Value>,
    name: &str,
    (lo, hi): (f64, f64),
) -> Result<Option<f64>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| (lo..=hi).contains(n))
            .map(Some)
            .ok_or_else(|| format!("« {name} » = {v} : nombre de {lo} à {hi} attendu")),
    }
}

/// Texte facultatif parmi une liste.
fn one_of<'a>(
    args: &'a Map<String, Value>,
    name: &str,
    accepted: &[&str],
) -> Result<Option<&'a str>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .filter(|s| accepted.contains(s))
            .map(Some)
            .ok_or_else(|| {
                format!(
                    "« {name} » = {v} inconnu ; valeurs : {}",
                    accepted.join(", ")
                )
            }),
    }
}

/// Entité de même identifiant dans l'arbre, sinon à ajouter à la racine.
fn put_node(root: &mut Node, node: Node) {
    fn find<'a>(node: &'a mut Node, id: &str) -> Option<&'a mut Node> {
        if node.id.as_deref() == Some(id) {
            return Some(node);
        }
        node.children.iter_mut().find_map(|c| find(c, id))
    }
    let old = node.id.clone().and_then(|id| find(root, &id));
    if let Some(old) = old {
        *old = node;
    } else {
        root.children.push(node);
    }
}

fn empty_screen(name: &str) -> ScreenDoc {
    ScreenDoc {
        version: se_ui::SEUI_VERSION,
        name: name.to_owned(),
        focus: None,
        back: None,
        overlay: false,
        hud: false,
        pause: false,
        transition: None,
        presets: BTreeMap::default(),
        root: Node::default(),
    }
}

/// Grande carte : légende, zoom, repère du joueur.
fn full_map() -> Result<ScreenDoc, String> {
    let toggle = |text: &str, id: &str| {
        json!({ "type": "setting", "text": text, "width": 130,
            "control": { "type": "toggle", "id": format!("carte.layer.{id}"), "value": true } })
    };
    parse(
        "carte",
        json!({
            "version": 1, "name": "carte", "focus": "carte.close", "transition": "zoom",
            "root": { "type": "panel", "children": [
                { "type": "panel", "absolute": true, "left": 0, "top": 0, "width": "100%", "height": "100%", "background": "scrim" },
                { "type": "map", "id": "carte.monde", "value": 0, "absolute": true, "right": 40, "top": 40, "width": 640, "height": 640 },
                { "type": "panel", "background": "panel", "radius": 16, "border": "border", "absolute": true,
                  "left": 40, "top": 40, "width": 340, "padding": 20, "gap": 10, "children": [
                    { "type": "text", "text": "Carte", "size": 24 },
                    toggle("Magasins", "shops"),
                    toggle("Quêtes", "quests"),
                    toggle("Joueurs", "players"),
                    { "type": "setting", "text": "Zoom", "width": 130, "control": { "type": "slider",
                        "id": "carte.zoom", "value": 100, "min": 100, "max": 800, "step": 50, "suffix": " %" } },
                    { "type": "text", "text": "Clique sur la carte pour poser un repère, et dessus pour l'enlever.",
                      "size": 13, "color": "text_muted", "width": 300, "wrap": true },
                    { "type": "button", "id": "carte.clear", "text": "Enlever le repère", "action": "map_clear", "width": 300 },
                    { "type": "button", "id": "carte.close", "text": "Fermer", "action": "back", "variant": "primary", "width": 300 }
                ] }
            ] }
        }),
    )
}

impl ToolContext<'_> {
    fn theme_file(&self) -> Result<ThemeFile, String> {
        ThemeFile::load_or_default(&self.assets_root.join(UI_DIR).join(THEME_FILE))
            .map_err(|e| e.to_string())
    }

    fn theme_json(file: &ThemeFile) -> Result<Value, String> {
        let theme = file.theme().map_err(|e| e.to_string())?;
        Ok(json!({
            "file": format!("{UI_DIR}/{THEME_FILE}"),
            "theme": file,
            "low_contrast": theme.contrast_issues(),
            "bases": Theme::PRESETS,
            "color_names": Theme::TOKENS,
        }))
    }

    fn ui_set_theme(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let mut file = self.theme_file().unwrap_or_default();
        let base = one_of(args, "base", Theme::PRESETS)?;
        let colors = match args.get("colors") {
            None | Some(Value::Null) => None,
            Some(Value::Object(c)) => Some(c),
            Some(other) => {
                return Err(format!(
                    "« colors » = {other} : objet attendu, ex. {{\"accent\": \"#4fd1c5\"}}"
                ));
            }
        };
        let radii = [
            ("panel_radius", number(args, "panel_radius", (0.0, 40.0))?),
            (
                "control_radius",
                number(args, "control_radius", (0.0, 40.0))?,
            ),
        ];
        if base.is_none() && colors.is_none() && radii.iter().all(|(_, r)| r.is_none()) {
            return Err(format!(
                "rien à changer : donner base ({}), colors, panel_radius ou control_radius",
                Theme::PRESETS.join(", ")
            ));
        }
        if let Some(base) = base.filter(|b| *b != file.base) {
            file = ThemeFile {
                base: base.to_owned(),
                ..ThemeFile::default()
            };
        }
        for (name, value) in colors.into_iter().flatten() {
            match value {
                Value::Null => {
                    file.colors.remove(name);
                }
                Value::String(c) => {
                    file.colors.insert(name.clone(), c.clone());
                }
                other => {
                    return Err(format!(
                        "couleur « {name} » = {other} : « #rrggbb » attendu"
                    ));
                }
            }
        }
        for (name, value) in radii {
            if let Some(v) = value {
                let slot = if name == "panel_radius" {
                    &mut file.panel_radius
                } else {
                    &mut file.control_radius
                };
                *slot = Some(v as f32);
            }
        }
        let theme = file.theme().map_err(|e| e.to_string())?;
        let text = file.to_toml().map_err(|e| e.to_string())?;
        self.write_ui_files(
            client,
            "ui_set_theme",
            "thème de l'interface",
            vec![(THEME_FILE.to_owned(), text)],
        )?;
        if let Some(mut flow) = self.engine.world.get_non_send_mut::<UiFlow>() {
            flow.set_theme(theme).map_err(|e| e.to_string())?;
        }
        let summary = format!("thème « {} » appliqué", file.base);
        Ok((vec![json_text(&Self::theme_json(&file)?)], summary))
    }

    /// Écrit des fichiers du dossier des écrans, en une étape annulable.
    fn write_ui_files(
        &mut self,
        client: &str,
        tool: &str,
        label: &str,
        files: Vec<(String, String)>,
    ) -> Result<(), String> {
        let command = self.ui_files_command(label, files)?;
        self.execute(client, tool, command).map(|_| ())
    }

    fn ui_files_command(
        &self,
        label: &str,
        files: Vec<(String, String)>,
    ) -> Result<Command, String> {
        let dir = self.assets_root.join(UI_DIR);
        std::fs::create_dir_all(&dir).map_err(|e| format!("« {} » : {e}", dir.display()))?;
        Ok(Command::Batch {
            label: label.to_owned(),
            commands: files
                .into_iter()
                .map(|(name, text)| Command::WriteFile {
                    path: dir.join(name).to_string_lossy().into_owned(),
                    contents: Some(text.into_bytes()),
                })
                .collect(),
        })
    }

    /// Écran du jeu lancé, sinon du dossier ; `None` : il n'existe pas.
    fn find_screen(&self, name: &str) -> Result<Option<ScreenDoc>, String> {
        if let Some(flow) = self.engine.world.get_non_send::<UiFlow>()
            && let Ok(doc) = flow.doc(name)
        {
            return Ok(Some(doc.clone()));
        }
        let path = self.screen_path(name);
        if !path.exists() {
            return Ok(None);
        }
        ScreenDoc::load(&path).map(Some).map_err(|e| e.to_string())
    }

    fn screen_path(&self, name: &str) -> std::path::PathBuf {
        self.assets_root
            .join(UI_DIR)
            .join(format!("{name}.{SEUI_EXTENSION}"))
    }

    fn screen_file(doc: &ScreenDoc) -> Result<(String, String), String> {
        let text = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
        // Relu comme le jeu le fera : un écran invalide n'est jamais écrit.
        ScreenDoc::parse(&text, &doc.name).map_err(|e| e.to_string())?;
        Ok((
            format!("{}.{SEUI_EXTENSION}", doc.name),
            format!("{text}\n"),
        ))
    }

    /// Donne les écrans écrits au jeu lancé ; `false` : aucune interface chargée.
    fn show_screens(&mut self, docs: &[ScreenDoc]) -> Result<bool, String> {
        let Some(mut flow) = self.engine.world.get_non_send_mut::<UiFlow>() else {
            return Ok(false);
        };
        for doc in docs {
            flow.insert(doc.clone()).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    fn unknown_screen(&self, name: &str) -> String {
        let known = self
            .engine
            .world
            .get_non_send::<UiFlow>()
            .map(UiFlow::screens)
            .unwrap_or_default();
        format!(
            "écran « {name} » inconnu ; écrans : {}",
            if known.is_empty() {
                "aucun (en créer un avec ui_write_screen)".to_owned()
            } else {
                known.join(", ")
            }
        )
    }

    fn ui_set_transition(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let name = Self::screen_name(args)?;
        let kind = one_of(args, "kind", TransitionKind::NAMES)?.ok_or_else(|| {
            format!(
                "argument « kind » manquant ; valeurs : {}",
                TransitionKind::NAMES.join(", ")
            )
        })?;
        let max = f64::from(se_ui::MAX_TRANSITION_SECONDS);
        let seconds = number(args, "seconds", (0.0, max))?
            .map_or(se_ui::DEFAULT_TRANSITION_SECONDS, |s| s as f32);
        let mut doc = self
            .find_screen(name)?
            .ok_or_else(|| self.unknown_screen(name))?;
        let kind: TransitionKind = parse("transition", json!(kind))?;
        doc.transition = Some(Transition { kind, seconds });
        self.write_ui_files(
            client,
            "ui_set_transition",
            &format!("transition de l'écran « {name} »"),
            vec![Self::screen_file(&doc)?],
        )?;
        let live = self.show_screens(std::slice::from_ref(&doc))?;
        let out = json!({ "screen": name, "transition": doc.transition, "live": live });
        Ok((
            vec![json_text(&out)],
            format!("transition de « {name} » réglée"),
        ))
    }

    fn ui_add_minimap(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let screen = if args.contains_key("screen") {
            Self::screen_name(args)?
        } else {
            "hud"
        };
        let corner = one_of(args, "corner", &CORNERS)?;
        let range = number(args, "range", RANGE)?;
        let side = number(args, "size", SIDE)?;
        let shape = one_of(args, "shape", &["round", "square"])?;
        let follow = args.get("follow").and_then(Value::as_str);
        if let Some(name) = follow {
            let world = &mut self.engine.world;
            let mut query = world.query::<&se_ecs::Name>();
            let names: Vec<&str> = query.iter(world).map(|n| n.0.as_str()).collect();
            if !names.contains(&name) {
                return Err(format!(
                    "aucune entité ne s'appelle « {name} » ; noms : {}",
                    names.into_iter().take(40).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        let found = self.find_screen(screen)?;
        let created = found.is_none();
        let mut doc = found.unwrap_or_else(|| empty_screen(screen));
        let id = format!("{screen}.minimap");
        // Déjà là : seuls les réglages donnés changent.
        let mut node = doc.node(&id).cloned().unwrap_or_else(|| Node {
            kind: NodeType::Minimap,
            id: Some(id.clone()),
            value: Some(json!(60)),
            absolute: true,
            right: Some(json!(20)),
            top: Some(json!(20)),
            width: Some(json!(180)),
            height: Some(json!(180)),
            ..Node::default()
        });
        if let Some(corner) = corner {
            let at = |on: bool| on.then(|| json!(20));
            node.top = at(corner.starts_with("top"));
            node.bottom = at(corner.starts_with("bottom"));
            node.left = at(corner.ends_with("left"));
            node.right = at(corner.ends_with("right"));
        }
        if let Some(range) = range {
            node.value = Some(json!(range));
        }
        if let Some(side) = side {
            node.width = Some(json!(side));
            node.height = Some(json!(side));
        }
        if let Some(shape) = shape {
            node.shape = Some(shape.to_owned());
        }
        if let Some(rotate) = args.get("rotate").and_then(Value::as_bool) {
            node.rotate = Some(rotate);
        }
        if let Some(follow) = follow {
            node.follow = Some(follow.to_owned());
        }
        put_node(&mut doc.root, node);
        let mut docs = vec![doc];
        if args.get("full_map").and_then(Value::as_bool) == Some(true)
            && self.find_screen("carte")?.is_none()
        {
            docs.push(full_map()?);
        }
        let files = docs
            .iter()
            .map(Self::screen_file)
            .collect::<Result<Vec<_>, _>>()?;
        self.write_ui_files(client, "ui_add_minimap", "minimap", files)?;
        let live = self.show_screens(&docs)?;
        // Un débutant doit la voir sans rien ouvrir lui-même.
        if let Some(mut flow) = self.engine.world.get_non_send_mut::<UiFlow>()
            && flow.stack().is_empty()
        {
            flow.open(screen).map_err(|e| e.to_string())?;
        }
        let out = json!({
            "screen": screen,
            "id": id,
            "created_screen": created,
            "files": docs.iter().map(|d| format!("{UI_DIR}/{}.{SEUI_EXTENSION}", d.name)).collect::<Vec<_>>(),
            "live": live,
            "next": "add_map_marker montre une entité sur la carte ; get_map_view vérifie le centre ; en script : ui.open(\"carte\")"
        });
        Ok((
            vec![json_text(&out)],
            format!("minimap dans l'écran « {screen} »"),
        ))
    }

    fn add_map_marker(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = crate::dispatch::arg_id(args)?;
        let entity = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let current = self
            .engine
            .world
            .get::<MapMarker>(entity)
            .cloned()
            .unwrap_or_default();
        let mut value = serde_json::to_value(&current).map_err(|e| e.to_string())?;
        for name in ["label", "shape", "size", "edge", "category"] {
            if let Some(v) = args.get(name) {
                value[name] = v.clone();
            }
        }
        if let Some(color) = args.get("color") {
            let text = color
                .as_str()
                .ok_or_else(|| format!("« color » = {color} : « #rrggbb » attendu"))?;
            value["color"] = json!(srgb(text)?);
        }
        let marker: MapMarker = parse("repère", value.clone())?;
        if !(4.0..=40.0).contains(&marker.size) {
            return Err(format!("« size » = {} : de 4 à 40", marker.size));
        }
        self.execute(
            client,
            "add_map_marker",
            Command::SetComponent {
                id,
                name: "MapMarker".to_owned(),
                value: value.clone(),
            },
        )?;
        let out = json!({ "id": id.0, "marker": value });
        Ok((
            vec![json_text(&out)],
            format!("repère de carte sur l'entité {id}"),
        ))
    }

    fn add_world_panel(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let text = args.get("text").and_then(Value::as_str);
        let on = match args.get("on") {
            None | Some(Value::Null) => None,
            Some(v) => Some(EntityId(v.as_u64().filter(|i| *i > 0).ok_or_else(
                || format!("« on » = {v} : identifiant d'entité attendu"),
            )?)),
        };
        if let Some(id) = on {
            entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        }
        let position: Option<[f32; 3]> = args
            .get("position")
            .map(|v| parse("position [x, y, z]", v.clone()))
            .transpose()?;
        if on.is_none() && position.is_none() {
            return Err(
                "donner « position » [x, y, z], ou « on » (entité qui porte le panneau)".into(),
            );
        }
        let size: [f32; 2] = match args.get("size") {
            Some(v) => parse("size [largeur, hauteur]", v.clone())?,
            None if on.is_some() => [1.2, 0.3],
            None => WorldPanel::default().size,
        };
        if !size.iter().all(|s| (0.05..=50.0).contains(s)) {
            return Err(format!("« size » = {size:?} : de 0,05 à 50 m"));
        }
        let feed = args.get("camera").and_then(Value::as_str);
        if let Some(name) = feed {
            self.check_panel_camera(name)?;
        }
        let mut docs = Vec::new();
        let screen = match (args.get("screen").and_then(Value::as_str), text) {
            (None, None) if feed.is_some() => {
                if self.find_screen(CAMERA_SCREEN)?.is_none() {
                    docs.push(parse(
                        "panneau",
                        json!({
                            "version": 1, "name": CAMERA_SCREEN, "transition": "none",
                            "root": { "type": "panel", "width": "100%", "height": "100%" }
                        }),
                    )?);
                }
                CAMERA_SCREEN.to_owned()
            }
            (Some(_), Some(_)) => {
                return Err("donner « text » ou « screen », pas les deux".into());
            }
            (None, None) => {
                return Err(
                    "donner « text » (texte du panneau), « screen » (écran .seui) ou « camera »"
                        .into(),
                );
            }
            (Some(_), None) => {
                let name = Self::screen_name(args)?;
                if self.find_screen(name)?.is_none() {
                    return Err(self.unknown_screen(name));
                }
                name.to_owned()
            }
            (None, Some(text)) => {
                // Même texte, même écran ; un autre texte ne remplace jamais un écran existant.
                let mut n = 1;
                let name = loop {
                    let name = format!("panneau_{n}");
                    if self.find_screen(&name)?.is_none() {
                        break name;
                    }
                    n += 1;
                };
                docs.push(sign(&name, text)?);
                name
            }
        };
        let mut panel = WorldPanel {
            size,
            billboard: args
                .get("billboard")
                .and_then(Value::as_bool)
                .unwrap_or(on.is_some()),
            ..WorldPanel::new(screen.clone())
        };
        if text.is_some() {
            // Une ligne de texte remplit le panneau quelle que soit sa taille.
            panel.height = 90.0;
        }
        if let Some(range) = number(args, "range", (1.0, 1000.0))? {
            panel.range = range as f32;
        }
        panel.camera = feed.unwrap_or_default().to_owned();
        if let Some(fov) = number(args, "camera_fov", (5.0, 150.0))? {
            panel.camera_fov = fov as f32;
        }
        panel.mirror = args.get("mirror").and_then(Value::as_bool) == Some(true);
        let yaw = number(args, "yaw", (-3600.0, 3600.0))?.unwrap_or(0.0) as f32;
        let above = number(args, "above", (-100.0, 100.0))?.unwrap_or(2.2) as f32;
        let offset = position.unwrap_or([0.0, above, 0.0]);
        let transform = se_ecs::Transform3d {
            translation: offset.into(),
            rotation: glam::Vec3::new(0.0, yaw, 0.0),
            ..se_ecs::Transform3d::default()
        };
        let label = text.unwrap_or(&screen);
        let mut components = se_ecs::SerializedComponents::new();
        components.insert("Name".into(), json!(format!("Panneau « {label} »")));
        components.insert(
            "WorldPanel".into(),
            serde_json::to_value(&panel).map_err(|e| e.to_string())?,
        );
        let placed = serde_json::to_value(transform).map_err(|e| e.to_string())?;
        if let Some(id) = on {
            components.insert(
                "Parent".into(),
                json!({ "id": id.0, "local": placed.clone() }),
            );
        }
        components.insert("Transform3d".into(), placed);
        let files = docs
            .iter()
            .map(Self::screen_file)
            .collect::<Result<Vec<_>, _>>()?;
        let mut commands = Vec::new();
        if !files.is_empty() {
            commands.push(self.ui_files_command("écran du panneau", files)?);
        }
        commands.push(Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        });
        let made = self.execute(
            client,
            "add_world_panel",
            Command::Batch {
                label: format!("panneau « {label} »"),
                commands,
            },
        )?;
        let live = self.show_screens(&docs)?;
        let out = json!({ "id": made["id"], "screen": screen, "panel": panel, "live": live });
        Ok((
            vec![json_text(&out)],
            format!("panneau « {label} » posé dans la scène"),
        ))
    }

    /// L'entité dont un panneau montre la vue existe.
    fn check_panel_camera(&mut self, name: &str) -> Result<(), String> {
        let world = &mut self.engine.world;
        let mut names: Vec<String> = world
            .query::<&se_ecs::Name>()
            .iter(world)
            .map(|n| n.0.clone())
            .collect();
        if names.iter().any(|n| n == name) {
            return Ok(());
        }
        names.sort();
        names.dedup();
        names.truncate(20);
        Err(format!(
            "« camera » : aucune entité nommée « {name} » ; noms existants : {}",
            names.join(", ")
        ))
    }

    fn get_map_view(&mut self) -> Out {
        let flow = self
            .engine
            .world
            .get_non_send::<UiFlow>()
            .ok_or("aucune interface ouverte : ajouter une minimap avec ui_add_minimap, puis lancer le jeu")?;
        let maps: Vec<Value> = flow
            .map_views()
            .into_iter()
            .map(|(id, view)| {
                json!({
                    "id": id,
                    "center": view.center.to_array(),
                    "heading_degrees": view.heading.to_degrees(),
                    "range": view.range,
                    "ground": view.ground.as_ref().map(|g| json!({ "min": g.min.to_array(), "max": g.max.to_array() })),
                    "points": view.points.iter().map(|p| json!({
                        "label": p.label, "position": p.position.to_array(), "shape": p.shape,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        if maps.is_empty() {
            return Err(format!(
                "aucune carte à l'écran (pile : {}) ; en ajouter une avec ui_add_minimap",
                flow.stack().join(" › ")
            ));
        }
        let summary = format!("{} carte(s) à l'écran", maps.len());
        let out = json!({ "maps": maps, "axes": "x vers l'est, y vers le nord (= −z de la scène 3D), en mètres" });
        Ok((vec![json_text(&out)], summary))
    }

    fn show_subtitle(&mut self, args: &Map<String, Value>) -> Out {
        let text = arg_str(args, "text")?.trim();
        if text.is_empty() {
            return Err("« text » est vide".into());
        }
        let seconds = number(args, "seconds", (0.5, 60.0))?
            .map_or_else(|| se_ui::reading_time(text), |s| s as f32);
        let mut subtitles = self
            .engine
            .world
            .get_resource_or_insert_with(Subtitles::default);
        if args.get("sound").and_then(Value::as_bool) == Some(true) {
            subtitles.caption(text, seconds);
        } else {
            subtitles.say(args.get("speaker").and_then(Value::as_str), text, seconds);
        }
        Ok((
            vec![json_text(&json!({ "text": text, "seconds": seconds }))],
            format!("sous-titre affiché {seconds:.1} s"),
        ))
    }

    fn set_accessibility(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let change = crate::locale::accessibility_change(self.assets_root, args)?;
        let text = change.settings.to_toml().map_err(|e| e.to_string())?;
        if let Some(dir) = change.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("« {} » : {e}", dir.display()))?;
        }
        self.execute(
            client,
            "set_accessibility",
            Command::WriteFile {
                path: change.path.to_string_lossy().into_owned(),
                contents: Some(text.into_bytes()),
            },
        )?;
        // Visible tout de suite dans le jeu lancé, menus et rendu compris.
        if change.path == self.assets_root.join(se_ui::ACCESSIBILITY_FILE) {
            self.engine.world.insert_resource(change.settings);
        }
        Ok(change.answer)
    }

    pub(crate) fn call_ui_world(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "ui_get_theme" => self.theme_file().and_then(|file| {
                let summary = format!("thème « {} »", file.base);
                Ok((vec![json_text(&Self::theme_json(&file)?)], summary))
            }),
            "ui_set_theme" => self.ui_set_theme(client, args),
            "ui_set_transition" => self.ui_set_transition(client, args),
            "ui_add_minimap" => self.ui_add_minimap(client, args),
            "add_map_marker" => self.add_map_marker(client, args),
            "add_world_panel" => self.add_world_panel(client, args),
            "get_map_view" => self.get_map_view(),
            "show_subtitle" => self.show_subtitle(args),
            "set_accessibility" => self.set_accessibility(client, args),
            _ => return None,
        })
    }
}

/// `#rrggbb` → composantes sRGB de 0 à 1.
fn srgb(text: &str) -> Result<[f32; 4], String> {
    let bad = || format!("couleur « {text} » illisible : « #rrggbb » attendu");
    let hex = text
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .ok_or_else(bad)?;
    let n = u32::from_str_radix(hex, 16).map_err(|_| bad())?;
    let [_, r, g, b] = n.to_be_bytes();
    Ok([r, g, b, 255].map(|c| f32::from(c) / 255.0))
}

/// Écran vide des panneaux qui ne montrent qu'une caméra.
const CAMERA_SCREEN: &str = "camera";

/// Panneau d'une ligne de texte, centrée.
fn sign(name: &str, text: &str) -> Result<ScreenDoc, String> {
    parse(
        "panneau",
        json!({
            "version": 1, "name": name, "transition": "none",
            "root": { "type": "panel", "width": "100%", "height": "100%", "background": "panel",
                "align": "center", "justify": "center", "radius": 12, "padding": 8,
                "children": [{ "type": "text", "id": format!("{name}.text"), "text": text, "size": 40 }] }
        }),
    )
}
