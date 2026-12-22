//! Phase 164 : ce que le joueur accepte d'envoyer au créateur du jeu, et ses parties.
//!
//! Deux écrans générés, dans l'UI du jeu (`se_ui`, pas egui) :
//! - [`CONSENT_SCREEN`] : question posée au premier lancement d'un jeu qui a une section
//!   `[creator]`, tout décoché ; l'action de bouton [`PRIVACY_ACTION`] la rouvre ;
//! - [`SAVES_SCREEN`], ouvert par l'action [`SAVES_ACTION`] : reprendre ou effacer une partie,
//!   activer les sauvegardes en ligne, relier un autre PC avec un code, trancher un conflit.
//!
//! Le réseau travaille sur un autre fil : l'image ne s'arrête jamais.

use std::collections::BTreeMap;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::Result;
use bevy_ecs::world::World;
use se_build::ProjectFile;
use se_creator::{Conflict, CreatorApi, CreatorConfig, CreatorLink, Keep, SaveMeta, SlotSync};
use se_ecs::ComponentRegistry;
use se_script_api::creator::{PlayerData, load_save, write_save};
use se_ui::{FlowEvent, ScreenDoc, UiFlow, UiValue};
use serde_json::{Value, json};

/// Écran de l'accord.
pub const CONSENT_SCREEN: &str = "creator.consent";
/// Écran des parties.
pub const SAVES_SCREEN: &str = "creator.saves";
/// Action d'un bouton du jeu qui rouvre l'écran de l'accord.
pub const PRIVACY_ACTION: &str = "privacy";
/// Action d'un bouton du jeu qui ouvre l'écran des parties.
pub const SAVES_ACTION: &str = "saves";

/// Niveau noté tant que les scripts d'une partie en ligne n'en annoncent pas (`stats.level`).
pub const ONLINE_LEVEL: &str = "en ligne";

const CRASHES: &str = "creator.consent.crashes";
const STATS: &str = "creator.consent.stats";
/// Lettres d'un code de liaison (les mêmes que le serveur).
const LETTERS: &str = "ABCDEFGHJKMNPQRSTVWXYZ23456789";
const CODE_LETTERS: usize = 8;
/// Attente la plus longue en quittant : le reste part au prochain lancement.
const QUIT_WAIT: Duration = Duration::from_secs(2);

/// Ce que le fil réseau a fait.
struct Done {
    status: String,
    conflicts: Option<Vec<Conflict>>,
    code: Option<String>,
}

/// Écrans et travail en cours.
pub struct PlayerScreens {
    game: String,
    link: bool,
    api: Option<CreatorApi>,
    status: String,
    conflicts: Vec<Conflict>,
    /// Code reçu, à entrer sur l'autre PC.
    code: Option<String>,
    /// Code en cours de saisie.
    typing: Option<String>,
    /// Partie à effacer, en attente de confirmation.
    deleting: Option<String>,
    job: Option<JoinHandle<Result<Done, String>>>,
    /// La question du premier lancement a été posée (sans fenêtre).
    asked: bool,
}

/// Ouvre les données du joueur pour le projet lancé et les range dans le monde.
///
/// `user_dir` : dossier du joueur pour ce jeu. Un problème (serveur mal écrit, disque plein)
/// n'empêche pas de jouer : il est rendu dans les messages.
pub fn open(
    world: &mut World,
    project: Option<&ProjectFile>,
    user_dir: &Path,
    level: &str,
) -> (PlayerScreens, Vec<String>) {
    let mut messages = Vec::new();
    let config = project.map_or_else(CreatorConfig::default, |p| p.creator.clone());
    let version = project.map_or(String::new(), |p| p.game_version.clone());
    let crash_dir =
        se_debug::crash::installed_dir().unwrap_or_else(|| se_debug::crash::default_dir("client"));
    if !config.url.is_empty() {
        // Les rapports de plantage portent le nom du jeu : seuls les siens partent.
        se_debug::crash::set_game(&config.game, &version);
    }
    se_debug::crash::set_scene(Some(level));
    let api = (config.cloud_saves && !config.url.is_empty())
        .then(|| CreatorApi::new(&config.url, &config.game, None))
        .transpose()
        .unwrap_or_else(|e| {
            messages.push(e.to_string());
            None
        });
    let mut link = CreatorLink::open(config, user_dir, &crash_dir, &version).unwrap_or_else(|e| {
        messages.push(e.to_string());
        None
    });
    if let Some(link) = &mut link
        && let Err(e) = link.start_session()
    {
        messages.push(e.to_string());
    }
    let screens = PlayerScreens {
        game: project.map_or_else(|| "ce jeu".to_owned(), |p| p.name.clone()),
        link: link.is_some(),
        api,
        status: String::new(),
        conflicts: Vec::new(),
        code: None,
        typing: None,
        deleting: None,
        job: None,
        asked: false,
    };
    let mut player = world.get_resource_or_insert_with(PlayerData::default);
    player.link = link;
    player.game_version = version;
    player.set_dir(user_dir.join("saves"));
    player.enter_level(level);
    (screens, messages)
}

