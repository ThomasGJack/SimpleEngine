//! Ordre de chargement : uniquement par les dépendances (tri topologique), égalités
//! départagées par `id` pour rester déterministe. Pas d'ordre manuel.

use std::collections::{BTreeMap, BTreeSet};

use semver::VersionReq;

use crate::ModError;
use crate::manifest::{ModManifest, lenient_version};

/// Ordre de chargement calculé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadOrder {
    /// Ids dans l'ordre de chargement.
    pub ids: Vec<String>,
    /// Dépendances transitives de chaque mod.
    ancestors: BTreeMap<String, BTreeSet<String>>,
}

impl LoadOrder {
    /// `true` si `a` dépend (directement ou non) de `b`.
    #[must_use]
    pub fn depends_on(&self, a: &str, b: &str) -> bool {
        self.ancestors.get(a).is_some_and(|s| s.contains(b))
    }

    /// `true` si l'un des deux mods dépend de l'autre.
    #[must_use]
    pub fn related(&self, a: &str, b: &str) -> bool {
        a == b || self.depends_on(a, b) || self.depends_on(b, a)
    }
}

/// Calcule l'ordre de chargement des mods.
///
/// # Errors
/// Id en double, dépendance absente ou de mauvaise version, cycle.
pub fn load_order(mods: &[&ModManifest]) -> Result<LoadOrder, ModError> {
    let mut by_id: BTreeMap<&str, &ModManifest> = BTreeMap::new();
    for m in mods {
        if by_id.insert(&m.id, m).is_some() {
            return Err(ModError::Dependencies(format!(
                "le mod « {} » est installé deux fois",
                m.id
            )));
        }
    }
    let installed = || by_id.keys().copied().collect::<Vec<_>>().join(", ");
    for m in mods {
        for (dep, req) in &m.dependencies {
            let Some(found) = by_id.get(dep.as_str()) else {
                return Err(ModError::Dependencies(format!(
                    "« {} » demande « {dep} » {req}, absent ; mods installés : {}",
                    m.id,
                    installed()
                )));
            };
            let ok = VersionReq::parse(req)
                .ok()
                .zip(lenient_version(&found.mod_version))
                .is_none_or(|(r, v)| r.matches(&v));
            if !ok {
                return Err(ModError::Dependencies(format!(
                    "« {} » demande « {dep} » {req}, installé : {}",
                    m.id, found.mod_version
                )));
            }
        }
    }
    // Kahn avec file triée (BTreeSet) : déterministe.
    let mut remaining: BTreeMap<&str, BTreeSet<&str>> = by_id
        .iter()
        .map(|(id, m)| (*id, m.dependencies.keys().map(String::as_str).collect()))
        .collect();
    let mut ids = Vec::new();
    let mut ancestors: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    while !remaining.is_empty() {
        let Some(next) = remaining
            .iter()
            .find(|(_, deps)| deps.is_empty())
            .map(|(id, _)| *id)
        else {
            let cycle: Vec<&str> = remaining.keys().copied().collect();
            return Err(ModError::Dependencies(format!(
                "dépendances en boucle entre : {}",
                cycle.join(", ")
            )));
        };
        remaining.remove(next);
        for deps in remaining.values_mut() {
            deps.remove(next);
        }
        let mut anc = BTreeSet::new();
        if let Some(m) = by_id.get(next) {
            for dep in m.dependencies.keys() {
                anc.insert(dep.clone());
                if let Some(a) = ancestors.get(dep) {
                    anc.extend(a.iter().cloned());
                }
            }
        }
        ancestors.insert(next.to_owned(), anc);
        ids.push(next.to_owned());
    }
    Ok(LoadOrder { ids, ancestors })
}

/// Phase 89 : graphe des dépendances au format DOT (Graphviz), lisible tel quel : une
/// ligne `"a" -> "b" [label="^1.0"]` par dépendance, absente marquée en rouge.
#[must_use]
pub fn dependency_graph(mods: &[&ModManifest]) -> String {
    let known: BTreeSet<&str> = mods.iter().map(|m| m.id.as_str()).collect();
    let mut out = String::from("digraph mods {\n");
    for m in mods {
        out.push_str(&format!(
            "  \"{}\" [label=\"{} {}\"];\n",
            m.id, m.id, m.mod_version
        ));
    }
    for m in mods {
        for (dep, req) in &m.dependencies {
            let missing = if known.contains(dep.as_str()) {
                ""
            } else {
                ", color=red, fontcolor=red"
            };
            out.push_str(&format!(
                "  \"{}\" -> \"{dep}\" [label=\"{req}\"{missing}];\n",
                m.id
            ));
        }
    }
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn m(id: &str, version: &str, deps: &[(&str, &str)]) -> ModManifest {
        let mut m = ModManifest::new(id, id, "demo");
        m.mod_version = version.to_owned();
        for (d, r) in deps {
            m.dependencies.insert((*d).to_owned(), (*r).to_owned());
        }
        m
    }

    #[test]
    fn topo_and_errors() {
        let a = m("z.lib", "2.1.0", &[]);
        let b = m("a.app", "1.0.0", &[("z.lib", "^2.0")]);
        let c = m("m.mid", "1.0.0", &[]);
        let order = load_order(&[&b, &a, &c]).unwrap();
        assert_eq!(order.ids, ["m.mid", "z.lib", "a.app"]);
        assert!(order.depends_on("a.app", "z.lib"));
        assert!(!order.related("m.mid", "z.lib"));
        let old = m("z.lib", "1.0.0", &[]);
        let e = load_order(&[&b, &old]).unwrap_err().to_string();
        assert!(e.contains("^2.0") && e.contains("1.0.0"), "{e}");
        let e = load_order(&[&b]).unwrap_err().to_string();
        assert!(e.contains("absent"), "{e}");
        let x = m("x.x", "1.0.0", &[("y.y", "*")]);
        let y = m("y.y", "1.0.0", &[("x.x", "*")]);
        assert!(
            load_order(&[&x, &y])
                .unwrap_err()
                .to_string()
                .contains("boucle")
        );
    }
}
