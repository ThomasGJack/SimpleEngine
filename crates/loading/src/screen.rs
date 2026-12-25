//! Écran `.seui` fait des réglages, et valeurs `@loading.*` qu'il montre.
//!
//! Un jeu peut écrire le sien (`ui/loading.seui`) avec les mêmes liaisons :
//!
//! | Liaison | Contenu |
//! |---|---|
//! | `@loading.progress` | avancement, de 0 à 100 |
//! | `@loading.percent` | « 71 % » |
//! | `@loading.step`, `@loading.detail` | étape en cours, « 34 sur 52 » |
//! | `@loading.tip` | astuce du moment |
//! | `@loading.steps.0.text` | étape 0 ; aussi `.detail`, `.waiting`, `.running`, `.done` |
//! | `@loading.waiting`, `@loading.failed`, `@loading.ready` | attente, échec, « Appuyer pour jouer » |
//! | `@loading.message`, `@loading.can_continue`, `@loading.can_menu` | échec |

use se_i18n::Translator;
use se_ui::{Fit, Node, NodeType, SEUI_VERSION, ScreenDoc, Theme, contrast_ratio, parse_color};
use serde_json::{Value, json};

use crate::progress::{FailureKind, Loading, Step, StepState, Unit};
use crate::{LoadingConfig, LoadingError, Style};

/// Nom de l'écran (`ui/loading.seui`).
pub const SCREEN: &str = "loading";
/// Début des liaisons.
pub const ROOT: &str = "@loading";
/// Identifiant de la barre ou de l'anneau.
pub const BAR: &str = "loading.progress";
/// Lignes de la liste d'étapes.
const ROWS: usize = 8;
/// Fichiers absents nommés, au plus.
const NAMED: usize = 4;

fn node(kind: NodeType) -> Node {
    Node {
        kind,
        ..Node::default()
    }
}

fn panel(children: Vec<Node>) -> Node {
    Node {
        children,
        ..node(NodeType::Panel)
    }
}

fn text(content: &str, size: f32, color: &str) -> Node {
    Node {
        text: Some(content.to_owned()),
        size: Some(size),
        color: Some(color.to_owned()),
        ..node(NodeType::Text)
    }
}

fn bound(path: &str, size: f32, color: &str) -> Node {
    Node {
        bind: Some(format!("{ROOT}.{path}")),
        ..text("", size, color)
    }
}

fn shown_if(path: &str, n: Node) -> Node {
    Node {
        visible_if: Some(format!("{ROOT}.{path}")),
        ..n
    }
}

fn button(id: &str, key: &str, action: &str, primary: bool) -> Node {
    Node {
        id: Some(format!("loading.{id}")),
        text: Some(format!("@engine.loading.{key}")),
        action: Some(format!("loading:{action}")),
        variant: primary.then(|| "primary".to_owned()),
        align: Some("center".to_owned()),
        size: Some(16.0),
        ..node(NodeType::Button)
    }
}

/// Même couleur, moins opaque.
fn faded(color: &str, alpha: f32) -> String {
    let base = color.split('@').next().unwrap_or(color);
    let base = if base.starts_with('#') && base.len() == 9 {
        &base[..7]
    } else {
        base
    };
    format!("{base}@{alpha}")
}

fn cover(path: &str) -> Node {
    Node {
        path: Some(path.to_owned()),
        alt: Some(String::new()),
        fit: Some(Fit::Cover),
        width: Some(json!("100%")),
        height: Some(json!("100%")),
        absolute: true,
        left: Some(json!(0)),
        top: Some(json!(0)),
        ..node(NodeType::Image)
    }
}

/// Bloc posé sur toute la largeur, à `bottom` du bas.
fn across(bottom: f32, children: Vec<Node>) -> Node {
    Node {
        absolute: true,
        left: Some(json!("6%")),
        right: Some(json!("6%")),
        bottom: Some(json!(bottom)),
        gap: Some(12.0),
        ..panel(children)
    }
}

