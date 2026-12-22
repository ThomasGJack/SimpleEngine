//! Fiches lisibles et création de matériaux par un jeu, un mod ou l'IA.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};
use toml::Table;

use crate::{Element, Library, Material, MatterError, Property, Quantity};

fn quantities(
    library: &Library,
    known: &BTreeMap<Property, Quantity>,
) -> (Value, Vec<&'static str>) {
    let mut out = Map::new();
    let mut unknown = Vec::new();
    for property in Property::ALL.iter().copied() {
        match known.get(&property) {
            Some(q) => {
                let mut value = serde_json::to_value(q).unwrap_or_default();
                value["label"] = json!(property.label());
                value["source_title"] = json!(library.source(&q.source).map(|s| s.title.as_str()));
                out.insert(property.key().to_owned(), value);
            }
            None => unknown.push(property.label()),
        }
    }
    (Value::Object(out), unknown)
}

/// Fiche complète d'un matériau : grandeurs, unités, marges, sources, et la liste de ce
/// qui est inconnu.
#[must_use]
pub fn describe_material(library: &Library, material: &Material) -> Value {
    let (properties, unknown) = quantities(library, &material.properties);
    let mut out = serde_json::to_value(material).unwrap_or_default();
    out["properties"] = properties;
    out["unknown"] = json!(unknown);
    out["physics"] = json!(library.physics(material, false));
    if let Some(finish) = library.finishes().iter().find(|f| f.id == material.finish) {
        out["appearance"] = json!(library.appearance(material, finish, false));
    }
    out
}

/// Fiche complète d'un élément du tableau périodique.
#[must_use]
pub fn describe_element(library: &Library, element: &Element) -> Value {
    let (properties, unknown) = quantities(library, &element.properties);
    let mut out = serde_json::to_value(element).unwrap_or_default();
    out["state_label"] = json!(element.state.label());
    out["properties"] = properties;
    out["unknown"] = json!(unknown);
    out
}

/// Matériau créé par un jeu, à partir d'un matériau existant ou de zéro.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomMaterial {
    /// Nouvel identifiant (minuscules, chiffres, `_`).
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Matériau de départ : ses valeurs non remplacées sont gardées, avec leur source.
    pub base: Option<String>,
    /// Famille, obligatoire sans matériau de départ.
    pub family: Option<String>,
    /// D'où viennent les valeurs données ici (« essais de l'atelier », « inventé pour le jeu »).
    pub source: String,
    /// Grandeurs, dans l'unité de chaque [`Property`].
    pub properties: BTreeMap<String, f64>,
    /// Couleur sRVB linéaire.
    pub color: Option<[f32; 3]>,
}

impl CustomMaterial {
    /// Texte du fichier `.semat`, déjà vérifié contre la bibliothèque.
    ///
    /// # Errors
    /// Matériau de départ inconnu, propriété inconnue, valeur hors des bornes physiques.
    pub fn to_semat(&self, library: &Library) -> Result<String, MatterError> {
        let fail = |message: String| MatterError::data(&format!("{}.semat", self.id), message);
        let source_id = format!("projet_{}", self.id);
        let mut entry = Table::new();
        if let Some(base) = &self.base {
            copy_base(library.material(base)?, &mut entry).map_err(|e| fail(e.to_string()))?;
        }
        entry.insert("id".into(), self.id.clone().into());
        entry.insert("name_fr".into(), self.name.clone().into());
        entry.insert("name_en".into(), self.name.clone().into());
        if let Some(family) = &self.family {
            entry.insert("family".into(), family.clone().into());
            if self.base.is_none() {
                entry.insert(
                    "tags".into(),
                    toml::Value::Array(vec![family.clone().into()]),
                );
            }
        }
        for (key, value) in &self.properties {
            let property = Property::parse(key).ok_or_else(|| {
                let known: Vec<_> = Property::ALL
                    .iter()
                    .map(|p| format!("{} ({})", p.key(), p.unit()))
                    .collect();
                fail(format!(
                    "propriété « {key} » inconnue ; possibles : {}",
                    known.join(", ")
                ))
            })?;
            let mut q = Table::new();
            q.insert("value".into(), (*value).into());
            q.insert("unit".into(), property.unit().into());
            q.insert("source".into(), source_id.clone().into());
            entry.insert(key.clone(), q.into());
        }
        if let Some(color) = self.color {
            let mut c = Table::new();
            let channels = color.iter().map(|v| f64::from(*v).into()).collect();
            c.insert("value".into(), toml::Value::Array(channels));
            c.insert("unit".into(), "sRGB linear".into());
            c.insert("source".into(), source_id.clone().into());
            entry.insert("color".into(), c.into());
            entry.remove("spectrum");
            entry.remove("spectrum_note");
        }
        let mut source = Table::new();
        source.insert("title".into(), self.source.clone().into());
        source.insert("url".into(), "projet".into());
        source.insert("licence".into(), "celle du projet".into());
        let mut sources = Table::new();
        sources.insert(source_id, source.into());
        let mut file = Table::new();
        file.insert("version".into(), 1.into());
        file.insert("source".into(), sources.into());
        file.insert("material".into(), toml::Value::Array(vec![entry.into()]));
        let text = toml::to_string_pretty(&file).map_err(|e| fail(e.to_string()))?;
        library
            .clone()
            .add_text(&format!("{}.semat", self.id), &text)?;
        Ok(text)
    }
}

fn copy_base(base: &Material, entry: &mut Table) -> Result<(), toml::ser::Error> {
    // Le modèle sérialisé a les mêmes clés que le fichier, aux noms propres près.
    let mut table = Table::try_from(base)?;
    for key in ["aliases", "element", "latin"] {
        table.remove(key);
    }
    if let Some(color) = table.get_mut("color").and_then(toml::Value::as_table_mut) {
        color.insert("unit".into(), "sRGB linear".into());
    }
    for key in ["absorption", "scattering"] {
        if let Some(entry) = table.get_mut(key).and_then(toml::Value::as_table_mut) {
            entry.insert("unit".into(), "1/m".into());
        }
    }
    if let Some(sound) = table
        .get_mut("sound_absorption")
        .and_then(toml::Value::as_table_mut)
    {
        sound.insert("unit".into(), "1".into());
    }
    entry.extend(table);
    for (property, quantity) in &base.properties {
        entry.insert(property.key().to_owned(), toml::Value::try_from(quantity)?);
    }
    Ok(())
}
