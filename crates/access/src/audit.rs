//! Vérification d'un projet : ce qui empêchera quelqu'un de jouer, et comment le corriger.
//!
//! Lit les écrans (`ui/*.seui`), les commandes (`input.toml`), les scènes et les traductions du
//! dossier des assets, sans lancer le jeu. Les flashs demandent des images : voir
//! [`crate::flash`] et [`flash_finding`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use glam::Vec2;
use se_audio::AudioEmitter;
use se_ecs::UiLabel;
use se_i18n::Translator;
use se_input::{Binding, Hand, InputMap};
use se_ui::{
    AccessRole, AccessibilitySettings, Color, DrawCmd, Font, MIN_CONTRAST, Nav, Node, NodeType,
    Theme, Ui, UiFlow, contrast_ratio, hex, srgb,
};
use serde::Serialize;
use serde_json::Value;

use crate::flash::{FlashKind, FlashReport};
use crate::sounds::{sound_key, sound_name};

/// Résolution virtuelle des écrans.
const SCREEN: Vec2 = Vec2::new(1280.0, 720.0);
/// Contraste suffisant pour un grand texte (WCAG AA), et taille à partir de laquelle il l'est.
const LARGE_CONTRAST: f32 = 3.0;
const LARGE_SIZE: f32 = 24.0;
/// Plus petit texte lisible (unités virtuelles : 18 pixels sur un écran 1080p).
const MIN_TEXT: f32 = 12.0;

/// Gravité d'un défaut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Dangereux, ou empêche quelqu'un de jouer.
    Error,
    /// Gêne une partie des joueurs.
    Warning,
    /// Amélioration conseillée.
    Advice,
}

/// Défaut trouvé dans un projet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Finding {
    /// Gravité.
    pub severity: Severity,
    /// Règle : `flash`, `contrast`, `text_size`, `text_fit`, `name`, `reach`, `keyboard`,
    /// `gamepad`, `one_hand`, `sound`, `options` ou `file`.
    pub rule: &'static str,
    /// Fichier (relatif aux assets), et élément s'il y a lieu.
    pub place: String,
    /// Ce qui ne va pas, avec les valeurs.
    pub problem: String,
    /// Comment le corriger.
    pub fix: String,
}

/// Vérifie le projet dont les assets sont dans `assets`. Défauts les plus graves d'abord.
#[must_use]
pub fn audit_project(assets: &Path) -> Vec<Finding> {
    let mut audit = Audit {
        translator: translator(assets),
        found: BTreeSet::new(),
    };
    audit.screens(assets);
    audit.inputs(assets);
    let mut scenes = Vec::new();
    files(assets, &["sescene", "seprefab"], &mut scenes);
    for path in scenes {
        audit.scene(assets, &path);
    }
    audit.found.into_iter().collect()
}

/// Défaut correspondant à une analyse de flashs ; `None` si elle est sans danger.
#[must_use]
pub fn flash_finding(report: &FlashReport, place: &str) -> Option<Finding> {
    report.dangerous.then(|| {
        let red = report.kind == Some(FlashKind::Red);
        Finding {
            severity: Severity::Error,
            rule: "flash",
            place: place.to_owned(),
            problem: format!(
                "{} flashs{} par seconde sur {} % de l'image, dès {:.1} s : risque de crise d'épilepsie (3 au plus)",
                report.flashes_per_second,
                if red { " rouges" } else { "" },
                (report.area * 100.0).round(),
                report.first_at.unwrap_or_default(),
            ),
            fix: "ralentir le clignotement à 3 par seconde au plus, réduire sa zone à moins d'un quart de l'écran, ou l'adoucir (moins de 10 % d'écart de luminosité)".to_owned(),
        }
    })
}

fn translator(assets: &Path) -> Option<Translator> {
    let dir = assets.join("i18n");
    let mut names = Vec::new();
    files(&dir, &["json"], &mut names);
    let first = names
        .iter()
        .filter_map(|p| p.file_stem()?.to_str())
        .min_by_key(|n| (*n != "en", (*n).to_owned()))?;
    Translator::load_dir(&dir, first).ok()
}

fn files(dir: &Path, extensions: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            files(&path, extensions, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| extensions.contains(&e))
        {
            out.push(path);
        }
    }
}