/// Étape en cours à gauche, pourcentage à droite.
fn headline(c: &LoadingConfig) -> Node {
    Node {
        direction: Some("row".to_owned()),
        justify: Some("between".to_owned()),
        align: Some("center".to_owned()),
        ..panel(vec![
            Node {
                direction: Some("row".to_owned()),
                gap: Some(10.0),
                ..panel(vec![
                    bound("step", 15.0, &c.text),
                    bound("detail", 15.0, &faded(&c.text, 0.65)),
                ])
            },
            bound("percent", 15.0, &c.accent),
        ])
    }
}

fn bar(c: &LoadingConfig, height: f32) -> Node {
    Node {
        id: Some(BAR.to_owned()),
        alt: Some("@engine.loading.title".to_owned()),
        bind: Some(format!("{ROOT}.progress")),
        max: Some(100.0),
        width: Some(json!("100%")),
        height: Some(json!(height)),
        color: Some(c.accent.clone()),
        ..node(NodeType::Bar)
    }
}

fn tip(c: &LoadingConfig) -> Option<Node> {
    (!c.tips.is_empty()).then(|| {
        let line = Node {
            wrap: true,
            grow: Some(1.0),
            ..bound("tip", 15.0, &faded(&c.text, 0.8))
        };
        Node {
            direction: Some("row".to_owned()),
            gap: Some(12.0),
            ..panel(vec![text("@engine.loading.tip", 13.0, &c.accent), line])
        }
    })
}

/// Logo, puis titre.
fn brand(c: &LoadingConfig, name: &str) -> Vec<Node> {
    let mut out = Vec::new();
    if let Some(logo) = &c.logo {
        out.push(Node {
            path: Some(logo.clone()),
            alt: Some(name.to_owned()),
            fit: Some(Fit::Contain),
            width: Some(json!(300)),
            height: Some(json!(150)),
            ..node(NodeType::Image)
        });
    }
    let title = match &c.title {
        Some(title) => title.as_str(),
        // Le logo porte déjà le nom du jeu.
        None if c.logo.is_some() => "",
        None => name,
    };
    if !title.is_empty() {
        out.push(text(title, 40.0, &c.text));
    }
    out
}

/// Colonne au centre, au-dessus du bas de l'écran.
fn centered(children: Vec<Node>) -> Node {
    Node {
        width: Some(json!("100%")),
        height: Some(json!("100%")),
        align: Some("center".to_owned()),
        justify: Some("center".to_owned()),
        gap: Some(24.0),
        padding: Some(json!([0, 24, 90, 24])),
        ..panel(children)
    }
}

fn ring(c: &LoadingConfig) -> Node {
    let side = || Some(json!(170));
    let gauge = Node {
        id: Some(BAR.to_owned()),
        alt: Some("@engine.loading.title".to_owned()),
        bind: Some(format!("{ROOT}.progress")),
        max: Some(100.0),
        start: Some(0.0),
        sweep: Some(360.0),
        thickness: Some(9.0),
        width: side(),
        color: Some(c.accent.clone()),
        background: Some(faded(&c.text, 0.14)),
        ..node(NodeType::Gauge)
    };
    let percent = Node {
        absolute: true,
        left: Some(json!(0)),
        top: Some(json!(0)),
        width: side(),
        height: side(),
        align: Some("center".to_owned()),
        justify: Some("center".to_owned()),
        ..panel(vec![bound("percent", 30.0, &c.text)])
    };
    Node {
        width: side(),
        height: side(),
        ..panel(vec![gauge, percent])
    }
}

