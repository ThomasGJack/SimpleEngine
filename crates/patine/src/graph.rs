//! Graphe chargé en mémoire : arbre de nœuds, liens et réglages.

use std::collections::HashMap;
use std::rc::Rc;

use serde_json::{Map, Value};

use crate::PatineError;
use crate::library::library;
use crate::model::{Model, Param};
use crate::shader::Uniform;

/// Nombre de nœuds au-delà duquel un fichier est refusé (fichier abîmé ou hostile).
const MAX_NODES: usize = 20_000;
/// Profondeur de sous-graphes au-delà de laquelle un fichier est refusé.
const MAX_DEPTH: usize = 40;

/// Ce que fait un nœud.
#[derive(Debug, Clone)]
pub enum Kind {
    /// Code GLSL.
    Shader(Rc<Model>),
    /// Sortie de la matière.
    Material(Rc<Model>),
    /// Sous-graphe.
    Graph(Links),
    /// Image intermédiaire, et la version du nœud (0 à 2).
    Buffer(u8),
    /// Image calculée en boucle.
    Iterate,
    /// Image du projet.
    Image,
    /// Entrées et sorties d'un sous-graphe.
    Ports(Vec<Port>),
    /// Choix entre plusieurs entrées.
    Switch,
    /// Réglages regroupés.
    Remote(Vec<Value>),
    /// Lien sans fil ; `true` : côté entrée.
    Portal(bool),
    /// Point de passage.
    Reroute,
    /// Note, sans effet.
    Comment,
    /// Nœud lu mais pas calculé.
    Unsupported(String),
}

/// Contenu d'un sous-graphe.
#[derive(Debug, Clone, Default)]
pub struct Links {
    /// Nœuds, par nom.
    pub nodes: HashMap<String, usize>,
    /// Nœuds dans l'ordre du fichier.
    pub order: Vec<usize>,
    /// Source de chaque entrée : (nœud, entrée) vers (nœud, sortie).
    pub sources: HashMap<(String, usize), (String, usize)>,
}

/// Une entrée ou une sortie de sous-graphe.
#[derive(Debug, Clone, Default)]
pub struct Port {
    /// Nom.
    pub name: String,
    /// Type.
    pub kind: String,
    /// Description.
    pub shortdesc: String,
}

/// Un nœud chargé.
#[derive(Debug, Clone)]
pub struct Node {
    /// Nom dans le graphe.
    pub name: String,
    /// Nom dans la bibliothèque, vide si le nœud porte son propre code.
    pub library: String,
    /// Nom affiché.
    pub label: String,
    /// Graphe qui le contient.
    pub parent: Option<usize>,
    /// Ce qu'il fait.
    pub kind: Kind,
    /// Réglages.
    pub params: HashMap<String, Value>,
    seed: f64,
    seed_locked: bool,
}

/// Sortie d'un nœud : (nœud, numéro de sortie).
pub type Socket = (usize, usize);

/// Arbre complet.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    /// Tous les nœuds ; le premier est le graphe du fichier.
    pub nodes: Vec<Node>,
    models: HashMap<(String, usize), Rc<Model>>,
}