struct Audit {
    translator: Option<Translator>,
    found: BTreeSet<Finding>,
}

impl Audit {
    fn add(
        &mut self,
        severity: Severity,
        rule: &'static str,
        place: impl Into<String>,
        problem: impl Into<String>,
        fix: impl Into<String>,
    ) {
        self.found.insert(Finding {
            severity,
            rule,
            place: place.into(),
            problem: problem.into(),
            fix: fix.into(),
        });
    }

    fn screens(&mut self, assets: &Path) {
        let dir = assets.join("ui");
        if !dir.is_dir() {
            return;
        }
        let flow =
            Font::for_project(assets).and_then(|font| UiFlow::new(&dir, font, Theme::forge_doux()));
        let mut flow = match flow {
            Ok(flow) => flow,
            Err(e) => {
                self.add(
                    Severity::Error,
                    "file",
                    "ui",
                    e.to_string(),
                    "corriger ce fichier, puis relancer la vérification",
                );
                return;
            }
        };
        for error in flow.errors().to_vec() {
            self.add(
                Severity::Error,
                "file",
                "ui",
                error,
                "corriger ce fichier, puis relancer la vérification",
            );
        }
        if let Some(tr) = &self.translator {
            let rtl = se_i18n::is_right_to_left(tr.language());
            let _ = flow.set_language(tr.strings(), rtl);
        }
        let names = flow.screens();
        let mut options = false;
        let mut controls = false;
        for name in &names {
            let Ok(doc) = flow.doc(name) else {
                continue;
            };
            let place = format!("ui/{name}.seui");
            options |= name.starts_with("options.accessibility");
            let mut images = Vec::new();
            walk(&doc.root, &mut |node| {
                options |= node
                    .action
                    .as_deref()
                    .is_some_and(|a| a.contains("options.accessibility"));
                if node.kind == NodeType::Image && node.alt.is_none() {
                    images.push(node.path.clone().unwrap_or_default());
                }
            });
            for image in images {
                self.add(
                    Severity::Advice,
                    "name",
                    format!("{place} : {image}"),
                    "image sans description : un joueur aveugle ne sait pas qu'elle est là",
                    "ajouter « alt » avec ce que montre l'image, ou « alt » vide si elle est décorative",
                );
            }
            if flow.reset(name).is_err() {
                continue;
            }
            if let Some(ui) = flow.top() {
                controls |= !ui.focusables().is_empty();
                self.contrast(ui, &place);
                self.names(ui, &place);
            }
            if let Some(ui) = flow.top_mut() {
                self.reach(ui, &place);
            }
        }
        if controls && !options {
            self.add(
                Severity::Warning,
                "options",
                "ui",
                "aucun menu n'ouvre les options d'accessibilité",
                "créer l'écran avec l'outil MCP ui_import_template (options.accessibility), et l'ouvrir depuis le menu avec l'action « open:options.accessibility »",
            );
        }
        self.big_text(&mut flow, &names);
    }

    fn contrast(&mut self, ui: &Ui, place: &str) {
        let disabled = ui.theme().text_disabled;
        for text in texts(&ui.draw_list()) {
            // Un texte grisé exprès (contrôle désactivé) n'a pas à être contrasté.
            if text.color == disabled {
                continue;
            }
            let needed = if text.size >= LARGE_SIZE {
                LARGE_CONTRAST
            } else {
                MIN_CONTRAST
            };
            if text.contrast < needed {
                let what = quote(&text.text);
                let (problem, fix) = if text.transparent {
                    (
                        format!(
                            "{what} : le jeu se voit derrière, le contraste tombe à {:.1} ({needed} au moins)",
                            text.contrast
                        ),
                        "mettre un panneau avec un fond opaque derrière ce texte (background « panel »)",
                    )
                } else {
                    (
                        format!(
                            "{what} : contraste {:.1} avec le fond ({needed} au moins)",
                            text.contrast
                        ),
                        "éclaircir le texte ou assombrir le fond (couleurs « text » et « panel » du thème)",
                    )
                };
                self.add(Severity::Error, "contrast", place, problem, fix);
            }
            if text.size < MIN_TEXT {
                self.add(
                    Severity::Warning,
                    "text_size",
                    place,
                    format!(
                        "{} : taille {} ({MIN_TEXT} au moins)",
                        quote(&text.text),
                        text.size
                    ),
                    format!("agrandir ce texte (« size » : {MIN_TEXT} ou plus)"),
                );
            }
        }
    }

