//! Fichier de matière `.sepatine` : le graphe, sa taille réelle, et quelques réglages simples
//! (humidité, usure…) qui commandent les réglages des nœuds.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::PatineError;
use crate::graph::{Graph, Kind, linked_changes, read_links};
use crate::values::{color, color_value};

/// Version du fichier.
pub const VERSION: u32 = 1;
/// Creux le plus profond, en part de la taille réelle.
pub const DEEPEST: f32 = 0.2;
/// À augmenter quand le calcul d'une même matière change : les images sont alors refaites.
const BAKE_VERSION: u32 = 1;
/// Extension des fichiers de matière.
pub const EXTENSION: &str = "sepatine";

/// Ce qu'un réglage simple change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Nœud, par son nom (`mur/Bricks` dans un sous-graphe).
    pub node: String,
    /// Réglage du nœud.
    pub param: String,
    /// Valeur quand le réglage simple est au minimum : nombre ou couleur.
    pub from: Value,
    /// Valeur quand il est au maximum.
    pub to: Value,
}

/// Réglage simple, aussi modifiable pendant le jeu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    /// Nom court (`wet`).
    pub name: String,
    /// Nom affiché (« Humidité »).
    #[serde(default)]
    pub label: String,
    /// Valeur de départ.
    #[serde(default)]
    pub value: f32,
    /// Minimum.
    #[serde(default)]
    pub min: f32,
    /// Maximum.
    #[serde(default = "one")]
    pub max: f32,
    /// Réglages de nœuds commandés.
    pub targets: Vec<Target>,
}

fn one() -> f32 {
    1.0
}
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}
fn default_meters() -> f32 {
    2.0
}
fn default_resolution() -> u32 {
    1024
}

/// Une matière.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// Version du fichier.
    pub version: u32,
    /// Phrase qui décrit la matière.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Côté réel de l'image, en mètres, avant qu'elle se répète.
    #[serde(default = "default_meters")]
    pub meters: f32,
    /// Vrai creux entre le point le plus haut et le plus bas, en mètres (0 : aucun). La hauteur
    /// vient de l'entrée « depth » du nœud Material.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub depth: f32,
    /// Côté des images calculées, en pixels.
    #[serde(default = "default_resolution")]
    pub resolution: u32,
    /// Réglages simples.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<Control>,
    /// Graphe de nœuds, comme dans un `.ptex`.
    pub graph: Value,
}

fn file_error(message: impl Into<String>) -> PatineError {
    PatineError::File(message.into())
}

fn name_of(node: &Value) -> &str {
    node.get("name").and_then(Value::as_str).unwrap_or("")
}

/// Valeur entre deux autres : nombres ou couleurs.
fn between(from: &Value, to: &Value, t: f32) -> Value {
    if let (Some(a), Some(b)) = (from.as_f64(), to.as_f64()) {
        return json!(a + (b - a) * f64::from(t));
    }
    if let (Some(a), Some(b)) = (color(from), color(to)) {
        return color_value(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t));
    }
    if t < 0.5 { from.clone() } else { to.clone() }
}

impl Document {
    /// Matière vide : un nœud de sortie, à compléter.
    #[must_use]
    pub fn empty() -> Self {
        Self::from_graph(json!({
            "type": "graph",
            "name": "graph",
            "label": "Graph",
            "nodes": [{ "name": "Material", "type": "material", "parameters": {},
                "node_position": { "x": 0.0, "y": 0.0 } }],
            "connections": [],
        }))
    }

    /// Matière autour d'un graphe.
    #[must_use]
    pub fn from_graph(graph: Value) -> Self {
        Self {
            version: VERSION,
            description: String::new(),
            meters: default_meters(),
            depth: 0.0,
            resolution: default_resolution(),
            controls: imported_controls(&graph),
            graph,
        }
    }