/// Comme [`open`], pour une partie en ligne : même accord, mais pas de parties enregistrées ici
/// (le serveur du jeu garde les personnages).
pub fn open_online(
    world: &mut World,
    project: &ProjectFile,
    user_dir: &Path,
) -> (PlayerScreens, Vec<String>) {
    let (mut screens, messages) = open(world, Some(project), user_dir, ONLINE_LEVEL);
    screens.api = None;
    player(world).without_saves();
    (screens, messages)
}

/// Fin du jeu : range la partie notée et laisse deux secondes à l'envoi.
pub fn close(world: &mut World) -> Result<(), String> {
    match world
        .get_resource_mut::<PlayerData>()
        .and_then(|mut p| p.link.take())
    {
        Some(mut link) => link.finish(QUIT_WAIT).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// Une image a été montrée, `seconds` après la précédente.
pub fn image_shown(world: &mut World, seconds: f32) {
    if let Some(link) = world
        .get_resource_mut::<PlayerData>()
        .as_mut()
        .and_then(|p| p.link.as_mut())
    {
        link.frame(seconds);
    }
}

/// Une erreur de script, avec son fichier et sa ligne.
pub fn script_error(world: &mut World, message: &str) {
    if let Some(link) = world
        .get_resource_mut::<PlayerData>()
        .as_mut()
        .and_then(|p| p.link.as_mut())
        && let Err(e) = link.script_error(message)
    {
        eprintln!("[créateur] {e}");
    }
}

/// Événement d'un écran de ce module, ou bouton du jeu qui en ouvre un.
fn is_mine(event: &FlowEvent) -> bool {
    match event {
        FlowEvent::Action { action, screen, .. } => {
            [CONSENT_SCREEN, SAVES_SCREEN].contains(&screen.as_str())
                || [PRIVACY_ACTION, SAVES_ACTION].contains(&action.as_str())
        }
        FlowEvent::Changed { key, .. } => key.starts_with(CONSENT_SCREEN),
        _ => false,
    }
}

impl PlayerScreens {
    /// `true` si la question n'a jamais été posée : l'écran doit s'ouvrir.
    #[must_use]
    pub fn must_ask(&self, world: &World) -> bool {
        self.link
            && world
                .get_resource::<PlayerData>()
                .and_then(|p| p.link.as_ref())
                .is_some_and(|l| !l.consent().asked)
    }

    /// Ouvre l'écran de l'accord.
    ///
    /// # Errors
    /// Pas d'interface.
    pub fn ask(&self, world: &mut World) -> Result<()> {
        let doc = if self.link {
            consent_screen(&self.game, world.get_resource::<PlayerData>())?
        } else {
            let children = [
                json!({ "type": "text", "text": "Vie privée", "size": 28.0 }),
                json!({ "type": "text", "text": "Ce jeu n'envoie rien à son créateur.",
                        "size": 15.0, "color": "text_muted", "wrap": true }),
                button("back", "Retour", "secondary"),
            ];
            screen(CONSENT_SCREEN, None, 720, &children)?
        };
        with_flow(world, |flow| {
            flow.insert(doc)?;
            if !flow.stack().iter().any(|s| s == CONSENT_SCREEN) {
                flow.open(CONSENT_SCREEN)?;
            }
            Ok(())
        })
    }

    /// Traite ce que le joueur a fait et la fin des travaux réseau. À appeler à chaque image.
    /// Rend les lignes à écrire dans la console.
    pub fn frame(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        events: &[FlowEvent],
    ) -> Vec<String> {
        let mut out = Vec::new();
        if self.job.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(job) = self.job.take()
        {
            self.finish_job(job);
            out.extend(
                self.refresh(world)
                    .err()
                    .map(|e| format!("parties : {e:#}")),
            );
        }
        for event in events {
            let FlowEvent::Action { action, screen, .. } = event else {
                continue;
            };
            let result = match action.as_str() {
                PRIVACY_ACTION => self.ask(world),
                SAVES_ACTION => self.open_saves(world),
                // Échap sur l'écran seul : fermé sans réponse, donc rien n'est envoyé.
                "back" if screen == CONSENT_SCREEN || screen == SAVES_SCREEN => {
                    with_flow(world, |flow| {
                        flow.close(screen);
                        Ok(())
                    })
                }
                a => match a.strip_prefix("creator.") {
                    Some(rest) => self.apply(world, registry, rest),
                    None => continue,
                },
            };
            out.extend(result.err().map(|e| format!("données du joueur : {e:#}")));
        }
        out
    }

    /// Sans fenêtre : pose la question, traite les clics faits par une IA (`ui_click`). Les
    /// événements des autres écrans restent dans la file.
    pub fn headless_ui(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        assets: &Path,
    ) -> Vec<String> {
        let mut out = Vec::new();
        if !self.asked {
            self.asked = true;
            if self.must_ask(world) {
                if world.get_non_send::<UiFlow>().is_none() {
                    out.extend(crate::game_ui::insert_flow(world, assets, None).1);
                }
                out.extend(self.ask(world).err().map(|e| format!("{e:#}")));
            }
        }
        let events = world
            .get_non_send_mut::<UiFlow>()
            .map(|mut flow| flow.take_events())
            .unwrap_or_default();
        let (mine, others): (Vec<_>, Vec<_>) = events.into_iter().partition(is_mine);
        if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
            flow.push_events(others);
        }
        out.extend(self.frame(world, registry, &mine));
        out
    }

    fn apply(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        action: &str,
    ) -> Result<()> {
        let (verb, arg) = action.split_once(':').unwrap_or((action, ""));
        match verb {
            "answer" => {
                let send = arg == "send";
                let on = |flow: &UiFlow, key: &str| {
                    send && matches!(flow.value(key), Ok(UiValue::Bool(true)))
                };
                let mut choice = (false, false);
                with_flow(world, |flow| {
                    choice = (on(flow, CRASHES), on(flow, STATS));
                    flow.close(CONSENT_SCREEN);
                    Ok(())
                })?;
                return player(world)
                    .answer(choice.0, choice.1)
                    .map_err(anyhow::Error::msg);
            }
            "erase" => {
                // Effacement demandé au serveur ; sans réseau, il le sera au prochain lancement.
                let result = player(world)
                    .link
                    .as_mut()
                    .map_or(Ok(()), CreatorLink::erase);
                with_flow(world, |flow| {
                    flow.close(CONSENT_SCREEN);
                    Ok(())
                })?;
                return result.map_err(anyhow::Error::from);
            }
            "save" => {
                let slot = free_slot(&saves(world)?);
                self.status = match write_save(world, registry, &slot, "", Value::Null) {
                    Ok(meta) => format!("Partie « {} » enregistrée.", title(&slot, &meta)),
                    Err(e) => e,
                };
            }
            "load" => match load_save(world, registry, arg) {
                Ok(_) => {
                    return with_flow(world, |flow| {
                        flow.close(SAVES_SCREEN);
                        Ok(())
                    });
                }
                Err(e) => self.status = e,
            },
            "delete" if self.deleting.as_deref() == Some(arg) => {
                self.deleting = None;
                let slot = arg.to_owned();
                self.online(world, "Partie effacée.", move |store, api| {
                    let api = api.filter(|_| store.is_online());
                    store.delete(&slot, api).map(|()| None)
                })?;
            }
            "delete" => self.deleting = Some(arg.to_owned()),
            "keep" => self.deleting = None,
            "cloud" => match arg {
                "on" => self.sync(world, true)?,
                "off" => self.online(
                    world,
                    "Sauvegardes en ligne arrêtées sur ce PC.",
                    |s, api| {
                        api.map_or(Ok(()), |api| s.go_offline(api, false))
                            .map(|()| None)
                    },
                )?,
                _ => self.sync(world, false)?,
            },
            "code" => {
                self.online(
                    world,
                    "Entre ce code sur l'autre PC dans les dix minutes.",
                    |s, api| api.map(|api| s.link_code(api)).transpose(),
                )?;
            }
            "type" => self.type_code(world, arg)?,
            "resolve" => {
                let (choice, slot) = arg.split_once('/').unwrap_or((arg, ""));
                let keep = match choice {
                    "local" => Keep::Local,
                    "remote" => Keep::Remote,
                    _ => Keep::Both,
                };
                let slot = slot.to_owned();
                self.conflicts.retain(|c| c.slot != slot);
                // Une version arrivée entre-temps redemande le choix : la liste le dira.
                self.run(world, move |store, api| {
                    let Some(api) = api else {
                        return Ok(None);
                    };
                    store.resolve(api, &slot, keep)?;
                    store.sync(api).map(Some)
                })?;
            }
            _ => anyhow::bail!("action « creator.{action} » inconnue"),
        }
        self.refresh(world)
    }

    /// Saisie du code, lettre par lettre : la manette suffit.
    fn type_code(&mut self, world: &mut World, key: &str) -> Result<()> {
        match key {
            "open" => self.typing = Some(String::new()),
            "close" => self.typing = None,
            "undo" => {
                if let Some(code) = &mut self.typing {
                    code.pop();
                }
            }
            letter => {
                if let Some(code) = &mut self.typing
                    && LETTERS.contains(letter)
                {
                    code.push_str(letter);
                }
            }
        }
        if self
            .typing
            .as_ref()
            .is_some_and(|c| c.len() >= CODE_LETTERS)
        {
            let code = self.typing.take().unwrap_or_default();
            self.run(world, move |store, api| {
                let Some(api) = api else {
                    return Ok(None);
                };
                store.link_with(api, &code)?;
                store.sync(api).map(Some)
            })?;
        }
        Ok(())
    }

    fn sync(&mut self, world: &mut World, start: bool) -> Result<()> {
        self.run(world, move |store, api| {
            let Some(api) = api else {
                return Ok(None);
            };
            if start {
                store.go_online(api)?;
            }
            store.sync(api).map(Some)
        })
    }

    /// Synchronisation sur le fil réseau.
    fn run(
        &mut self,
        world: &mut World,
        work: impl FnOnce(
            &se_creator::SaveStore,
            Option<&CreatorApi>,
        )
            -> Result<Option<BTreeMap<String, SlotSync>>, se_creator::CreatorError>
        + Send
        + 'static,
    ) -> Result<()> {
        self.spawn(world, move |store, api| {
            let synced = work(store, api)?;
            let conflicts: Vec<Conflict> = synced
                .iter()
                .flatten()
                .filter_map(|(_, s)| match s {
                    SlotSync::Conflict(conflict) => Some(conflict.clone()),
                    _ => None,
                })
                .collect();
            let failed = synced.iter().flatten().find_map(|(slot, s)| match s {
                SlotSync::Failed { reason } => Some((slot, reason)),
                _ => None,
            });
            Ok(Done {
                status: match (conflicts.len(), failed) {
                    (0, None) => "Parties à jour en ligne.".to_owned(),
                    (0, Some((slot, reason))) => {
                        format!("Partie « {slot} » non envoyée : {reason}")
                    }
                    (n, _) => format!("{n} partie(s) à choisir ci-dessous."),
                },
                conflicts: Some(conflicts),
                code: None,
            })
        })
    }

    /// Autre travail réseau ; `work` peut rendre un code de liaison.
    fn online(
        &mut self,
        world: &mut World,
        status: &'static str,
        work: impl FnOnce(
            &se_creator::SaveStore,
            Option<&CreatorApi>,
        ) -> Result<Option<String>, se_creator::CreatorError>
        + Send
        + 'static,
    ) -> Result<()> {
        self.spawn(world, move |store, api| {
            let code = work(store, api)?;
            Ok(Done {
                status: status.to_owned(),
                conflicts: None,
                code,
            })
        })
    }

    fn spawn(
        &mut self,
        world: &mut World,
        work: impl FnOnce(
            &se_creator::SaveStore,
            Option<&CreatorApi>,
        ) -> Result<Done, se_creator::CreatorError>
        + Send
        + 'static,
    ) -> Result<()> {
        if self.job.is_some() {
            self.status = "Encore un instant…".to_owned();
            return Ok(());
        }
        let store = saves(world)?;
        let api = self.api.clone();
        self.status = "En cours…".to_owned();
        self.job = Some(
            std::thread::Builder::new()
                .name("parties en ligne".into())
                .spawn(move || work(&store, api.as_ref()).map_err(|e| e.to_string()))?,
        );
        Ok(())
    }

    fn finish_job(&mut self, job: JoinHandle<Result<Done, String>>) {
        match job.join() {
            Ok(Ok(done)) => {
                self.status = done.status;
                self.code = done.code;
                if let Some(conflicts) = done.conflicts {
                    self.conflicts = conflicts;
                }
            }
            Ok(Err(e)) => {
                self.status = e;
                self.code = None;
            }
            Err(_) => "Le travail en ligne s'est arrêté.".clone_into(&mut self.status),
        }
    }

    /// Ouvre l'écran des parties et, si le joueur a choisi les sauvegardes en ligne, les met à
    /// jour.
    ///
    /// # Errors
    /// Pas d'interface ou pas de dossier de parties.
    pub fn open_saves(&mut self, world: &mut World) -> Result<()> {
        self.status.clear();
        self.typing = None;
        self.deleting = None;
        if self.api.is_some() && saves(world)?.is_online() {
            self.sync(world, false)?;
        }
        let doc = self.saves_screen(world)?;
        with_flow(world, |flow| {
            flow.insert(doc)?;
            if !flow.stack().iter().any(|s| s == SAVES_SCREEN) {
                flow.open(SAVES_SCREEN)?;
            }
            Ok(())
        })
    }

    fn refresh(&self, world: &mut World) -> Result<()> {
        let doc = self.saves_screen(world)?;
        with_flow(world, |flow| Ok(flow.insert(doc)?))
    }

    fn saves_screen(&self, world: &mut World) -> Result<ScreenDoc> {
        let store = saves(world)?;
        let mut rows = Vec::new();
        for c in &self.conflicts {
            rows.push(conflict_row(c));
        }
        for (slot, meta) in store.list().iter().take(6) {
            rows.push(self.save_row(slot, meta));
        }
        if rows.is_empty() {
            rows.push(
                json!({ "type": "text", "text": "Aucune partie enregistrée.",
                              "color": "text_muted" }),
            );
        }
        if let Some(code) = &self.typing {
            rows = code_keys(code);
        }
        let mut footer = vec![button("creator.save", "Enregistrer la partie", "primary")];
        if self.typing.is_some() {
            footer = vec![
                button("creator.type:undo", "Effacer une lettre", "ghost"),
                button("creator.type:close", "Annuler", "ghost"),
            ];
        } else if self.api.is_some() {
            if store.is_online() {
                footer.push(button("creator.cloud:sync", "Synchroniser", "ghost"));
                footer.push(button("creator.code", "Relier un autre PC", "ghost"));
                footer.push(button("creator.cloud:off", "Arrêter le en ligne", "ghost"));
            } else {
                footer.push(button(
                    "creator.cloud:on",
                    "Garder mes parties en ligne",
                    "ghost",
                ));
                footer.push(button("creator.type:open", "J'ai un code", "ghost"));
            }
        }
        footer.push(json!({ "type": "panel", "grow": 1.0 }));
        footer.push(button("back", "Retour", "secondary"));
        let mut children = vec![
            json!({ "type": "text", "text": "Parties", "size": 30.0 }),
            json!({ "type": "text", "id": "creator.saves.status", "text": self.status,
                    "color": "text_muted", "size": 14.0, "wrap": true }),
        ];
        if let Some(code) = &self.code {
            children.push(
                json!({ "type": "text", "id": "creator.saves.code", "text": code,
                                  "size": 34.0, "color": "accent" }),
            );
        }
        children.push(json!({ "type": "panel", "direction": "column", "gap": 8.0,
                              "children": rows }));
        children.push(json!({ "type": "panel", "direction": "row", "gap": 8.0,
                              "align": "center", "children": footer }));
        screen(SAVES_SCREEN, None, 980, &children)
    }

    fn save_row(&self, slot: &str, meta: &SaveMeta) -> Value {
        let actions = if self.deleting.as_deref() == Some(slot) {
            vec![
                button(&format!("creator.delete:{slot}"), "Oui, effacer", "danger"),
                button("creator.keep", "Garder", "ghost"),
            ]
        } else {
            vec![
                button(&format!("creator.load:{slot}"), "Reprendre", "primary"),
                button(&format!("creator.delete:{slot}"), "Effacer", "ghost"),
            ]
        };
        row(&title(slot, meta), &describe(meta), actions)
    }
}

fn player(world: &mut World) -> bevy_ecs::world::Mut<'_, PlayerData> {
    world.get_resource_or_insert_with(PlayerData::default)
}

