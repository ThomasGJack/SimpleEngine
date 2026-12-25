//! Réglages du créateur, dans la scène : un temps par image, et c'est tout.

use bevy_ecs::component::Component;
use bevy_ecs::world::{Mut, World};
use se_command::{Command, EntityId, IdAllocator};
use se_core::{Engine, TickProfile};
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::plan::{Detail, Pool, Spec};

const NAME: &str = "DetailSettings";
/// Étapes du tick citées dans le rapport, les plus longues d'abord.
const STAGES: usize = 6;

/// Temps au plus d'un système ou d'une famille.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    /// Nom du système (`soft_bodies`) ou de la famille (`physics`).
    pub of: String,
    /// Temps au plus, en ms.
    pub ms: f32,
}

impl Limit {
    pub(crate) fn covers(&self, spec: &Spec) -> bool {
        self.of == spec.name || self.of == spec.group
    }
}

/// Budget de temps de la scène (une seule entité le porte). Sans lui, le moteur vise la cadence de
/// l'écran, et les règles du jeu suivent leurs seuils physiques sans autre limite.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DetailSettings {
    /// Temps d'une image (ms). Absent : celui de l'écran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_ms: Option<f32>,
    /// Temps des règles du jeu par tick (ms), compté sur la machine de référence : le résultat
    /// reste le même partout. Absent : aucune limite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_ms: Option<f32>,
    /// Limites propres à un système ou à une famille.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub limits: Vec<Limit>,
    /// « Tout calculer » : chaque zone au plus fin, pour comparer à la référence.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub everything: bool,
}

/// Champs à changer ; `0` retire une limite.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DetailRequest {
    /// Temps d'une image (ms).
    pub frame_ms: Option<f32>,
    /// Temps des règles du jeu par tick (ms de référence).
    pub game_ms: Option<f32>,
    /// Système ou famille visé par `ms`.
    pub system: Option<String>,
    /// Temps au plus de `system` (ms).
    pub ms: Option<f32>,
    /// Tout au plus fin.
    pub everything: Option<bool>,
}

/// Commande prête à exécuter.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Commande annulable.
    pub command: Command,
    /// Entité qui porte les réglages.
    pub id: EntityId,
    /// Phrase pour l'historique.
    pub summary: String,
}

/// Enregistre le composant (sans effet s'il l'est déjà).
///
/// # Errors
/// [`EcsError::DuplicateName`] si un autre composant porte ce nom.
pub fn register_detail_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains(NAME) {
        return Ok(());
    }
    registry.register::<DetailSettings>(NAME)
}

/// Met le socle dans le moteur (sans effet s'il y est). Chaque système qui s'en sert l'appelle.
pub fn install_detail(engine: &mut Engine) {
    if engine.world.contains_resource::<Detail>() {
        return;
    }
    engine.world.insert_resource(Detail::default());
    engine.add_fixed_systems(read_settings);
}

/// Système : les réglages de la scène passent dans le socle.
fn read_settings(world: &mut World, found: &mut bevy_ecs::query::QueryState<&DetailSettings>) {
    let first = found.iter(world).next();
    let Some(detail) = world.get_resource::<Detail>() else {
        return;
    };
    let default = DetailSettings::default();
    if detail.settings() == first.unwrap_or(&default) {
        return;
    }
    let settings = first.cloned().unwrap_or_default();
    if let Some(mut detail) = world.get_resource_mut::<Detail>() {
        detail.set_settings(settings);
    }
}

fn limit(name: &str, ms: f32) -> Result<Option<f32>, String> {
    if !(0.0..=1000.0).contains(&ms) {
        return Err(format!(
            "« {name} » : nombre de 0 à 1000 ms attendu, reçu {ms} (0 retire la limite)"
        ));
    }
    Ok((ms > 0.0).then_some(ms))
}

/// Change les réglages de la scène.
///
/// # Errors
/// Valeur hors limites ou système inconnu, avec la liste de ceux qui existent.
pub fn settings_command(world: &mut World, request: DetailRequest) -> Result<Plan, String> {
    let mut query = world.query::<(&EntityId, &DetailSettings)>();
    let known = query.iter(world).next().map(|(id, s)| (*id, s.clone()));
    let mut settings = known.as_ref().map(|(_, s)| s.clone()).unwrap_or_default();
    if let Some(ms) = request.frame_ms {
        settings.frame_ms = limit("frame_ms", ms)?;
    }
    if let Some(ms) = request.game_ms {
        settings.game_ms = limit("game_ms", ms)?;
    }
    if let Some(everything) = request.everything {
        settings.everything = everything;
    }
    match (request.system, request.ms) {
        (Some(of), Some(ms)) => {
            check(world, &of)?;
            settings.limits.retain(|l| l.of != of);
            if let Some(ms) = limit("ms", ms)? {
                settings.limits.push(Limit { of, ms });
            }
        }
        (None, None) => {}
        _ => {
            return Err("« system » et « ms » vont ensemble : {system: \"physics\", ms: 3}".into());
        }
    }
    let value = serde_json::to_value(&settings).map_err(|e| e.to_string())?;
    let (id, command) = match known {
        Some((id, _)) => (
            id,
            Command::SetComponent {
                id,
                name: NAME.to_owned(),
                value,
            },
        ),
        None => {
            let id = world
                .get_resource_or_insert_with(IdAllocator::default)
                .allocate();
            let components = [
                ("Name".to_owned(), json!("Budget de temps")),
                (NAME.to_owned(), value),
            ];
            (
                id,
                Command::CreateEntity {
                    id: Some(id),
                    components: components.into_iter().collect(),
                    scene_order: None,
                },
            )
        }
    };
    Ok(Plan {
        command,
        id,
        summary: phrase(&settings),
    })
}

