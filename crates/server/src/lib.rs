//! Serveur de jeu SimpleEngine (bibliothèque partagée par le binaire et ses tests).
//!
//! [`GameServer`] réunit le moteur (logique à pas fixe, physique), le réseau
//! ([`se_net::NetServer`]), les mesures ([`ServerMetrics`]) et, en option, le serveur MCP
//! avec les outils propres au serveur (`list_players`, `server_metrics`, `spawn_bots`,
//! `kick_bots`) en plus de ceux du moteur, et les ressources de la phase 11.

#[macro_use]
pub mod say;

pub mod actions;
pub mod admin;
pub mod building;
pub mod cluster;
mod dropped;
pub mod endurance;
pub mod helm;
mod in_hand;
pub mod keep;
pub mod lobby;
pub mod mcp;
pub mod metrics;
mod model_size;
pub mod mods;
pub mod persistence;
pub mod phone;
pub mod player_state;
pub mod resources;
mod roster;
pub mod script_net;
pub mod script_players;
pub mod shard_tools;
pub mod shown;
pub mod shutdown;
pub mod smoothing;
pub mod social;
pub mod walking;
pub mod world_sounds;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use se_combat::{Combat, CombatConfig};
use se_core::Engine;
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::query::{With, Without};
use se_ecs::world::World;
use se_net::{
    NetServer, Player, Replicated, ReplicationRegistry, ServerConfig, ServerEvent, WORLD_SAVE_FILE,
    load_world_snapshot, save_world_snapshot,
};
use se_resources::ResourceManager;

pub use admin::{AdminSetup, ServerAdmin};
pub use building::{BuildingMetrics, BuildingState, WorldPersistence};
pub use mcp::{ServerMcp, server_tool_defs};
pub use metrics::{ServerMetrics, TickMetrics};
pub use persistence::{PersistMetrics, Persistence};

/// Ticks joués par [`GameServer::settle`] : le vent attend que la physique ait lu la scène.
const SETTLE_TICKS: usize = 2;

/// Options de démarrage de [`GameServer::with_setup`].
#[derive(Default)]
pub struct ServerSetup<'a> {
    /// Dossier de ressources (phase 11) : scripts serveur exécutés ici, paquets client
    /// envoyés aux joueurs.
    pub resources: Option<&'a Path>,
    /// Dossier de sauvegarde (phase 13) : si un instantané du monde s'y trouve, il
    /// remplace la scène de la configuration ([`GameServer::restored`]).
    pub restore: Option<&'a Path>,
    /// Sauvegarde des joueurs (phase 10) : positions écrites par lots et à la
    /// déconnexion, relues quand un client revient avec son jeton.
    pub persistence: Option<Persistence>,
    /// Dossier du journal local des joueurs (phase 142), avec `persistence` : leurs
    /// changements survivent à un serveur tué et à une base coupée.
    pub journal: Option<&'a Path>,
    /// Administration (phase 39) : `admin.toml`, sanctions, console web.
    pub admin: AdminSetup,
    /// Sauvegarde du monde modifiable (phase 29) : constructions, meubles, sol, plantes,
    /// arbres, propriétés écrits par lots et à l'arrêt, rechargés au démarrage.
    pub world_persistence: Option<WorldPersistence>,
}

/// Moteur + réseau + mesures (+ MCP).
pub struct GameServer {
    /// Moteur (monde ECS, logique à pas fixe).
    pub engine: Engine,
    /// Réseau.
    pub net: NetServer,
    /// Mesures des ticks.
    pub ticks: TickMetrics,
    /// Serveur MCP, s'il est démarré.
    pub mcp: Option<ServerMcp>,
    /// Vrai si le serveur a été lancé avec un dossier de ressources (phase 11). Le
    /// `ResourceManager` vit dans le monde (ressource non-`Send`) pour que les outils MCP
    /// `list_resources` / `restart_resource` le trouvent comme dans l'éditeur.
    pub resources: bool,
    /// Vrai si le monde vient d'un instantané sauvegardé (et non de la scène).
    pub restored: bool,
    /// Sauvegarde des joueurs (phase 10), si elle est branchée.
    pub persistence: Option<Persistence>,
    /// Chat et voix (phase 36).
    pub social: social::Social,
    /// Joueurs présents, annoncés aux clients.
    presence: roster::Presence,
    /// Phase 34 : sharding (zone ou instance d'un cluster), s'il est branché.
    pub shard: Option<se_shard::ShardNode>,
    /// Phase 34 : durée de travail du tick en cours (logique puis réplication).
    tick_work: Duration,
    /// Combat (phase 35) : historique des positions, validation des tirs.
    pub combat: Combat,
    /// Phase 37 : battements de cœur vers le serveur maître (liste de serveurs).
    pub registrar: Option<se_lobby::Registrar>,
    /// Administration (phase 39) : rôles, sanctions, historique, alertes, console web.
    pub admin: ServerAdmin,
    /// Monde modifiable par les joueurs (phase 29) : sauvegarde et bots bâtisseurs.
    pub building: BuildingState,
    /// Phase 88 : mods imposés (publiés, vérifiés au handshake), s'il y en a.
    pub mods: Option<mods::ServerModsHost>,
    /// Phase 84 : joueurs VR (poses validées, saisies, dons, téléportations).
    pub xr: se_xr::XrServer,
    /// Dernier refus VR écrit dans la console.
    xr_logged: Option<Instant>,
    /// Allure des joueurs donnée à leurs animations.
    graph_feed: walking::GraphFeed,
    /// Phase 141 : gestes des joueurs (portes, objets) validés et confirmés.
    pub actions: se_action::ActionServer,
    /// Phase 141 : essai `action_probe` en cours.
    pub probe: Option<actions::ProbeRun>,
    /// Phase 140 : essai `net_probe` en cours.
    pub net_probe: Option<smoothing::NetProbeRun>,
    /// Phase 142 : composants gardés avec les joueurs (outil `player_save`).
    pub player_save: player_state::SharedPlayerSave,
    /// Phase 65 : ville vivante, si la scène contient un `LivingCity`.
    pub city: Option<se_living_city::CityServer>,
    /// Course du serveur, si la scène est un jeu de voiture (phase 171).
    pub race: Option<se_race::net::RaceHost>,
    /// Phase 135 : joueurs annoncés aux scripts.
    script_players: script_players::ScriptPlayers,
    /// Phase 130 : sons du monde déjà envoyés à chaque joueur.
    world_sounds: se_audio::contact::WorldSoundSender,
    client_errors: script_net::ClientErrors,
    script_console: script_net::ScriptConsole,
    next_tick: Instant,
    last_receive: Instant,
}