fn saves(world: &mut World) -> Result<se_creator::SaveStore> {
    player(world).saves().map_err(anyhow::Error::msg)
}

fn with_flow(world: &mut World, f: impl FnOnce(&mut UiFlow) -> Result<()>) -> Result<()> {
    let mut flow = world
        .get_non_send_mut::<UiFlow>()
        .ok_or_else(|| anyhow::anyhow!("pas d'interface dans ce mode"))?;
    f(&mut flow)
}

/// Premier emplacement libre : `partie-1`, `partie-2`…
fn free_slot(store: &se_creator::SaveStore) -> String {
    let mut n = store.list().len() + 1;
    // Une partie illisible ici (version plus récente du jeu) n'est pas dans la liste.
    while store.is_taken(&format!("partie-{n}")) {
        n += 1;
    }
    format!("partie-{n}")
}

fn title(slot: &str, meta: &SaveMeta) -> String {
    if meta.title.is_empty() {
        slot.to_owned()
    } else {
        meta.title.clone()
    }
}

/// « il y a 5 min · 1 h 20 de jeu · windows ».
fn describe(meta: &SaveMeta) -> String {
    let ago = se_creator::now_unix().saturating_sub(meta.saved_at);
    let when = match ago {
        0..60 => "à l'instant".to_owned(),
        60..3600 => format!("il y a {} min", ago / 60),
        3600..86_400 => format!("il y a {} h", ago / 3600),
        _ => format!("il y a {} j", ago / 86_400),
    };
    let minutes = (meta.played / 60.0) as u64;
    let played = if minutes < 60 {
        format!("{minutes} min de jeu")
    } else {
        format!("{} h {:02} de jeu", minutes / 60, minutes % 60)
    };
    format!("{when} · {played} · {}", meta.device)
}

