//! Bibliothèque des nœuds, reprise de Material Maker (licence MIT, voir
//! `data/LICENSE-material-maker.md`) par `tools/patine/import_nodes.py`.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{Value, json};

/// Nœuds écartés parce que la licence de leur code ne convient pas, et ce qui les remplace.
const LEFT_OUT: [(&str, &str); 5] = [
    ("skewed_bricks", "bricks3 suivi de shear"),
    ("skewed_uneven_bricks", "bricks_uneven4 suivi de shear"),
    ("shard_fbm", "crystal"),
    ("voronoi_triangle", "voronoi2"),
    ("hbao", "occlusion2"),
];

/// Nœuds sans modèle dans la bibliothèque, écrits dans le moteur : nom, nom affiché, description.
pub const BUILT_IN: [(&str, &str, &str); 7] = [
    (
        "buffer",
        "Buffer",
        "Garde son entrée dans une image, pour les calculs lourds qui suivent",
    ),
    (
        "iterate_buffer",
        "Iterate Buffer",
        "Applique plusieurs fois une boucle de nœuds à une image",
    ),
    ("image", "Image", "Lit une image PNG ou JPEG du projet"),
    ("switch", "Switch", "Choisit une entrée parmi plusieurs"),
    ("remote", "Remote", "Regroupe des réglages d'autres nœuds"),
    ("reroute", "Reroute", "Fait passer un lien"),
    ("graph", "Graph", "Range des nœuds dans un sous-graphe"),
];

/// Bibliothèque des nœuds.
pub struct Library {
    nodes: HashMap<String, Value>,
    order: Vec<String>,
}

/// Résultat d'une recherche.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Nom à donner pour créer le nœud.
    pub name: String,
    /// Nom affiché.
    pub label: String,
    /// Rangement (`Pattern/Bricks`).
    pub place: String,
    /// Description en anglais, d'origine.
    pub description: String,
}

/// La bibliothèque, lue une seule fois.
#[must_use]
pub fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        Library::read(
            include_str!("../data/nodes.json"),
            include_str!("../data/se_nodes.toml"),
        )
    })
}

/// Nœud de `data/se_nodes.toml` dans la forme de ceux de Material Maker.
fn own_node(name: &str, node: &Value) -> Value {
    let field = |v: &Value, key: &str| v.get(key).cloned().unwrap_or_else(|| json!(""));
    let list = |key: &str| (node.get(key).and_then(Value::as_array).cloned()).unwrap_or_default();
    let value = |p: &Value| {
        let default = field(p, "default");
        match p.get("type").and_then(Value::as_str) {
            Some("color") => {
                crate::values::color(&default).map_or(default, crate::values::color_value)
            }
            _ => default,
        }
    };
    let params = list("params");
    json!({
        "name": name,
        "type": "shader",
        "place": node.get("place"),
        "words": list("words"),
        "seed_int": 0,
        "parameters": params.iter()
            .map(|p| (field(p, "name").as_str().unwrap_or("").to_owned(), value(p)))
            .collect::<serde_json::Map<_, _>>(),
        "shader_model": {
            "name": field(node, "label"),
            "longdesc": field(node, "description"),
            "global": field(node, "global"),
            "includes": list("includes"),
            "instance": "",
            "code": field(node, "code"),
            "inputs": list("inputs").iter().map(|i| json!({
                "name": field(i, "name"),
                "type": field(i, "type"),
                "default": field(i, "default"),
                "shortdesc": field(i, "label"),
                "longdesc": field(i, "description"),
            })).collect::<Vec<_>>(),
            "outputs": list("outputs").iter().map(|o| {
                let kind = field(o, "type");
                let mut out = json!({ "type": kind, "shortdesc": field(o, "label") });
                if let Some(kind) = kind.as_str() {
                    out[kind] = field(o, "code");
                }
                out
            }).collect::<Vec<_>>(),
            "parameters": params.iter().map(|p| json!({
                "name": field(p, "name"),
                "type": field(p, "type"),
                "label": field(p, "label"),
                "shortdesc": field(p, "label"),
                "default": value(p),
                "min": p.get("min").cloned().unwrap_or_else(|| json!(0.0)),
                "max": p.get("max").cloned().unwrap_or_else(|| json!(1.0)),
                "step": p.get("step").cloned().unwrap_or_else(|| json!(0.01)),
            })).collect::<Vec<_>>(),
        },
    })
}

impl Library {
    fn read(imported: &str, ours: &str) -> Self {
        let mut nodes: serde_json::Map<String, Value> =
            serde_json::from_str(imported).unwrap_or_default();
        let ours: serde_json::Map<String, Value> = toml::from_str(ours).unwrap_or_default();
        nodes.extend((ours.into_iter()).map(|(name, node)| (name.clone(), own_node(&name, &node))));
        Self {
            order: nodes.keys().cloned().collect(),
            nodes: nodes.into_iter().collect(),
        }
    }

