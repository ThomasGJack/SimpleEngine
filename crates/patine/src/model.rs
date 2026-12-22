//! Modèle d'un nœud : entrées, sorties, réglages et code GLSL.

use serde::Deserialize;
use serde_json::Value;

use crate::shader::TYPES;
use crate::text::{expand_generic, instance_functions, pass_variations};

/// Une entrée.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Input {
    /// Nom dans le code.
    pub name: String,
    /// Type attendu.
    #[serde(rename = "type")]
    pub kind: String,
    /// Description courte.
    pub shortdesc: String,
    /// Valeur quand rien n'est relié (GLSL).
    pub default: String,
    /// Lue par une fonction (échantillonnée plusieurs fois) plutôt que recopiée en ligne.
    #[serde(deserialize_with = "flag")]
    pub function: bool,
}

/// `true` ou `"true"` : les deux existent dans les fichiers.
fn flag<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<bool, D::Error> {
    let value = Value::deserialize(reader)?;
    Ok(value.as_bool().unwrap_or(value == "true"))
}

/// Une sortie : son type et l'expression qui la calcule, par type.
#[derive(Debug, Clone, Default)]
pub struct Output {
    /// Type principal.
    pub kind: String,
    /// Description courte.
    pub shortdesc: String,
    /// Expressions GLSL par type.
    pub code: Vec<(String, String)>,
}

/// Un choix d'une liste.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// Nom affiché.
    pub name: String,
    /// Texte placé dans le code.
    pub value: String,
}

/// Un réglage.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Param {
    /// Nom dans les fichiers.
    pub name: String,
    /// Type (`float`, `enum`, `color`, `gradient`…).
    #[serde(rename = "type")]
    pub kind: String,
    /// Nom affiché.
    pub label: String,
    /// Description courte.
    pub shortdesc: String,
    /// Valeur de départ.
    pub default: Value,
    /// Plus petite valeur du curseur.
    pub min: Option<f64>,
    /// Plus grande valeur du curseur.
    pub max: Option<f64>,
    /// Pas du curseur.
    pub step: Option<f64>,
    /// Plus petite taille (puissance de deux).
    pub first: Option<f64>,
    /// Plus grande taille (puissance de deux).
    pub last: Option<f64>,
    /// Choix possibles.
    pub values: Vec<Choice>,
}

/// Modèle complet, prêt pour le générateur.
#[derive(Debug, Clone, Default)]
pub struct Model {
    /// Nom affiché.
    pub name: String,
    /// Description.
    pub description: String,
    /// Fonctions partagées.
    pub global: String,
    /// Fonctions propres au nœud.
    pub instance: String,
    /// Code en ligne.
    pub code: String,
    /// Fonctions partagées prises à d'autres nœuds.
    pub includes: Vec<String>,
    /// Entrées.
    pub inputs: Vec<Input>,
    /// Sorties.
    pub outputs: Vec<Output>,
    /// Réglages.
    pub params: Vec<Param>,
    /// Le code se sert de la graine.
    pub uses_seed: bool,
}

/// Texte écrit d'un bloc ou ligne par ligne.
fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(lines)) => lines
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn list<T: serde::de::DeserializeOwned>(value: Option<&Value>) -> Vec<T> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|i| serde_json::from_value(i.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

impl Model {
    /// Lit un modèle (`shader_model` d'un fichier) ; `size` : nombre d'entrées des nœuds à
    /// nombre d'entrées variable.
    #[must_use]
    pub fn read(data: &Value, size: usize) -> Self {
        let mut model = Self {
            name: text(data.get("name")),
            description: [text(data.get("shortdesc")), text(data.get("longdesc"))]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(". "),
            global: text(data.get("global")),
            instance: text(data.get("instance")),
            code: text(data.get("code")),
            includes: list(data.get("includes")),
            inputs: list(data.get("inputs")),
            outputs: Vec::new(),
            params: list(data.get("parameters")),
            uses_seed: false,
        };
        for output in data
            .get("outputs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let code: Vec<(String, String)> = TYPES
                .iter()
                .filter_map(|t| {
                    let code = output.get(t.name)?.as_str()?;
                    Some((t.name.to_owned(), code.to_owned()))
                })
                .collect();
            let declared = output.get("type").and_then(Value::as_str).unwrap_or("");
            let kind = if code.iter().any(|(k, _)| k == declared) {
                declared.to_owned()
            } else {
                code.first().map(|(k, _)| k.clone()).unwrap_or_default()
            };
            model.outputs.push(Output {
                kind,
                shortdesc: text(output.get("shortdesc")),
                code,
            });
        }
        model.link_variations();
        model.expand(size.max(1));
        model.uses_seed = std::iter::once(&model.code)
            .chain(std::iter::once(&model.instance))
            .chain(
                model
                    .outputs
                    .iter()
                    .flat_map(|o| o.code.iter().map(|c| &c.1)),
            )
            .any(|c| c.contains("$seed") || c.contains("$(seed)"));
        model
    }

    fn link_variations(&mut self) {
        let functions = instance_functions(&self.instance);
        if functions.is_empty() {
            return;
        }
        self.instance = pass_variations(&self.instance, &functions);
        self.code = pass_variations(&self.code, &functions);
        for param in &mut self.params {
            for choice in &mut param.values {
                choice.value = pass_variations(&choice.value, &functions);
            }
        }
        for output in &mut self.outputs {
            for (_, code) in &mut output.code {
                *code = pass_variations(code, &functions);
            }
        }
    }

    /// Le nœud a-t-il un nombre d'entrées variable ?
    #[must_use]
    pub fn is_generic(data: &Value) -> bool {
        ["inputs", "parameters"].iter().any(|key| {
            data.get(*key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|i| i.get("name").and_then(Value::as_str))
                .any(|name| name.contains('#'))
        })
    }

    fn expand(&mut self, size: usize) {
        self.inputs = repeat(
            &self.inputs,
            size,
            |i| i.name.contains('#'),
            |i, n| {
                i.name = i.name.replace('#', n);
                i.shortdesc = i.shortdesc.replace('#', n);
            },
        );
        self.params = repeat(
            &self.params,
            size,
            |p| p.name.contains('#'),
            |p, n| {
                p.name = p.name.replace('#', n);
                p.shortdesc = p.shortdesc.replace('#', n);
            },
        );
        self.outputs = repeat(
            &self.outputs,
            size,
            |o| o.code.iter().any(|(_, c)| c.contains('#')),
            |o, n| {
                o.shortdesc = o.shortdesc.replace('#', n);
                for (_, code) in &mut o.code {
                    *code = code.replace('#', n);
                }
            },
        );
        self.code = expand_generic(&self.code, size);
        self.instance = expand_generic(&self.instance, size);
    }
}

/// Répète le premier groupe d'éléments numérotés.
fn repeat<T: Clone>(
    items: &[T],
    size: usize,
    numbered: impl Fn(&T) -> bool,
    number: impl Fn(&mut T, &str),
) -> Vec<T> {
    let Some(first) = items.iter().position(&numbered) else {
        return items.to_vec();
    };
    let last = items[first..]
        .iter()
        .position(|i| !numbered(i))
        .map_or(items.len(), |n| first + n);
    let mut out = items[..first].to_vec();
    for n in 1..=size {
        for item in &items[first..last] {
            let mut item = item.clone();
            number(&mut item, &n.to_string());
            out.push(item);
        }
    }
    out.extend_from_slice(&items[last..]);
    out
}