/// L'identifiant d'un bouton est son action : une IA le retrouve sans deviner.
fn button(action: &str, text: &str, variant: &str) -> Value {
    json!({ "type": "button", "id": format!("{SAVES_SCREEN}.{action}"), "text": text,
            "action": action, "variant": variant })
}

fn row(title: &str, info: &str, actions: Vec<Value>) -> Value {
    json!({ "type": "panel", "direction": "row", "gap": 12.0, "padding": 12.0,
            "align": "center", "background": "panel_header", "radius": 10.0, "children": [
        { "type": "panel", "direction": "column", "gap": 4.0, "grow": 1.0, "children": [
            { "type": "text", "text": title, "size": 18.0 },
            { "type": "text", "text": info, "size": 13.0, "color": "text_muted" }
        ] },
        { "type": "panel", "direction": "row", "gap": 6.0, "children": actions }
    ] })
}

fn conflict_row(c: &Conflict) -> Value {
    let info = format!(
        "Deux versions. Ce PC : {}. En ligne : {}.",
        describe(&c.local),
        describe(&c.remote)
    );
    let choice = |keep: &str, text: &str| {
        button(
            &format!("creator.resolve:{keep}/{}", c.slot),
            text,
            "secondary",
        )
    };
    row(
        &title(&c.slot, &c.local),
        &info,
        vec![
            choice("local", "Ce PC"),
            choice("remote", "En ligne"),
            choice("both", "Les deux"),
        ],
    )
}