/// Phase 69 : installe la navigation, les cerveaux (racine : les ressources), les mini
/// vies, les dialogues (racine : les assets, où vivent les modèles `talk/`) et
/// l'apprentissage borné réglé par la section `[brain_learning]` du `.seserver`.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_mini_ia(
    engine: &mut Engine,
    resources: &Path,
    assets: &Path,
    config: &ServerConfig,
) -> Result<()> {
    se_nav::install_nav(engine)?;
    se_brain::install_brains(engine, resources.to_path_buf())?;
    se_brain::living::install_living(engine)?;
    se_brain::talk::ecs::install_talk_engine(engine, assets)?;
    let l = &config.brain_learning;
    se_brain::online::install_online_learning(
        engine,
        se_brain::online::OnlineLearning {
            enabled: l.enabled,
            brains: l.brains.clone(),
            cpu_budget_ms: l.cpu_budget_ms,
            max_change: l.max_change,
            window_s: l.window_s,
            ..se_brain::online::OnlineLearning::default()
        },
    );
    Ok(())
}

impl GameServer {
    /// Crée le moteur (physique installée), charge la scène de la configuration (toutes
    /// ses entités sont répliquées) et ouvre le port UDP.
    ///
    /// # Errors
    /// Fréquence invalide, scène illisible, port pris.
    pub fn new(config: &ServerConfig) -> Result<Self> {
        Self::with_setup(config, ServerSetup::default())
    }