fn check(world: &World, of: &str) -> Result<(), String> {
    let Some(detail) = world.get_resource::<Detail>() else {
        return Err("aucun système à détail variable dans ce moteur".to_owned());
    };
    let specs = || detail.systems.iter().map(|s| &s.spec);
    if specs().any(|s| s.name == of || (!of.is_empty() && s.group == of)) {
        return Ok(());
    }
    let mut names: Vec<&str> = specs().flat_map(|s| [s.group, s.name]).collect();
    names.retain(|n| !n.is_empty());
    names.sort_unstable();
    names.dedup();
    Err(format!(
        "« {of} » inconnu ; systèmes et familles : {}",
        names.join(", ")
    ))
}

fn phrase(s: &DetailSettings) -> String {
    if s.everything {
        return "détail : tout est calculé au plus fin".to_owned();
    }
    let mut parts = vec![match s.frame_ms {
        Some(ms) => format!("image en {ms} ms"),
        None => "cadence de l'écran".to_owned(),
    }];
    if let Some(ms) = s.game_ms {
        parts.push(format!("règles du jeu en {ms} ms"));
    }
    parts.extend(
        s.limits
            .iter()
            .map(|l| format!("{} sous {} ms", l.of, l.ms)),
    );
    format!("détail : {}", parts.join(", "))
}

/// Réglages, partage et ce qui a été allégé.
#[must_use]
pub fn describe(world: &World) -> Value {
    let Some(detail) = world.get_resource::<Detail>() else {
        return json!({ "systems": [], "note": "aucun système à détail variable ici" });
    };
    let report = detail.report();
    let mut eased: Vec<_> = report
        .systems
        .iter()
        .filter_map(|s| s.eased.clone())
        .collect();
    eased.extend(detail.others().iter().filter_map(|o| {
        let what = o.eased.as_ref()?;
        Some(format!("{} : {what}", o.label))
    }));
    // Une limite que même le calcul le plus grossier dépasse doit se savoir.
    let settings = detail.settings();
    let limits = settings.limits.iter().map(|l| {
        let covered = || detail.systems.iter().filter(|s| l.covers(&s.spec));
        let labels: Vec<_> = covered().map(|s| s.spec.label).collect();
        let planned = covered().map(|s| s.planned).sum::<f32>();
        (labels.join(", "), l.ms, planned)
    });
    let game = settings.game_ms.map(|ms| {
        let here = report.systems.iter().filter(|s| s.pool == Pool::Game);
        (
            "règles du jeu".to_owned(),
            ms,
            here.map(|s| s.planned_ms).sum(),
        )
    });
    let missed: Vec<String> = limits
        .chain(game)
        .filter(|(_, ms, planned)| !settings.everything && *planned > ms * 1.01 + 0.01)
        .map(|(of, ms, planned)| {
            format!(
                "{of} : {planned:.1} ms au plus grossier, pour une limite de {ms} ms. Moins d'objets, ou des objets moins fins, pour y tenir"
            )
        })
        .collect();
    let stages = world.get_resource::<TickProfile>().map(|p| {
        let hot = p.hottest(STAGES);
        let line = |s: &se_core::StageStats| json!({ "name": s.name, "ms": s.mean_ms });
        hot.iter().map(line).collect::<Vec<_>>()
    });
    json!({
        "settings": detail.settings(),
        "pools": report.pools,
        "systems": report.systems,
        "others": detail.others(),
        "tick_stages": stages.unwrap_or_default(),
        "eased": if eased.is_empty() {
            json!("rien : toute erreur tient sous un pixel ou sous son seuil physique")
        } else {
            json!(eased)
        },
        "missed": missed,
    })
}

/// Applique tout de suite les réglages de la scène, sans attendre le prochain tick, puis décrit le
/// partage qu'ils donnent ([`describe`]). Les demandes sont celles du dernier calcul.
pub fn settle(world: &mut World) -> Value {
    let settings = world
        .query::<&DetailSettings>()
        .iter(world)
        .next()
        .cloned()
        .unwrap_or_default();
    with_detail(world, |_, detail| {
        detail.set_settings(settings);
        for pool in Pool::ALL {
            detail.plan(pool, 0.0);
        }
    });
    describe(world)
}

/// Lance `run` avec le socle sorti du monde ; rien si le moteur ne l'a pas.
pub fn with_detail<R>(
    world: &mut World,
    run: impl FnOnce(&mut World, &mut Detail) -> R,
) -> Option<R> {
    world
        .contains_resource::<Detail>()
        .then(|| world.resource_scope(|world, mut detail: Mut<Detail>| run(world, &mut detail)))
}