fn code_keys(code: &str) -> Vec<Value> {
    let shown: String = code
        .chars()
        .chain(std::iter::repeat('·'))
        .take(CODE_LETTERS)
        .collect();
    let mut rows = vec![
        json!({ "type": "text", "id": "creator.saves.typed", "text": shown,
                                "size": 34.0 }),
    ];
    for line in LETTERS.as_bytes().chunks(10) {
        let keys: Vec<Value> = line
            .iter()
            .map(|l| {
                let l = char::from(*l).to_string();
                button(&format!("creator.type:{l}"), &l, "secondary")
            })
            .collect();
        rows.push(json!({ "type": "panel", "direction": "row", "gap": 6.0, "children": keys }));
    }
    rows
}

fn consent_screen(game: &str, player: Option<&PlayerData>) -> Result<ScreenDoc> {
    let consent = player
        .and_then(|p| p.link.as_ref())
        .map(CreatorLink::consent);
    let (asked, crashes, stats) =
        consent.map_or((false, false, false), |c| (c.asked, c.crashes, c.stats));
    let text = |t: &str, size: f32| json!({ "type": "text", "text": t, "size": size, "wrap": true, "color": "text_muted" });
    let toggle = |id: &str, label: &str, on: bool| {
        json!({ "type": "setting", "text": label,
                "control": { "type": "toggle", "id": id, "value": on } })
    };
    let answer = |id: &str, label: &str, variant: &str| {
        json!({ "type": "button", "id": format!("{CONSENT_SCREEN}.{id}"), "text": label,
                "action": format!("creator.{id}"), "variant": variant })
    };
    // Accepter et refuser ont la même taille et la même place.
    let mut buttons = vec![
        answer("answer:send", "Envoyer ce que j'ai coché", "secondary"),
        answer("answer:none", "Ne rien envoyer", "secondary"),
    ];
    if asked {
        buttons.push(answer("erase", "Effacer ce qui a été envoyé", "danger"));
    }
    let children = [
        json!({ "type": "text", "text": format!("Aider le créateur de {game} ?"), "size": 28.0,
                "wrap": true }),
        text(
            "Le créateur peut corriger et améliorer le jeu avec ces informations. Rien ne part \
             sans ton accord, et tu peux changer d'avis plus tard.",
            15.0,
        ),
        toggle(CRASHES, "Envoyer les plantages", crashes),
        text(
            "L'erreur, la version du jeu et le système. Les noms de dossiers personnels sont \
             retirés.",
            13.0,
        ),
        toggle(STATS, "Envoyer les statistiques de jeu", stats),
        text(
            "Les niveaux joués, le temps de jeu, la fluidité et le modèle de carte graphique, \
             avec un numéro tiré au hasard. Ni nom, ni adresse.",
            13.0,
        ),
        json!({ "type": "panel", "direction": "row", "gap": 8.0, "children": buttons }),
    ];
    screen(CONSENT_SCREEN, Some(CRASHES), 720, &children)
}

fn screen(name: &str, focus: Option<&str>, width: u32, children: &[Value]) -> Result<ScreenDoc> {
    let mut doc = json!({
        "version": se_ui::SEUI_VERSION,
        "name": name,
        "root": { "type": "panel", "direction": "column", "align": "center",
                  "justify": "center", "background": "#0c0d10@0.85", "children": [
            { "type": "panel", "direction": "column", "gap": 12.0, "padding": 24.0,
              "width": width, "background": "panel", "radius": 14.0, "border": "border",
              "children": children }
        ] }
    });
    if let Some(focus) = focus {
        doc["focus"] = json!(focus);
    }
    let doc: ScreenDoc = serde_json::from_value(doc)?;
    doc.validate(name)?;
    Ok(doc)
}
