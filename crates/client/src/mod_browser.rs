//! Greffe : navigateur de mods **en jeu** (écran `mods.browser`, UI maison `se_ui`, pas egui).
//!
//! Le joueur parcourt un dépôt de mods ou le portail se.simplegames.fr, filtre par tag, trie,
//! installe ou désinstalle un mod dans son profil actif. Les mods se chargent au démarrage :
//! l'écran le rappelle après chaque changement (« effet au prochain lancement »).
//!
//! L'écran est généré à chaque changement ([`ModBrowser::screen`]) puis remis dans le
//! [`UiFlow`] ; ses boutons portent des actions `mods.*` traitées par [`ModBrowser::apply`].

use std::path::PathBuf;

use anyhow::{Context, Result};
use se_mods::{BrowseSort, ModRegistry, Profile};
use se_ui::{ScreenDoc, UiFlow};
use serde_json::{Value, json};

/// Nom de l'écran généré.
pub const BROWSER_SCREEN: &str = "mods.browser";
/// Action d'un bouton du jeu qui ouvre le navigateur (ex. menu principal).
pub const OPEN_ACTION: &str = "mods";
/// Mods par page.
pub const PAGE_SIZE: usize = 4;

/// D'où viennent les mods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserSource {
    /// Dépôt local ou partagé (`--depot`).
    Depot(PathBuf),
    /// Portail (`--portal`).
    Portal(String),
}

/// Une fiche affichée.
#[derive(Debug, Clone, PartialEq)]
pub struct BrowserCard {
    /// Identifiant.
    pub id: String,
    /// Nom.
    pub name: String,
    /// Dernière version publiée.
    pub version: String,
    /// Auteurs.
    pub authors: String,
    /// Description.
    pub description: String,
    /// Tags.
    pub tags: Vec<String>,
    /// Note moyenne (0 à 5).
    pub rating: f32,
    /// Téléchargements.
    pub downloads: u64,
    /// Mis en avant.
    pub featured: bool,
    /// Code natif : jamais installé depuis le navigateur.
    pub native: bool,
    /// Version installée dans le profil.
    pub installed: Option<String>,
}

/// État du navigateur.
pub struct ModBrowser {
    source: BrowserSource,
    profile: Profile,
    game: String,
    all: Vec<BrowserCard>,
    tag: Option<String>,
    sort: BrowseSort,
    page: usize,
    /// Dernier message affiché (installé, refusé…).
    pub status: String,
    /// Le profil a changé depuis l'ouverture (redémarrage nécessaire).
    pub changed: bool,
}

impl ModBrowser {
    /// Ouvre le navigateur sur une source et un profil, pour le jeu `game` (vide : tous).
    ///
    /// # Errors
    /// Dépôt illisible, portail injoignable.
    pub fn new(source: BrowserSource, profile: Profile, game: &str) -> Result<Self> {
        let mut b = Self {
            source,
            profile,
            game: game.to_owned(),
            all: Vec::new(),
            tag: None,
            sort: BrowseSort::Trending,
            page: 0,
            status: String::new(),
            changed: false,
        };
        b.refresh()?;
        Ok(b)
    }

    /// Relit la source et le profil.
    ///
    /// # Errors
    /// Dépôt illisible, portail injoignable.
    pub fn refresh(&mut self) -> Result<()> {
        let installed = self.profile.installed();
        let version_of = |id: &str| {
            installed
                .iter()
                .find(|(i, _, _)| i == id)
                .map(|(_, v, _)| v.clone())
        };
        self.all = match &self.source {
            BrowserSource::Depot(dir) => {
                let registry = ModRegistry::open(dir)?;
                registry
                    .search("", &[], &self.game, BrowseSort::Trending)
                    .into_iter()
                    .map(|m| BrowserCard {
                        id: m.id.clone(),
                        name: m.name.clone(),
                        version: m.latest().map(|v| v.version.clone()).unwrap_or_default(),
                        authors: m.authors.join(", "),
                        description: m.description.clone(),
                        tags: m.tags.clone(),
                        rating: m.rating(),
                        downloads: m.downloads,
                        featured: m.featured,
                        native: m.native,
                        installed: version_of(&m.id),
                    })
                    .collect()
            }
            BrowserSource::Portal(url) => se_mods::portal_search(url, "", &[], &self.game)
                .with_context(|| format!("portail {url}"))?
                .iter()
                .map(|v| card_from_json(v, &version_of))
                .collect(),
        };
        Ok(())
    }

