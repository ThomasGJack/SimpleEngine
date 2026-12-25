use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use serde::Serialize;

use crate::contact::{FrictionPair, ReboundPair};
use crate::optics::{Observer, Spectrum};
use crate::parse::{Parsed, parse_file, parse_observer};
use crate::{Element, Finish, Material, MatterError};

macro_rules! embedded {
    ($($name:literal),+ $(,)?) => { [$(($name, include_str!(concat!("../data/", $name)))),+] };
}

const FILES: [(&str, &str); 25] = embedded![
    "sources.toml",
    "finishes.toml",
    "spectra.toml",
    "fluid_spectra.toml",
    "elements.toml",
    "contacts.toml",
    "materials/ceramic.toml",
    "materials/concrete.toml",
    "materials/gas.toml",
    "materials/glass.toml",
    "materials/ice.toml",
    "materials/leather.toml",
    "materials/liquid.toml",
    "materials/metal.toml",
    "materials/paper.toml",
    "materials/plastic.toml",
    "materials/rubber.toml",
    "materials/safety_glass.toml",
    "materials/soil.toml",
    "materials/stone.toml",
    "materials/textile.toml",
    "materials/tissue.toml",
    "materials/wood.toml",
    "heat.toml",
    "electric.toml",
];

type ReadFile = (&'static str, Result<Parsed, MatterError>);

/// Lit les fichiers livrés sur plusieurs cœurs, rendus dans l'ordre donné.
#[cfg(not(target_arch = "wasm32"))]
fn parse_together(files: [(&'static str, &'static str); 25]) -> Vec<ReadFile> {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    // Le plus gros fichier fait un tiers du travail : plus de fils n'apporterait rien.
    let threads = cores.min(4);
    // Les plus longs d'abord, sinon le dernier fil finit seul.
    let mut order: Vec<usize> = (0..files.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(files[*i].1.len()));
    let (order, next) = (&order, &AtomicUsize::new(0));
    let work = move || {
        let mut read = Vec::new();
        while let Some(i) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
            let (file, text) = files[*i];
            read.push((*i, (file, parse_file(file, text))));
        }
        read
    };
    let mut read = std::thread::scope(|scope| {
        let mut helpers = Vec::new();
        for _ in 1..threads {
            // Sans fil disponible, celui-ci lit tout.
            helpers.extend(std::thread::Builder::new().spawn_scoped(scope, work));
        }
        let mut read = work();
        for helper in helpers {
            match helper.join() {
                Ok(part) => read.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        read
    });
    read.sort_unstable_by_key(|(i, _)| *i);
    read.into_iter().map(|(_, file)| file).collect()
}

/// Le navigateur n'a qu'un fil.
#[cfg(target_arch = "wasm32")]
fn parse_together(files: [(&'static str, &'static str); 25]) -> Vec<ReadFile> {
    files
        .into_iter()
        .map(|(file, text)| (file, parse_file(file, text)))
        .collect()
}

/// Extension des fichiers de matériaux d'un jeu ou d'un mod.
const EXTENSION: &str = "semat";

/// Provenance d'une valeur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    /// Titre, auteurs.
    pub title: String,
    /// Adresse.
    pub url: String,
    /// Licence ou statut.
    pub licence: String,
}

/// Bibliothèque de matériaux. La cloner est peu coûteux (contenu partagé).
#[derive(Debug, Clone)]
pub struct Library {
    sources: Arc<BTreeMap<String, Source>>,
    elements: Arc<Vec<Element>>,
    materials: BTreeMap<String, Arc<Material>>,
    names: HashMap<String, String>,
    finishes: Arc<Vec<Finish>>,
    spectra: Arc<BTreeMap<String, Spectrum>>,
    friction: Arc<Vec<FrictionPair>>,
    rebound: Arc<Vec<ReboundPair>>,
    observer: Arc<Observer>,
}

/// Forme comparable d'un nom : minuscules, sans accent ni ponctuation.
fn fold(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.trim().to_lowercase().chars() {
        match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' | 'í' => out.push('i'),
            'ô' | 'ö' | 'ó' => out.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => out.push('u'),
            'ç' => out.push('c'),
            'œ' => out.push_str("oe"),
            c if c.is_alphanumeric() => out.push(c),
            _ if !out.ends_with(' ') => out.push(' '),
            _ => {}
        }
    }
    out.trim().to_owned()
}