    fn names(&mut self, ui: &Ui, place: &str) {
        for node in ui.access_nodes() {
            // Un emplacement vide dit déjà « vide ».
            if node.name.trim().is_empty() && node.focusable && node.role != AccessRole::Slot {
                self.add(
                    Severity::Error,
                    "name",
                    match &node.key {
                        Some(key) => format!("{place} : {key}"),
                        None => place.to_owned(),
                    },
                    "contrôle sans nom : un lecteur d'écran ne peut pas dire à quoi il sert",
                    "lui donner un texte, le mettre dans une ligne « setting », ou ajouter « alt »",
                );
            }
        }
    }

    /// Tous les contrôles s'atteignent au clavier ou à la manette.
    fn reach(&mut self, ui: &mut Ui, place: &str) {
        let all = ui.focusables();
        let Some(first) = ui.focus().or_else(|| all.first().copied()) else {
            return;
        };
        let mut seen = vec![first];
        let mut queue = VecDeque::from([first]);
        while let Some(from) = queue.pop_front() {
            for nav in [Nav::Up, Nav::Down, Nav::Left, Nav::Right] {
                ui.set_focus(Some(from));
                ui.navigate(nav);
                if let Some(to) = ui.focus()
                    && !seen.contains(&to)
                {
                    seen.push(to);
                    queue.push_back(to);
                }
            }
        }
        ui.set_focus(Some(first));
        for id in all.into_iter().filter(|id| !seen.contains(id)) {
            let name = ui.key_of(id).map_or_else(|| id.to_string(), str::to_owned);
            self.add(
                Severity::Error,
                "reach",
                format!("{place} : {name}"),
                "contrôle impossible à atteindre au clavier ou à la manette",
                "l'aligner avec les autres contrôles, sans le recouvrir",
            );
        }
    }

    /// Texte à 200 % : rien ne doit sortir de l'écran.
    fn big_text(&mut self, flow: &mut UiFlow, names: &[String]) {
        let settings = AccessibilitySettings {
            text_scale: 2.0,
            ..AccessibilitySettings::default()
        };
        if flow.set_accessibility(&settings).is_err() {
            return;
        }
        for name in names {
            if flow.reset(name).is_err() {
                continue;
            }
            let Some(ui) = flow.top() else {
                continue;
            };
            let out: Vec<String> = texts(&ui.draw_list())
                .into_iter()
                .filter(|t| {
                    t.zone[0] < -1.0
                        || t.zone[1] < -1.0
                        || t.zone[2] > SCREEN.x + 1.0
                        || t.zone[3] > SCREEN.y + 1.0
                })
                .map(|t| quote(&t.text))
                .collect();
            if let Some(first) = out.first() {
                self.add(
                    Severity::Warning,
                    "text_fit",
                    format!("ui/{name}.seui"),
                    format!(
                        "avec le texte à 200 %, {} texte(s) sortent de l'écran, dont {first}",
                        out.len()
                    ),
                    "répartir l'écran sur plusieurs colonnes ou plusieurs pages, et laisser les panneaux grandir (sans « height » fixe)",
                );
            }
        }
    }