fn row(c: &LoadingConfig, i: usize) -> Node {
    let dot = |side: f32, color: String| Node {
        width: Some(json!(side)),
        height: Some(json!(side)),
        radius: Some(side / 2.0),
        background: Some(color),
        ..panel(Vec::new())
    };
    // Rond plein : finie ; cerclé : en cours, ou à venir.
    let mark = |state: &str, color: String| {
        let hole = (state != "done").then(|| dot(8.0, c.background.clone()));
        let mark = Node {
            align: Some("center".to_owned()),
            justify: Some("center".to_owned()),
            children: hole.into_iter().collect(),
            ..dot(14.0, color)
        };
        shown_if(&format!("steps.{i}.{state}"), mark)
    };
    let label = |state: &str, color: String| {
        let n = bound(&format!("steps.{i}.text"), 17.0, &color);
        shown_if(&format!("steps.{i}.{state}"), n)
    };
    let line = Node {
        direction: Some("row".to_owned()),
        align: Some("center".to_owned()),
        gap: Some(14.0),
        ..panel(vec![
            mark("done", c.accent.clone()),
            mark("running", c.accent.clone()),
            mark("waiting", faded(&c.text, 0.3)),
            label("done", faded(&c.text, 0.8)),
            label("running", c.text.clone()),
            label("waiting", faded(&c.text, 0.45)),
            bound(&format!("steps.{i}.detail"), 15.0, &faded(&c.text, 0.6)),
        ])
    };
    shown_if(&format!("steps.{i}.text"), line)
}

/// Fenêtre d'échec : ce qui manque, puis Réessayer, Continuer, Menu.
fn failure() -> Node {
    let buttons = Node {
        direction: Some("row".to_owned()),
        flex_wrap: true,
        gap: Some(12.0),
        ..panel(vec![
            button("retry", "retry", "retry", true),
            shown_if(
                "can_continue",
                button("continue", "continue", "continue", false),
            ),
            shown_if("can_menu", button("menu", "menu", "menu", false)),
        ])
    };
    let card = Node {
        width: Some(json!("80%")),
        background: Some("panel".to_owned()),
        border: Some("border".to_owned()),
        radius: Some(16.0),
        padding: Some(json!([28, 32, 28, 32])),
        gap: Some(18.0),
        ..panel(vec![
            text("@engine.loading.failed", 24.0, "text"),
            Node {
                wrap: true,
                width: Some(json!("100%")),
                ..bound("message", 16.0, "text_muted")
            },
            buttons,
        ])
    };
    let veil = Node {
        absolute: true,
        left: Some(json!(0)),
        top: Some(json!(0)),
        width: Some(json!("100%")),
        height: Some(json!("100%")),
        align: Some("center".to_owned()),
        justify: Some("center".to_owned()),
        background: Some("#000000@0.55".to_owned()),
        ..panel(vec![card])
    };
    shown_if("failed", veil)
}

