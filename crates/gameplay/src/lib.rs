//! `se_gameplay` — systèmes de gameplay prêts à l'emploi (bloc M de la roadmap), utilisés par
//! les ressources officielles (`assets/resources/inventaire`…).
//!
//! Principes :
//!
//! - **L'état vit dans l'ECS** : inventaires, porte-monnaie, boutiques, fabrications… sont des
//!   composants sérialisables (scènes, sauvegardes, réplication).
//! - **Une action = une transaction** ([`Tx`]) : tout ou rien, jamais de duplication.
//! - **Une action = une fonction Luau = un outil MCP** ([`ServiceDef`]) : l'IA pilote tout
//!   avec exactement les mêmes actions que les scripts ; côté MCP, chaque action passe par
//!   `se_command` (annulable, journal IA).
//! - **Définitions en JSON** ([`GameData`]) dans les ressources, rechargées à chaud.
//!
//! Installation : `se_gameplay::install(&mut engine, GameplayConfig::new("assets/resources"))?`
//! avant de créer l'hôte de scripts.

mod api_docs;
mod craft;
mod crowd;
mod data;
mod data_services;
mod dialogue;
mod economy;
mod error;
mod events;
mod inventory;
mod life;
mod lives;
mod mmo;
mod npc;
mod progression;
mod quests;
mod rng;
mod rp;
mod seasons;
mod service;
mod survival;
mod tx;

pub use craft::{CraftJob, Crafting, CraftingStation, STATION_RANGE, craft_system, craftable};
pub use data::{
    DATA_VERSION, DataFile, GameData, ItemDef, RecipeDef, ShopDef, is_valid_id, safe_data_path,
};
pub use dialogue::{
    Action, ChoiceDef, Condition, DialogueDef, DialogueState, NodeDef, view as dialogue_view,
};
pub use economy::{
    AuditReport, EconomyLedger, Holder, MAX_COINS, Shop, ShopEntry, Wallet, add_coins, audit,
    exchange, holders, note_created, note_destroyed, reward_coins,
};
pub use error::{GameResult, GameplayError};
pub use events::{EVENT_CAPACITY, GameEvent, GameEvents};
pub use inventory::{INVENTORY_HINT, Inventory, ItemStack, give, take, transfer};
pub use life::{
    ActiveMoodlet, ActivityDef, Autonomy, InteractionDef, LifeActivity, LifeObject, LifeRng, Mood,
    MoodletDef, NEEDS, Needs, Relation, Relationships, interact, life_system,
};
pub use lives::{
    Alert, AlertDef, AlertKind, Doing, Fact, Happening, Kin, Known, LifeMemory, LifeNeeds,
    LifePlace, LivesStats, PLACE_RADIUS, PlaceKind, PlaceState, RESIDENT_BRAIN, Reported, Resident,
    Sighting, Town, TownOptions, TownPlan, Via, at_place, clear_alert, conversation, lives_system,
    plan_town, raise_alert, recollections, report,
};
pub use mmo::{
    AuctionHouse, ClassDef, Combatant, DungeonDef, DungeonInstance, EncounterDef, Listing, Monster,
    MonsterDef, Party, hold_auctions, mmo_system,
};
pub use npc::{
    BrainKind, BtNode, CmpOp, Consideration, Curve, Director, DirectorEventDef, GOAP_MAX_DEPTH,
    GoapGoal, LOD0_RANGE, LOD1_RANGE, MEMORY_CAPACITY, MemoryEntry, Npc, NpcActionDef, NpcBrainDef,
    NpcMemory, NpcObserver, NpcPlace, NpcStats, NpcVarEffect, RoutineSlot, THINK_INTERVAL,
    UtilityOption, VarCondition, director_system, eval_bt, eval_utility, npc_system, plan_goap,
    tension_of,
};
pub use progression::{
    Job, JobDef, SkillDef, SkillProgress, SkillReq, Skills, add_xp, check_skill, job_system,
    join_job,
};
pub use quests::{
    ActiveQuest, ObjectiveDef, ObjectiveKind, QuestCursor, QuestDef, QuestLog, Reward, XpReward,
    accept as accept_quest, check_available, complete as complete_quest, quest_system,
};
pub use rng::Rng;
pub use rp::{
    CriminalRecord, Dispatch, EmergencyCall, Estate, MEDIC_JOB, POLICE_JOB, Phone, PhoneMessage,
    rp_system,
};
pub use seasons::{herd_members_system, ice_collider, ice_system, season_viewers_system};
pub use service::{
    Args, Param, ServiceDef, ServiceKind, ServiceRun, call_direct, find_service,
    install_script_services, opt, req, run_direct, run_for_command, services,
};
pub use survival::{
    ConsumableDef, Creature, CreatureDef, CreatureSpawner, Crop, CropDef, DayCycle, REACH,
    ResourceNode, ResourceNodeDef, Vitals, survival_system,
};
pub use tx::{EntityIndex, GameComponent, Pending, Staged, Tx, find_entity, publish, staged};

use std::path::PathBuf;

use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use se_core::Engine;
use se_ecs::{ComponentRegistry, EcsError};