    fn inputs(&mut self, assets: &Path) {
        let path = assets.join("input.toml");
        if !path.exists() {
            return;
        }
        let map = match InputMap::load(&path) {
            Ok(map) => map,
            Err(e) => {
                self.add(
                    Severity::Error,
                    "file",
                    "input.toml",
                    e.to_string(),
                    "corriger ce fichier, puis relancer la vérification",
                );
                return;
            }
        };
        let any_pad = map
            .actions()
            .any(|a| bindings(&map, a).iter().any(Binding::is_gamepad));
        if !any_pad && map.actions().next().is_some() {
            self.add(
                Severity::Warning,
                "gamepad",
                "input.toml",
                "le jeu ne se joue pas à la manette, donc pas avec une manette adaptée",
                "ajouter une liaison « Pad:… » ou « PadAxis:… » à chaque action",
            );
        }
        let actions: Vec<String> = map.actions().map(str::to_owned).collect();
        for action in &actions {
            let list = bindings(&map, action);
            let pad = list.iter().any(Binding::is_gamepad);
            if any_pad && !pad {
                self.add(
                    Severity::Warning,
                    "gamepad",
                    format!("input.toml : {action}"),
                    "action impossible à la manette, donc avec une manette adaptée",
                    "ajouter une liaison « Pad:… » ou « PadAxis:… »",
                );
            }
            if list.iter().all(Binding::is_gamepad) {
                self.add(
                    Severity::Warning,
                    "keyboard",
                    format!("input.toml : {action}"),
                    "action impossible au clavier et à la souris",
                    "ajouter une liaison « Key:… » ou « Mouse:… »",
                );
            }
        }
        for (hand, name) in [(Hand::Left, "gauche"), (Hand::Right, "droite")] {
            let left_out = map
                .one_handed(hand)
                .map(|layout| layout.left_out)
                .unwrap_or_default();
            if !left_out.is_empty() {
                self.add(
                    Severity::Warning,
                    "one_hand",
                    "input.toml",
                    format!(
                        "trop d'actions pour jouer de la seule main {name} : {} restent sans touche",
                        left_out.join(", ")
                    ),
                    "répartir les actions en contextes (à pied, en voiture…), ou en regrouper plusieurs dans un menu",
                );
            }
        }
    }

    fn scene(&mut self, assets: &Path, path: &Path) {
        let place = path
            .strip_prefix(assets)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        // Une scène illisible est signalée au chargement ; ici, on passe.
        let Some(json) = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        else {
            return;
        };
        let mut sounds: BTreeMap<String, u32> = BTreeMap::new();
        components(&json, &mut |name, value| match name {
            "AudioEmitter" => {
                if let Ok(e) = serde_json::from_value::<AudioEmitter>(value.clone())
                    && e.caption.is_none()
                    && e.bus != "music"
                    && self
                        .translator
                        .as_ref()
                        .is_none_or(|t| t.get(&sound_key(&e.sound)).is_none())
                {
                    *sounds.entry(e.sound).or_default() += 1;
                }
            }
            "UiLabel" => {
                if let Ok(label) = serde_json::from_value::<UiLabel>(value.clone()) {
                    self.label(&label, &place);
                }
            }
            _ => {}
        });
        for (sound, count) in sounds {
            self.add(
                Severity::Advice,
                "sound",
                format!("{place} : {sound}"),
                format!(
                    "{count} source(s) sans légende : un joueur sourd lira « {} »",
                    sound_name(&sound)
                ),
                format!(
                    "écrire « caption » sur l'AudioEmitter, ou traduire la clé « {} »",
                    sound_key(&sound)
                ),
            );
        }
    }

    fn label(&mut self, label: &UiLabel, place: &str) {
        if !label.visible || label.text.trim().is_empty() {
            return;
        }
        let [r, g, b, a] = label.color;
        // Le HUD met un fond sombre presque opaque derrière ses textes.
        let backs: Vec<Color> = [hex(0, 1.0), hex(0xff_ff_ff, 1.0)]
            .into_iter()
            .map(|scene| {
                if label.background {
                    over(hex(UiLabel::BACK.0, UiLabel::BACK.1), scene)
                } else {
                    scene
                }
            })
            .collect();
        let contrast = worst(srgb(r, g, b, a), &backs);
        let needed = if label.size >= LARGE_SIZE {
            LARGE_CONTRAST
        } else {
            MIN_CONTRAST
        };
        // Un viseur ou un point n'est pas un texte à lire.
        if contrast < needed && label.text.chars().filter(|c| c.is_alphanumeric()).count() > 1 {
            self.add(
                Severity::Error,
                "contrast",
                place,
                format!(
                    "{} : contraste {contrast:.1} sur un décor clair ou sombre ({needed} au moins)",
                    quote(&label.text)
                ),
                if label.background {
                    "éclaircir la couleur du texte (« color »)"
                } else {
                    "remettre le fond du texte (« background » : true)"
                },
            );
        }
        if label.size < MIN_TEXT {
            self.add(
                Severity::Warning,
                "text_size",
                place,
                format!(
                    "{} : taille {} ({MIN_TEXT} au moins)",
                    quote(&label.text),
                    label.size
                ),
                format!("agrandir ce texte (« size » : {MIN_TEXT} ou plus)"),
            );
        }
    }
}

