//! `save.*` et `stats.*` (phase 164) : parties enregistrées et niveaux suivis par le créateur.
//!
//! [`PlayerData`] vit dans le monde. Le programme qui lance le jeu y range le dossier des
//! parties et, si le joueur est d'accord, le lien avec le créateur ; sans lui, les fonctions de
//! `stats` ne font rien. Écrire ou reprendre une partie touche tout le monde : la demande d'un
//! script est exécutée au début du tick suivant ([`step`]), jamais au milieu d'un script.

use std::path::PathBuf;

use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;
use se_command::{Signal, Signals};
use se_core::FixedStep;
use se_creator::{CreatorLink, SAVE_VERSION, SaveFile, SaveMeta, SaveStore, check_slot};
use se_ecs::ComponentRegistry;
use se_script::{GlobalScriptStates, LogLevel, ScriptHost, api};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Args, Functions};

/// Message envoyé aux scripts après la reprise d'une partie, avec les données de `save.write`.
pub const LOADED_MESSAGE: &str = "save_loaded";

/// Données du joueur sur ce PC : parties, accord et envois au créateur.
#[derive(Resource, Default)]
pub struct PlayerData {
    /// Lien avec le créateur (`None` : le jeu n'a pas de section `[creator]`).
    pub link: Option<CreatorLink>,
    /// Version du jeu, notée dans les parties.
    pub game_version: String,
    /// Nom du niveau en cours, donné par un script ou par la scène.
    pub level: String,
    /// Un script nomme les niveaux (`stats.level`) : la scène ne le fait plus.
    named: bool,
    dir: Option<PathBuf>,
    played: f64,
    data: Value,
    requests: Vec<Request>,
}

enum Request {
    Write {
        slot: String,
        title: String,
        data: Value,
    },
    Load(String),
}

impl PlayerData {
    /// Range les parties dans `dir`.
    pub fn set_dir(&mut self, dir: PathBuf) {
        self.dir = Some(dir);
    }

    /// Partie en ligne : le serveur du jeu garde les personnages, `save.*` répond une erreur.
    pub fn without_saves(&mut self) {
        self.dir = None;
    }

    /// Parties de ce PC.
    ///
    /// # Errors
    /// Aucun dossier de parties : le jeu n'a pas été lancé depuis un projet.
    pub fn saves(&self) -> Result<SaveStore, String> {
        self.dir.as_deref().map(SaveStore::new).ok_or_else(|| {
            "pas de dossier de parties ici : il existe chez le joueur, dans un jeu lancé depuis \
             un projet (.seproj) ou l'éditeur, pas sur un serveur"
                .to_owned()
        })
    }

    /// Entre dans le niveau `name`.
    pub fn enter_level(&mut self, name: &str) {
        name.clone_into(&mut self.level);
        if let Some(link) = &mut self.link {
            link.level(name);
        }
    }

    /// La scène a changé : elle donne le nom du niveau, si aucun script ne s'en charge.
    pub(crate) fn enter_scene(&mut self, path: &str) {
        if !self.named {
            let name = std::path::Path::new(path).file_stem();
            self.enter_level(&name.unwrap_or_default().to_string_lossy());
        }
    }

    /// Nouvelle partie : temps de jeu, données et demandes de la précédente oubliés.
    pub(crate) fn begin(&mut self) {
        self.played = 0.0;
        self.data = Value::Null;
        self.requests.clear();
        self.named = false;
    }

    /// Le joueur vient de répondre : la partie en cours commence à être notée s'il accepte.
    ///
    /// # Errors
    /// Choix impossible à enregistrer (il vaut un refus).
    pub fn answer(&mut self, crashes: bool, stats: bool) -> Result<(), String> {
        let Some(link) = &mut self.link else {
            return Err("ce jeu n'a pas de section [creator] : il n'envoie rien".to_owned());
        };
        link.answer(crashes, stats).map_err(|e| e.to_string())?;
        link.start_session().map_err(|e| e.to_string())?;
        link.level(&self.level);
        Ok(())
    }

    /// Demande la reprise de `slot` au début du prochain tick.
    pub fn ask_load(&mut self, slot: &str) {
        self.requests.push(Request::Load(slot.to_owned()));
    }
}