/// Distance d'édition, pour proposer les noms proches d'une faute de frappe. Seul le début de
/// `a` compte : comparer un texte de plusieurs pages à chaque nom figerait le jeu.
fn distance(a: &str, b: &str) -> usize {
    const COMPARED: usize = 64;
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().take(COMPARED).enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = cost.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

impl Library {
    /// Bibliothèque livrée avec le moteur, lue une seule fois.
    ///
    /// # Errors
    /// [`MatterError::Data`] si un fichier livré est invalide (couvert par les tests).
    pub fn builtin() -> Result<&'static Self, MatterError> {
        static BUILTIN: OnceLock<Result<Library, MatterError>> = OnceLock::new();
        BUILTIN
            .get_or_init(Self::read_builtin)
            .as_ref()
            .map_err(Clone::clone)
    }

    fn read_builtin() -> Result<Self, MatterError> {
        let mut library = Self {
            sources: Arc::default(),
            elements: Arc::default(),
            materials: BTreeMap::new(),
            names: HashMap::new(),
            finishes: Arc::default(),
            spectra: Arc::default(),
            friction: Arc::default(),
            rebound: Arc::default(),
            observer: Arc::new(parse_observer(
                "cie.toml",
                include_str!("../data/cie.toml"),
            )?),
        };
        // Chaque programme lit ces fichiers à son démarrage : un fil par part, puis tout est
        // ajouté dans l'ordre, comme un fichier après l'autre.
        for (file, parsed) in parse_together(FILES) {
            library.add(file, parsed?)?;
        }
        Ok(library)
    }

    /// Ajoute le contenu d'un fichier `.semat`. Un matériau de même identifiant remplace le
    /// précédent : un jeu ou un mod peut corriger une valeur.
    ///
    /// # Errors
    /// [`MatterError::Data`] : fichier invalide, source non déclarée, finition ou spectre
    /// inconnu. La bibliothèque n'est alors pas modifiée.
    pub fn add_text(&mut self, file: &str, text: &str) -> Result<usize, MatterError> {
        let parsed = parse_file(file, text)?;
        let count = parsed.materials.len();
        let mut next = self.clone();
        next.add(file, parsed)?;
        *self = next;
        Ok(count)
    }

    /// Bibliothèque du moteur complétée par `<assets>/materials/*.semat`, dans l'ordre des noms.
    ///
    /// # Errors
    /// [`MatterError::Data`] si un fichier est illisible ou invalide.
    pub fn for_assets(assets: &Path) -> Result<Self, MatterError> {
        let mut library = Self::builtin()?.clone();
        let folder = assets.join("materials");
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return Ok(library);
        };
        let mut files: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == EXTENSION))
            .collect();
        files.sort();
        for path in files {
            let name = path.display().to_string();
            let text = std::fs::read_to_string(&path)
                .map_err(|e| MatterError::data(&name, e.to_string()))?;
            library.add_text(&name, &text)?;
        }
        Ok(library)
    }

    fn add(&mut self, file: &str, parsed: Parsed) -> Result<(), MatterError> {
        let fail = |message: String| Err(MatterError::data(file, message));
        Arc::make_mut(&mut self.sources).extend(parsed.sources);
        for spectrum in parsed.spectra {
            Arc::make_mut(&mut self.spectra).insert(spectrum.id.clone(), spectrum);
        }
        for finish in parsed.finishes {
            let finishes = Arc::make_mut(&mut self.finishes);
            finishes.retain(|f| f.id != finish.id);
            finishes.push(finish);
        }
        let known_source = |source: &str| self.sources.contains_key(source);
        let quantities = parsed
            .elements
            .iter()
            .flat_map(|e| e.properties.values())
            .chain(parsed.materials.iter().flat_map(|m| m.properties.values()))
            .chain(parsed.heat.iter().flat_map(|h| h.properties.values()));
        let cited: BTreeSet<&str> = quantities
            .flat_map(|q| {
                std::iter::once(q.source.as_str())
                    .chain(q.check.as_ref().map(|c| c.source.as_str()))
            })
            .chain(
                parsed
                    .materials
                    .iter()
                    .filter_map(|m| Some(m.color.as_ref()?.source.as_str())),
            )
            .chain(
                parsed
                    .materials
                    .iter()
                    .filter_map(|m| Some(m.sound_absorption.as_ref()?.source.as_str())),
            )
            .chain(parsed.materials.iter().flat_map(|m| {
                [&m.absorption, &m.scattering]
                    .into_iter()
                    .flatten()
                    .map(|c| c.source.as_str())
            }))
            .chain(parsed.friction.iter().map(|p| p.source.as_str()))
            .chain(parsed.rebound.iter().map(|p| p.source.as_str()))
            .chain(self.spectra.values().map(|s| s.source.as_str()))
            .collect();
        if let Some(missing) = cited.into_iter().find(|s| !known_source(s)) {
            return fail(format!(
                "source « {missing} » non déclarée : ajoutez une table [source.{missing}] avec title, url et licence"
            ));
        }
        let spectra = parsed
            .elements
            .iter()
            .map(|e| (&e.id, &e.spectrum))
            .chain(parsed.materials.iter().map(|m| (&m.id, &m.spectrum)));
        for (id, spectrum) in spectra {
            if let Some(spectrum) = spectrum
                && !self.spectra.contains_key(spectrum)
            {
                return fail(format!("« {id} » : spectre « {spectrum} » introuvable"));
            }
        }
        Arc::make_mut(&mut self.elements).extend(parsed.elements);
        for extra in parsed.heat {
            let mut found = false;
            for material in self.materials.values_mut().filter(|m| m.is(&extra.target)) {
                found = true;
                let material = Arc::make_mut(material);
                for (property, quantity) in &extra.properties {
                    material
                        .properties
                        .entry(*property)
                        .or_insert_with(|| quantity.clone());
                }
            }
            if !found {
                return fail(format!(
                    "[[heat]] : aucun matériau ni classe « {} »",
                    extra.target
                ));
            }
        }
        for material in parsed.materials {
            if self.finish(&material.finish).is_err() {
                return fail(format!(
                    "matériau « {} » : finition « {} » inconnue",
                    material.id, material.finish
                ));
            }
            // Le premier matériau qui prend un nom le garde ; l'identifiant est toujours à lui.
            self.names.insert(fold(&material.id), material.id.clone());
            for name in material
                .aliases
                .iter()
                .chain([&material.name_fr, &material.name_en])
            {
                self.names
                    .entry(fold(name))
                    .or_insert_with(|| material.id.clone());
            }
            self.materials
                .insert(material.id.clone(), Arc::new(material));
        }
        Arc::make_mut(&mut self.friction).extend(parsed.friction);
        Arc::make_mut(&mut self.rebound).extend(parsed.rebound);
        Ok(())
    }

    /// Matériau par identifiant ou par nom, en français ou en anglais, sans tenir compte des
    /// majuscules ni des accents.
    ///
    /// # Errors
    /// [`MatterError::UnknownMaterial`] avec les noms les plus proches.
    pub fn material(&self, name: &str) -> Result<&Material, MatterError> {
        let wanted = fold(name);
        if let Some(material) = self
            .names
            .get(&wanted)
            .and_then(|id| self.materials.get(id))
        {
            return Ok(material);
        }
        let mut close: Vec<(usize, &str)> = self
            .names
            .keys()
            .map(|n| {
                let shared = n.contains(&wanted) || wanted.contains(n.as_str());
                (
                    distance(&wanted, n) - usize::from(shared).min(distance(&wanted, n)),
                    n.as_str(),
                )
            })
            .collect();
        close.sort_unstable();
        Err(MatterError::UnknownMaterial {
            name: name.to_owned(),
            close: close
                .iter()
                .take(5)
                .map(|(_, n)| *n)
                .collect::<Vec<_>>()
                .join(", "),
            count: self.materials.len(),
        })
    }

    /// Tous les matériaux, par identifiant.
    pub fn materials(&self) -> impl Iterator<Item = &Material> {
        self.materials.values().map(Arc::as_ref)
    }

    /// Matériaux dont un nom contient `text`, limités à une famille ou une matière `family`.
    #[must_use]
    pub fn search(&self, text: &str, family: Option<&str>) -> Vec<&Material> {
        let exact = self.material(text).ok().map(|m| m.id.as_str());
        let text = fold(text);
        let mut found: Vec<&Material> = self
            .materials()
            .filter(|m| family.is_none_or(|f| m.family == f || m.is(f)))
            .filter(|m| {
                text.is_empty()
                    || fold(&m.id).contains(&text)
                    || [&m.name_fr, &m.name_en]
                        .into_iter()
                        .chain(&m.aliases)
                        .chain(&m.latin)
                        .any(|n| fold(n).contains(&text))
            })
            .collect();
        // « chêne » désigne un matériau précis : il passe avant les autres chênes.
        found.sort_by_key(|m| Some(m.id.as_str()) != exact);
        found
    }

    /// Familles présentes.
    #[must_use]
    pub fn families(&self) -> BTreeSet<&str> {
        self.materials().map(|m| m.family.as_str()).collect()
    }

    /// Les 118 éléments, par numéro atomique.
    #[must_use]
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// Élément par symbole, nom ou numéro atomique.
    ///
    /// # Errors
    /// [`MatterError::UnknownElement`].
    pub fn element(&self, name: &str) -> Result<&Element, MatterError> {
        let wanted = fold(name);
        self.elements
            .iter()
            .find(|e| {
                e.number.to_string() == wanted
                    || [&e.symbol, &e.id, &e.name_fr, &e.name_en]
                        .into_iter()
                        .any(|n| fold(n) == wanted)
            })
            .ok_or_else(|| MatterError::UnknownElement(name.to_owned()))
    }

    /// Finitions existantes.
    #[must_use]
    pub fn finishes(&self) -> &[Finish] {
        &self.finishes
    }

    /// Finition par identifiant ou par nom.
    ///
    /// # Errors
    /// [`MatterError::UnknownFinish`] avec les finitions possibles.
    pub fn finish(&self, name: &str) -> Result<&Finish, MatterError> {
        let wanted = fold(name);
        self.finishes
            .iter()
            .find(|f| {
                [&f.id, &f.name_fr, &f.name_en]
                    .into_iter()
                    .chain(&f.aliases)
                    .any(|n| fold(n) == wanted)
            })
            .ok_or_else(|| MatterError::UnknownFinish {
                name: name.to_owned(),
                known: self
                    .finishes
                    .iter()
                    .map(|f| f.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            })
    }

    /// Spectre optique mesuré.
    #[must_use]
    pub fn spectrum(&self, id: &str) -> Option<&Spectrum> {
        self.spectra.get(id)
    }

    /// Source citée par une valeur.
    #[must_use]
    pub fn source(&self, id: &str) -> Option<&Source> {
        self.sources.get(id)
    }

    /// Paires de frottement mesurées.
    #[must_use]
    pub fn friction_pairs(&self) -> &[FrictionPair] {
        &self.friction
    }

    /// Rebonds mesurés.
    #[must_use]
    pub fn rebound_pairs(&self) -> &[ReboundPair] {
        &self.rebound
    }

    pub(crate) fn shared_observer(&self) -> Arc<Observer> {
        Arc::clone(&self.observer)
    }

    pub(crate) fn observer(&self) -> &Observer {
        &self.observer
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Lire les fichiers sur plusieurs cœurs rend la même liste, dans le même ordre, que les lire
    /// un par un : un matériau peut en remplacer un autre, l'ordre compte.
    #[test]
    fn files_read_together_keep_their_order_and_errors() {
        let mut files = FILES;
        files[5].1 = "version = 99";
        let together = parse_together(files);
        assert_eq!(together.len(), files.len());
        for ((file, text), (read, parsed)) in files.into_iter().zip(together) {
            assert_eq!(file, read);
            let ids =
                |p: Result<Parsed, MatterError>| p.map(|p| p.materials).map_err(|e| e.to_string());
            assert_eq!(ids(parsed), ids(parse_file(file, text)), "{file}");
        }
    }
}