/// Écran décrit par les réglages. `name` : nom du jeu, montré sans titre ni logo.
#[must_use]
pub fn describe(c: &LoadingConfig, name: &str) -> ScreenDoc {
    let play = || shown_if("ready", button("play", "play", "play", true));
    let progress = |height: f32| {
        shown_if(
            "waiting",
            Node {
                gap: Some(12.0),
                ..panel(vec![headline(c), bar(c, height)])
            },
        )
    };
    let mut children = Vec::new();
    if let Some(image) = &c.image {
        children.push(cover(image));
        if c.style != Style::Image {
            // Les textes restent lisibles sur une image claire.
            children.push(Node {
                absolute: true,
                left: Some(json!(0)),
                top: Some(json!(0)),
                width: Some(json!("100%")),
                height: Some(json!("100%")),
                background: Some(faded(&c.background, 0.6)),
                ..panel(Vec::new())
            });
        }
    }
    let mut center = brand(c, name);
    let mut bottom = Vec::new();
    match c.style {
        Style::Bar => bottom.push(progress(8.0)),
        Style::Image => {}
        Style::Ring => {
            center.push(shown_if("waiting", ring(c)));
            let step = Node {
                align: Some("center".to_owned()),
                gap: Some(6.0),
                ..panel(vec![
                    bound("step", 17.0, &c.text),
                    bound("detail", 15.0, &faded(&c.text, 0.65)),
                ])
            };
            center.push(shown_if("waiting", step));
        }
        Style::Steps => {
            center.push(Node {
                gap: Some(12.0),
                ..panel((0..ROWS).map(|i| row(c, i)).collect())
            });
            bottom.push(progress(4.0));
        }
    }
    if c.style == Style::Image {
        // Image dégagée : tout tient dans un bandeau en bas.
        let mut band = brand(c, name);
        band.extend(tip(c));
        band.push(progress(5.0));
        band.push(play());
        children.push(Node {
            absolute: true,
            left: Some(json!(0)),
            right: Some(json!(0)),
            bottom: Some(json!(0)),
            background: Some(faded(&c.background, 0.72)),
            padding: Some(json!([20, 48, 28, 48])),
            gap: Some(12.0),
            ..panel(band)
        });
    } else {
        center.push(play());
        children.push(centered(center));
        bottom.extend(tip(c));
        children.push(across(48.0, bottom));
    }
    children.push(failure());
    ScreenDoc {
        version: SEUI_VERSION,
        name: SCREEN.to_owned(),
        focus: None,
        back: Some("none".to_owned()),
        overlay: false,
        hud: false,
        pause: false,
        transition: Some(c.transition),
        presets: std::collections::BTreeMap::new(),
        root: Node {
            background: Some(c.background.clone()),
            ..panel(children)
        },
    }
}

/// L'écran montre-t-il l'avancement réel ? Sinon c'est un ancien écran aux valeurs écrites.
#[must_use]
pub fn is_bound(doc: &ScreenDoc) -> bool {
    fn any(n: &Node) -> bool {
        let reads = |p: &Option<String>| p.as_ref().is_some_and(|p| p.contains(ROOT));
        reads(&n.bind) || n.children.iter().any(any)
    }
    any(&doc.root)
}

/// Thème du jeu avec les couleurs de l'écran : boutons à la couleur de la barre.
///
/// # Errors
/// Couleur illisible.
pub fn theme(base: &Theme, c: &LoadingConfig) -> Result<Theme, LoadingError> {
    let color = |text: &str| parse_color(text, base).map_err(LoadingError::Value);
    let accent = color(&c.accent)?;
    let [dark, light] = [base.on_accent, base.text];
    Ok(Theme {
        accent,
        on_accent: if contrast_ratio(accent, dark) >= contrast_ratio(accent, light) {
            dark
        } else {
            light
        },
        ..base.clone()
    })
}

/// Texte écrit par le créateur : `@clé` traduite, sinon tel quel.
fn own_text(tr: &Translator, text: &str) -> String {
    match text.strip_prefix('@') {
        Some(key) => tr.t(key),
        None => text.to_owned(),
    }
}

/// Nom d'une étape.
#[must_use]
pub fn step_name(tr: &Translator, step: &Step) -> String {
    match &step.label {
        Some(label) => own_text(tr, label),
        None => known_name(tr, &step.id),
    }
}

/// Nom traduit d'une étape du moteur ; sinon son identifiant.
fn known_name(tr: &Translator, id: &str) -> String {
    if crate::steps::ALL.contains(&id) {
        tr.t(&format!("engine.loading.step.{id}"))
    } else {
        id.to_owned()
    }
}