    /// Un nœud par son nom.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.nodes.get(name)
    }

    /// Fonctions partagées d'un nœud.
    #[must_use]
    pub fn global(&self, name: &str) -> &str {
        self.get(name)
            .and_then(|n| n.get("shader_model")?.get("global")?.as_str())
            .unwrap_or("")
    }

    /// Tous les noms, dans l'ordre alphabétique.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.order
    }

    /// Pourquoi ce nœud n'existe pas, et quoi prendre à la place.
    #[must_use]
    pub fn missing(&self, name: &str) -> String {
        if let Some((_, instead)) = LEFT_OUT.iter().find(|(n, _)| *n == name) {
            return format!(
                "nœud « {name} » absent de SE : la licence de son code d'origine ne permet pas de le livrer. À la place : {instead}"
            );
        }
        if matches!(
            name,
            "raymarching" | "material_raymarching" | "raymarching_preview" | "material_3d"
        ) {
            return format!(
                "nœud « {name} » absent de SE : il affiche une forme 3D dans Godot au lieu de produire une matière. À la place : sdf3d_* suivi de box ou sphere, relié à un nœud material"
            );
        }
        let close: Vec<String> = self.search(name, 6).into_iter().map(|f| f.name).collect();
        if close.is_empty() {
            format!(
                "nœud « {name} » inconnu ; chercher avec patine_nodes (ex. « bricks », « noise »)"
            )
        } else {
            format!("nœud « {name} » inconnu ; proches : {}", close.join(", "))
        }
    }

    /// Description d'un nœud.
    #[must_use]
    pub fn describe(&self, name: &str) -> Option<Found> {
        if let Some((n, label, description)) = BUILT_IN.iter().find(|(n, _, _)| *n == name) {
            return Some(Found {
                name: (*n).to_owned(),
                label: (*label).to_owned(),
                place: "Outils".to_owned(),
                description: (*description).to_owned(),
            });
        }
        let node = self.get(name)?;
        let field = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
        let model = node.get("shader_model").unwrap_or(node);
        let mut label = field(model, "name");
        if label.is_empty() {
            label = field(node, "label");
        }
        let short = field(model, "shortdesc");
        let long = field(model, "longdesc");
        Some(Found {
            name: name.to_owned(),
            label,
            place: field(node, "place"),
            description: if long.is_empty() { short } else { long },
        })
    }

    /// Cherche des nœuds par mot, en français ou en anglais. Sans mot : tous ceux du catalogue.
    #[must_use]
    pub fn search(&self, query: &str, limit: usize) -> Vec<Found> {
        let words: Vec<String> = query
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .flat_map(|w| {
                translate(w)
                    .split(' ')
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut found: Vec<(u32, Found)> = Vec::new();
        for name in self
            .names()
            .iter()
            .map(String::as_str)
            .chain(BUILT_IN.map(|b| b.0))
        {
            let Some(item) = self.describe(name) else {
                continue;
            };
            // Les nœuds sans rangement sont d'anciennes versions, gardées pour ouvrir les fichiers.
            if item.place.is_empty() {
                continue;
            }
            if words.is_empty() {
                found.push((0, item));
                continue;
            }
            let extra = self
                .get(name)
                .and_then(|n| n.get("words"))
                .map(ToString::to_string)
                .unwrap_or_default()
                .to_lowercase();
            let title = format!("{} {}", item.name, item.label).to_lowercase();
            let place = item.place.to_lowercase();
            let description = item.description.to_lowercase();
            let score: u32 = words
                .iter()
                .map(|w| {
                    if title.contains(w.as_str()) {
                        8
                    } else if extra.contains(w.as_str()) {
                        5
                    } else if place.contains(w.as_str()) {
                        3
                    } else {
                        u32::from(description.contains(w.as_str()))
                    }
                })
                .sum();
            if score > 0 {
                found.push((score, item));
            }
        }
        found.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        found.into_iter().take(limit).map(|(_, f)| f).collect()
    }
}

/// Mots français courants vers les noms des nœuds.
fn translate(word: &str) -> &str {
    match word {
        "brique" | "briques" => "brick",
        "bruit" => "noise",
        "tuile" | "tuiles" | "carreau" | "carreaux" => "tile",
        "flou" | "flouter" => "blur",
        "couleur" | "couleurs" | "coloriser" | "colorer" => "color",
        "dégradé" | "degrade" => "gradient",
        "mélange" | "melange" | "mélanger" | "melanger" => "blend",
        "forme" | "formes" => "shape",
        "relief" | "normale" | "normales" => "normal",
        "rayure" | "rayures" | "griffures" => "scratch",
        "nuage" | "nuages" => "cloud",
        "tissage" | "tissu" | "tressage" => "weave",
        "déformer" | "deformer" | "déformation" | "deformation" => "warp",
        "tourner" | "rotation" => "rotate",
        "déplacer" | "deplacer" => "translate",
        "agrandir" | "échelle" | "echelle" => "scale",
        "inverser" => "invert",
        "saleté" | "salete" | "sale" => "dirt",
        "cristal" | "cristaux" => "crystal",
        "cercle" | "cercles" => "circle",
        "ligne" | "lignes" => "line",
        "courbe" => "curve",
        "alvéoles" | "alveoles" | "hexagone" | "hexagones" => "beehive",
        "contour" | "contours" | "bord" | "bords" => "edge",
        "arrondi" | "biseau" => "bevel",
        "contraste" | "luminosité" | "luminosite" => "contrast",
        "calcul" | "maths" => "math",
        "pavé" | "pavés" | "pave" | "paves" => "pavement",
        "hauteur" => "height",
        "occlusion" => "occlusion",
        "cellules" | "cellule" => "voronoi",
        "image" | "photo" => "image",
        other => other,
    }
}
