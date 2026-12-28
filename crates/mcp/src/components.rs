//! Composants expliqués : à quoi ils servent, leurs champs et une valeur de départ
//! (outil `describe_component`, menu « Ajouter un composant » de l'éditeur).

use se_command::MatterLibrary;
use se_ecs::ComponentRegistry;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Composants dont on a besoin pour un premier jeu, avec leur rôle.
const USUAL: &[(&str, &str)] = &[
    ("Name", "Nom de l'entité, un simple texte."),
    (
        "Transform",
        "Place en 2D : translation [x, y] en mètres, rotation en degrés, échelle.",
    ),
    (
        "Sprite",
        "Image 2D (image des assets) ou, sans image, rectangle de couleur ; size en mètres ; layer : plan d'affichage, le plus grand passe devant (0 par défaut).",
    ),
    ("SpriteAnimation", "Animation d'un sprite (.seanim)."),
    (
        "Camera2d",
        "Vue 2D, centrée sur son Transform : height = hauteur visible en mètres.",
    ),
    ("RigidBody", "Corps physique 2D ; il lui faut un Collider."),
    ("Collider", "Forme solide 2D."),
    (
        "Transform3d",
        "Place en 3D : translation [x, y, z] en mètres, Y vers le haut.",
    ),
    (
        "Model3d",
        "Modèle 3D : un .glb des assets ou une forme fournie (@cube, @sphere, @cylindre, @plan, @arbre…).",
    ),
    ("Material3d", "Couleur et matière d'un Model3d."),
    ("Camera3d", "Vue 3D ; target = point regardé."),
    (
        "PhotoCamera",
        "Appareil photo réel d'une Camera3d : objectif, ouverture, pose, sensibilité, mise au point (plus simple : photo_camera).",
    ),
    ("DirectionalLight", "Soleil."),
    ("PointLight", "Lampe."),
    ("Environment", "Ciel, brouillard et lumière d'ambiance."),
    (
        "RigidBody3d",
        "Corps physique 3D ; il lui faut un Collider3d.",
    ),
    (
        "Collider3d",
        "Forme solide 3D : {\"box\": {\"half_extents\": [x, y, z]}}, {\"sphere\": {\"radius\": 0.5}}, {\"capsule\" ou \"cylinder\": {\"half_height\": 0.5, \"radius\": 0.5}}. density en kg/m³ : 100 si rien n'est dit, un objet creux ordinaire ; hollow : creux intérieur, de 0 (plein) à 1 (ballon).",
    ),
    (
        "CharacterController",
        "Fait marcher, sauter, grimper et nager un personnage. Pour le mener quelque part : gesture_travel.",
    ),
    (
        "Climbable",
        "On grimpe partout sur cet objet (everywhere: true, grillage) ou nulle part (false, vitrine).",
    ),
    (
        "Burden",
        "Charge sur le dos : mass (kg), volume (litres), ahead (m, négatif dans le dos). Penche, ralentit et fatigue.",
    ),
    (
        "Script",
        "Script Luau de l'entité ; path relatif au dossier scripts.",
    ),
    (
        "Data",
        "Valeurs libres du jeu (score, vies…), lues et écrites par les scripts.",
    ),
    (
        "Zone",
        "Volume invisible : on_enter et on_exit dans le script.",
    ),
    ("Health", "Points de vie."),
    (
        "Wear",
        "Rouille, poussière, boue et rayures de l'objet ; pour le vieillir, le rayer ou le nettoyer : wear_age, wear_scratch, wear_clean.",
    ),
    (
        "WearSettings",
        "Usure de toute la scène : active ou non, vitesse, air du lieu, effets sur le jeu.",
    ),
    ("UiLabel", "Texte affiché à l'écran."),
    (
        "CinePlayback",
        "Joue une cinématique .secine dès l'ouverture de la scène, aussi dans le jeu compilé ; par script : cine.play.",
    ),
    (
        "TrailPlayback",
        "Fait suivre un trajet .setrail à l'entité, aussi dans le jeu compilé ; par script : trail.play.",
    ),
    ("AudioEmitter", "Son joué depuis l'entité."),
    (
        "Horn",
        "Avertisseur calculé (klaxon, trompe, sirène de navire) ; pour le fabriquer d'une phrase : horn_sound.",
    ),
    (
        "Rope",
        "Corde, câble, chaîne, élastique ou tuyau entre deux points ; pour la poser : rope_create.",
    ),
    (
        "Pulley",
        "Poulie : une corde qui la cite dans via passe dans sa gorge.",
    ),
    (
        "SuspensionBridge",
        "Pont suspendu calculé pour sa charge ; pour le poser avec ses pylônes et son tablier : bridge_create.",
    ),
];