fn text(data: &Value, key: &str) -> String {
    data.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn index(value: Option<&Value>) -> usize {
    value
        .and_then(Value::as_f64)
        .map_or(0, |v| v.max(0.0) as usize)
}

/// Liens d'un graphe, dans l'une des trois écritures connues.
#[must_use]
pub fn read_links(data: &Value) -> Vec<((String, usize), (String, usize))> {
    match data {
        Value::Array(links) => links
            .iter()
            .filter_map(|c| {
                if let Some(c) = c.as_array() {
                    return Some((
                        (c.first()?.as_str()?.to_owned(), index(c.get(1))),
                        (c.get(2)?.as_str()?.to_owned(), index(c.get(3))),
                    ));
                }
                Some((
                    (
                        c.get("from")?.as_str()?.to_owned(),
                        index(c.get("from_port")),
                    ),
                    (c.get("to")?.as_str()?.to_owned(), index(c.get("to_port"))),
                ))
            })
            .collect(),
        Value::Object(targets) => targets
            .iter()
            .flat_map(|(to, ports)| {
                ports
                    .as_object()
                    .into_iter()
                    .flatten()
                    .filter_map(|(port, from)| {
                        Some((
                            (
                                from.get("node")?.as_str()?.to_owned(),
                                index(from.get("port")),
                            ),
                            (to.clone(), port.parse().ok()?),
                        ))
                    })
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Réglages des nœuds écrits dans le moteur.
#[must_use]
pub fn built_in_params(kind: &Kind, params: &HashMap<String, Value>) -> Vec<Param> {
    let float = |name: &str, label: &str, min: f64, max: f64, step: f64, default: f64| Param {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: "float".to_owned(),
        min: Some(min),
        max: Some(max),
        step: Some(step),
        default: default.into(),
        ..Param::default()
    };
    let flag = |name: &str, label: &str, default: bool| Param {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: "boolean".to_owned(),
        default: default.into(),
        ..Param::default()
    };
    let size = Param {
        name: "size".to_owned(),
        label: "Size".to_owned(),
        kind: "size".to_owned(),
        first: Some(4.0),
        last: Some(12.0),
        default: 9.into(),
        ..Param::default()
    };
    match kind {
        Kind::Buffer(0) => vec![size, float("lod", "Lod", 0.0, 10.0, 0.01, 0.0)],
        Kind::Buffer(1) => vec![size],
        Kind::Buffer(_) => vec![
            size,
            flag("filter", "Filter", true),
            flag("mipmap", "Mipmap", true),
            flag("f32", "32 bits", false),
        ],
        Kind::Iterate => vec![
            size,
            flag("shrink", "Shrink", false),
            flag("autostop", "Auto stop", false),
            float("iterations", "Iterations", 1.0, 50.0, 1.0, 5.0),
            flag("filter", "Filter", true),
            flag("mipmap", "Mipmap", true),
            flag("f32", "32 bits", false),
        ],
        Kind::Image => vec![
            Param {
                name: "image".to_owned(),
                label: "Image".to_owned(),
                kind: "image_path".to_owned(),
                default: "".into(),
                ..Param::default()
            },
            flag("fix_ar", "Fix Aspect Ratio", false),
            flag("clamp", "Clamp", false),
            flag("filter", "Filter", true),
        ],
        Kind::Switch => {
            let choices = params.get("choices").and_then(Value::as_f64).unwrap_or(2.0);
            vec![
                float("outputs", "Outputs", 1.0, 5.0, 1.0, 2.0),
                float("choices", "Choices", 2.0, 5.0, 1.0, 2.0),
                float("source", "Source", 0.0, choices - 1.0, 1.0, 0.0),
            ]
        }
        Kind::Portal(_) => vec![Param {
            name: "link".to_owned(),
            kind: "string".to_owned(),
            default: "aperture_1".into(),
            ..Param::default()
        }],
        _ => Vec::new(),
    }
}

/// Noms des configurations d'un réglage groupé, dans l'ordre de leurs numéros.
#[must_use]
pub fn configurations(widget: &Value) -> Vec<&String> {
    let mut names: Vec<&String> = widget
        .get("configurations")
        .and_then(Value::as_object)
        .map(|c| c.keys().collect())
        .unwrap_or_default();
    names.sort();
    names
}

/// Ce qu'un réglage groupé change : (nœud, réglage, valeur).
#[must_use]
pub fn linked_changes(widget: &Value, value: &Value) -> Vec<(String, String, Value)> {
    let targets = |list: Option<&Value>, fixed: Option<&Value>| {
        list.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|w| {
                let value = fixed
                    .or_else(|| w.get("value"))
                    .cloned()
                    .unwrap_or(Value::Null);
                (text(w, "node"), text(w, "widget"), value)
            })
            .collect::<Vec<_>>()
    };
    match text(widget, "type").as_str() {
        "linked_control" => targets(widget.get("linked_widgets"), Some(value)),
        "config_control" => {
            let chosen = value
                .as_bool()
                .map_or_else(|| index(Some(value)), usize::from);
            let names = configurations(widget);
            names.get(chosen).map_or_else(Vec::new, |name| {
                targets(widget.get("configurations").and_then(|c| c.get(name)), None)
            })
        }
        _ => Vec::new(),
    }
}

impl Graph {
    /// Charge un graphe (contenu d'un `.ptex`, ou `graph` d'un `.sepatine`).
    ///
    /// # Errors
    /// Nœud inconnu, fichier trop gros ou qui n'est pas un graphe.
    pub fn load(data: &Value) -> Result<Self, PatineError> {
        if data.get("nodes").and_then(Value::as_array).is_none() {
            return Err(PatineError::NotAGraph);
        }
        let mut graph = Self::default();
        graph.add(data, None, 0)?;
        Ok(graph)
    }

    /// Charge un nœud seul, pour lire ses entrées, sorties et réglages.
    ///
    /// # Errors
    /// Nœud inconnu.
    pub fn single(data: &Value) -> Result<Self, PatineError> {
        let mut graph = Self::default();
        graph.add(data, None, 0)?;
        Ok(graph)
    }

    fn model(&mut self, data: &Value, library_name: &str, size: usize) -> Rc<Model> {
        if library_name.is_empty() {
            return Rc::new(Model::read(data, size));
        }
        Rc::clone(
            self.models
                .entry((library_name.to_owned(), size))
                .or_insert_with(|| Rc::new(Model::read(data, size))),
        )
    }

    /// Quel genre de nœud décrivent ces données (hors bibliothèque).
    fn kind(&mut self, data: &Value, library_name: &str, size: usize) -> Option<Kind> {
        let model = data.get("shader_model").or_else(|| data.get("model_data"));
        let ty = text(data, "type");
        if ty == "material_export" || model.is_some_and(|m| m.get("preview_shader").is_some()) {
            let model = self.model(model.unwrap_or(&Value::Null), library_name, 1);
            return Some(Kind::Material(model));
        }
        if data.get("connections").is_some() || data.get("nodes").is_some() {
            return Some(Kind::Graph(Links::default()));
        }
        if data.get("is_brush").is_some() || data.get("sdf_scene").is_some() {
            return Some(Kind::Unsupported(ty));
        }
        if let Some(model) = model {
            return Some(Kind::Shader(self.model(model, library_name, size)));
        }
        if let Some(widgets) = data.get("widgets") {
            return Some(Kind::Remote(
                widgets.as_array().cloned().unwrap_or_default(),
            ));
        }
        Some(match ty.as_str() {
            "buffer" => Kind::Buffer(match index(data.get("version")) {
                0 => 0,
                1 => 1,
                _ => 2,
            }),
            "iterate_buffer" => Kind::Iterate,
            "image" => Kind::Image,
            "switch" => Kind::Switch,
            "remote" => Kind::Remote(Vec::new()),
            "reroute" => Kind::Reroute,
            "graph" => Kind::Graph(Links::default()),
            "comment" | "comment_line" | "export" | "autoexport" | "debug" => Kind::Comment,
            "portal" => Kind::Portal(index(data.get("io")) == 0),
            "text" | "meshmap" | "webcam" | "sdf" => Kind::Unsupported(ty),
            "ios" => Kind::Ports(
                data.get("ports")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|p| Port {
                        name: text(p, "name"),
                        kind: text(p, "type"),
                        shortdesc: text(p, "shortdesc"),
                    })
                    .collect(),
            ),
            _ => return None,
        })
    }

    fn add(
        &mut self,
        data: &Value,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<usize, PatineError> {
        if self.nodes.len() >= MAX_NODES || depth > MAX_DEPTH {
            return Err(PatineError::TooBig);
        }
        let id = self.nodes.len();
        let ty = text(data, "type");
        // Deux nœuds dont les anciens fichiers portent une copie dépassée.
        let old = data
            .get("shader_model")
            .is_some_and(|m| text(m, "name") == "Levels");
        let source = if old { "height_blend_levels" } else { &ty };
        let size = index(data.get("generic_size")).clamp(1, 32);
        let built_in = if old { None } else { self.kind(data, "", size) };
        let (kind, base) = match built_in {
            Some(kind) => (kind, None),
            None => {
                let base = library()
                    .get(source)
                    .ok_or_else(|| PatineError::UnknownNode(library().missing(source)))?;
                let size = size.max(index(base.get("generic_size")).clamp(1, 32));
                let size = if data.get("generic_size").is_some() {
                    index(data.get("generic_size")).clamp(1, 32)
                } else {
                    size
                };
                let kind = self
                    .kind(base, source, size)
                    .ok_or_else(|| PatineError::UnknownNode(library().missing(source)))?;
                (kind, Some(base))
            }
        };
        let library_name = base.map(|_| source.to_owned()).unwrap_or_default();
        let label = match &kind {
            Kind::Shader(m) | Kind::Material(m) if !m.name.is_empty() => m.name.clone(),
            _ => {
                let own = text(data, "label");
                let shown = if own.is_empty() {
                    base.map(|b| text(b, "label")).unwrap_or_default()
                } else {
                    own
                };
                if shown.is_empty() { ty.clone() } else { shown }
            }
        };
        let name = text(data, "name");
        let (seed, seed_locked) = seed_of(data);
        let is_graph = matches!(kind, Kind::Graph(_));
        self.nodes.push(Node {
            name: if name.is_empty() { ty } else { name },
            library: library_name,
            label,
            parent,
            kind,
            params: HashMap::new(),
            seed,
            seed_locked,
        });
        if is_graph {
            self.fill(id, base.unwrap_or(data), depth)?;
        }
        if let Some(base) = base {
            self.apply_params(id, base.get("parameters"));
        }
        let params = data.get("parameters");
        if params.is_some() || is_graph {
            self.apply_params(id, params);
        } else {
            // Très anciens fichiers : réglages posés directement sur le nœud.
            for param in self.params(id) {
                if param.name != "type"
                    && let Some(value) = data.get(&param.name)
                {
                    self.set(id, &param.name, value.clone());
                }
            }
        }
        Ok(id)
    }

    fn fill(&mut self, id: usize, data: &Value, depth: usize) -> Result<(), PatineError> {
        let mut links = Links::default();
        for child in data
            .get("nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let child = self.add(child, Some(id), depth + 1)?;
            links.order.push(child);
            let name = self.nodes[child].name.clone();
            links.nodes.entry(name).or_insert(child);
        }
        for (from, to) in read_links(data.get("connections").unwrap_or(&Value::Null)) {
            links.sources.insert(to, from);
        }
        self.nodes[id].kind = Kind::Graph(links);
        Ok(())
    }

    fn apply_params(&mut self, id: usize, params: Option<&Value>) {
        let empty = Map::new();
        let params = params.and_then(Value::as_object).unwrap_or(&empty);
        for (name, value) in params {
            self.set(id, name, value.clone());
        }
    }

    /// Change un réglage ; un réglage groupé change aussi les nœuds qu'il commande.
    pub fn set(&mut self, id: usize, name: &str, value: Value) {
        match &self.nodes[id].kind {
            Kind::Graph(links) => {
                if let Some(remote) = links.nodes.get("gen_parameters").copied() {
                    self.set(remote, name, value.clone());
                }
            }
            Kind::Remote(widgets) => {
                let changes = widgets
                    .iter()
                    .find(|w| text(w, "name") == name)
                    .map(|w| linked_changes(w, &value))
                    .unwrap_or_default();
                for (node, widget, value) in changes {
                    if let Some(target) = self.sibling(id, &node).filter(|t| *t != id) {
                        self.set(target, &widget, value);
                    }
                }
            }
            _ => {}
        }
        self.nodes[id].params.insert(name.to_owned(), value);
    }

    /// Nœud voisin, par nom.
    #[must_use]
    pub fn sibling(&self, id: usize, name: &str) -> Option<usize> {
        self.links(self.nodes[id].parent?)?.nodes.get(name).copied()
    }

    /// Contenu d'un sous-graphe.
    #[must_use]
    pub fn links(&self, id: usize) -> Option<&Links> {
        match &self.nodes.get(id)?.kind {
            Kind::Graph(links) => Some(links),
            _ => None,
        }
    }

    /// Cherche un nœud par chemin (`Bricks` ou `mur/Bricks`).
    #[must_use]
    pub fn find(&self, path: &str) -> Option<usize> {
        path.split('/')
            .filter(|p| !p.is_empty())
            .try_fold(0, |at, name| self.links(at)?.nodes.get(name).copied())
    }

    /// Réglages d'un nœud.
    #[must_use]
    pub fn params(&self, id: usize) -> Vec<Param> {
        let node = &self.nodes[id];
        match &node.kind {
            Kind::Shader(m) | Kind::Material(m) => m.params.clone(),
            Kind::Graph(links) => links
                .nodes
                .get("gen_parameters")
                .map(|r| self.params(*r))
                .unwrap_or_default(),
            Kind::Remote(widgets) => widgets.iter().filter_map(|w| self.widget(id, w)).collect(),
            kind => built_in_params(kind, &node.params),
        }
    }

    fn widget(&self, id: usize, widget: &Value) -> Option<Param> {
        let mut param = match text(widget, "type").as_str() {
            "config_control" => {
                let names = configurations(widget);
                if names == ["False", "True"] {
                    Param {
                        kind: "boolean".to_owned(),
                        default: false.into(),
                        ..Param::default()
                    }
                } else {
                    Param {
                        kind: "enum".to_owned(),
                        default: 0.into(),
                        values: names
                            .into_iter()
                            .map(|n| crate::model::Choice {
                                name: n.clone(),
                                value: n.clone(),
                            })
                            .collect(),
                        ..Param::default()
                    }
                }
            }
            "linked_control" => {
                let first = widget.get("linked_widgets")?.get(0)?;
                let target = self.sibling(id, &text(first, "node"))?;
                if target == id {
                    return None;
                }
                let name = text(first, "widget");
                self.params(target).into_iter().find(|p| p.name == name)?
            }
            "named_parameter" => Param {
                kind: "float".to_owned(),
                min: widget.get("min").and_then(Value::as_f64),
                max: widget.get("max").and_then(Value::as_f64),
                step: widget.get("step").and_then(Value::as_f64),
                default: widget.get("default").cloned().unwrap_or(Value::Null),
                ..Param::default()
            },
            _ => return None,
        };
        param.name = text(widget, "name");
        param.label = text(widget, "label");
        param.shortdesc = text(widget, "shortdesc");
        Some(param)
    }

    /// Valeur d'un réglage : celle du fichier, sinon celle de départ.
    #[must_use]
    pub fn value(&self, id: usize, name: &str) -> Value {
        if let Some(value) = self.nodes[id].params.get(name) {
            return value.clone();
        }
        self.params(id)
            .into_iter()
            .find(|p| p.name == name)
            .map_or(Value::Null, |p| p.default)
    }

    /// Valeur d'un réglage en nombre.
    #[must_use]
    pub fn number(&self, id: usize, name: &str, default: f64) -> f64 {
        match self.value(id, name) {
            Value::Bool(b) => f64::from(u8::from(b)),
            value => value.as_f64().unwrap_or(default),
        }
    }

    /// Valeur d'un réglage oui ou non.
    #[must_use]
    pub fn flag(&self, id: usize, name: &str, default: bool) -> bool {
        self.number(id, name, f64::from(u8::from(default))) != 0.0
    }

    /// Entrées d'un nœud : nom, type, description.
    #[must_use]
    pub fn inputs(&self, id: usize) -> Vec<Port> {
        let port = |name: &str, kind: &str| Port {
            name: name.to_owned(),
            kind: kind.to_owned(),
            shortdesc: String::new(),
        };
        let node = &self.nodes[id];
        match &node.kind {
            Kind::Shader(m) | Kind::Material(m) => m
                .inputs
                .iter()
                .map(|i| Port {
                    name: i.name.clone(),
                    kind: i.kind.clone(),
                    shortdesc: i.shortdesc.clone(),
                })
                .collect(),
            Kind::Graph(links) => links
                .nodes
                .get("gen_inputs")
                .map(|i| self.ports(*i))
                .unwrap_or_default(),
            Kind::Ports(ports) if node.name != "gen_inputs" => ports.clone(),
            Kind::Buffer(_) => vec![port("in", "rgba")],
            Kind::Iterate => vec![port("in", "rgba"), port("loop_in", "rgba")],
            Kind::Reroute => vec![port("in", "any")],
            Kind::Portal(true) => vec![port("in", "any")],
            Kind::Switch => {
                let (choices, outputs) = self.switch_size(id);
                (0..choices * outputs)
                    .map(|i| {
                        port(
                            &format!("{}{}", letter(i % outputs), i / outputs + 1),
                            "any",
                        )
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// Sorties d'un nœud.
    #[must_use]
    pub fn outputs(&self, id: usize) -> Vec<Port> {
        let port = |name: &str, kind: &str| Port {
            name: name.to_owned(),
            kind: kind.to_owned(),
            shortdesc: String::new(),
        };
        let node = &self.nodes[id];
        match &node.kind {
            Kind::Shader(m) => m
                .outputs
                .iter()
                .map(|o| Port {
                    name: String::new(),
                    kind: o.kind.clone(),
                    shortdesc: o.shortdesc.clone(),
                })
                .collect(),
            Kind::Graph(links) => links
                .nodes
                .get("gen_outputs")
                .map(|i| self.ports(*i))
                .unwrap_or_default(),
            Kind::Ports(ports) if node.name != "gen_outputs" => ports.clone(),
            Kind::Buffer(0) => vec![port("", "rgba"), port("lod", "rgba")],
            Kind::Buffer(_) | Kind::Image => vec![port("", "rgba")],
            Kind::Iterate => vec![port("out", "rgba"), port("loop_out", "rgba")],
            Kind::Reroute | Kind::Portal(false) => vec![port("", "any")],
            Kind::Switch => (0..self.switch_size(id).1)
                .map(|i| port(&letter(i).to_string(), "any"))
                .collect(),
            Kind::Unsupported(_) => vec![port("", "rgba")],
            _ => Vec::new(),
        }
    }

    fn ports(&self, id: usize) -> Vec<Port> {
        match &self.nodes[id].kind {
            Kind::Ports(ports) => ports.clone(),
            _ => Vec::new(),
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn switch_size(&self, id: usize) -> (usize, usize) {
        let read = |name| self.number(id, name, 2.0).clamp(1.0, 26.0) as usize;
        (read("choices"), read("outputs"))
    }

    /// Entrée choisie par un aiguillage pour cette sortie.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn switch_input(&self, id: usize, output: usize) -> usize {
        output + self.number(id, "source", 0.0).max(0.0) as usize * self.switch_size(id).1
    }

    /// Sortie qui alimente une entrée, à travers les sous-graphes.
    #[must_use]
    pub fn source(&self, id: usize, input: usize) -> Option<Socket> {
        let name = &self.nodes[id].name;
        self.port_source(self.nodes[id].parent?, name, input, 0)
    }

    /// Le nœud qui calcule vraiment une sortie (un sous-graphe la confie à l'un de ses nœuds).
    #[must_use]
    pub fn resolve(&self, socket: Socket) -> Option<Socket> {
        if self.links(socket.0).is_some() {
            return self.port_source(socket.0, "gen_outputs", socket.1, 0);
        }
        Some(socket)
    }

    fn port_source(&self, graph: usize, name: &str, input: usize, depth: usize) -> Option<Socket> {
        if depth > 4 * MAX_DEPTH {
            return None;
        }
        let found = if name == "gen_inputs" {
            let node = &self.nodes[graph];
            self.port_source(node.parent?, &node.name, input, depth + 1)
        } else {
            let links = self.links(graph)?;
            let (from, port) = links.sources.get(&(name.to_owned(), input))?;
            let id = *links.nodes.get(from)?;
            if self.links(id).is_some() {
                self.port_source(id, "gen_outputs", *port, depth + 1)
            } else {
                Some((id, *port))
            }
        }?;
        // Une entrée de sous-graphe renvoie à ce qui est relié au sous-graphe lui-même.
        if self.nodes[found.0].name == "gen_inputs"
            && matches!(self.nodes[found.0].kind, Kind::Ports(_))
        {
            let inner = self.nodes[found.0].parent?;
            return self.port_source(inner, "gen_inputs", found.1, depth + 1);
        }
        Some(found)
    }

    /// Source d'un lien sans fil.
    #[must_use]
    pub fn portal_source(&self, id: usize) -> Option<Socket> {
        let link = self.value(id, "link");
        self.links(self.nodes[id].parent?)?
            .order
            .iter()
            .copied()
            .find(|n| {
                matches!(self.nodes[*n].kind, Kind::Portal(true)) && self.value(*n, "link") == link
            })
            .and_then(|n| self.source(n, 0))
    }

    /// Graine d'un nœud, ajoutée à celle des graphes qui le contiennent.
    #[must_use]
    pub fn seed(&self, id: usize) -> f64 {
        let node = &self.nodes[id];
        match node.parent {
            Some(parent) if !node.seed_locked => node.seed + self.seed(parent),
            _ => node.seed,
        }
    }

    /// Réglages nommés visibles depuis un nœud (`$nom` dans une formule).
    #[must_use]
    pub fn named(&self, id: usize) -> Vec<(String, Uniform)> {
        let Some(links) = self.nodes[id].parent.and_then(|p| self.links(p)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for remote in &links.order {
            let Kind::Remote(widgets) = &self.nodes[*remote].kind else {
                continue;
            };
            for widget in widgets {
                if text(widget, "type") == "named_parameter" {
                    let name = text(widget, "name");
                    let value = self.number(*remote, &name, 0.0);
                    out.push((
                        name.clone(),
                        Uniform::float(format!("o{remote}_{name}"), value),
                    ));
                }
            }
        }
        out
    }

    /// Nœud de sortie de la matière.
    #[must_use]
    pub fn material(&self) -> Option<usize> {
        self.links(0)?
            .order
            .iter()
            .copied()
            .find(|n| matches!(self.nodes[*n].kind, Kind::Material(_)))
    }
}

#[allow(clippy::cast_possible_truncation)]
fn letter(i: usize) -> char {
    char::from(b'A' + (i % 26) as u8)
}

fn seed_of(data: &Value) -> (f64, bool) {
    let locked = data
        .get("seed_locked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let read = |key: &str| data.get(key).and_then(Value::as_f64);
    if let Some(seed) = read("seed_int") {
        (seed / 4_294_967_296.0, locked)
    } else if let Some(seed) = read("seed") {
        (seed, locked)
    } else if let Some(seed) = read("seed_value") {
        (seed, true)
    } else {
        let at = |axis: &str| {
            data.get("node_position")
                .and_then(|p| p.get(axis))
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        };
        #[allow(clippy::cast_possible_truncation)]
        let mixed = (at("x") as i64).wrapping_mul(0x1f1f_1f1f) ^ at("y") as i64;
        #[allow(clippy::cast_precision_loss)]
        ((mixed % 65_536) as f64, false)
    }
}