    /// Comme [`GameServer::new`], avec les options de [`ServerSetup`].
    ///
    /// # Errors
    /// Comme [`GameServer::new`], plus dossier de ressources ou sauvegarde illisible.
    pub fn with_setup(config: &ServerConfig, setup: ServerSetup<'_>) -> Result<Self> {
        let ServerSetup {
            resources,
            restore,
            persistence,
            journal,
            admin,
            world_persistence,
        } = setup;
        let mut engine = Engine::new(config.tick_rate)?;
        // Pour les systèmes qui lisent un modèle sans connaître le dossier du jeu (pièces
        // d'une voiture qui se casse).
        se_core::register_asset_root(asset_root_of(config));
        // Terrain solide (phase 114), avant la physique du même tick.
        se_terrain::install_terrain_solids(&mut engine, asset_root_of(config))?;
        // Physique calculée côté serveur (phase 15) ; enregistre aussi ses composants de scène.
        se_physics::install_physics(&mut engine, se_physics::PhysicsConfig::default())?;
        // Phase 35 : santé, armes et importance réseau dans les scènes et le MCP.
        se_combat::register_components(&mut engine.registry)?;
        // Phase 84 : avant la scène, qui peut contenir des objets à prendre (`Grabbable`).
        se_xr::register_xr_components(&mut engine.registry)?;
        // Phase 141 : portes, objets à ramasser et armes, prédits par les clients.
        se_action::register_action_components(&mut engine.registry)?;
        engine
            .registry
            .register::<se_net::NetImportance>("NetImportance")?;
        // Phase 100 : portée sonore d'une entité (couche d'intérêt « audible »).
        engine
            .registry
            .register::<se_net::NetAudible>("NetAudible")?;
        shown::register(&mut engine.registry)?;
        // Physique 3D (phase 18) : `rapier3d`, pour les scènes 3D et les avatars 3D.
        // Les liquides (phase 153) poussent les corps juste avant le pas de physique.
        se_physics::register_physics3d_components(&mut engine.registry)?;
        se_liquid::install_liquids(&mut engine);
        se_grains::install_loose_ground(&mut engine);
        // Gaz, pression et vérins (phase 156).
        se_gas::install_gas(&mut engine);
        // Phase 179 : scènes des essais de référence.
        se_trials::install(&mut engine);
        // Vent réel (phase 158) : les clients refont le même champ à partir du décor marqué.
        engine.world.insert_resource(se_wind::WindConfig {
            mark_scenery: true,
            ..se_wind::WindConfig::default()
        });
        se_wind::install_wind(&mut engine);
        // Phase 170 : vaisseaux, connus de tous même en orbite.
        engine.world.insert_resource(se_space::SpaceRules {
            solo: true,
            share: Some(share_ship),
        });
        se_space::install_space(&mut engine)?;
        se_heat::install_heat(&mut engine);
        se_electric::install_electricity(&mut engine);
        se_destruction::register_destruction_components(&mut engine.registry)?;
        // Phase 119 : la casse et les corps mous entourent le pas de physique.
        se_destruction::install_physics_with_destruction(
            &mut engine,
            se_physics::Physics3dConfig::default(),
        );
        // Phase 205 : cordes, câbles, chaînes et ponts suspendus, autour du même pas.
        se_rope::install_ropes(&mut engine);
        // Phase 206 : rouille, poussière, boue et rayures, d'après ce que les objets vivent.
        se_wear::install_wear(&mut engine);
        // Phase 177 : créatures qui marchent, pilotées pendant le pas de physique.
        se_creature::install_creatures(&mut engine, asset_root_of(config))?;
        // Phase 209 : machines, avant les cordes et la physique qu'elles entraînent.
        se_machine::install_machines(&mut engine);
        // Phase 201 : mains qui saisissent, juste avant le pas de physique.
        se_hands::install_hands(&mut engine, se_hands::BuiltinShapes(se_mcp::builtin_shape))?;
        // Monde modifiable (phase 29) : composants connus avant de relire un instantané.
        se_building::register_building_components(&mut engine.registry)?;
        // Gameplay prêt à l'emploi (phases 48+), avant l'hôte de scripts.
        let data_root =
            resources.map_or_else(|| PathBuf::from("assets/resources"), Path::to_path_buf);
        for e in se_gameplay::install(
            &mut engine,
            se_gameplay::GameplayConfig::new(data_root.clone()),
        )? {
            say!("données de gameplay : {e}");
        }
        // Matériaux réels (phase 152) : `material.*` et les `.semat` du projet.
        if let Err(e) = se_script::install_matter(&mut engine.world, &asset_root_of(config)) {
            say!("matériaux du projet : {e}");
        }
        // Phase 69 : mini IA (cerveaux sur le navmesh, mini vies, dialogues, apprentissage
        // borné), avant les ressources pour que leurs scripts aient `living.*` et `talk.*`.
        install_mini_ia(&mut engine, &data_root, &asset_root_of(config), config)?;
        // Phase 136 : physique, navigation et réseau dans les scripts.
        se_script_api::install(&mut engine)?;
        engine.world.insert_resource(se_script_api::NetRole::Server);
        engine
            .world
            .insert_resource(se_trail::TrailLibrary::new(&asset_root_of(config)));
        if let Some(dir) = resources {
            let manager = resources::start_resources(&mut engine, dir, &asset_root_of(config))?;
            engine.world.insert_non_send(manager);
        } else {
            resources::start_scene_scripts(&mut engine, &asset_root_of(config))?;
        }
        let resources = resources.is_some();
        // Animation avancée (phase 31) : interactions à deux décidées ici, graphes, émotes.
        se_anim::install_anim(&mut engine, asset_root_of(config), true)?;
        // Phase 141 : les tirs sont jugés sur la pose animée du modèle. Une forme intégrée
        // (`@cube`…) n'a ni fichier ni os : le corps droit est le bon.
        if let Some(model) = &config.player_model
            && !model.starts_with('@')
            && let Err(e) = engine
                .world
                .resource::<se_anim::AnimAssets>()
                .skeleton(model)
        {
            eprintln!(
                "attention : modèle des joueurs « {model} » illisible au serveur ({e}) ; les tirs seront jugés sur un corps droit"
            );
        }
        // Sol réel (boîtes `Collider3d`) pour l'IK, le ragdoll et le ragdoll actif (phase 33 bis).
        engine
            .world
            .insert_resource(se_anim::GroundProvider(se_physics::ground_height_3d));
        // Phase 125 : déplacement porté par les clips arrêté par les murs, coups qui blessent.
        engine
            .world
            .insert_resource(se_anim::RootMotionRule(se_physics::stop_at_walls));
        se_combat::install_melee(&mut engine)?;
        // Ville vivante (phase 65) : composants connus avant la scène et l'instantané.
        se_living_city::install_server(&mut engine)?;
        // Véhicules et montures (phase 30) : pas fixe serveur, réplication du composant
        // `Vehicle`, conduite par les entrées des joueurs (crochet de contrôle).
        se_vehicle::install_server(&mut engine)?;
        // Jeux de voiture (phase 171) : composants connus avant la scène, règles de course.
        se_race::install(&mut engine)?;
        // `Data` porte l'inventaire et l'état de jeu des scripts : l'administration
        // (rollback) et l'anti-triche le lisent même sans ressources, et
        // une scène ou un instantané peut en contenir.
        if !engine.registry.contains("Data") {
            se_script::register_script_component(&mut engine.registry)?;
        }
        se_script::share_registry(&mut engine.world, &engine.registry);
        let mut restored = false;
        if let Some(dir) = restore {
            let count = load_world_snapshot(&mut engine.world, &engine.registry, dir)?;
            if let Some(count) = count {
                say!(
                    "monde restauré depuis « {} » : {count} entités répliquées",
                    dir.join(WORLD_SAVE_FILE).display()
                );
                restored = true;
            }
        }
        if let Some(scene) = config.scene.as_ref().filter(|_| !restored) {
            let count = load_replicated_scene(&mut engine, scene)?;
            say!("scène « {} » : {count} entités répliquées", scene.display());
        }
        let admin = ServerAdmin::start(&admin, &config.name)?;
        // Monde modifiable (phase 29) : installé, rechargé depuis la base (qui fait foi).
        let building = BuildingState::start(&mut engine, world_persistence, &scene_name(config))?;
        let mut replication = ReplicationRegistry::base();
        replication.add("Health", &engine.registry)?;
        // Phase 31 : animation avancée décidée par le serveur (phase 79 : Allure).
        for name in [
            "AnimGraph",
            "Emote",
            "Interaction",
            "Ragdoll",
            "ActiveRagdoll",
            "Flesh",
            "BodyStudy",
            "Allure",
        ] {
            replication.add(name, &engine.registry)?;
        }
        // Phase 154 : chaleur visible et jets d'eau (feux et explosions : `SHOWN`) ; le calcul
        // reste au serveur.
        for name in ["Heat", "Spray"] {
            replication.add(name, &engine.registry)?;
        }
        // Phase 155 : mesures de chaque appareil ; les circuits ne se calculent qu'ici.
        for name in se_electric::REPLICATED {
            replication.add(name, &engine.registry)?;
        }
        se_vehicle::add_replication(&mut replication, &engine.registry)?;
        // Phase 115 : obstacles et terrain, pour que la prédiction des clients s'y heurte.
        for name in [
            "Collider3d",
            "Collider",
            "Climbable",
            se_terrain::TERRAIN_COMPONENT,
        ] {
            replication.add(name, &engine.registry)?;
        }
        // Phase 119 : objets cassables, brisés et mous ; leurs poses voyagent à part.
        for name in se_destruction::REPLICATED {
            replication.add(name, &engine.registry)?;
        }
        // Phase 162 : végétation vivante et glace des lacs (l'eau est dans `SHOWN`).
        for name in ["Planting", "PlantView", "WildfireView", "IceCover"] {
            replication.add(name, &engine.registry)?;
        }
        // Phase 158 : de quoi refaire le même vent chez chaque client.
        for name in se_space::REPLICATED {
            replication.add(name, &engine.registry)?;
        }
        // Les clients placent un vaisseau d'après sa trajectoire : en retard, il resterait au sol
        // puis sauterait de plusieurs mètres au décollage.
        replication.add_prompt("SpaceTrack", &engine.registry)?;
        for name in ["WindBlocker", "WindCloth", "WindSource"] {
            replication.add(name, &engine.registry)?;
        }
        // Phase 84 : joueurs VR (tête et mains) et objets tenus, décidés par le serveur.
        for name in se_xr::XR_REPLICATED {
            replication.add(name, &engine.registry)?;
        }
        for name in se_action::ACTION_REPLICATED {
            replication.add(name, &engine.registry)?;
        }
        for name in shown::SHOWN {
            replication.add(name, &engine.registry)?;
        }
        // En dernier : la taille des entités est celle de la fin du tick.
        engine
            .world
            .insert_resource(model_size::ModelSizes::new(asset_root_of(config)));
        engine.add_fixed_systems(shown::update_reach);
        engine.add_fixed_systems(walking::give_stride);
        // Phase 65 : la scène (ou l'instantané) contient un `LivingCity` → ville habitée.
        let city = se_living_city::populate_from_scene(&mut engine)?;
        let mut config = config.clone();
        if let Some(city) = &city {
            city.configure(&mut config);
            say!(
                "ville vivante : {} bâtiments, {} commerces, {} piétons, {} voitures, {} à conduire",
                city.plan.city.buildings.len(),
                city.plan.shops.len(),
                city.walkers,
                city.cars,
                city.plan.parked.len()
            );
        }
        // Phase 171 : la scène est un jeu de voiture → course tenue par le serveur.
        let race = se_race::net::RaceHost::from_scene(&mut engine)?;
        if let Some(race) = &race {
            race.configure(&mut config);
        }
        let mut net = NetServer::bind(&config, replication)?;
        if restored {
            net.resume_at(engine.tick_count());
        }
        // Phase 115 : joueurs et bots marchent dans le monde physique, avec la règle que les
        // clients rejouent. Le décor est posé avant la première arrivée.
        let walk = se_walk::WalkConfig::from_section(config.character.as_ref(), config.is_3d())
            .map_err(|e| anyhow::anyhow!("configuration du serveur : {e}"))?;
        net.set_walker(Some(Box::new(se_walk::ServerCharacters::new(walk))));
        se_terrain::terrain_solids_system(&mut engine.world);
        net.set_control_hook(Box::new(helm::ShipControlHook(
            se_vehicle::VehicleControlHook,
        )));
        if let Some(race) = &race {
            race.attach(&mut net);
        }
        net.set_join_filter(admin.join_filter());
        net.assign_net_ids(&mut engine.world);
        se_net::add_session_hooks(&mut engine.world);
        if let Some(p) = &persistence {
            if let Some(dir) = journal {
                let recovered = p.open_journal(dir)?;
                if recovered > 0 {
                    say!("journal des joueurs : {recovered} joueur(s) repris, pas encore en base");
                }
            }
            net.set_session_loader(p.loader());
        }
        // Phase 142 : inventaire, argent et progression suivent la session du joueur.
        player_state::check(&config.player_save, &engine.registry)
            .map_err(|e| anyhow::anyhow!("[player_save] : {e}"))?;
        let player_save = player_state::SharedPlayerSave::new(config.player_save.clone().into());
        // Ce qui appartient à un joueur le désigne par son identifiant, qu'il retrouve à son
        // retour.
        engine.world.init_resource::<se_net::WorldIds>();
        net.set_state_keeper(Box::new(player_state::AvatarState::new(
            engine.registry.clone(),
            player_save.clone(),
            config.respawn_mode == se_net::RespawnMode::LastPosition,
        )));
        let mut combat = Combat::new(CombatConfig::new(config.tick_rate));
        // Phase 140 : un tireur est jugé sur ce qu'il a vu, retard d'affichage compris.
        combat.config.max_rewind_ms = smoothing::max_rewind_ms(&config.smoothing);
        // Phase 141 : la pose jugée est celle que les joueurs voient.
        combat.avatar_clips = Some([config.walk_clip.clone(), config.idle_clip.clone()]);
        let now = Instant::now();
        Ok(Self {
            engine,
            net,
            ticks: TickMetrics::new(config.tick_rate),
            mcp: None,
            resources,
            restored,
            persistence,
            social: social::Social::new(config.tick_rate),
            presence: roster::Presence::default(),
            shard: None,
            tick_work: Duration::ZERO,
            combat,
            registrar: None,
            admin,
            building,
            mods: None,
            xr: se_xr::XrServer::default(),
            xr_logged: None,
            graph_feed: walking::GraphFeed::default(),
            actions: se_action::ActionServer::default(),
            probe: None,
            net_probe: None,
            player_save,
            city,
            race,
            script_players: script_players::ScriptPlayers::default(),
            world_sounds: se_audio::contact::WorldSoundSender::default(),
            client_errors: script_net::ClientErrors::default(),
            script_console: script_net::ScriptConsole::default(),
            next_tick: now,
            last_receive: now,
        })
    }