/// Composants gérés par le moteur pendant la partie (ou par l'arbre de la Hiérarchie) : les ajouter
/// à la main n'a pas de sens, le menu ne les propose pas.
pub const ENGINE_COMPONENTS: [&str; 66] = [
    "BlackBox",
    "Bolt",
    "Cable",
    "CameraFollow",
    "Combatant",
    "Crafting",
    "CrowdOutfit",
    "DialogueState",
    "DungeonInstance",
    "ElectricState",
    "Emote",
    "Fallen",
    "FallingSnow",
    "Fissures",
    "FlowField",
    "GasPiston",
    "Gesture",
    "GroundBed",
    "GrownTree",
    "Held",
    "Helm",
    "HelmKeys",
    "HerdMember",
    "IceCover",
    "Interaction",
    "Job",
    "JointLine",
    "LifeActivity",
    "LiquidDrops",
    "MachineMotion",
    "MachineState",
    "MachineTurn",
    "Monster",
    "NavGroup",
    "NavQueueTicket",
    "NavTrip",
    "Parent",
    "Party",
    "PlantLife",
    "PlantView",
    "Power",
    "PrefabLink",
    "RopeLine",
    "RopeState",
    "Rubble",
    "RubbleShards",
    "Seated",
    "Seats",
    "Shock",
    "SoftShape",
    "SpaceClock",
    "SpaceFlight",
    "SpacePart",
    "SpaceTrack",
    "StructureWear",
    "Terrain",
    "TerrainWear",
    "TrailRecorder",
    "Trek",
    "VehicleDamage",
    "VehicleDebris",
    "VehicleHull",
    "VehicleRigging",
    "WetFilm",
    "Wildfire",
    "WildfireView",
];

/// Masse volumique (kg/m³) d'un objet dont on n'a choisi ni le poids ni la matière : celle d'une
/// caisse ou d'un ballon ordinaire, creux. À 1 kg/m³, la valeur d'un fichier qui n'en dit rien, un
/// objet flotterait dans l'air comme un ballon de baudruche.
pub const USUAL_DENSITY: f32 = 100.0;

