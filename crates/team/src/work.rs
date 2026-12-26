//! Réservations et « Qui fait quoi » : ce que chacun occupe, et ce qu'une modification touche.
//!
//! Ces règles servent deux fois : le serveur refuse, et l'éditeur prévient avant d'essayer.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::share::check_path;

/// Durée d'une réservation sans activité, si le projet n'en dit rien.
pub const HOLD_MINUTES: u64 = 30;
/// Réservation prise toute seule en modifiant un fichier.
pub const AUTO_SECONDS: u64 = 120;
/// Une place demandée se libère après ce temps sans activité ni réponse.
pub const ASKED_SECONDS: u64 = 300;
/// Longueur d'une note ou d'un message.
pub const MAX_TEXT: usize = 200;
/// Objets d'une même réservation.
pub const MAX_OBJECTS: usize = 2000;
/// Lots de commandes imbriqués.
const MAX_DEPTH: usize = 32;

/// Partie d'un projet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Fichier (`assets/scenes/village.sescene`), ou dossier s'il finit par `/`.
    pub path: String,
    /// Objets de cette scène ; vide : la scène entière.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub objects: BTreeSet<u64>,
    /// Zone de cette scène.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<Zone>,
}

/// Cercle vu de dessus : `x` et `z` en 3D, `x` et `y` en 2D.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    /// Centre, en mètres.
    pub center: [f64; 2],
    /// Rayon, en mètres.
    pub radius: f64,
}

impl Zone {
    fn gap(self, p: [f64; 2]) -> f64 {
        (self.center[0] - p[0]).hypot(self.center[1] - p[1])
    }

    /// `true` si ce point est dedans.
    #[must_use]
    pub fn holds(self, p: [f64; 2]) -> bool {
        self.gap(p) <= self.radius
    }
}

impl Target {
    /// Un fichier ou un dossier entier.
    #[must_use]
    pub fn file(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    /// `true` si seule une partie de la scène est visée.
    #[must_use]
    pub fn partial(&self) -> bool {
        self.zone.is_some() || !self.objects.is_empty()
    }

    /// Vérifie une partie demandée.
    ///
    /// # Errors
    /// Chemin refusé, trop d'objets, zone vide.
    pub fn check(&self) -> Result<(), String> {
        let path = self.path.strip_suffix('/').unwrap_or(&self.path);
        check_path(path).map_err(|e| format!("« {} » : {e}", self.path))?;
        if self.partial() && !self.path.ends_with(".sescene") {
            return Err(format!(
                "objets et zone se réservent dans une scène ; « {} » n'en est pas une",
                self.path
            ));
        }
        if self.objects.len() > MAX_OBJECTS {
            return Err(format!(
                "{} objets : au plus {MAX_OBJECTS} par réservation ; réserver plutôt une zone",
                self.objects.len()
            ));
        }
        if self.zone.is_some() && !self.objects.is_empty() {
            return Err("réserver des objets ou une zone, pas les deux à la fois".to_owned());
        }
        if let Some(z) = self.zone
            && !(z.radius > 0.0 && z.radius <= 1e6 && z.center.iter().all(|c| c.is_finite()))
        {
            return Err("zone : un centre et un rayon entre 0 et 1 000 000 m".to_owned());
        }
        Ok(())
    }

    /// `true` si `path` est ce fichier, ou se trouve dans ce dossier.
    #[must_use]
    pub fn covers(&self, path: &str) -> bool {
        covers(&self.path, path)
    }

    /// Ce que c'est, en clair.
    #[must_use]
    pub fn label(&self) -> String {
        let scene = self.path.rsplit('/').next().unwrap_or(&self.path);
        match (self.objects.len(), self.zone) {
            (0, None) => self.path.clone(),
            (1, _) => format!(
                "l'objet n° {} de {scene}",
                self.objects.first().copied().unwrap_or_default()
            ),
            (0, Some(z)) => format!(
                "la zone de {} m autour de ({}, {}) dans {scene}",
                z.radius, z.center[0], z.center[1]
            ),
            (n, _) => format!("{n} objets de {scene}"),
        }
    }
}

/// Sous Windows et macOS, deux noms qui ne diffèrent que par les majuscules sont le même fichier.
fn covers(area: &str, path: &str) -> bool {
    let (area, path) = (area.to_lowercase(), path.to_lowercase());
    if area.ends_with('/') {
        path.starts_with(&area)
    } else {
        area == path
    }
}

/// Qui occupe une partie : un compte, par lui-même ou par son IA, depuis un appareil.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Who {
    /// Clé du compte.
    pub account: String,
    /// Nom affiché.
    pub name: String,
    /// Son IA.
    pub ai: bool,
    /// Appareil connecté.
    pub session: String,
}