/// « 34 sur 52 », « 18 sur 26 Mo », ou « en cours » quand le total est inconnu.
#[must_use]
pub fn step_detail(tr: &Translator, step: &Step) -> String {
    match step.state {
        StepState::Waiting => return String::new(),
        StepState::Running => {}
        StepState::Done if step.total.is_none() => return String::new(),
        StepState::Done => {}
    }
    let number = |v: f64| match step.unit {
        Unit::Items => tr.number(v.floor(), 0),
        Unit::Bytes if v < 10e6 => tr.number(v / 1e6, 1),
        Unit::Bytes => tr.number((v / 1e6).floor(), 0),
    };
    let done = number(step.done);
    match (step.unit, step.total) {
        (Unit::Items, Some(total)) => tr.t_args(
            "engine.loading.count",
            &[("done", &done), ("total", &number(total))],
        ),
        (Unit::Bytes, Some(total)) => tr.t_args(
            "engine.loading.size",
            &[("done", &done), ("total", &number(total))],
        ),
        (Unit::Bytes, None) if step.done > 0.0 => {
            tr.t_args("engine.loading.size_open", &[("done", &done)])
        }
        _ => tr.t("engine.loading.running"),
    }
}

/// Message d'un échec, pour le joueur.
#[must_use]
pub fn failure_text(tr: &Translator, loading: &Loading) -> String {
    let Some(failure) = loading.failure() else {
        return String::new();
    };
    let step = loading
        .step(&failure.step)
        .map_or_else(|| known_name(tr, &failure.step), |s| step_name(tr, s));
    match &failure.kind {
        FailureKind::Missing { files } => {
            let named = files.iter().take(NAMED).cloned().collect::<Vec<_>>();
            let mut out = tr.t_args("engine.loading.missing", &[("files", &named.join(", "))]);
            if files.len() > NAMED {
                let more = tr.number((files.len() - NAMED) as f64, 0);
                out.push(' ');
                out.push_str(&tr.t_args("engine.loading.missing_more", &[("number", &more)]));
            }
            out
        }
        FailureKind::Unreachable { address } => {
            tr.t_args("engine.loading.unreachable", &[("address", address)])
        }
        FailureKind::Cut => tr.t("engine.loading.cut"),
        FailureKind::Stuck => tr.t_args("engine.loading.stuck", &[("step", &step)]),
        FailureKind::Other => format!("{step} : {}", failure.detail),
    }
}

/// Valeurs de l'écran, sous `@loading`. `seconds` : temps passé, pour les astuces ; `press` :
/// le jeu est prêt et attend le joueur.
#[must_use]
pub fn values(
    loading: &Loading,
    c: &LoadingConfig,
    tr: &Translator,
    seconds: f64,
    press: bool,
) -> Value {
    let steps: Vec<Value> = loading
        .steps()
        .iter()
        .take(ROWS)
        .map(|s| {
            json!({
                "text": step_name(tr, s),
                "detail": step_detail(tr, s),
                "waiting": s.state == StepState::Waiting,
                "running": s.state == StepState::Running,
                "done": s.state == StepState::Done,
            })
        })
        .collect();
    let tip = if c.tips.is_empty() {
        String::new()
    } else {
        let turn = (seconds.max(0.0) / f64::from(c.tip_seconds.max(1.0))) as usize;
        own_text(tr, &c.tips[turn % c.tips.len()])
    };
    let failure = loading.failure();
    let current = loading.current().filter(|_| !loading.is_complete());
    json!({
        "progress": loading.progress() * 100.0,
        // Arrondi vers le bas : 100 % n'apparaît que quand tout est prêt.
        "percent": tr.percent((loading.progress() * 100.0).floor() / 100.0),
        "step": current.map_or(String::new(), |s| step_name(tr, s)),
        "detail": current.map_or(String::new(), |s| step_detail(tr, s)),
        "tip": tip,
        "steps": steps,
        "waiting": !press,
        "ready": press && failure.is_none(),
        "failed": failure.is_some(),
        "message": failure_text(tr, loading),
        "can_continue": failure.is_some_and(|f| f.can_continue),
        "can_menu": failure.is_some_and(|f| f.can_menu),
    })
}

