//! Diff client/serveur : quoi télécharger, quoi purger, selon les zones demandées.

use std::collections::BTreeSet;

use crate::{AssetError, AssetManifest, COMMON_ZONE};

/// Zones qu'un client veut avoir en cache. `common` est toujours incluse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZoneSet {
    /// Toutes les zones du manifeste.
    All,
    /// `common` + ces zones.
    Only(BTreeSet<String>),
}

impl Default for ZoneSet {
    fn default() -> Self {
        Self::Only(BTreeSet::new())
    }
}

impl ZoneSet {
    /// `common` + les zones données.
    #[must_use]
    pub fn only<I, S>(zones: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self::Only(zones.into_iter().map(Into::into).collect())
    }

    /// `true` si la zone doit être en cache.
    #[must_use]
    pub fn contains(&self, zone: &str) -> bool {
        match self {
            Self::All => true,
            Self::Only(set) => zone == COMMON_ZONE || set.contains(zone),
        }
    }

    /// Vérifie que chaque zone demandée existe dans `manifest`.
    ///
    /// # Errors
    /// [`AssetError::UnknownZone`] avec la liste des zones existantes.
    pub fn check(&self, manifest: &AssetManifest) -> Result<(), AssetError> {
        let Self::Only(set) = self else {
            return Ok(());
        };
        let known = manifest.zones();
        for zone in set {
            if zone != COMMON_ZONE && !known.contains(zone) {
                return Err(AssetError::UnknownZone {
                    zone: zone.clone(),
                    known: known.into_iter().collect::<Vec<_>>().join(", "),
                });
            }
        }
        Ok(())
    }

    /// Le manifeste `remote` réduit aux zones demandées.
    #[must_use]
    pub fn filter(&self, remote: &AssetManifest) -> AssetManifest {
        AssetManifest {
            version: remote.version,
            revision: remote.revision,
            files: remote
                .files
                .iter()
                .filter(|(_, e)| self.contains(&e.zone))
                .map(|(p, e)| (p.clone(), e.clone()))
                .collect(),
        }
    }
}

/// Résultat de [`diff`] (chemins triés).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssetDiff {
    /// À télécharger : absents du cache ou de hash différent.
    pub download: Vec<String>,
    /// À retirer du cache : disparus du serveur ou hors des zones demandées.
    pub remove: Vec<String>,
}

impl AssetDiff {
    /// `true` si le cache est à jour.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.download.is_empty() && self.remove.is_empty()
    }
}

/// Compare le cache local au manifeste du serveur, pour les zones `zones`.
#[must_use]
pub fn diff(local: &AssetManifest, remote: &AssetManifest, zones: &ZoneSet) -> AssetDiff {
    let wanted = zones.filter(remote);
    let download = wanted
        .files
        .iter()
        .filter(|(p, e)| local.files.get(*p).is_none_or(|l| l.hash != e.hash))
        .map(|(p, _)| p.clone())
        .collect();
    let remove = local
        .files
        .iter()
        .filter(|(p, l)| wanted.files.get(*p).is_none_or(|e| e.hash != l.hash))
        .map(|(p, _)| p.clone())
        .collect();
    AssetDiff { download, remove }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AssetEntry;

    fn manifest(files: &[(&str, &str)]) -> AssetManifest {
        AssetManifest {
            files: files
                .iter()
                .map(|(p, h)| {
                    (
                        (*p).to_owned(),
                        AssetEntry {
                            hash: (*h).to_owned(),
                            size: 1,
                            zone: crate::zone_of(p).to_owned(),
                        },
                    )
                })
                .collect(),
            ..AssetManifest::default()
        }
    }

    #[test]
    fn diff_downloads_changed_and_purges_old_and_other_zones() {
        let local = manifest(&[("a.png", "1"), ("b.png", "2"), ("zones/ville/c.png", "3")]);
        let remote = manifest(&[
            ("a.png", "1"),
            ("b.png", "22"),
            ("d.png", "4"),
            ("zones/ville/c.png", "3"),
            ("zones/foret/e.png", "5"),
        ]);
        let d = diff(&local, &remote, &ZoneSet::only(["foret"]));
        assert_eq!(d.download, ["b.png", "d.png", "zones/foret/e.png"]);
        assert_eq!(d.remove, ["b.png", "zones/ville/c.png"]);
        let all = diff(&local, &remote, &ZoneSet::All);
        assert_eq!(all.remove, ["b.png"]);
        assert!(diff(&remote, &remote, &ZoneSet::All).is_empty());
    }

    #[test]
    fn unknown_zone_lists_known_ones() {
        let remote = manifest(&[("zones/foret/e.png", "5"), ("a.png", "1")]);
        let err = ZoneSet::only(["desert"])
            .check(&remote)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("« desert »") && err.contains("common, foret"),
            "{err}"
        );
    }
}