impl Who {
    /// `true` si `self` peut toucher à ce qu'occupe `holder`. Une personne passe devant ses
    /// propres IA ; deux IA du même compte, sur deux appareils, se respectent.
    #[must_use]
    pub fn may_touch(&self, holder: &Self) -> bool {
        self.account == holder.account && (!self.ai || self.session == holder.session)
    }

    /// « Léa » ou « l'IA de Léa ».
    #[must_use]
    pub fn label(&self) -> String {
        if self.ai {
            format!("l'IA de {}", self.name)
        } else {
            self.name.clone()
        }
    }
}

/// Demande faite à celui qui occupe une place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// Qui demande.
    pub who: Who,
    /// Son message.
    pub text: String,
    /// Secondes Unix.
    pub at: u64,
}

/// Une réservation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hold {
    /// Numéro, unique dans le projet.
    pub id: u64,
    /// Ce qui est réservé.
    pub target: Target,
    /// Nom de l'objet, quand il n'y en a qu'un.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Par qui.
    pub who: Who,
    /// Ce qu'il y fait.
    #[serde(default)]
    pub note: String,
    /// Début (secondes Unix).
    pub since: u64,
    /// Dernière activité dedans.
    pub active: u64,
    /// Durée sans activité avant de se libérer, en secondes.
    pub idle: u64,
    /// Prise toute seule, en modifiant un fichier.
    #[serde(default)]
    pub auto: bool,
    /// Ceux qui demandent la place.
    #[serde(default)]
    pub asks: Vec<Ask>,
    /// Réponse à ces demandes.
    #[serde(default)]
    pub answer: String,
}

impl Hold {
    /// Heure à laquelle elle se libère sans nouvelle activité.
    #[must_use]
    pub fn until(&self) -> u64 {
        let idle = self.active + self.idle;
        // Une réponse vaut activité : la place reste à qui répond.
        match self.asks.iter().map(|a| a.at).min() {
            Some(asked) => idle.min(self.active.max(asked) + ASKED_SECONDS),
            None => idle,
        }
    }

    /// Ce qui est réservé, avec le nom de l'objet quand il en a un.
    #[must_use]
    pub fn label(&self) -> String {
        if self.name.is_empty() {
            return self.target.label();
        }
        let scene = self.target.path.rsplit('/').next().unwrap_or_default();
        format!("l'objet « {} » de {scene}", self.name)
    }

    /// Phrase de refus : qui, quoi, depuis quand, et que faire.
    #[must_use]
    pub fn refusal(&self, now: u64) -> String {
        let minutes = now.saturating_sub(self.since) / 60;
        let since = match minutes {
            0 => "à l'instant".to_owned(),
            1..=119 => format!("depuis {minutes} min"),
            _ => format!("depuis {} h", minutes / 60),
        };
        let note = if self.note.is_empty() {
            String::new()
        } else {
            format!(" (« {} »)", self.note)
        };
        format!(
            "{} : réservé par {} {since}{note}. Travailler sur autre chose, ou demander la place \
             (réservation n° {})",
            self.label(),
            self.who.label(),
            self.id
        )
    }
}

/// Ce qu'il faut savoir d'une scène pour dire ce qu'une commande touche.
pub trait SceneView {
    /// Parent d'un objet.
    fn parent(&self, id: u64) -> Option<u64>;
    /// Objets attachés à celui-ci.
    fn children(&self, id: u64) -> Vec<u64>;
    /// Position vue de dessus.
    fn place(&self, id: u64) -> Option<[f64; 2]>;
}

/// Ce qu'une commande touche.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Touch {
    /// Objets changés, ceux qui les portent, et ceux qu'ils emportent.
    pub ids: BTreeSet<u64>,
    /// Objets changés eux-mêmes.
    pub own: BTreeSet<u64>,
    /// Positions avant et après.
    pub places: Vec<[f64; 2]>,
    /// Écriture de fichier, ou commande illisible : jamais acceptée dans une scène partagée.
    pub refused: bool,
}