    /// Lit un `.sepatine`, ou un `.ptex` de Material Maker.
    ///
    /// # Errors
    /// Fichier illisible, version plus récente que le moteur ou graphe invalide.
    pub fn read(text: &str) -> Result<Self, PatineError> {
        let data: Value =
            serde_json::from_str(text).map_err(|e| file_error(format!("JSON invalide : {e}")))?;
        let document = if data.get("graph").is_some() {
            let version = data.get("version").and_then(Value::as_u64).unwrap_or(0);
            if version > u64::from(VERSION) {
                return Err(file_error(format!(
                    "matière en version {version}, ce moteur lit jusqu'à la version {VERSION} : mettre SimpleEngine à jour"
                )));
            }
            serde_json::from_value(data)
                .map_err(|e| file_error(format!("matière invalide : {e}")))?
        } else {
            Self::from_graph(data)
        };
        document.check()?;
        Ok(document)
    }

    /// Texte du fichier.
    ///
    /// # Errors
    /// Valeur impossible à écrire.
    pub fn write(&self) -> Result<String, PatineError> {
        serde_json::to_string_pretty(self)
            .map(|t| t + "\n")
            .map_err(|e| file_error(e.to_string()))
    }

    /// Vérifie la matière sans la calculer.
    ///
    /// # Errors
    /// Valeur hors limites, nœud inconnu, réglage simple qui vise un nœud absent.
    pub fn check(&self) -> Result<(), PatineError> {
        if !(0.01..=1000.0).contains(&self.meters) {
            return Err(file_error(format!(
                "« meters » vaut {} : entre 0.01 et 1000 mètres",
                self.meters
            )));
        }
        let deepest = self.meters * DEEPEST;
        if !(0.0..=deepest * 1.0001).contains(&self.depth) {
            return Err(file_error(format!(
                "« depth » vaut {} : entre 0 (aucun creux) et {deepest} mètre(s), un cinquième de la taille réelle",
                self.depth
            )));
        }
        if !self.resolution.is_power_of_two() || !(64..=4096).contains(&self.resolution) {
            return Err(file_error(format!(
                "« resolution » vaut {} : 64, 128, 256, 512, 1024, 2048 ou 4096",
                self.resolution
            )));
        }
        let graph = Graph::load(&self.graph)?;
        for control in &self.controls {
            if control.max <= control.min {
                return Err(file_error(format!(
                    "réglage « {} » : max ({}) doit dépasser min ({})",
                    control.name, control.max, control.min
                )));
            }
            for target in &control.targets {
                let id = find(&graph, &target.node)?;
                known_param(&graph, id, &target.param)?;
            }
        }
        Ok(())
    }