/// Valeur de départ d'un composant ajouté depuis l'Inspecteur ou par l'IA : complète, prête à être réglée.
#[must_use]
pub fn starting_value(name: &str) -> Value {
    match name {
        "AnimGraph" => json!({"graph": "graphs/humain.json"}),
        "Animator" => json!({"clip": "idle"}),
        "CinePlayback" => json!({"cine": "cine/intro.secine"}),
        "TrailPlayback" => json!({"trail": "trails/ronde.setrail"}),
        "AudioEmitter" => json!({"sound": "audio/son.ogg"}),
        "AudioOccluder" | "ReverbZone" => json!({"size": [4, 3, 4]}),
        "CityPiece" => json!({"kind": "maison"}),
        "Collider" => json!({"shape": {"box": {"half_extents": [0.5, 0.5]}}}),
        "Collider3d" => {
            json!({"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}, "density": USUAL_DENSITY})
        }
        "CraftingStation" => json!({"kind": "établi"}),
        "HitBody" => {
            json!({"zones": [{"part": "head", "a": [0, 1.6, 0], "b": [0, 1.6, 0], "radius": 0.15}]})
        }
        "BoneSocket" => json!({"bone": "main_droite"}),
        "Joints2d" | "Joints3d" => json!({"links": []}),
        "Vehicle" => json!({"params": {"car": {}}}),
        "VehicleShell" => json!({"material": "steel", "stiffness": 1, "hold": 1}),
        "LiquidFlow" => json!({"size": [100, 100], "cell": 0.5}),
        "LooseDebris" => json!(se_ecs::LooseDebris::default()),
        "LooseGround" => json!({"soil": "sand", "size": [20, 20], "depth": 0.4}),
        "LiquidGate" => json!({"width": 4, "height": 3}),
        "MachinePart" => {
            json!({"part": {"gear": {"teeth": 24, "module": 0.01, "width": 0.04}}})
        }
        "LiquidSource" => json!({"rate": 0.01}),
        "LiquidSurge" => json!({"peak": 20}),
        "LiquidTank" => json!({"size": [1, 1, 1]}),
        "Health" => json!({"current": 100, "max": 100}),
        "Weapon" => json!({"damage": 25, "range": 30, "cooldown_ticks": 4, "ammo": 30}),
        "Creature" => json!({"kind": "loup", "health": 50}),
        "CreatureBody" => json!({"plan": {
        "version": 1, "name": "chien", "mass": 28, "body": [0.24, 0.3, 0.75],
        "legs": [
            {"hip": [-0.1, -0.05, -0.28], "foot": [-0.1, -0.47, -0.28],
             "upper": 0.23, "lower": 0.23, "radius": 0.03, "bend": "back"},
            {"hip": [0.1, -0.05, -0.28], "foot": [0.1, -0.47, -0.28],
             "upper": 0.23, "lower": 0.23, "radius": 0.03, "bend": "back"},
            {"hip": [-0.1, -0.05, 0.28], "foot": [-0.1, -0.47, 0.28],
             "upper": 0.23, "lower": 0.23, "radius": 0.03},
            {"hip": [0.1, -0.05, 0.28], "foot": [0.1, -0.47, 0.28],
             "upper": 0.23, "lower": 0.23, "radius": 0.03}
        ]}}),
        "CreatureSpawner" => json!({"creature": "loup", "max": 3, "every": 30}),
        "Crop" => json!({"kind": "blé", "growth": 0}),
        "Electric" => json!({"device": {"lamp": {"volts": 230, "watts": 10}}}),
        "Estate" => json!({"name": "Maison", "price": 1000}),
        "GasBlast" => json!({"tnt": 1}),
        "GasLink" => json!({"diameter": 0.1}),
        "GasVolume" => {
            json!({"size": [4, 2.5, 4], "shape": "box", "contents": [{"gas": "air", "mass": 48.2}]})
        }
        "GrassField" => json!({"area": [20, 20]}),
        "PhysicsTrial" => json!({"trial": "04"}),
        "Planting" => {
            json!({"area": [60, 60], "plants": [{"species": "oak", "density": 0.05}]})
        }
        "Flock" => json!({"species": "starling", "count": 1200, "radius": 90}),
        "Herd" => json!({"species": "deer", "ages": [2, 3, 3, 2, 1], "home": [0, 0]}),
        "Landmark" => json!({"kind": "mairie"}),
        "LifeObject" => json!({"activities": ["s'asseoir"]}),
        "Maille" | "Model3d" => json!({"model": "@cube"}),
        "MusicTrigger" => json!({"state": "exploration"}),
        "Name" => json!("entité"),
        "NavObstacle" => json!({"shape": {"box": {"half_extents": [0.5, 0.5]}}}),
        "NavSurface" => json!({"half_extents": [5, 0.1, 5]}),
        "Needs" => json!({"values": {"faim": 100}}),
        "Npc" => json!({"brain": "villageois"}),
        "NpcPlace" => json!({"tag": "maison"}),
        "Phone" => json!({"number": "0600000000"}),
        "RoomAir" => json!({"size": [4, 2.5, 4], "opening": [0.9, 2.0]}),
        "Spray" => json!({"liters_per_minute": 100, "radius": 1.0}),
        "RailTrack" => json!({"points": [[0, 0.7, 0], [0, 0.7, -200]]}),
        "RealMaterial" => json!({"material": "acier"}),
        "ResourceNode" => json!({"kind": "arbre", "charges": 5}),
        "ScatterField" => json!({"model": "@cube", "count": 50, "area": [20, 20]}),
        "Rope" => json!({"kind": "rope", "to_anchor": [3, 0, 0], "length": 3.5}),
        "Script" => json!({"path": "nouveau.luau"}),
        "Shop" => json!({"entries": []}),
        "SoftBody" => {
            json!({"shape": {"box": {"half_extents": [0.4, 0.4, 0.4]}}, "young": 0.05, "density": 200})
        }
        "Sprite" => json!({"image": "@white"}),
        "SpriteAnimation" => json!({"anim": "images/animation.seanim"}),
        "Stroll" => json!({"center": [0, 0], "radius": [5, 5], "speed": 1.4}),
        "Transform" => json!({"translation": [0, 0]}),
        "Transform3d" => json!({"translation": [0, 0, 0]}),
        "UiLabel" => json!({"text": "Bonjour"}),
        "Vegetation" => json!({"species": "chêne"}),
        "Wallet" => json!({"coins": 100}),
        "Water" => json!({"size": [20, 20]}),
        _ => json!({}),
    }
}

/// « composant « Collider3d » invalide : … » : l'erreur ne dit pas quoi écrire, une valeur
/// valide si.
pub(crate) fn with_example(message: String) -> String {
    let name = message
        .split_once("composant « ")
        .and_then(|(_, rest)| rest.split_once(" » invalide"))
        .map(|(name, _)| starting_value(name).to_string());
    match name {
        Some(example) if example != "{}" => {
            format!("{message}. Exemple valide : {example} (détail : describe_component)")
        }
        _ => message,
    }
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "describe_component",
        description: "Explique un composant `name` : rôle, champs acceptés et valeur de départ à donner à create_entity ou set_component. Sans `name` : les composants courants avec leur rôle, puis la liste de tous les autres.",
        schema: object(json!({ "name": { "type": "string" } }), &[]),
        permission: Permission::Read,
        hints: ToolHints::READ,
    }]
}