    /// Finit le chargement avant d'accueillir les joueurs : au premier tick la physique lit la
    /// scène et les gravats se découpent, au deuxième le vent calcule sa carte d'abri. Le monde
    /// avance de ces deux ticks, comme il l'aurait fait en attendant le premier joueur.
    pub fn settle(&mut self) {
        for _ in 0..SETTLE_TICKS {
            self.tick();
        }
        self.ticks = TickMetrics::new(1.0 / self.engine.step().as_secs_f64());
        self.last_receive = Instant::now();
        self.next_tick = self.last_receive + self.engine.step();
    }

    /// Un tick logique complet : entrées, logique, réplication. Mesuré.
    pub fn tick(&mut self) {
        self.tick_simulate();
        self.tick_replicate();
    }

    /// Phase 170 : un passager voit aussi ce qui entoure son vaisseau.
    fn look_out_of_ships(&mut self) {
        let world = &mut self.engine.world;
        for viewer in self.net.viewers_info() {
            let outside = se_space::ship_of(world, viewer.entity)
                .and_then(|(ship, _)| Some(world.get::<se_ecs::Transform3d>(ship)?.position()));
            let Ok(mut player) = world.get_entity_mut(viewer.entity) else {
                continue;
            };
            match outside {
                Some(at) => {
                    player.insert(se_net::AlsoSees(at));
                }
                None => {
                    player.remove::<se_net::AlsoSees>();
                }
            }
        }
    }

