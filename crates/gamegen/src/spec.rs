//! Lecture d'une description libre : modèle de projet, décor, métiers, lieux.

use serde::{Deserialize, Serialize};

/// Modèles de projets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameTemplate {
    /// MMO : quêtes, monstres, groupes.
    Mmo,
    /// Survie : récolte, faim, abris.
    Survie,
    /// RP : métiers, salaires, services publics.
    Rp,
    /// Life sim : besoins, relations, maisons.
    Life,
    /// Ferme : cultures, saisons, vente.
    Ferme,
}

impl GameTemplate {
    /// Tous les modèles.
    pub const ALL: [Self; 5] = [Self::Mmo, Self::Survie, Self::Rp, Self::Life, Self::Ferme];

    /// Nom (`mmo`, `survie`…).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mmo => "mmo",
            Self::Survie => "survie",
            Self::Rp => "rp",
            Self::Life => "life",
            Self::Ferme => "ferme",
        }
    }

    /// Depuis un nom.
    ///
    /// # Errors
    /// Message listant les modèles.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|t| t.as_str() == name)
            .ok_or_else(|| {
                format!(
                    "modèle « {name} » inconnu ; modèles : {}",
                    Self::ALL.map(Self::as_str).join(", ")
                )
            })
    }

    /// Ce que le modèle apporte.
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::Mmo => "quêtes à étapes, PNJ donneurs de quêtes, monnaie, progression lente",
            Self::Survie => "récolte, faim qui baisse, nourriture à acheter ou cueillir",
            Self::Rp => {
                "métiers proposés par des PNJ, salaires réguliers, quêtes d'accueil, économie"
            }
            Self::Life => "besoins (énergie, social), relations entre joueurs, maisons",
            Self::Ferme => "champs, récoltes vendues au marché, saisons",
        }
    }

    /// Métiers proposés par défaut.
    #[must_use]
    pub fn default_roles(self) -> &'static [&'static str] {
        match self {
            Self::Mmo => &["aubergiste", "forgeron", "garde"],
            Self::Survie => &["marchand", "bûcheron", "médecin"],
            Self::Rp => &["policier", "médecin", "marchand"],
            Self::Life => &["boulanger", "maire", "cuisinier"],
            Self::Ferme => &["fermier", "marchand", "boulanger"],
        }
    }
}

/// Métiers connus : (métier, mots-clés, lieu, salaire de base par heure de jeu).
pub const ROLES: &[(&str, &[&str], &str, u32)] = &[
    (
        "policier",
        &["polic", "gendarme", "shérif", "police", "cop"],
        "commissariat",
        120,
    ),
    (
        "médecin",
        &[
            "médecin", "medecin", "docteur", "ambulanc", "infirm", "doctor",
        ],
        "hôpital",
        130,
    ),
    (
        "marchand",
        &[
            "marchand",
            "commerçant",
            "vendeur",
            "épicier",
            "merchant",
            "shop",
        ],
        "marché",
        90,
    ),
    ("pêcheur", &["pêch", "pech", "fisher"], "port", 80),
    (
        "fermier",
        &["fermier", "agricult", "paysan", "farmer"],
        "ferme",
        80,
    ),
    ("forgeron", &["forgeron", "smith"], "forge", 95),
    (
        "garagiste",
        &["garag", "mécanicien", "mecanicien", "mechanic"],
        "garage",
        100,
    ),
    (
        "chauffeur",
        &["taxi", "chauffeur", "livreur", "driver"],
        "station",
        85,
    ),
    ("maire", &["maire", "mayor"], "mairie", 140),
    (
        "cuisinier",
        &["cuisin", "chef", "restaura", "cook"],
        "restaurant",
        90,
    ),
    ("boulanger", &["boulang", "baker"], "boulangerie", 85),
    (
        "aubergiste",
        &["auberg", "tavern", "barman", "innkeeper"],
        "auberge",
        85,
    ),
    ("garde", &["garde", "soldat", "guard"], "caserne", 110),
    (
        "bûcheron",
        &["bûcheron", "bucheron", "lumberjack"],
        "scierie",
        80,
    ),
    ("mineur", &["mineur", "mine ", "miner"], "mine", 95),
];

/// Lieu d'un métier.
#[must_use]
pub fn zone_of(role: &str) -> &'static str {
    ROLES.iter().find(|r| r.0 == role).map_or("place", |r| r.2)
}

/// Salaire de base d'un métier.
#[must_use]
pub fn base_wage(role: &str) -> u32 {
    ROLES.iter().find(|r| r.0 == role).map_or(80, |r| r.3)
}

/// Décor général.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    /// Ville ou village à l'intérieur des terres.
    Ville,
    /// Bord de mer (bande d'eau au nord).
    Cote,
    /// Clairière en forêt (beaucoup d'arbres).
    Foret,
    /// Désert (sable, peu d'arbres).
    Desert,
}

impl Setting {
    /// Tous les décors.
    pub const ALL: [Self; 4] = [Self::Ville, Self::Cote, Self::Foret, Self::Desert];