/// Copie du registre des composants, pour les systèmes qui appliquent des transactions.
#[derive(Resource, Clone, Default)]
pub struct GameplayRegistry(pub ComponentRegistry);

/// Options d'installation.
#[derive(Debug, Clone)]
pub struct GameplayConfig {
    /// Dossier des ressources : ses `<nom>/data/*.json` sont chargés.
    pub data_root: PathBuf,
}

impl GameplayConfig {
    /// Données cherchées sous `data_root`.
    pub fn new(data_root: impl Into<PathBuf>) -> Self {
        Self {
            data_root: data_root.into(),
        }
    }
}

/// Enregistre les composants de gameplay (scènes, MCP, Luau).
///
/// # Errors
/// Nom déjà enregistré.
pub fn register_gameplay_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    fn reg<T: GameComponent>(r: &mut ComponentRegistry) -> Result<(), EcsError> {
        if r.contains(T::NAME) {
            return Ok(());
        }
        r.register::<T>(T::NAME)
    }
    reg::<Inventory>(registry)?;
    reg::<Wallet>(registry)?;
    reg::<Shop>(registry)?;
    reg::<EconomyLedger>(registry)?;
    reg::<Crafting>(registry)?;
    reg::<CraftingStation>(registry)?;
    reg::<Skills>(registry)?;
    reg::<Job>(registry)?;
    reg::<QuestLog>(registry)?;
    reg::<DialogueState>(registry)?;
    reg::<Vitals>(registry)?;
    reg::<DayCycle>(registry)?;
    reg::<ResourceNode>(registry)?;
    reg::<Crop>(registry)?;
    reg::<Creature>(registry)?;
    reg::<CreatureSpawner>(registry)?;
    reg::<Estate>(registry)?;
    reg::<Phone>(registry)?;
    reg::<Dispatch>(registry)?;
    reg::<CriminalRecord>(registry)?;
    reg::<Needs>(registry)?;
    reg::<Mood>(registry)?;
    reg::<Relationships>(registry)?;
    reg::<LifeActivity>(registry)?;
    reg::<LifeObject>(registry)?;
    reg::<Autonomy>(registry)?;
    reg::<Party>(registry)?;
    reg::<Combatant>(registry)?;
    reg::<Monster>(registry)?;
    reg::<DungeonInstance>(registry)?;
    reg::<AuctionHouse>(registry)?;
    reg::<Npc>(registry)?;
    reg::<NpcPlace>(registry)?;
    reg::<NpcObserver>(registry)?;
    reg::<NpcMemory>(registry)?;
    reg::<Director>(registry)?;
    reg::<Resident>(registry)?;
    reg::<LifeMemory>(registry)?;
    reg::<LifePlace>(registry)?;
    reg::<Town>(registry)?;
    lives::link(registry);
    seasons::link(registry);
    se_nav::register_nav_components(registry)?;
    Ok(())
}

/// Installe le gameplay : composants, définitions (`<data_root>/*/data/*.json`), systèmes à
/// pas fixe et services Luau. Renvoie les erreurs de chargement des définitions (non bloquantes).
///
/// # Errors
/// Composant déjà enregistré sous un autre type.
pub fn install(
    engine: &mut Engine,
    config: GameplayConfig,
) -> Result<Vec<GameplayError>, EcsError> {
    register_gameplay_components(&mut engine.registry)?;
    se_senses::register_senses_components(&mut engine.registry)?;
    se_brain::talk::ecs::register_talk_components(&mut engine.registry)?;
    let mut data = GameData::new(config.data_root);
    let mut errors: Vec<GameplayError> = data.merge_builtin().err().into_iter().collect();
    errors.extend(data.load_all());
    engine.world.insert_resource(data);
    engine.world.init_resource::<GameEvents>();
    engine.world.init_resource::<se_nav::CrowdBodies>();
    engine.world.init_resource::<se_seasons::SeasonViewers>();
    engine
        .world
        .insert_resource(GameplayRegistry(engine.registry.clone()));
    install_script_services(&mut engine.world);
    engine
        .world
        .insert_resource(se_brain::talk::ecs::TalkMemories(conversation));
    let mut hooks = engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default);
    hooks.reset("mini vies", |world, _| {
        world.insert_resource(life::LifeRng::default());
    });
    hooks.reset("saisons", |world, _| {
        world.insert_resource(se_seasons::SeasonStats::default());
    });
    hooks.reset("vies de PNJ", |world, _| {
        world.insert_resource(lives::LivesCursor::default());
        world.insert_resource(LivesStats::default());
    });
    engine.add_fixed_systems(
        (
            craft_system,
            job_system,
            survival_system,
            rp_system,
            life_system,
            mmo_system,
            lives_system,
            npc_system,
            director_system,
            quest_system,
            crowd::crowd_players_system,
        )
            .chain(),
    );
    engine.add_fixed_systems(
        (
            seasons::season_viewers_system,
            se_seasons::seasons_system,
            seasons::ice_system,
            seasons::herd_members_system,
        )
            .chain(),
    );
    Ok(errors)
}