    /// Toutes les fiches de la source (sans filtre).
    #[must_use]
    pub fn cards(&self) -> &[BrowserCard] {
        &self.all
    }

    /// Fiches filtrées (tag) et triées.
    #[must_use]
    pub fn filtered(&self) -> Vec<&BrowserCard> {
        let mut list: Vec<&BrowserCard> = self
            .all
            .iter()
            .filter(|c| self.tag.as_ref().is_none_or(|t| c.tags.contains(t)))
            .collect();
        match self.sort {
            BrowseSort::Trending => list.sort_by(|a, b| {
                b.featured
                    .cmp(&a.featured)
                    .then(b.downloads.cmp(&a.downloads))
                    .then(a.name.cmp(&b.name))
            }),
            BrowseSort::Rating => {
                list.sort_by(|a, b| b.rating.total_cmp(&a.rating).then(a.name.cmp(&b.name)))
            }
            BrowseSort::Name => list.sort_by(|a, b| a.name.cmp(&b.name)),
        }
        list
    }

    /// Nombre de pages (au moins 1).
    #[must_use]
    pub fn pages(&self) -> usize {
        self.filtered().len().div_ceil(PAGE_SIZE).max(1)
    }

    /// Page affichée (à partir de 0).
    #[must_use]
    pub fn page(&self) -> usize {
        self.page
    }