    /// Arrivée d'une téléportation VR (phase 84) : sur le sol du serveur, sans alerter
    /// l'anti-triche.
    fn land_teleport(&mut self, player: u32, from: glam::Vec3, to: glam::Vec3) {
        let Some(viewer) = self
            .net
            .viewers_info()
            .into_iter()
            .find(|v| v.net_id == player)
        else {
            return;
        };
        let world = &self.engine.world;
        let below = world
            .get_resource::<se_physics::Physics3d>()
            .and_then(|p| {
                let filter = se_physics::QueryFilter3d::solid_ground();
                p.ground_below(to + glam::Vec3::Y * 0.5, 4000.0, &filter)
            })
            .map(|hit| hit.point.y);
        let height =
            below.unwrap_or_else(|| se_vehicle::world_ground(world).ground.height(to.x, to.z));
        if let Some(mut transform) = self
            .engine
            .world
            .get_mut::<se_ecs::Transform3d>(viewer.entity)
        {
            transform.translation.y = height;
        }
        self.admin
            .guard
            .displace(&viewer.name, (to.x - from.x, from.z - to.z));
    }

    /// Première moitié du tick : entrées, logique, puis (phase 34) transferts aux
    /// frontières et fantômes envoyés aux shards voisins.
    pub fn tick_simulate(&mut self) {
        let begin = Instant::now();
        // Phase 63 : chaque tick est une « image » du profileur (outils MCP profile_*).
        let profiler = self
            .engine
            .world
            .get_resource_or_insert_with(se_debug::ProfilerHandle::default)
            .clone();
        profiler.begin_frame();
        let step = self.engine.step().as_secs_f32();
        {
            let _s = profiler.scope("entrées");
            se_action::ActionServer::hold_dead_players(&mut self.engine.world);
            self.net.apply_inputs(&mut self.engine.world, step);
            self.graph_feed.run(&mut self.engine.world, step);
            se_action::ActionServer::free_dead_hands(&mut self.engine.world, &mut self.xr);
            // Avant de placer les objets portés : celui qu'une main va chercher reste où il est.
            in_hand::follow(&mut self.engine.world);
            self.xr.tick(&mut self.net, &mut self.engine.world);
            for event in self.xr.drain_events() {
                match event {
                    se_xr::XrEvent::Teleported { player, from, to } => {
                        self.land_teleport(player, from, to);
                    }
                    se_xr::XrEvent::Rejected { player, reason } => {
                        // Une ligne par seconde au plus : un client modifié remplirait le
                        // disque.
                        if self
                            .xr_logged
                            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
                        {
                            self.xr_logged = Some(Instant::now());
                            let reason: String = reason.chars().take(200).collect();
                            eprintln!("VR : joueur {player} : {reason}");
                        }
                    }
                    se_xr::XrEvent::Released { object, .. }
                        if !in_hand::holds(&self.engine.world, object) =>
                    {
                        dropped::let_go(&mut self.engine.world, object);
                    }
                    _ => {}
                }
            }
            in_hand::follow(&mut self.engine.world);
            dropped::fall(&mut self.engine.world, step);
            equip_3d_avatars(&mut self.engine.world);
            // Aussi sans scripts : les zones, les PNJ et les pas reconnaissent les joueurs.
            self.script_players
                .update(&mut self.engine.world, &self.engine.registry);
            if self
                .engine
                .world
                .contains_non_send::<se_script::ScriptHost>()
            {
                script_net::receive(&mut self.net, &mut self.engine.world);
            }
            self.client_errors
                .receive(&mut self.net, &mut self.engine.world);
        }
        {
            let _s = profiler.scope("logique");
            self.net.begin_logic(&self.engine.world);
            self.building.act(&mut self.engine);
            // Phase 170 : le temps ne s'accélère que pour un joueur seul.
            let alone = self.net.viewers_info().len() <= 1;
            if let Some(mut rules) = self.engine.world.get_resource_mut::<se_space::SpaceRules>() {
                rules.solo = alone;
            }
            self.look_out_of_ships();
            self.engine.tick();
            self.net.end_logic(&self.engine.world);
            for fault in self.engine.take_new_faults() {
                eprintln!("{fault}");
                se_debug::crash::note(fault.to_string());
            }
        }
        building::mark_replicated(&mut self.engine.world);
        se_destruction::stream::mark_replicated(&mut self.engine.world);
        actions::mark_replicated(&mut self.engine.world);
        actions::end_explosions(&mut self.engine.world);
        self.net.assign_net_ids(&mut self.engine.world);
        script_net::send(&mut self.net, &mut self.engine.world);
        self.script_console.print(&self.engine.world);
        if let Some(shard) = self.shard.as_mut() {
            shard.outgoing(&mut self.net, &mut self.engine.world, &self.engine.registry);
        }
        self.tick_work = begin.elapsed();
    }