    /// Le réglage simple `name`.
    ///
    /// # Errors
    /// Réglage inconnu ; le message donne ceux qui existent.
    pub fn control(&self, name: &str) -> Result<&Control, PatineError> {
        self.controls
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| {
                let known: Vec<&str> = self.controls.iter().map(|c| c.name.as_str()).collect();
                file_error(if known.is_empty() {
                    format!("réglage « {name} » inconnu : cette matière n'en a aucun")
                } else {
                    format!(
                        "réglage « {name} » inconnu ; réglages : {}",
                        known.join(", ")
                    )
                })
            })
    }

    /// Valeurs qui diffèrent du fichier, ramenées dans leurs limites et à dix pas par réglage :
    /// une valeur qui change sans cesse dans le jeu ne fait calculer que quelques images. Les
    /// noms inconnus sont ignorés.
    #[must_use]
    pub fn live_values(&self, values: &BTreeMap<String, f32>) -> BTreeMap<String, f32> {
        const STEPS: f32 = 10.0;
        let mut out = BTreeMap::new();
        for control in &self.controls {
            let Some(value) = values.get(&control.name).filter(|v| v.is_finite()) else {
                continue;
            };
            let span = control.max - control.min;
            let clamped = value.max(control.min).min(control.max);
            if (clamped - control.value).abs() < span / STEPS / 2.0 {
                continue;
            }
            let step = ((clamped - control.min) / span * STEPS).round() / STEPS;
            out.insert(control.name.clone(), control.min + step * span);
        }
        out
    }

    /// Graphe prêt à calculer, avec les réglages simples (`values` remplace ceux du fichier).
    ///
    /// # Errors
    /// Graphe invalide.
    pub fn graph(&self, values: &BTreeMap<String, f32>) -> Result<Graph, PatineError> {
        let mut graph = Graph::load(&self.graph)?;
        for control in &self.controls {
            let value = values.get(&control.name).copied().unwrap_or(control.value);
            let t = ((value - control.min) / (control.max - control.min)).clamp(0.0, 1.0);
            for target in &control.targets {
                if let Some(id) = graph.find(&target.node) {
                    graph.set(id, &target.param, between(&target.from, &target.to, t));
                }
            }
        }
        Ok(graph)
    }

    /// Empreinte de ce qui change l'image : graphe, résolution, réglages.
    #[must_use]
    pub fn fingerprint(&self, values: &BTreeMap<String, f32>) -> String {
        let mut graph = self.graph.clone();
        forget_layout(&mut graph);
        let mut parts = json!([
            BAKE_VERSION,
            self.resolution,
            self.controls,
            graph,
            self.live_values(values)
        ]);
        // La hauteur entre dans les images ; sa profondeur en mètres, non.
        if self.depth > 0.0
            && let Some(parts) = parts.as_array_mut()
        {
            parts.push(json!("creux"));
        }
        let text = parts.to_string();
        Sha256::digest(text.as_bytes())
            .iter()
            .take(10)
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Le graphe, avec ses réglages simples appliqués, pour Material Maker. Les nœuds propres à SE
    /// emportent leur modèle.
    #[must_use]
    pub fn to_ptex(&self) -> Value {
        let mut copy = self.clone();
        for control in &self.controls {
            let t = ((control.value - control.min) / (control.max - control.min)).clamp(0.0, 1.0);
            for target in &control.targets {
                let _ = copy.set_param(
                    &target.node,
                    &target.param,
                    between(&target.from, &target.to, t),
                );
            }
        }
        embed_models(&mut copy.graph);
        copy.graph
    }

    /// Ajoute un nœud et renvoie son nom. `inside` : sous-graphe (`""` : à la racine).
    ///
    /// # Errors
    /// Type inconnu, nom déjà pris, réglage inconnu.
    pub fn add_node(
        &mut self,
        inside: &str,
        kind: &str,
        name: Option<&str>,
        params: &Map<String, Value>,
        position: Option<[f64; 2]>,
    ) -> Result<String, PatineError> {
        let mut probe = Graph::single(&json!({ "type": kind, "name": "essai" }))?;
        let mut clean = Map::new();
        for (param, value) in params {
            known_param(&probe, 0, param)?;
            let value = clean_value(&probe, 0, param, value.clone())?;
            probe.set(0, param, value.clone());
            clean.insert(param.clone(), value);
        }
        let nodes = children(level(&mut self.graph, inside)?)?;
        let taken = |n: &str| nodes.iter().any(|c| name_of(c) == n);
        let name = match name {
            Some(name) if name.is_empty() || name.contains('/') => {
                return Err(file_error(format!(
                    "nom de nœud « {name} » refusé : ni vide, ni « / »"
                )));
            }
            Some(name) if taken(name) => {
                return Err(file_error(format!(
                    "un nœud s'appelle déjà « {name} » ; noms pris : {}",
                    nodes.iter().map(name_of).collect::<Vec<_>>().join(", ")
                )));
            }
            Some(name) => name.to_owned(),
            None => (1..)
                .map(|i| {
                    if i == 1 {
                        kind.to_owned()
                    } else {
                        format!("{kind}_{i}")
                    }
                })
                .find(|n| !taken(n))
                .unwrap_or_default(),
        };
        let [x, y] = position.unwrap_or_else(|| {
            let low = (nodes.iter())
                .filter_map(|n| n.pointer("/node_position/y")?.as_f64())
                .fold(f64::NEG_INFINITY, f64::max);
            [0.0, if low.is_finite() { low + 180.0 } else { 0.0 }]
        });
        let mut node = json!({
            "name": name,
            "type": kind,
            "parameters": clean,
            "node_position": { "x": x, "y": y },
        });
        match kind {
            // Sans version, un buffer suit les règles des très anciens fichiers.
            "buffer" => node["version"] = json!(1),
            "graph" => {
                node["nodes"] = json!([]);
                node["connections"] = json!([]);
            }
            _ => {}
        }
        nodes.push(node);
        Ok(name)
    }

    /// Place un nœud dans le dessin du graphe, sans effet sur l'image.
    ///
    /// # Errors
    /// Nœud inconnu.
    pub fn move_node(&mut self, path: &str, position: [f64; 2]) -> Result<(), PatineError> {
        find(&Graph::load(&self.graph)?, path)?;
        let (inside, name) = split(path);
        let nodes = children(level(&mut self.graph, inside)?)?;
        if let Some(node) = nodes.iter_mut().find(|n| name_of(n) == name) {
            node["node_position"] = json!({ "x": position[0], "y": position[1] });
        }
        Ok(())
    }

    /// Place de chaque nœud d'un niveau dans le dessin du graphe.
    #[must_use]
    pub fn positions(&self, inside: &str) -> BTreeMap<String, [f64; 2]> {
        let mut at = &self.graph;
        for name in inside.split('/').filter(|p| !p.is_empty()) {
            let nodes = at.get("nodes").and_then(Value::as_array);
            match nodes.and_then(|n| n.iter().find(|n| name_of(n) == name)) {
                Some(node) => at = node,
                None => return BTreeMap::new(),
            }
        }
        let axis = |n: &Value, axis: &str| {
            n.pointer(&format!("/node_position/{axis}"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        };
        (at.get("nodes").and_then(Value::as_array).into_iter())
            .flatten()
            .map(|n| (name_of(n).to_owned(), [axis(n, "x"), axis(n, "y")]))
            .collect()
    }

    /// Retire un nœud, ses liens et les réglages simples qui le visaient.
    ///
    /// # Errors
    /// Nœud inconnu.
    pub fn remove_node(&mut self, path: &str) -> Result<(), PatineError> {
        find(&Graph::load(&self.graph)?, path)?;
        let (inside, name) = split(path);
        let graph = level(&mut self.graph, inside)?;
        children(graph)?.retain(|n| name_of(n) != name);
        let mut links = read_links(graph.get("connections").unwrap_or(&Value::Null));
        links.retain(|((from, _), (to, _))| from != name && to != name);
        write_links(graph, &links);
        let below = format!("{path}/");
        for control in &mut self.controls {
            (control.targets).retain(|t| t.node != path && !t.node.starts_with(&below));
        }
        self.controls.retain(|c| !c.targets.is_empty());
        Ok(())
    }

    /// Relie la sortie `from` à l'entrée `to` de deux nœuds voisins. Un port se donne par son
    /// numéro ou son nom. L'ancien lien de l'entrée est remplacé.
    ///
    /// # Errors
    /// Nœud ou port inconnu, types incompatibles, boucle.
    pub fn connect(&mut self, from: (&str, &Value), to: (&str, &Value)) -> Result<(), PatineError> {
        let graph = Graph::load(&self.graph)?;
        let (inside, from_name) = split(from.0);
        let (other, to_name) = split(to.0);
        if inside != other {
            return Err(file_error(format!(
                "« {} » et « {} » ne sont pas dans le même sous-graphe",
                from.0, to.0
            )));
        }
        let (a, b) = (find(&graph, from.0)?, find(&graph, to.0)?);
        let outputs = graph.outputs(a);
        let inputs = graph.inputs(b);
        let output = port(&outputs, from.1, "sortie", from.0)?;
        let input = port(&inputs, to.1, "entrée", to.0)?;
        let (out_kind, in_kind) = (&outputs[output].kind, &inputs[input].kind);
        let feeds = in_kind == "any"
            || out_kind == "any"
            || crate::shader::IoType::find(out_kind)
                .is_some_and(|t| crate::shader::IoType::find(in_kind).is_some_and(|i| t.feeds(i)));
        if !feeds {
            return Err(file_error(format!(
                "la sortie {output} de « {} » ({out_kind}) n'entre pas dans l'entrée {input} de « {} » ({in_kind})",
                from.0, to.0
            )));
        }
        let at = level(&mut self.graph, inside)?;
        let mut links = read_links(at.get("connections").unwrap_or(&Value::Null));
        // Une boucle est permise par l'entrée « loop_in » d'un iterate_buffer.
        let looping = |name: &str, port: usize| {
            port == 1
                && graph
                    .find(inside)
                    .and_then(|at| graph.links(at)?.nodes.get(name).copied())
                    .is_some_and(|id| matches!(graph.nodes[id].kind, Kind::Iterate))
        };
        let through: Vec<_> = (links.iter())
            .filter(|(_, to)| !looping(&to.0, to.1))
            .cloned()
            .collect();
        if !looping(to_name, input) && reaches(&through, to_name, from_name) {
            return Err(PatineError::Cycle(to.0.to_owned()));
        }
        links.retain(|(_, target)| (target.0.as_str(), target.1) != (to_name, input));
        links.push(((from_name.to_owned(), output), (to_name.to_owned(), input)));
        write_links(at, &links);
        Ok(())
    }

    /// Débranche une entrée.
    ///
    /// # Errors
    /// Nœud ou port inconnu, entrée déjà libre.
    pub fn disconnect(&mut self, path: &str, input: &Value) -> Result<(), PatineError> {
        let graph = Graph::load(&self.graph)?;
        let input = port(&graph.inputs(find(&graph, path)?), input, "entrée", path)?;
        let (inside, name) = split(path);
        let at = level(&mut self.graph, inside)?;
        let mut links = read_links(at.get("connections").unwrap_or(&Value::Null));
        let before = links.len();
        links.retain(|(_, to)| (to.0.as_str(), to.1) != (name, input));
        if links.len() == before {
            return Err(file_error(format!(
                "l'entrée {input} de « {path} » n'est reliée à rien"
            )));
        }
        write_links(at, &links);
        Ok(())
    }

    /// Change un réglage d'un nœud, et ceux qu'il commande.
    ///
    /// # Errors
    /// Nœud ou réglage inconnu, valeur du mauvais type.
    pub fn set_param(&mut self, path: &str, param: &str, value: Value) -> Result<(), PatineError> {
        let graph = Graph::load(&self.graph)?;
        let id = find(&graph, path)?;
        known_param(&graph, id, param)?;
        let value = clean_value(&graph, id, param, value)?;
        let (inside, name) = split(path);
        let nodes = children(level(&mut self.graph, inside)?)?;
        let mut changes = vec![(name.to_owned(), param.to_owned(), value.clone())];
        if let Kind::Remote(widgets) = &graph.nodes[id].kind {
            changes.extend(
                (widgets.iter())
                    .filter(|w| w.get("name").and_then(Value::as_str) == Some(param))
                    .flat_map(|w| linked_changes(w, &value)),
            );
        }
        for (node, param, value) in changes {
            if let Some(node) = nodes.iter_mut().find(|n| name_of(n) == node)
                && let Some(node) = node.as_object_mut()
            {
                let params = node.entry("parameters").or_insert_with(|| json!({}));
                if let Some(params) = params.as_object_mut() {
                    params.insert(param, value);
                }
            }
        }
        Ok(())
    }
}

/// Les réglages mis en avant par l'auteur d'un `.ptex` deviennent des réglages simples.
fn imported_controls(graph: &Value) -> Vec<Control> {
    let Ok(loaded) = Graph::load(graph) else {
        return Vec::new();
    };
    let Some(remote) = loaded.find("gen_parameters") else {
        return Vec::new();
    };
    #[allow(clippy::cast_possible_truncation)]
    let control = |p: crate::model::Param| {
        let (min, max) = (p.min?, p.max?);
        (p.kind == "float" && max > min).then(|| Control {
            label: if p.label.is_empty() {
                p.name.clone()
            } else {
                p.label
            },
            value: loaded.number(remote, &p.name, min).clamp(min, max) as f32,
            min: min as f32,
            max: max as f32,
            targets: vec![Target {
                node: "gen_parameters".to_owned(),
                param: p.name.clone(),
                from: json!(min),
                to: json!(max),
            }],
            name: p.name,
        })
    };
    loaded
        .params(remote)
        .into_iter()
        .filter_map(control)
        .collect()
}

fn embed_models(graph: &mut Value) {
    let Ok(nodes) = children(graph) else { return };
    for node in nodes {
        let kind = node.get("type").and_then(Value::as_str).unwrap_or("");
        if kind.starts_with("se_")
            && let Some(model) = crate::library::library().get(kind)
        {
            let mut shader = model.get("shader_model").cloned().unwrap_or_default();
            // Les fonctions communes de SE n'existent pas ailleurs.
            let shared = crate::library::library().global("se_tools").to_owned();
            if let Some(shader) = shader.as_object_mut() {
                shader.remove("includes");
                let own = (shader.get("global").and_then(Value::as_str)).unwrap_or("");
                let global = format!("{shared}\n{own}");
                shader.insert("global".to_owned(), json!(global));
            }
            node["shader_model"] = shader;
            node["type"] = json!("shader");
        } else if node.get("nodes").is_some() {
            embed_models(node);
        }
    }
}

/// Retire la place des nœuds : déplacer un nœud ne change pas l'image.
fn forget_layout(graph: &mut Value) {
    if let Some(nodes) = graph.get_mut("nodes").and_then(Value::as_array_mut) {
        for node in nodes {
            if let Some(node) = node.as_object_mut() {
                node.remove("node_position");
            }
            forget_layout(node);
        }
    }
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn children(graph: &mut Value) -> Result<&mut Vec<Value>, PatineError> {
    graph
        .get_mut("nodes")
        .and_then(Value::as_array_mut)
        .ok_or(PatineError::NotAGraph)
}

fn level<'g>(graph: &'g mut Value, inside: &str) -> Result<&'g mut Value, PatineError> {
    let mut at = graph;
    for name in inside.split('/').filter(|p| !p.is_empty()) {
        let node = (children(at)?.iter_mut().find(|n| name_of(n) == name))
            .ok_or_else(|| file_error(format!("sous-graphe « {inside} » introuvable")))?;
        if node.get("nodes").is_none() {
            return Err(file_error(format!(
                "« {name} » vient de la bibliothèque : son contenu ne se modifie pas"
            )));
        }
        at = node;
    }
    Ok(at)
}

/// Sortie puis entrée d'un lien : nom du nœud et numéro de la prise.
type Link = ((String, usize), (String, usize));

fn write_links(graph: &mut Value, links: &[Link]) {
    graph["connections"] = links
        .iter()
        .map(|(from, to)| {
            json!({ "from": from.0, "from_port": from.1, "to": to.0, "to_port": to.1 })
        })
        .collect();
}

/// `true` si `target` dépend de `start`.
fn reaches(links: &[Link], start: &str, target: &str) -> bool {
    let mut seen = vec![start];
    let mut at = 0;
    while let Some(name) = seen.get(at).copied() {
        if name == target {
            return true;
        }
        for (from, to) in links {
            if from.0 == name && !seen.contains(&to.0.as_str()) {
                seen.push(&to.0);
            }
        }
        at += 1;
    }
    false
}

/// Le nœud `path` d'un graphe.
///
/// # Errors
/// Nœud inconnu ; le message donne ceux du même niveau.
pub fn find(graph: &Graph, path: &str) -> Result<usize, PatineError> {
    if let Some(id) = graph.find(path).filter(|id| *id != 0) {
        return Ok(id);
    }
    let parent = graph.find(split(path).0).unwrap_or(0);
    let mut names: Vec<&str> = graph
        .links(parent)
        .map(|l| l.nodes.keys().map(String::as_str).collect())
        .unwrap_or_default();
    names.sort_unstable();
    Err(file_error(format!(
        "nœud « {path} » introuvable ; nœuds existants : {}",
        names.join(", ")
    )))
}

fn known_param(graph: &Graph, id: usize, param: &str) -> Result<(), PatineError> {
    let params = graph.params(id);
    if params.iter().any(|p| p.name == param) {
        return Ok(());
    }
    let known: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
    let node = &graph.nodes[id].label;
    Err(file_error(if known.is_empty() {
        format!("« {node} » n'a pas de réglage « {param} » : il n'en a aucun")
    } else {
        format!(
            "« {node} » n'a pas de réglage « {param} » ; réglages : {}",
            known.join(", ")
        )
    }))
}

/// Vérifie une valeur et l'écrit comme Material Maker (une couleur peut être donnée en
/// `"#rrggbb"`, un choix par son nom).
fn clean_value(graph: &Graph, id: usize, param: &str, value: Value) -> Result<Value, PatineError> {
    let Some(p) = graph.params(id).into_iter().find(|p| p.name == param) else {
        return Ok(value);
    };
    let wrong = |wanted: &str| {
        Err(file_error(format!(
            "réglage « {param} » : {value} reçu, {wanted} attendu"
        )))
    };
    match p.kind.as_str() {
        // Une formule en texte est permise, comme dans Material Maker.
        "float" if !value.is_number() && !value.is_string() => wrong("un nombre"),
        "size" if !value.is_number() => {
            wrong("un nombre (puissance de deux : 10 pour 1024 pixels)")
        }
        "boolean" if !value.is_boolean() => wrong("true ou false"),
        "color" => match color(&value) {
            Some(c) => Ok(color_value(c)),
            None => wrong("\"#rrggbb\" ou {r, g, b, a}"),
        },
        "gradient" => match crate::values::Gradient::read(&value) {
            Some(gradient) => Ok(gradient.write()),
            None => wrong(
                "un dégradé [{\"pos\": 0, \"color\": \"#202020\"}, {\"pos\": 1, \"color\": \"#ffffff\"}]",
            ),
        },
        "enum" => {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let chosen = match &value {
                Value::String(s) => (p.values.iter()).position(|c| {
                    c.name.eq_ignore_ascii_case(s) || c.value.eq_ignore_ascii_case(s)
                }),
                other => (other.as_f64())
                    .filter(|v| *v >= 0.0)
                    .map(|v| v as usize)
                    .filter(|v| *v < p.values.len()),
            };
            if let Some(chosen) = chosen {
                return Ok(json!(chosen));
            }
            let choices: Vec<String> = (p.values.iter().enumerate())
                .map(|(i, c)| format!("{i} = {}", c.name))
                .collect();
            wrong(&format!("un choix ({})", choices.join(", ")))
        }
        _ => Ok(value),
    }
}

fn port(
    ports: &[crate::graph::Port],
    wanted: &Value,
    what: &str,
    node: &str,
) -> Result<usize, PatineError> {
    #[allow(clippy::cast_possible_truncation)]
    let found = match wanted {
        Value::Number(n) => n.as_u64().map(|n| n as usize).filter(|n| *n < ports.len()),
        Value::String(s) => {
            let s = s.to_lowercase();
            ports.iter().position(|p| {
                p.name.to_lowercase() == s
                    || p.name.to_lowercase().trim_end_matches("_tex") == s
                    || p.shortdesc.to_lowercase() == s
            })
        }
        Value::Null if !ports.is_empty() => Some(0),
        _ => None,
    };
    found.ok_or_else(|| {
        let known: Vec<String> = ports
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let name = if p.shortdesc.is_empty() {
                    &p.name
                } else {
                    &p.shortdesc
                };
                format!("{i} = {name} ({})", p.kind)
            })
            .collect();
        file_error(format!(
            "« {node} » n'a pas de {what} {wanted} ; {what}s : {}",
            if known.is_empty() {
                "aucune".to_owned()
            } else {
                known.join(", ")
            }
        ))
    })
}