/// Enregistre la partie en cours dans `slot`. À appeler entre deux ticks.
///
/// # Errors
/// Nom refusé, dossier absent ou écriture impossible.
pub fn write_save(
    world: &mut World,
    registry: &ComponentRegistry,
    slot: &str,
    title: &str,
    data: Value,
) -> Result<SaveMeta, String> {
    let scene = se_core::world_snapshot(world, registry).map_err(|e| e.to_string())?;
    let game = crate::scene::game_state(world);
    let scripts = world
        .get_resource::<GlobalScriptStates>()
        .cloned()
        .unwrap_or_default();
    let mut player = world.get_resource_or_insert_with(PlayerData::default);
    let level = player.level.clone();
    let title = if title.trim().is_empty() {
        player.level.clone()
    } else {
        title.trim().to_owned()
    };
    let file = SaveFile {
        version: SAVE_VERSION,
        meta: SaveMeta {
            title,
            played: player.played,
            game_version: player.game_version.clone(),
            // Date et système : remplis à l'écriture.
            ..SaveMeta::default()
        },
        world: json!({ "scene": scene, "scripts": scripts, "level": level, "game": game }),
        data: data.clone(),
    };
    let meta = player
        .saves()?
        .save(slot, file)
        .map_err(|e| e.to_string())?;
    player.data = data;
    Ok(meta)
}

/// Reprend la partie `slot`. À appeler entre deux ticks. En cas d'erreur, la partie en cours
/// reste intacte.
///
/// # Errors
/// Partie absente, abîmée ou d'une version plus récente du jeu.
pub fn load_save(
    world: &mut World,
    registry: &ComponentRegistry,
    slot: &str,
) -> Result<SaveMeta, String> {
    let file = world
        .get_resource_or_insert_with(PlayerData::default)
        .saves()?
        .load(slot)
        .map_err(|e| e.to_string())?;
    let origin = format!("partie « {slot} »");
    let scene = file.world["scene"].to_string();
    se_core::restore_scene_str(world, registry, &scene, &origin).map_err(|e| e.to_string())?;
    se_command::assign_ids(world, registry);
    resume(world, &file, &origin)?;
    Ok(file.meta)
}

/// Remet l'état des scripts, le temps de jeu et les données de `file`, dont la scène vient
/// d'être chargée, puis prévient les scripts.
///
/// # Errors
/// État des scripts illisible.
pub fn resume(world: &mut World, file: &SaveFile, origin: &str) -> Result<(), String> {
    let scripts = GlobalScriptStates::deserialize(&file.world["scripts"])
        .map_err(|e| format!("{origin} : état des scripts illisible : {e}"))?;
    world.insert_resource(scripts);
    let mut player = world.get_resource_or_insert_with(PlayerData::default);
    player.played = file.meta.played;
    player.data = file.data.clone();
    if let Some(level) = file.world["level"].as_str()
        && level != player.level
    {
        player.enter_level(level);
    }
    crate::scene::resume_game(world, &file.world["game"])
        .map_err(|e| format!("{origin} : état du jeu illisible : {e}"))?;
    // La partie reprend : ni menu principal ni pause ne restent devant elle.
    if let Some(mut flow) = world.get_non_send_mut::<se_ui::UiFlow>() {
        flow.close_menus();
    }
    world
        .get_resource_or_insert_with(Signals::default)
        .push(Signal::Message {
            name: LOADED_MESSAGE.to_owned(),
            data: file.data.clone(),
            from: None,
            to: None,
        });
    Ok(())
}

/// Compte le temps de jeu et exécute les demandes des scripts.
pub(crate) fn step(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.0, |s| s.0);
    if let Some(mut player) = world.get_resource_mut::<PlayerData>() {
        player.played += f64::from(dt);
    }
    run_requests(world);
}