/// Champs d'un composant. Le décodeur les énumère quand il en reçoit un qu'il ne connaît pas.
fn fields(registry: &ComponentRegistry, name: &str) -> Vec<String> {
    let mut probe = starting_value(name);
    let Some(object) = probe.as_object_mut() else {
        return Vec::new();
    };
    object.insert("?".to_owned(), Value::Null);
    let Err(error) = registry.decode(name, &probe.to_string()) else {
        return Vec::new();
    };
    let error = error.to_string();
    error
        .split_once("expected ")
        .map(|(_, list)| {
            list.split('`')
                .skip(1)
                .step_by(2)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

impl ToolContext<'_> {
    /// Donne un poids crédible à un solide 3D posé sans `density` : le sien s'il en avait déjà
    /// un, celui de sa matière réelle, sinon [`USUAL_DENSITY`].
    pub(crate) fn weigh(&self, collider: &mut Value, material: Option<&str>, before: Option<f32>) {
        let Some(fields) = collider.as_object_mut() else {
            return;
        };
        if fields.contains_key("density") {
            return;
        }
        let real = || {
            let library = MatterLibrary::of(&self.engine.world).ok()?;
            let material = library.material(material?).ok()?;
            #[allow(clippy::cast_possible_truncation)]
            Some(library.physics(material, false).density.value as f32)
        };
        let density = before.or_else(real).unwrap_or(USUAL_DENSITY);
        fields.insert("density".to_owned(), json!(density));
    }

    pub(crate) fn describe_component(&mut self, args: &Map<String, Value>) -> Out {
        let registry = &self.engine.registry;
        let role = |name: &str| USUAL.iter().find(|(n, _)| *n == name).map(|(_, doc)| *doc);
        let Some(name) = args.get("name").and_then(Value::as_str) else {
            let usual: Map<String, Value> = USUAL
                .iter()
                .filter(|(name, _)| registry.contains(name))
                .map(|(name, doc)| ((*name).to_owned(), json!(doc)))
                .collect();
            let others: Vec<&str> = registry
                .names()
                .into_iter()
                .filter(|n| role(n).is_none() && !ENGINE_COMPONENTS.contains(n))
                .collect();
            let s = format!("{} composants", usual.len() + others.len());
            return Ok((
                vec![json_text(&json!({ "usual": usual, "others": others }))],
                s,
            ));
        };
        let start = starting_value(name);
        // Même refus que set_component si le nom est inconnu, avec la liste.
        let decoded = registry
            .decode(name, &start.to_string())
            .map_err(|e| e.to_string());
        if !registry.contains(name) {
            return Err(decoded.err().unwrap_or_default());
        }
        let mut out = json!({ "name": name, "fields": fields(registry, name) });
        if let Some(doc) = role(name) {
            out["role"] = json!(doc);
        }
        if decoded.is_ok() {
            out["example"] = start;
        }
        if ENGINE_COMPONENTS.contains(&name) {
            out["note"] = json!("posé par le moteur pendant la partie, à ne pas ajouter à la main");
        }
        Ok((vec![json_text(&out)], format!("composant {name}")))
    }
}