    /// Seconde moitié du tick : (phase 34) messages des shards voisins, puis réplication.
    /// Mesuré (les deux moitiés, sans l'attente entre elles).
    pub fn tick_replicate(&mut self) {
        let begin = Instant::now();
        let profiler = self
            .engine
            .world
            .get_resource_or_insert_with(se_debug::ProfilerHandle::default)
            .clone();
        let scope = profiler.scope("réplication");
        if let Some(shard) = self.shard.as_mut() {
            shard.incoming(&mut self.net, &mut self.engine.world, &self.engine.registry);
        }
        self.combat.equip_players(&mut self.engine.world);
        let step = self.engine.step().as_secs_f32();
        {
            let sanctions = admin::lock(&self.admin.sanctions);
            let now = se_admin::now_unix();
            self.social
                .tick(&mut self.net, &self.engine.world, step, |name, token| {
                    sanctions.mute_of(name, token, now).is_some()
                });
        }
        // Phase 142 : un objet gagné est à l'abri avant que le joueur le voie.
        let changed = self.net.changed_sessions(&mut self.engine.world);
        if let Some(p) = &self.persistence {
            p.commit(&changed);
        }
        self.net.send(&mut self.engine.world, &self.engine.registry);
        self.net.send_tilts(&self.engine.world, |world, entity| {
            world.get::<se_vehicle::Vehicle>(entity).is_some()
        });
        world_sounds::send(
            &mut self.world_sounds,
            &mut self.net,
            &mut self.engine.world,
            step,
        );
        se_destruction::stream::send(&mut self.net, &mut self.engine.world);
        // Phase 161 : lacs, cuves et eau qui coule.
        se_liquid::stream::send(&mut self.net, &mut self.engine.world);
        // Phase 176 : ornières, trous et dunes.
        se_grains::stream::send(&mut self.net, &mut self.engine.world);
        let step = self.engine.step().as_secs_f32();
        self.net.sync_environment(&mut self.engine.world, step);
        // Positions du tick qui vient de partir : base de la compensation de lag.
        self.combat.record(self.net.tick(), &mut self.engine.world);
        self.actions
            .send_inventories(&mut self.net, &mut self.engine.world);
        self.presence.send_seats(&mut self.net, &self.engine.world);
        lobby::refresh_registration(self);
        drop(scope);
        profiler.end_frame();
        let work = std::mem::take(&mut self.tick_work) + begin.elapsed();
        self.ticks.record(work);
        if let Some(shard) = self.shard.as_mut() {
            shard.record_tick(work);
        }
    }