fn bindings(map: &InputMap, action: &str) -> Vec<Binding> {
    map.contexts()
        .map(|(name, _)| Some(name))
        .chain([None])
        .flat_map(|c| map.bindings_in(c, action).to_vec())
        .collect()
}

fn walk(node: &Node, visit: &mut dyn FnMut(&Node)) {
    visit(node);
    if let Some(control) = &node.control {
        walk(control, visit);
    }
    for child in &node.children {
        walk(child, visit);
    }
}

/// Visite tous les composants d'une scène ou d'un prefab, enfants compris.
fn components(value: &Value, visit: &mut dyn FnMut(&str, &Value)) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if key == "components"
                    && let Value::Object(list) = child
                {
                    for (name, component) in list {
                        visit(name, component);
                    }
                } else {
                    components(child, visit);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| components(v, visit)),
        _ => {}
    }
}

fn quote(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 40 {
        let cut: String = text.chars().take(38).collect();
        format!("« {}… »", cut.trim_end())
    } else {
        format!("« {text} »")
    }
}

/// Texte dessiné, et son contraste avec ce qu'il y a dessous.
struct Shown {
    text: String,
    size: f32,
    color: Color,
    contrast: f32,
    /// On voit le jeu à travers le fond.
    transparent: bool,
    zone: [f32; 4],
}

fn over(top: Color, back: Color) -> Color {
    let a = top[3].clamp(0.0, 1.0);
    let mix = |i: usize| top[i] * a + back[i] * (1.0 - a);
    [mix(0), mix(1), mix(2), 1.0]
}

/// Pire contraste d'un texte sur plusieurs fonds possibles.
fn worst(text: Color, backs: &[Color]) -> f32 {
    backs
        .iter()
        .map(|b| contrast_ratio(over(text, *b), *b))
        .fold(f32::INFINITY, f32::min)
}

