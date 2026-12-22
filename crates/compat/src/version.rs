//! Versions `x.y.z` du moteur.

use std::fmt;
use std::str::FromStr;

/// Version du moteur en cours d'exécution.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Une version `majeure.mineure.correctif` ; le suffixe de préversion (`-beta.1`) est ignoré :
/// une préversion suit les règles de la version qu'elle prépare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// Majeure.
    pub major: u32,
    /// Mineure.
    pub minor: u32,
    /// Correctif.
    pub patch: u32,
}

impl Version {
    /// Version `major.minor.patch`.
    #[must_use]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Première version où une écriture dépassée depuis `self` peut disparaître : deux versions
    /// mineures plus tard avant la 1.0, puis seulement à la version majeure suivante.
    #[must_use]
    pub const fn earliest_removal(self) -> Self {
        if self.major == 0 {
            Self::new(0, self.minor + 2, 0)
        } else {
            Self::new(self.major + 1, 0, 0)
        }
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let core = text.trim().trim_start_matches('v');
        let core = core.split(['-', '+']).next().unwrap_or_default();
        let numbers: Vec<u32> = core.split('.').map_while(|p| p.parse().ok()).collect();
        match (&numbers[..], core.split('.').count()) {
            (&[major, minor, patch], 3) => Ok(Self::new(major, minor, patch)),
            _ => Err(format!(
                "« {text} » n'est pas une version ; écriture attendue : 0.2.0"
            )),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// [`ENGINE_VERSION`], lue.
#[must_use]
pub fn engine_version() -> Version {
    ENGINE_VERSION.parse().unwrap_or(Version::new(0, 0, 0))
}

/// Place de la version d'un projet par rapport au moteur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// Le projet ne dit pas avec quelle version il a été fait (avant la 0.2).
    Unknown,
    /// Projet plus ancien : il s'ouvre, et peut être mis à jour.
    Older(Version),
    /// Même version (le correctif ne compte pas).
    Same,
    /// Projet fait avec une version plus récente : rien ne garantit qu'il s'ouvre ici.
    Newer(Version),
}

/// Compare la version inscrite dans un projet à celle du moteur `engine`.
#[must_use]
pub fn relation(project: Option<&str>, engine: Version) -> Relation {
    let Some(version) = project.and_then(|v| v.parse::<Version>().ok()) else {
        return Relation::Unknown;
    };
    match (version.major, version.minor).cmp(&(engine.major, engine.minor)) {
        std::cmp::Ordering::Less => Relation::Older(version),
        std::cmp::Ordering::Equal => Relation::Same,
        std::cmp::Ordering::Greater => Relation::Newer(version),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_and_ordered() {
        assert_eq!("v0.2.1".parse(), Ok(Version::new(0, 2, 1)));
        assert_eq!("0.3.0-beta.1".parse(), Ok(Version::new(0, 3, 0)));
        assert!("0.2".parse::<Version>().is_err());
        assert!("0.2.x".parse::<Version>().is_err());
        assert!(Version::new(0, 10, 0) > Version::new(0, 9, 9));
        assert!(engine_version() > Version::new(0, 0, 0));
    }

    #[test]
    fn announced_period() {
        assert_eq!(
            Version::new(0, 3, 1).earliest_removal(),
            Version::new(0, 5, 0)
        );
        assert_eq!(
            Version::new(1, 4, 0).earliest_removal(),
            Version::new(2, 0, 0)
        );
    }

    #[test]
    fn project_relation() {
        let engine = Version::new(0, 3, 2);
        assert_eq!(relation(None, engine), Relation::Unknown);
        assert_eq!(relation(Some("0.3.9"), engine), Relation::Same);
        assert_eq!(
            relation(Some("0.2.0"), engine),
            Relation::Older(Version::new(0, 2, 0))
        );
        assert_eq!(
            relation(Some("0.4.0"), engine),
            Relation::Newer(Version::new(0, 4, 0))
        );
    }
}