    /// Relève le réseau et les appels MCP ; exécute le tick s'il est dû. À appeler en boucle
    /// (≈ toutes les millisecondes). Renvoie les événements réseau.
    pub fn poll(&mut self) -> Vec<ServerEvent> {
        let now = Instant::now();
        let dt = now - self.last_receive;
        self.last_receive = now;
        self.net.receive(dt, &mut self.engine.world);
        self.actions.pump(
            &mut self.net,
            &mut self.engine.world,
            &self.engine.registry,
            &mut self.xr,
        );
        self.resolve_fire();
        if let Some(mut mcp) = self.mcp.take() {
            // Un joueur déplacé par l'IA ou l'éditeur n'a pas triché.
            self.net.begin_logic(&self.engine.world);
            mcp.pump(self);
            self.net.end_logic(&self.engine.world);
            self.mcp = Some(mcp);
        }
        // Avant le tick, qui annonce l'avatar : un joueur a sa carte avant de pouvoir marcher.
        let mut events = self.net.drain_events();
        self.greet(&events);
        if now >= self.next_tick {
            self.tick();
            let step = self.engine.step();
            self.next_tick += step;
            if now > self.next_tick + step * 5 {
                // Serveur gelé (débogueur…) : pas de rattrapage massif.
                self.next_tick = now + step;
            }
        }
        let during_tick = self.net.drain_events();
        self.greet(&during_tick);
        events.extend(during_tick);
        admin::on_events(self, &events);
        admin::maintain(self);
        admin::pump_web(self);
        self.building.queue_due(&mut self.engine);
        for line in self.presence.on_events(&mut self.net, &events) {
            self.social.chat.system(None, &line);
        }
        if let Some(city) = &self.city {
            city.pump(&mut self.net, &mut self.engine);
        }
        if let Some(race) = &mut self.race {
            race.pump(&mut self.net, &mut self.engine);
        }
        if let Some(p) = self.persistence.as_mut() {
            for session in self.net.drain_departed() {
                p.save_now(&session);
            }
            if p.queue_due() {
                p.queue(&self.net.connected_sessions(&self.engine.world));
            }
        } else {
            // Sans base, personne ne lit les départs : ne pas les accumuler.
            self.net.drain_departed();
        }
        if let Some(mut manager) = self.engine.world.remove_non_send::<ResourceManager>() {
            // Paquets préparés par un redémarrage (console ou outil MCP `restart_resource`).
            resources::broadcast_bundles(&mut self.net, &mut manager);
            for event in &events {
                if let ServerEvent::PlayerJoined { client_id, .. } = event {
                    resources::send_all_bundles(&mut self.net, &mut manager, *client_id);
                }
            }
            self.engine.world.insert_non_send(manager);
        }
        events
    }

    /// Joueurs qui arrivent : le vent, le ciel, la ville ou le circuit, dont le client a besoin
    /// pour prédire son premier pas.
    fn greet(&mut self, events: &[ServerEvent]) {
        for event in events {
            if let ServerEvent::PlayerJoined {
                client_id, net_id, ..
            } = event
            {
                self.actions.forget(*net_id);
                self.net
                    .send_environment(*client_id, &mut self.engine.world);
            }
        }
        if let Some(city) = &self.city {
            city.on_events(&mut self.net, &mut self.engine.world, events);
        }
        if let Some(race) = &self.race {
            race.on_events(&mut self.net, &mut self.engine.world, events);
        }
    }

    /// Phase 35 : valide les tirs reçus (compensation de lag) et diffuse les résultats.
    pub fn resolve_fire(&mut self) -> Vec<se_net::CombatEvent> {
        let requests = self.net.drain_fire_requests();
        let mut events = Vec::with_capacity(requests.len());
        for request in requests {
            let event = self
                .combat
                .resolve(&mut self.engine.world, &request, self.net.tick());
            // Un tir refusé ne regarde que le tireur : diffusé, il suffirait d'en envoyer des
            // milliers pour saturer la connexion des voisins.
            let refused = self
                .combat
                .recent_shots()
                .next_back()
                .is_some_and(|shot| shot.verdict.refused());
            if refused {
                self.net.answer_shooter(request.client_id, &event);
            } else {
                self.net.send_combat_event(&event);
            }
            if let Some(shot) = self.combat.recent_shots().next_back()
                && shot
                    .verdict
                    .suspicious(f64::from(self.net.tick()) - shot.render_tick)
            {
                self.actions.report(
                    request.shooter,
                    format!(
                        "tir impossible : {}",
                        event.reason.clone().unwrap_or_default()
                    ),
                );
            }
            events.push(event);
        }
        events
    }

    /// Sauvegarde tout de suite les joueurs en jeu et attend l'écriture (arrêt du serveur,
    /// mise à jour). Renvoie le nombre de joueurs écrits (0 sans persistance).
    ///
    /// # Errors
    /// Base injoignable.
    pub fn save_players(&mut self) -> Result<usize> {
        let Some(p) = self.persistence.as_ref() else {
            return Ok(0);
        };
        let sessions = self.net.connected_sessions(&self.engine.world);
        p.queue(&sessions);
        for session in self.net.drain_departed() {
            p.save_now(&session);
        }
        p.flush()?;
        Ok(sessions.len())
    }

    /// Sauvegarde tout de suite le monde modifiable et attend l'écriture (arrêt du
    /// serveur, mise à jour). Renvoie le nombre d'objets du dernier lot (0 sans base).
    ///
    /// # Errors
    /// Base injoignable.
    pub fn save_world(&mut self) -> Result<usize> {
        self.building.save_now(&mut self.engine)
    }