    /// Nom (`ville`, `cote`…).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ville => "ville",
            Self::Cote => "cote",
            Self::Foret => "foret",
            Self::Desert => "desert",
        }
    }

    /// Lit un nom de décor.
    ///
    /// # Errors
    /// Message listant les décors existants.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|s| s.as_str() == name)
            .ok_or_else(|| {
                format!(
                    "décor « {name} » inconnu ; décors existants : {}",
                    Self::ALL.map(Self::as_str).join(", ")
                )
            })
    }
}

fn title_for(template: GameTemplate, setting: Setting) -> String {
    format!(
        "{} {}",
        match template {
            GameTemplate::Rp => "RP",
            GameTemplate::Mmo => "Aventure",
            GameTemplate::Survie => "Survie",
            GameTemplate::Life => "Vie",
            GameTemplate::Ferme => "Ferme",
        },
        match setting {
            Setting::Cote => "du Port",
            Setting::Foret => "de la Forêt",
            Setting::Desert => "des Sables",
            Setting::Ville => "de la Ville",
        }
    )
}

/// Tout ce qu'il faut pour fabriquer le jeu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameSpec {
    /// Description d'origine.
    pub description: String,
    /// Nom technique (dossier, fichiers).
    pub name: String,
    /// Titre affiché.
    pub title: String,
    /// Modèle de projet.
    pub template: GameTemplate,
    /// Décor.
    pub setting: Setting,
    /// Métiers (un PNJ employeur chacun).
    pub roles: Vec<String>,
    /// Joueurs par serveur.
    pub slots: usize,
    /// Graine.
    pub seed: u64,
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        let c = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '_',
        };
        if c != '_' || !out.ends_with('_') {
            out.push(c);
        }
    }
    out.trim_matches('_').chars().take(32).collect()
}

/// Nom technique sûr (lettres, chiffres, `_`).
#[must_use]
pub fn safe_slug(text: &str) -> String {
    let s = slug(text);
    if s.is_empty() { "jeu".to_owned() } else { s }
}

impl GameSpec {
    /// Force le modèle de projet (les métiers par défaut suivent s'ils n'étaient pas cités).
    #[must_use]
    pub fn with_template(mut self, template: GameTemplate) -> Self {
        let defaults: Vec<String> = self
            .template
            .default_roles()
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        if self.roles == defaults {
            self.roles = template
                .default_roles()
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
        }
        self.template = template;
        self.title = title_for(template, self.setting);
        self.name = safe_slug(&self.title);
        self
    }

    /// Lit une description libre (français ou anglais).
    ///
    /// # Errors
    /// Message si la description est vide.
    pub fn from_description(description: &str, seed: u64) -> Result<Self, String> {
        let d = description.trim();
        if d.is_empty() {
            return Err(
                "description vide : décrivez le jeu en une phrase (genre, lieu, métiers…)"
                    .to_owned(),
            );
        }
        let t = format!(" {} ", d.to_lowercase());
        let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
        let template = if has(&[
            " rp",
            "roleplay",
            "role-play",
            "jeu de rôle",
            "jeu de role",
            "gta",
            "fivem",
        ]) {
            GameTemplate::Rp
        } else if has(&["survie", "survival", "zombie", "naufrag"]) {
            GameTemplate::Survie
        } else if has(&["ferme", "farm", "agricol", "récolte"]) {
            GameTemplate::Ferme
        } else if has(&["life", "sims", "simulation de vie", "vie quotidienne"]) {
            GameTemplate::Life
        } else if has(&["mmo", "donjon", "raid", "monstre", "aventure"]) {
            GameTemplate::Mmo
        } else {
            GameTemplate::Rp
        };
        let setting = if has(&[
            "côt", "cot", "mer", "port", "plage", "océan", "ocean", "coast", "sea", "île", "ile ",
        ]) {
            Setting::Cote
        } else if has(&["forêt", "foret", "bois ", "forest"]) {
            Setting::Foret
        } else if has(&["désert", "desert", "sable"]) {
            Setting::Desert
        } else {
            Setting::Ville
        };
        let mut roles: Vec<String> = ROLES
            .iter()
            .filter(|(_, words, _, _)| words.iter().any(|w| t.contains(w)))
            .map(|r| r.0.to_owned())
            .collect();
        if roles.is_empty() {
            roles = template
                .default_roles()
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
        }
        roles.truncate(8);
        let slots = t
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse::<usize>().ok())
            .find(|n| (2..=1000).contains(n))
            .unwrap_or(64);
        let title = title_for(template, setting);
        Ok(Self {
            description: d.to_owned(),
            name: safe_slug(&title),
            title,
            template,
            setting,
            roles,
            slots,
            seed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_description() {
        let s = GameSpec::from_description(
            "Un petit serveur RP pour 32 joueurs dans un port de pêche, avec un policier, un médecin et un pêcheur",
            1,
        )
        .unwrap();
        assert_eq!(s.template, GameTemplate::Rp);
        assert_eq!(s.setting, Setting::Cote);
        assert_eq!(s.roles, ["policier", "médecin", "pêcheur"]);
        assert_eq!(s.slots, 32);
        assert_eq!(s.name, "rp_du_port");
        assert!(GameSpec::from_description("  ", 0).is_err());
        assert_eq!(
            GameSpec::from_description("une ferme", 0).unwrap().template,
            GameTemplate::Ferme
        );
    }
}