/// Valeur d'une liaison `@loading.…` dans [`values`].
#[must_use]
pub fn resolve(values: &Value, path: &str) -> Option<Value> {
    let mut parts = path.split('.');
    (parts.next()? == ROOT).then_some(())?;
    se_ui::field_at(values, parts).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::{Failure, steps};

    fn french() -> Translator {
        se_i18n::engine_translator("fr").unwrap()
    }

    #[test]
    fn every_style_is_a_valid_screen_bound_to_real_progress() {
        for style in [Style::Bar, Style::Ring, Style::Steps, Style::Image] {
            let config = LoadingConfig {
                style,
                logo: Some("ui/logo.png".to_owned()),
                image: Some("ui/fond.png".to_owned()),
                tips: vec!["Astuce".to_owned()],
                ..LoadingConfig::default()
            };
            let doc = describe(&config, "Essai");
            doc.validate("essai").unwrap();
            assert!(is_bound(&doc), "{style:?}");
            let text = serde_json::to_string(&doc).unwrap();
            assert_eq!(ScreenDoc::parse(&text, "essai").unwrap(), doc);
        }
    }

    #[test]
    fn every_style_fits_any_window() {
        let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        let font = se_ui::Font::for_project(assets).unwrap();
        for style in Style::NAMES {
            let text = format!("style = \"{style}\"\ntips = [\"Une astuce plus longue\"]");
            let config = LoadingConfig::parse(&text, "essai").unwrap();
            let mut flow = se_ui::UiFlow::new("@essai", font.clone(), Theme::forge_doux()).unwrap();
            flow.insert(describe(&config, "Jeu")).unwrap();
            flow.open(SCREEN).unwrap();
            for width in [1.0, 2.8, 60.0, 405.0, 1280.0, 2560.0, 180_000.0] {
                let size = glam::Vec2::new(width, 720.0);
                flow.frame(&se_ui::UiInput::default(), size).unwrap();
            }
        }
    }

    #[test]
    fn the_player_reads_what_is_done_and_what_is_left() {
        let mut loading = Loading::preview(
            &[
                (steps::DOWNLOAD, None),
                (steps::SHADERS, None),
                ("monde", Some("Génération du monde")),
            ],
            0.5,
        );
        let config = LoadingConfig {
            tips: vec!["Un".to_owned(), "Deux".to_owned()],
            ..LoadingConfig::default()
        };
        let tr = french();
        let shown = values(&loading, &config, &tr, 7.0, false);
        assert_eq!(shown["step"], "Shaders");
        assert_eq!(shown["detail"], "26 sur 52");
        assert_eq!(shown["steps"][0]["detail"], "26 sur 26 Mo");
        assert_eq!(shown["steps"][2]["text"], "Génération du monde");
        assert_eq!(shown["tip"], "Deux");
        assert_eq!(resolve(&shown, "@loading.steps.0.done"), Some(json!(true)));
        loading.fail(Failure {
            step: steps::MODELS.to_owned(),
            kind: FailureKind::Missing {
                files: (0..6).map(|i| format!("models/{i}.glb")).collect(),
            },
            detail: String::new(),
            can_continue: true,
            can_menu: false,
        });
        let shown = values(&loading, &config, &tr, 0.0, false);
        let message = shown["message"].as_str().unwrap();
        assert!(
            message.contains("models/3.glb") && message.contains('2'),
            "{message}"
        );
        assert_eq!(shown["can_continue"], true);
    }

    #[test]
    fn every_text_exists_in_every_language() {
        let mut keys: Vec<String> = steps::ALL.iter().map(|s| format!("step.{s}")).collect();
        keys.extend(
            [
                "title",
                "tip",
                "count",
                "size",
                "size_open",
                "running",
                "failed",
                "missing",
                "missing_more",
                "unreachable",
                "cut",
                "stuck",
                "retry",
                "continue",
                "menu",
                "play",
            ]
            .map(str::to_owned),
        );
        for language in se_i18n::engine_locales().unwrap() {
            for key in &keys {
                let key = format!("engine.loading.{key}");
                assert!(
                    language.strings.contains_key(&key),
                    "{} : {key}",
                    language.language
                );
            }
        }
    }
}