    /// Fin du compte à rebours d'une mise à jour du cœur (phase 13) : sauvegarde des joueurs
    /// (positions, phase 10), message « redémarrage » à tous, instantané du monde dans
    /// `save_dir`, puis fermeture des connexions et du port UDP. Le serveur est consommé :
    /// l'appelant relance ensuite le binaire avec `--restore` (ou un nouveau
    /// [`GameServer`] avec [`ServerSetup::restore`]). Les clients se reconnectent seuls
    /// avec leur jeton.
    ///
    /// # Errors
    /// Instantané du monde impossible à écrire. Un échec de la sauvegarde des joueurs
    /// n'arrête pas la mise à jour : il est rapporté dans [`UpdateShutdown::players`].
    pub fn shutdown_for_update(mut self, message: &str, save_dir: &Path) -> Result<UpdateShutdown> {
        let players = self.save_players().map_err(|e| format!("{e:#}"));
        if let Err(e) = self.save_world() {
            eprintln!("mise à jour : sauvegarde du monde modifiable impossible : {e:#}");
        }
        let notified = self.net.announce_restart(message);
        let entities =
            save_world_snapshot(&mut self.engine.world, &self.engine.registry, save_dir)?;
        // Laisse partir le message avant de fermer les connexions.
        std::thread::sleep(Duration::from_millis(100));
        self.net.shutdown();
        Ok(UpdateShutdown {
            players,
            notified,
            entities,
            snapshot: save_dir.join(WORLD_SAVE_FILE),
        })
        // `self` est libéré ici : le port UDP est rendu pour le serveur suivant.
    }

    /// Exécute une ligne de la console des ressources (`restart <ressource>`, `list`…).
    pub fn console_line(&mut self, line: &str) -> String {
        let Some(mut manager) = self.engine.world.remove_non_send::<ResourceManager>() else {
            return "aucune ressource : lancer le serveur avec --resources DOSSIER".to_owned();
        };
        let out = resources::console_line(&mut self.engine, &mut manager, line);
        self.engine.world.insert_non_send(manager);
        out
    }

    /// Temps restant avant le prochain tick.
    #[must_use]
    pub fn until_next_tick(&self) -> Duration {
        self.next_tick.saturating_duration_since(Instant::now())
    }

    /// Mesures actuelles (outil MCP `server_metrics`).
    #[must_use]
    pub fn metrics(&self) -> ServerMetrics {
        ServerMetrics::collect(self)
    }
}

/// Donne un corps `rapier3d` aux avatars 3D (joueurs et bots) qui n'en ont pas encore :
/// cinématique (déplacé par les entrées, pousse les objets dynamiques) et capsule de 1,8 m.
pub fn equip_3d_avatars(world: &mut World) {
    let mut query = world.query_filtered::<Entity, (
        With<Player>,
        With<Transform3d>,
        Without<se_physics::RigidBody3d>,
    )>();
    let new: Vec<Entity> = query.iter(world).collect();
    for entity in new {
        world.entity_mut(entity).insert((
            se_physics::RigidBody3d::new(se_physics::BodyKind::Kinematic),
            se_physics::Collider3d::new(se_physics::ColliderShape3d::Capsule {
                half_height: 0.6,
                radius: 0.3,
            })
            .in_layer(se_physics::CollisionLayer::Character)
            // La position d'un personnage est celle de ses pieds.
            .at_offset(glam::Vec3::Y * 0.9),
        ));
    }
}

/// Dossier d'assets du serveur : le dossier parent `assets` de la scène de la configuration,
/// celui qui contient son dossier `scenes/`, sinon `assets` (chemins des modèles et des
/// `.seanimgraph`).
#[must_use]
pub fn asset_root_of(config: &ServerConfig) -> std::path::PathBuf {
    let folder = config.scene.as_ref().and_then(|scene| scene.parent());
    if let Some(assets) = folder
        .into_iter()
        .flat_map(Path::ancestors)
        .find(|dir| dir.file_name().is_some_and(|n| n == "assets"))
    {
        return assets.to_path_buf();
    }
    folder
        .filter(|dir| dir.file_name().is_some_and(|n| n == "scenes"))
        .and_then(Path::parent)
        .map_or_else(|| std::path::PathBuf::from("assets"), Path::to_path_buf)
}

/// Bilan de [`GameServer::shutdown_for_update`].
#[derive(Debug)]
pub struct UpdateShutdown {
    /// Joueurs sauvegardés (0 sans persistance), ou l'erreur de la base.
    pub players: std::result::Result<usize, String>,
    /// Joueurs prévenus du redémarrage.
    pub notified: usize,
    /// Entités écrites dans l'instantané du monde (joueurs exclus).
    pub entities: usize,
    /// Chemin de l'instantané.
    pub snapshot: std::path::PathBuf,
}

/// Nom de la scène du serveur, sans son dossier : les ruines gardées en base lui appartiennent.
fn scene_name(config: &ServerConfig) -> String {
    let file = config.scene.as_ref().and_then(|s| s.file_name());
    file.map_or_else(String::new, |f| f.to_string_lossy().into_owned())
}

/// Charge `scene` et marque toutes ses entités comme répliquées.
///
/// # Errors
/// Scène illisible ou invalide.
pub fn load_replicated_scene(engine: &mut Engine, scene: &Path) -> Result<usize> {
    let count = engine
        .load_scene(scene)
        .with_context(|| format!("scène du serveur « {} »", scene.display()))?;
    let entities = se_core::scene_entities(&mut engine.world, &engine.registry);
    for entity in entities {
        engine.world.entity_mut(entity).insert(Replicated);
    }
    Ok(count)
}

/// Phase 170 : une pièce de vaisseau part vers les clients, le vaisseau lui-même même de loin.
fn share_ship(world: &mut World, entity: Entity, far: bool) {
    let Ok(mut entity) = world.get_entity_mut(entity) else {
        return;
    };
    if !entity.contains::<se_net::Replicated>() {
        entity.insert(se_net::Replicated);
    }
    if far && !entity.contains::<se_net::Everywhere>() {
        entity.insert(se_net::Everywhere);
    }
}