/// Textes d'un écran. Derrière l'écran, le jeu peut être noir comme blanc : on garde le pire.
fn texts(list: &[DrawCmd]) -> Vec<Shown> {
    let unknown = [hex(0, 1.0), hex(0xff_ff_ff, 1.0)];
    let mut out = Vec::new();
    for (i, cmd) in list.iter().enumerate() {
        let (rect, size, color, spans) = match cmd {
            DrawCmd::Text {
                rect, size, color, ..
            } => (*rect, *size, *color, Vec::new()),
            DrawCmd::Paragraph {
                rect,
                size,
                color,
                text,
                ..
            } => {
                let colors = text.spans.iter().filter_map(|s| s.color);
                (*rect, *size, *color, colors.collect())
            }
            _ => continue,
        };
        let text = cmd.text().unwrap_or_default();
        if text.trim().is_empty() || color[3] <= 0.05 {
            continue;
        }
        let at = rect.center();
        let mut backs = unknown;
        for below in &list[..i] {
            match below {
                DrawCmd::Rect { rect, color } | DrawCmd::RoundRect { rect, color, .. }
                    if rect.contains(at) =>
                {
                    backs = backs.map(|b| over(*color, b));
                }
                DrawCmd::Image { rect, .. } | DrawCmd::Picture { rect, .. }
                    if rect.contains(at) =>
                {
                    backs = unknown;
                }
                _ => {}
            }
        }
        let mut contrast = worst(color, &backs);
        for [r, g, b] in spans {
            let c = srgb(
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                color[3],
            );
            contrast = contrast.min(worst(c, &backs));
        }
        out.push(Shown {
            text,
            size,
            color,
            contrast,
            transparent: contrast_ratio(backs[0], backs[1]) > 1.5,
            zone: [rect.x, rect.y, rect.x + rect.w, rect.y + rect.h],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Project(PathBuf);

    impl Project {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("se_audit_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("ui")).unwrap();
            std::fs::create_dir_all(dir.join("scenes")).unwrap();
            Self(dir)
        }

        fn write(self, path: &str, text: &str) -> Self {
            std::fs::write(self.0.join(path), text).unwrap();
            self
        }

        fn rules(&self) -> Vec<(&'static str, String)> {
            audit_project(&self.0)
                .into_iter()
                .map(|f| (f.rule, format!("{} | {}", f.place, f.problem)))
                .collect()
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_trapped_screen_lists_its_defects() {
        let p = Project::new("ecran").write(
            "ui/menu.seui",
            r##"{"version":1,"name":"menu","root":{"type":"panel","background":"#202020","padding":[20,20,20,20],"gap":10,"children":[
                {"type":"text","text":"Presque invisible","size":16,"color":"#3a3a3a"},
                {"type":"text","text":"Bien visible","size":16,"color":"#ffffff"},
                {"type":"text","text":"Minuscule","size":8,"color":"#ffffff"},
                {"type":"image","path":"logo.png"},
                {"type":"toggle","id":"menu.mystere"},
                {"type":"setting","text":"Musique","control":{"type":"toggle","id":"menu.musique"}},
                {"type":"button","id":"menu.jouer","text":"Jouer","action":"play"}]}}"##,
        );
        let found = p.rules();
        let has =
            |rule: &str, what: &str| found.iter().any(|(r, t)| *r == rule && t.contains(what));
        assert!(has("contrast", "Presque invisible"), "{found:?}");
        assert!(!has("contrast", "Bien visible"), "{found:?}");
        assert!(has("text_size", "Minuscule"));
        assert!(has("name", "logo.png"));
        assert!(
            has("name", "menu.mystere") && !has("name", "menu.musique"),
            "{found:?}"
        );
        assert!(has("options", "accessibilité"));
        assert!(!has("reach", ""), "{found:?}");
    }

    #[test]
    fn text_over_the_game_needs_a_background() {
        let p = Project::new("hud")
            .write(
                "ui/hud.seui",
                r##"{"version":1,"name":"hud","root":{"type":"panel","children":[
                    {"type":"text","text":"Sans fond","size":16,"color":"#ffffff"}]}}"##,
            )
            .write(
                "scenes/a.sescene",
                r#"{"version":2,"entities":[
                    {"id":1,"components":{"UiLabel":{"text":"Score 12"}}},
                    {"id":2,"components":{"UiLabel":{"text":"Nu","background":false}}},
                    {"id":3,"components":{"UiLabel":{"text":"+","background":false}}},
                    {"id":4,"components":{"AudioEmitter":{"sound":"audio/porte_02.ogg"}}},
                    {"id":5,"components":{"AudioEmitter":{"sound":"audio/chien.ogg","caption":"Aboiement"}}}]}"#,
            );
        let found = p.rules();
        let contrast: Vec<&String> = found
            .iter()
            .filter(|(r, _)| *r == "contrast")
            .map(|(_, t)| t)
            .collect();
        assert_eq!(contrast.len(), 2, "{found:?}");
        assert!(contrast.iter().any(|t| t.contains("Nu")));
        assert!(contrast.iter().any(|t| t.contains("Sans fond")));
        let sounds: Vec<_> = found.iter().filter(|(r, _)| *r == "sound").collect();
        assert_eq!(sounds.len(), 1);
        assert!(sounds[0].1.contains("« Porte »"), "{sounds:?}");
    }

    #[test]
    fn inputs_are_checked_for_every_device_and_hand() {
        let p = Project::new("commandes").write(
            "input.toml",
            "version = 1\n[actions]\njump = [\"Key:Space\", \"Pad:South\"]\nsecret = [\"Key:KeyP\"]\nboost = [\"Pad:North\"]\n",
        );
        let found = p.rules();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            found
                .iter()
                .any(|(r, t)| *r == "gamepad" && t.contains("secret"))
        );
        assert!(
            found
                .iter()
                .any(|(r, t)| *r == "keyboard" && t.contains("boost"))
        );
    }

    #[test]
    fn an_empty_project_has_no_defect() {
        assert!(Project::new("vide").rules().is_empty());
        assert!(audit_project(Path::new("nulle_part")).is_empty());
    }
}