    /// Tags connus, triés.
    #[must_use]
    pub fn tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self.all.iter().flat_map(|c| c.tags.clone()).collect();
        tags.sort();
        tags.dedup();
        tags
    }

    /// Insère l'écran à jour dans `flow` et l'ouvre par-dessus l'écran courant.
    ///
    /// # Errors
    /// Écran invalide.
    pub fn open(&self, flow: &mut UiFlow) -> Result<()> {
        flow.insert(self.screen()?)?;
        flow.open(BROWSER_SCREEN)?;
        Ok(())
    }

    /// Traite une action `mods.*` venue d'un bouton : renvoie `false` si l'action n'est pas
    /// pour le navigateur. Après une action traitée, l'écran est reconstruit dans `flow`.
    /// Une installation refusée (mod natif, archive altérée…) n'est pas une erreur : la
    /// raison s'affiche dans [`ModBrowser::status`].
    ///
    /// # Errors
    /// Écran invalide, source illisible.
    pub fn apply(&mut self, flow: &mut UiFlow, action: &str) -> Result<bool> {
        let Some(rest) = action.strip_prefix("mods.") else {
            return Ok(false);
        };
        let (verb, arg) = rest.split_once(':').unwrap_or((rest, ""));
        match verb {
            "install" => self.install(arg)?,
            "uninstall" => match self.profile.uninstall(arg) {
                Ok(_) => {
                    self.status = format!("{arg} désinstallé (effet au prochain lancement)");
                    self.changed = true;
                    self.refresh()?;
                }
                Err(e) => self.status = e.to_string(),
            },
            "page" => {
                let last = self.pages() - 1;
                self.page = match arg {
                    "prev" => self.page.saturating_sub(1),
                    _ => (self.page + 1).min(last),
                };
            }
            "sort" => {
                self.sort = match arg {
                    "rating" => BrowseSort::Rating,
                    "name" => BrowseSort::Name,
                    _ => BrowseSort::Trending,
                };
                self.page = 0;
            }
            "tag" => {
                self.tag = (!arg.is_empty() && arg != "*").then(|| arg.to_owned());
                self.page = 0;
            }
            "refresh" => {
                self.refresh()?;
                self.status = format!("{} mod(s)", self.all.len());
            }
            _ => return Ok(false),
        }
        flow.insert(self.screen()?)?;
        Ok(true)
    }

    fn install(&mut self, id: &str) -> Result<()> {
        if self.all.iter().any(|c| c.id == id && c.native) {
            self.status = format!(
                "{id} contient du code natif (DLL) : il s'installe à la main seulement, après \
                 avoir lu l'avertissement"
            );
            return Ok(());
        }
        let result = match &self.source {
            BrowserSource::Depot(dir) => {
                ModRegistry::open(dir).and_then(|mut r| r.install(id, None, &self.profile))
            }
            BrowserSource::Portal(url) => se_mods::portal_install(url, id, &self.profile),
        };
        match result {
            Ok(_) => {
                self.status = format!("{id} installé (effet au prochain lancement)");
                self.changed = true;
                self.refresh()?;
            }
            Err(e) => self.status = e.to_string(),
        }
        Ok(())
    }

    /// Écran `mods.browser` généré pour l'état courant.
    ///
    /// # Errors
    /// Écran invalide (ne devrait pas arriver).
    pub fn screen(&self) -> Result<ScreenDoc> {
        let source = match &self.source {
            BrowserSource::Depot(d) => format!("dépôt {}", d.display()),
            BrowserSource::Portal(u) => format!("portail {u}"),
        };
        let tab = |id: String, label: String, action: String, active: bool| {
            json!({ "type": "button", "id": id, "text": label, "action": action,
                    "variant": "tab", "active": active })
        };
        let mut tags = vec![tab(
            "mods.tag.tous".into(),
            "Tous".into(),
            "mods.tag:*".into(),
            self.tag.is_none(),
        )];
        for t in self.tags() {
            tags.push(tab(
                format!("mods.tag.{t}"),
                t.clone(),
                format!("mods.tag:{t}"),
                self.tag.as_deref() == Some(t.as_str()),
            ));
        }
        let sorts: Vec<Value> = [
            ("trending", "Populaires", BrowseSort::Trending),
            ("rating", "Mieux notés", BrowseSort::Rating),
            ("name", "Nom", BrowseSort::Name),
        ]
        .into_iter()
        .map(|(key, label, s)| {
            tab(
                format!("mods.sort.{key}"),
                label.into(),
                format!("mods.sort:{key}"),
                self.sort == s,
            )
        })
        .collect();
        let list = self.filtered();
        let page = self.page.min(self.pages() - 1);
        let mut rows: Vec<Value> = list
            .iter()
            .skip(page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .map(|c| card_row(c))
            .collect();
        if rows.is_empty() {
            rows.push(json!({ "type": "text", "text": "Aucun mod pour ce filtre.",
                              "color": "text_muted" }));
        }
        let status = if self.status.is_empty() {
            format!("Profil « {} » · {}", self.profile.name, source)
        } else {
            self.status.clone()
        };
        let mut footer = vec![
            json!({ "type": "button", "id": "mods.page.prev", "text": "‹ Précédente",
                    "action": "mods.page:prev", "variant": "ghost" }),
            json!({ "type": "text", "id": "mods.page.label",
                    "text": format!("Page {} / {}", page + 1, self.pages()),
                    "color": "text_muted" }),
            json!({ "type": "button", "id": "mods.page.next", "text": "Suivante ›",
                    "action": "mods.page:next", "variant": "ghost" }),
            json!({ "type": "panel", "grow": 1.0 }),
            json!({ "type": "button", "id": "mods.refresh", "text": "Actualiser",
                    "action": "mods.refresh", "variant": "ghost" }),
        ];
        footer.push(
            json!({ "type": "button", "id": "mods.close", "text": "Retour",
                            "action": "back", "variant": "primary" }),
        );
        let doc = json!({
            "version": se_ui::SEUI_VERSION,
            "name": BROWSER_SCREEN,
            "focus": "mods.tag.tous",
            "root": { "type": "panel", "direction": "column", "align": "center",
                      "justify": "center", "background": "#0c0d10@0.85", "children": [
                { "type": "panel", "direction": "column", "gap": 12.0, "padding": 24.0,
                  "width": 980, "background": "panel", "radius": 14.0, "border": "border",
                  "children": [
                    { "type": "text", "text": "Mods", "size": 30.0 },
                    { "type": "text", "id": "mods.status", "text": status,
                      "color": "text_muted", "size": 14.0 },
                    { "type": "panel", "direction": "row", "gap": 6.0, "flex_wrap": true,
                      "children": tags },
                    { "type": "panel", "direction": "row", "gap": 6.0, "children": sorts },
                    { "type": "panel", "direction": "column", "gap": 8.0, "children": rows },
                    { "type": "panel", "direction": "row", "gap": 8.0, "align": "center",
                      "children": footer }
                ] }
            ] }
        });
        let doc: ScreenDoc = serde_json::from_value(doc).context("écran du navigateur de mods")?;
        doc.validate(BROWSER_SCREEN)?;
        Ok(doc)
    }
}