impl Touch {
    /// `true` si `target` (de la scène `path`) est touchée.
    #[must_use]
    pub fn hits(&self, path: &str, target: &Target) -> bool {
        if !target.covers(path) {
            return false;
        }
        match target.zone {
            Some(zone) => self.places.iter().any(|p| zone.holds(*p)),
            None => target.objects.is_empty() || !target.objects.is_disjoint(&self.ids),
        }
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

/// Position écrite dans un composant `Transform3d` ou `Transform`.
fn place_in(name: &str, value: &Value) -> Option<[f64; 2]> {
    let t = &value["translation"];
    let second = match name {
        "Transform3d" => 2,
        "Transform" => 1,
        _ => return None,
    };
    Some([number(&t[0])?, number(&t[second])?])
}

fn place_of(components: &Map<String, Value>) -> Option<[f64; 2]> {
    ["Transform3d", "Transform"]
        .iter()
        .find_map(|n| place_in(n, components.get(*n)?))
}

/// Nom d'un objet, raccourci pour tenir dans une liste.
fn name_in(value: Option<&Value>) -> String {
    let name = value.and_then(Value::as_str).unwrap_or_default();
    name.chars().take(60).collect()
}

/// Ajoute ceux qui portent `id`, et renvoie celui qui est tout en haut.
fn carriers(view: &impl SceneView, id: u64, out: &mut BTreeSet<u64>) -> u64 {
    let (mut top, mut seen) = (id, BTreeSet::from([id]));
    while let Some(up) = view.parent(top) {
        if !seen.insert(up) {
            break;
        }
        top = up;
    }
    out.extend(seen);
    top
}

/// Ajoute tous ceux qui sont attachés à `id`, de proche en proche.
fn carried(view: &impl SceneView, id: u64, out: &mut BTreeSet<u64>) {
    let (mut left, mut seen) = (vec![id], BTreeSet::from([id]));
    while let Some(id) = left.pop() {
        left.extend(view.children(id).into_iter().filter(|c| seen.insert(*c)));
    }
    out.extend(seen);
}

/// Dit ce que touche une commande de scène (forme JSON de `se_command::Command`).
#[must_use]
pub fn touch(view: &impl SceneView, command: &Value) -> Touch {
    let mut out = Touch::default();
    touch_into(view, command, 0, &mut out);
    out
}

fn touch_into(view: &impl SceneView, command: &Value, depth: usize, out: &mut Touch) {
    // Placement d'un objet : le sien, ou celui de l'objet qui le porte.
    let around = |id: u64, out: &mut Touch| {
        out.own.insert(id);
        out.ids.insert(id);
        let top = carriers(view, id, &mut out.ids);
        out.places.extend(view.place(top));
    };
    let moved = |id: u64, out: &mut Touch| carried(view, id, &mut out.ids);
    let kind = command["type"].as_str().unwrap_or_default();
    let id = command["id"].as_u64();
    match (kind, id) {
        ("create_entity", id) => {
            if let Some(id) = id {
                out.own.insert(id);
                out.ids.insert(id);
            }
            let Some(components) = command["components"].as_object() else {
                return;
            };
            match components.get("Parent").and_then(|p| p["id"].as_u64()) {
                Some(up) => {
                    out.ids.insert(up);
                    let top = carriers(view, up, &mut out.ids);
                    out.places.extend(view.place(top));
                }
                None => out.places.extend(place_of(components)),
            }
        }
        ("delete_entity", Some(id)) => {
            around(id, out);
            moved(id, out);
        }
        ("set_component" | "remove_component", Some(id)) => {
            around(id, out);
            let name = command["name"].as_str().unwrap_or_default();
            if matches!(name, "Transform" | "Transform3d" | "Parent") {
                moved(id, out);
                out.places.extend(place_in(name, &command["value"]));
            }
            if name == "Parent"
                && let Some(up) = command["value"]["id"].as_u64()
            {
                out.ids.insert(up);
                let top = carriers(view, up, &mut out.ids);
                out.places.extend(view.place(top));
            }
        }
        ("restore_placement", _) => {
            for p in command["places"].as_array().into_iter().flatten() {
                let Some(id) = p["id"].as_u64() else { continue };
                around(id, out);
                moved(id, out);
                out.places
                    .extend(place_in("Transform3d", &p["transform3d"]));
                out.places.extend(place_in("Transform", &p["transform"]));
            }
        }
        ("batch", _) if depth < MAX_DEPTH => {
            for c in command["commands"].as_array().into_iter().flatten() {
                touch_into(view, c, depth + 1, out);
            }
        }
        _ => out.refused = true,
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Light {
    parent: Option<u64>,
    place: Option<[f64; 2]>,
    name: String,
}

/// Ce que le serveur retient d'une scène ouverte : qui porte quoi, et où. Il ne connaît pas les
/// composants des jeux.
#[derive(Debug, Clone, Default)]
pub struct Mirror {
    all: BTreeMap<u64, Light>,
    children: BTreeMap<u64, BTreeSet<u64>>,
}

impl SceneView for Mirror {
    fn parent(&self, id: u64) -> Option<u64> {
        self.all.get(&id)?.parent
    }

    fn children(&self, id: u64) -> Vec<u64> {
        self.children
            .get(&id)
            .map_or_else(Vec::new, |c| c.iter().copied().collect())
    }

    fn place(&self, id: u64) -> Option<[f64; 2]> {
        self.all.get(&id)?.place
    }
}

impl Mirror {
    /// Nombre d'objets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// `true` si la scène est vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// `true` si cet objet existe.
    #[must_use]
    pub fn contains(&self, id: u64) -> bool {
        self.all.contains_key(&id)
    }

    /// Nom de cet objet, ou vide.
    #[must_use]
    pub fn name(&self, id: u64) -> &str {
        self.all.get(&id).map_or("", |l| l.name.as_str())
    }

    /// Objets dont la place est dans `zone`.
    pub fn inside(&self, zone: Zone) -> impl Iterator<Item = u64> {
        self.all
            .iter()
            .filter(move |(_, l)| l.place.is_some_and(|p| zone.holds(p)))
            .map(|(id, _)| *id)
    }

    fn link(&mut self, id: u64, parent: Option<u64>) {
        let light = self.all.entry(id).or_default();
        let before = std::mem::replace(&mut light.parent, parent);
        if let Some(set) = before.and_then(|b| self.children.get_mut(&b)) {
            set.remove(&id);
        }
        if let Some(up) = parent {
            self.children.entry(up).or_default().insert(id);
        }
    }

    /// Ajoute un objet.
    pub fn insert(&mut self, id: u64, components: &Map<String, Value>) {
        let light = self.all.entry(id).or_default();
        light.place = place_of(components);
        light.name = name_in(components.get("Name"));
        self.link(id, components.get("Parent").and_then(|p| p["id"].as_u64()));
    }

    fn remove(&mut self, id: u64) {
        let mut gone = BTreeSet::from([id]);
        carried(self, id, &mut gone);
        for id in gone {
            self.link(id, None);
            self.all.remove(&id);
            self.children.remove(&id);
        }
    }

    /// Suit une commande acceptée.
    pub fn apply(&mut self, command: &Value) {
        let Some(kind) = command["type"].as_str() else {
            return;
        };
        let id = command["id"].as_u64();
        match (kind, id) {
            ("create_entity", Some(id)) if !self.contains(id) => {
                if let Some(c) = command["components"].as_object() {
                    self.insert(id, c);
                }
            }
            ("delete_entity", Some(id)) if self.contains(id) => self.remove(id),
            ("set_component" | "remove_component", Some(id)) if self.contains(id) => {
                let name = command["name"].as_str().unwrap_or_default();
                if name == "Parent" {
                    self.link(id, command["value"]["id"].as_u64());
                } else if name == "Name" {
                    self.all.entry(id).or_default().name = name_in(command.get("value"));
                } else if matches!(name, "Transform" | "Transform3d") {
                    self.all.entry(id).or_default().place = place_in(name, &command["value"]);
                }
            }
            ("restore_placement", _) => {
                for p in command["places"].as_array().into_iter().flatten() {
                    let Some(id) = p["id"].as_u64().filter(|id| self.contains(*id)) else {
                        continue;
                    };
                    self.link(id, p["parent"]["id"].as_u64());
                    let place = place_in("Transform3d", &p["transform3d"])
                        .or_else(|| place_in("Transform", &p["transform"]));
                    self.all.entry(id).or_default().place = place;
                }
            }
            ("batch", _) => {
                for c in command["commands"].as_array().into_iter().flatten() {
                    self.apply(c);
                }
            }
            _ => {}
        }
    }
}

/// `true` si deux parties se recouvrent. `scene` : objets de la scène, si elle est ouverte.
#[must_use]
pub fn overlap(a: &Target, b: &Target, scene: Option<&Mirror>) -> bool {
    let (dir, other) = if a.path.ends_with('/') {
        (a, b)
    } else {
        (b, a)
    };
    let same_place = a.covers(&b.path)
        || b.covers(&a.path)
        || dir.path.ends_with('/')
            && other
                .path
                .to_lowercase()
                .starts_with(&dir.path.to_lowercase());
    if !same_place {
        return false;
    }
    let inside = |objects: &BTreeSet<u64>, zone: Zone| {
        scene.is_some_and(|m| {
            objects.iter().any(|id| {
                let mut up = BTreeSet::new();
                let top = carriers(m, *id, &mut up);
                m.place(top).is_some_and(|p| zone.holds(p))
            })
        })
    };
    match (a.zone, b.zone) {
        (Some(x), Some(y)) => x.gap(y.center) <= x.radius + y.radius,
        (Some(z), None) if !b.objects.is_empty() => inside(&b.objects, z),
        (None, Some(z)) if !a.objects.is_empty() => inside(&a.objects, z),
        (None, None) if !a.objects.is_empty() && !b.objects.is_empty() => {
            // Un objet emporte ceux qui lui sont attachés.
            let with = |t: &Target| {
                let mut all = t.objects.clone();
                if let Some(m) = scene {
                    for id in &t.objects {
                        carried(m, *id, &mut all);
                    }
                }
                all
            };
            !with(a).is_disjoint(&with(b))
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scene() -> Mirror {
        let mut m = Mirror::default();
        for (id, up, x) in [
            (1, None, 0.0),
            (2, Some(1), 1.0),
            (3, Some(2), 2.0),
            (4, None, 50.0),
        ] {
            let mut c = Map::new();
            c.insert(
                "Transform3d".into(),
                json!({ "translation": [x, 9.0, 0.0] }),
            );
            if let Some(up) = up {
                c.insert("Parent".into(), json!({ "id": up }));
            }
            m.insert(id, &c);
        }
        m
    }

    fn who(account: &str, ai: bool, session: &str) -> Who {
        Who {
            account: account.into(),
            name: account.into(),
            ai,
            session: session.into(),
        }
    }

    #[test]
    fn ce_que_touche_une_commande() {
        let m = scene();
        let objects = |ids: &[u64]| Target {
            path: "a.sescene".into(),
            objects: ids.iter().copied().collect(),
            zone: None,
        };
        let hits = |c: Value, t: &Target| touch(&m, &c).hits("a.sescene", t);
        let color = json!({ "type": "set_component", "id": 1, "name": "Color", "value": {} });
        let shift = json!({ "type": "set_component", "id": 1, "name": "Transform3d",
            "value": { "translation": [70.0, 0.0, 0.0] } });
        assert!(hits(color.clone(), &objects(&[1])));
        assert!(
            !hits(color.clone(), &objects(&[3])),
            "la couleur ne descend pas"
        );
        assert!(
            hits(shift.clone(), &objects(&[3])),
            "déplacer emporte les attachés"
        );
        assert!(hits(
            json!({ "type": "delete_entity", "id": 1 }),
            &objects(&[3])
        ));
        assert!(hits(
            json!({ "type": "set_component", "id": 3, "name": "Color", "value": {} }),
            &objects(&[1])
        ));
        let zone = |x: f64, radius| Target {
            zone: Some(Zone {
                center: [x, 0.0],
                radius,
            }),
            ..objects(&[])
        };
        assert!(hits(shift.clone(), &zone(70.0, 2.0)), "entre dans la zone");
        assert!(hits(shift, &zone(0.0, 2.0)), "sort de la zone");
        assert!(!hits(color, &zone(50.0, 5.0)));
        let grouped = json!({ "type": "batch", "label": "", "commands": [
            { "type": "delete_entity", "id": 4 }] });
        assert!(hits(grouped, &objects(&[4])));
        assert!(touch(&m, &json!({ "type": "write_file", "path": "x" })).refused);
        assert!(!Target::file("b.sescene").covers("a.sescene"));
        assert!(Target::file("Assets/").covers("assets/a.sescene"));
    }

    #[test]
    fn le_miroir_suit_la_scene() {
        let mut m = scene();
        m.apply(&json!({ "type": "delete_entity", "id": 2 }));
        assert_eq!(m.len(), 2);
        assert!(m.children(1).is_empty());
        m.apply(
            &json!({ "type": "set_component", "id": 4, "name": "Parent", "value": { "id": 1 } }),
        );
        assert_eq!(m.children(1), [4]);
        m.apply(&json!({ "type": "remove_component", "id": 4, "name": "Parent" }));
        assert_eq!((m.children(1).len(), m.parent(4)), (0, None));
        // Un lien en boucle, envoyé par un éditeur trafiqué, ne bloque pas le serveur.
        m.apply(
            &json!({ "type": "set_component", "id": 4, "name": "Parent", "value": { "id": 1 } }),
        );
        m.apply(
            &json!({ "type": "set_component", "id": 1, "name": "Parent", "value": { "id": 4 } }),
        );
        let t = touch(&m, &json!({ "type": "delete_entity", "id": 1 }));
        assert_eq!(t.ids, BTreeSet::from([1, 4]));
        m.apply(&json!({ "type": "delete_entity", "id": 1 }));
        assert!(m.is_empty());
    }

    #[test]
    fn recouvrements() {
        let m = scene();
        let t = |path: &str, ids: &[u64], zone: Option<(f64, f64)>| Target {
            path: path.into(),
            objects: ids.iter().copied().collect(),
            zone: zone.map(|(x, radius)| Zone {
                center: [x, 0.0],
                radius,
            }),
        };
        let over = |a: &Target, b: &Target| {
            let r = overlap(a, b, Some(&m));
            assert_eq!(r, overlap(b, a, Some(&m)));
            r
        };
        let s = "a/s.sescene";
        assert!(over(&t("a/", &[], None), &t("a/b/", &[], None)));
        assert!(over(&t("a/", &[], None), &t(s, &[4], None)));
        assert!(!over(&t("a/b", &[], None), &t("a/bc", &[], None)));
        assert!(over(&t(s, &[], None), &t(s, &[4], None)));
        assert!(over(&t(s, &[1], None), &t(s, &[3], None)));
        assert!(!over(&t(s, &[1], None), &t(s, &[4], None)));
        assert!(over(&t(s, &[4], None), &t(s, &[], Some((48.0, 3.0)))));
        assert!(!over(&t(s, &[4], None), &t(s, &[], Some((0.0, 3.0)))));
        assert!(over(
            &t(s, &[], Some((0.0, 3.0))),
            &t(s, &[], Some((5.0, 3.0)))
        ));
        assert!(!over(
            &t(s, &[], Some((0.0, 3.0))),
            &t(s, &[], Some((9.0, 3.0)))
        ));
    }

    #[test]
    fn a_qui_est_la_place() {
        let mine = who("léa", true, "pc1");
        assert!(
            who("léa", false, "pc2").may_touch(&mine),
            "une personne passe devant son IA"
        );
        assert!(who("léa", true, "pc1").may_touch(&mine));
        assert!(
            !who("léa", true, "pc2").may_touch(&mine),
            "deux IA se respectent"
        );
        assert!(!who("tom", false, "pc1").may_touch(&mine));
        let mut h = Hold {
            id: 1,
            target: Target::file("a.luau"),
            name: String::new(),
            who: mine,
            note: "la porte".into(),
            since: 0,
            active: 600,
            idle: 1800,
            auto: false,
            asks: Vec::new(),
            answer: String::new(),
        };
        assert_eq!(h.until(), 2400);
        h.asks.push(Ask {
            who: who("tom", false, "x"),
            text: String::new(),
            at: 700,
        });
        assert_eq!(h.until(), 1000);
        h.active = 900;
        assert_eq!(h.until(), 1200, "l'activité garde la place");
        let said = h.refusal(780);
        for part in ["a.luau", "l'IA de léa", "13 min", "la porte", "n° 1"] {
            assert!(said.contains(part), "{said}");
        }
    }
}