/// Exécute les demandes des scripts, même en pause. Une erreur va dans la console.
pub(crate) fn run_requests(world: &mut World) {
    let Some(mut player) = world.get_resource_mut::<PlayerData>() else {
        return;
    };
    if player.requests.is_empty() {
        return;
    }
    let requests = std::mem::take(&mut player.requests);
    let Some(registry) = world
        .get_non_send::<ScriptHost>()
        .map(|h| h.registry().clone())
    else {
        return;
    };
    for request in requests {
        let result = match request {
            Request::Write { slot, title, data } => {
                write_save(world, &registry, &slot, &title, data)
            }
            Request::Load(slot) => load_save(world, &registry, &slot),
        };
        if let Err(e) = result
            && let Some(mut host) = world.get_non_send_mut::<ScriptHost>()
        {
            host.logs.push(LogLevel::Error, "save", None, e);
        }
    }
}

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "save",
            "write",
            &[("slot", "string"), ("title", "string?"), ("data", "any?")],
            "",
            "Enregistre la partie : toute la scène, l'état des scripts et `data`, au tick suivant. \
             L'emplacement s'écrit en minuscules, chiffres, « - » et « _ ».",
            "save.write(\"partie-1\", \"Forêt, niveau 12\", { pieces = 40 })",
        ),
        write,
    ),
    (
        api(
            "save",
            "load",
            &[("slot", "string")],
            "boolean",
            "Reprend une partie au tick suivant ; faux si l'emplacement est vide. Les scripts \
             abonnés reçoivent ensuite le message « save_loaded » avec les données de save.write.",
            "function on_start(self: EntityId)\n    message.on(\"save_loaded\", \"reprise\")\n    if not save.load(\"partie-1\") then\n        log.info(\"nouvelle partie\")\n    end\nend\nfunction reprise(self: EntityId, data: any)\n    log.info(\"partie reprise\", data)\nend",
        ),
        load,
    ),
    (
        api(
            "save",
            "list",
            &[],
            "{SaveInfo}",
            "Parties enregistrées, la plus récente d'abord.",
            "for _, partie in save.list() do\n    log.info(partie.slot, partie.title, partie.played)\nend",
        ),
        list,
    ),
    (
        api(
            "save",
            "delete",
            &[("slot", "string")],
            "boolean",
            "Efface une partie de ce PC ; faux si l'emplacement est vide. Une copie en ligne se \
             supprime depuis l'écran des parties.",
            "save.delete(\"partie-1\")",
        ),
        delete,
    ),
    (
        api(
            "save",
            "data",
            &[],
            "any",
            "Données de la dernière partie enregistrée ou reprise, ou nil.",
            "function on_start(self: EntityId)\n    save.write(\"partie-1\", \"Forêt\", { pieces = 40 })\n    timer.after(0.5, \"relire\")\nend\nfunction relire(self: EntityId)\n    local data = save.data()\n    if data then\n        log.info(\"pièces\", data.pieces)\n    end\nend",
        ),
        data,
    ),
    (
        api(
            "stats",
            "level",
            &[("name", "string")],
            "",
            "Le joueur entre dans un niveau. Le créateur voit alors où les joueurs s'arrêtent, \
             si le joueur a accepté l'envoi. Sans appel, le niveau est le nom de la scène.",
            "stats.level(\"foret\")",
        ),
        level,
    ),
    (
        api(
            "stats",
            "level_done",
            &[],
            "",
            "Le joueur a fini le niveau en cours.",
            "stats.level(\"foret\")\nstats.level_done()",
        ),
        level_done,
    ),
];

type Out = Result<Value, String>;

fn player(world: &mut World) -> bevy_ecs::world::Mut<'_, PlayerData> {
    world.get_resource_or_insert_with(PlayerData::default)
}

fn slot<'a>(a: &'a Args<'_>) -> Result<&'a str, String> {
    let slot = a.text("slot");
    check_slot(slot).map_err(|e| e.to_string())?;
    Ok(slot)
}

fn write(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Out {
    let mut player = player(world);
    player.saves()?;
    let request = Request::Write {
        slot: slot(a)?.to_owned(),
        title: a.text("title").to_owned(),
        data: a.value("data").cloned().unwrap_or_default(),
    };
    player.requests.push(request);
    Ok(Value::Null)
}

fn load(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Out {
    let mut player = player(world);
    let slot = slot(a)?;
    let asked = |r: &Request| matches!(r, Request::Write { slot: s, .. } if s == slot);
    let found = player.requests.iter().any(asked)
        || player.saves()?.list().iter().any(|(name, _)| name == slot);
    if found {
        player.ask_load(slot);
    }
    Ok(json!(found))
}

fn list(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Out {
    let saves = player(world).saves()?.list();
    Ok(saves
        .into_iter()
        .map(|(slot, m)| {
            json!({ "slot": slot, "title": m.title, "saved_at": m.saved_at, "played": m.played })
        })
        .collect())
}

fn delete(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Out {
    let saves = player(world).saves()?;
    let slot = slot(a)?;
    if !saves.list().iter().any(|(name, _)| name == slot) {
        return Ok(json!(false));
    }
    saves.delete(slot, None).map_err(|e| e.to_string())?;
    Ok(json!(true))
}

fn data(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Out {
    Ok(player(world).data.clone())
}

fn level(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Out {
    let mut player = player(world);
    player.named = true;
    player.enter_level(a.text("name"));
    Ok(Value::Null)
}

fn level_done(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Out {
    if let Some(link) = &mut player(world).link {
        link.level_done();
    }
    Ok(Value::Null)
}