fn card_row(c: &BrowserCard) -> Value {
    let stars = if c.rating > 0.0 {
        format!("★ {:.1}", c.rating)
    } else {
        "pas encore noté".to_owned()
    };
    let mut info = format!(
        "{} · v{} · {} · {} téléchargement(s)",
        if c.authors.is_empty() {
            "?"
        } else {
            &c.authors
        },
        c.version,
        stars,
        c.downloads
    );
    if c.featured {
        info.push_str(" · mis en avant");
    }
    let action = if c.native {
        json!({ "type": "text", "id": format!("mods.native.{}", c.id),
                "text": "Natif : à installer à la main", "color": "warn" })
    } else if let Some(v) = &c.installed {
        let update = v != &c.version;
        json!({ "type": "panel", "direction": "row", "gap": 6.0, "children": [
            if update {
                json!({ "type": "button", "id": format!("mods.install.{}", c.id),
                        "text": format!("Mettre à jour ({v} → {})", c.version),
                        "action": format!("mods.install:{}", c.id), "variant": "primary" })
            } else {
                json!({ "type": "text", "text": format!("Installé ({v})"),
                        "color": "accent" })
            },
            json!({ "type": "button", "id": format!("mods.uninstall.{}", c.id),
                    "text": "Désinstaller", "action": format!("mods.uninstall:{}", c.id),
                    "variant": "danger" })
        ] })
    } else {
        json!({ "type": "button", "id": format!("mods.install.{}", c.id), "text": "Installer",
                "action": format!("mods.install:{}", c.id), "variant": "primary" })
    };
    json!({ "type": "panel", "direction": "row", "gap": 12.0, "padding": 12.0,
            "align": "center", "background": "panel_header", "radius": 10.0, "children": [
        { "type": "panel", "direction": "column", "gap": 4.0, "grow": 1.0, "children": [
            { "type": "text", "text": c.name, "size": 18.0 },
            { "type": "text", "text": info, "size": 13.0, "color": "text_muted" },
            { "type": "text", "text": c.description, "size": 13.0, "wrap": true }
        ] },
        action
    ] })
}

fn card_from_json(v: &Value, version_of: &dyn Fn(&str) -> Option<String>) -> BrowserCard {
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let list = |k: &str| -> Vec<String> {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let id = s("id");
    BrowserCard {
        name: s("name"),
        version: v["versions"]
            .as_array()
            .and_then(|a| a.last())
            .and_then(|l| l["version"].as_str())
            .unwrap_or_default()
            .to_owned(),
        authors: list("authors").join(", "),
        description: s("description"),
        tags: list("tags"),
        rating: v["rating"].as_f64().unwrap_or(0.0) as f32,
        downloads: v["downloads"].as_u64().unwrap_or(0),
        featured: v["featured"].as_bool().unwrap_or(false),
        native: v["native"].as_bool().unwrap_or(false),
        installed: version_of(&id),
        id,
    }
}
