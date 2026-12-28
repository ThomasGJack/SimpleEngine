//! Poser, régler et mesurer : les mêmes demandes servent au MCP, à Luau et à l'éditeur, et chacune
//! donne une seule commande annulable.

use glam::DVec3;
use se_command::{Command, EntityId, IdAllocator, MatterLibrary, entity_by_id};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    Bolt, BulbKind, Cable, Device, Electric, ElectricState, Magnet, Name, Plug, Pole, Power,
    RealMaterial, Shock, Transform3d,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{ElectricReport, laws};

/// Genres d'appareils, tels qu'on les demande.
pub const KINDS: &[&str] = &[
    "battery",
    "generator",
    "lamp",
    "motor",
    "heater",
    "resistor",
    "appliance",
    "switch",
    "fuse",
    "breaker",
    "transformer",
    "electromagnet",
    "socket",
];

/// Appareil à créer (`id` absent) ou à régler. Tout ce qui n'est pas donné garde sa valeur, ou
/// prend celle d'un appareil courant.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DeviceRequest {
    /// Entité existante : appareil à régler, ou objet qui en devient un.
    pub id: Option<EntityId>,
    /// Nom.
    pub name: Option<String>,
    /// Position (m).
    pub position: Option<[f64; 3]>,
    /// Genre, parmi [`KINDS`].
    pub kind: Option<String>,
    /// Sorte de lampe : `led` ou `filament`.
    pub lamp: Option<String>,
    /// Étanche.
    pub sealed: Option<bool>,
    /// Répare : fusible remplacé, disjoncteur réarmé, appareil grillé changé.
    pub repair: bool,
    /// Valeurs propres au genre : `volts`, `watts`, `closed`, `amps`…
    #[serde(flatten)]
    pub values: Map<String, Value>,
}

/// Câble à créer (`id` absent) ou à régler.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CableRequest {
    /// Câble existant.
    pub id: Option<EntityId>,
    /// Nom.
    pub name: Option<String>,
    /// Premier appareil (ou objet en métal).
    pub from: Option<EntityId>,
    /// Second appareil.
    pub to: Option<EntityId>,
    /// Borne du premier ; absente : sa sortie s'il en a une, sinon `+`.
    pub from_pole: Option<Pole>,
    /// Borne du second ; absente : `+`.
    pub to_pole: Option<Pole>,
    /// Métal des fils.
    pub material: Option<String>,
    /// Section d'un fil (mm²).
    pub section: Option<f32>,
    /// Un ou deux fils.
    pub wires: Option<u8>,
    /// Longueur (m).
    pub length: Option<f32>,
    /// Points de passage (m).
    pub path: Option<Vec<[f32; 3]>>,
    /// Gaine intacte.
    pub insulated: Option<bool>,
    /// Coupé.
    pub cut: Option<bool>,
    /// Cordon souple, qui casse s'il est trop tendu ; `false` : un câble fixe.
    pub flexible: Option<bool>,
    /// Brins de chaque fil d'un cordon souple ; absent : 20 par mm².
    pub strands: Option<u16>,
    /// Brins déjà cassés.
    pub broken: Option<u16>,
    /// Remplace le câble par un neuf : brins, gaine et coupure.
    pub repair: bool,
}

/// Brins par mm² d'un cordon souple : brins de 0,25 mm (CEI 60228, classe 5).
const STRANDS: f32 = 20.0;
/// Mou d'un cordon souple posé sans longueur.
const SLACK: f64 = 1.1;

/// Aimant permanent à poser sur un objet, ou à créer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MagnetRequest {
    /// Objet existant.
    pub id: Option<EntityId>,
    /// Nom.
    pub name: Option<String>,
    /// Position (m).
    pub position: Option<[f64; 3]>,
    /// Aimantation (T).
    pub tesla: Option<f32>,
    /// Diamètre et épaisseur (m).
    pub size: Option<[f32; 2]>,
}

/// Coup de foudre.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StrikeRequest {
    /// Où descend l'éclair (m) ; il frappe ce qui dépasse le plus autour.
    pub position: Option<[f64; 3]>,
    /// Courant (kA).
    pub kiloamps: Option<f32>,
}

/// Commande prête à exécuter.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Lot annulable en une fois.
    pub command: Command,
    /// Entité créée ou modifiée.
    pub id: EntityId,
    /// Phrase pour l'historique.
    pub summary: String,
}

fn plan(id: EntityId, summary: String, commands: Vec<Command>) -> Plan {
    Plan {
        command: Command::Batch {
            label: summary.clone(),
            commands,
        },
        id,
        summary,
    }
}

fn positive(name: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(format!("« {name} » : nombre positif attendu, reçu {value}"))
    }
}

fn json_of(value: &impl serde::Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn set(id: EntityId, name: &str, value: Value) -> Command {
    Command::SetComponent {
        id,
        name: name.to_owned(),
        value,
    }
}

/// Crée ou modifie une entité qui porte `components`, avec un modèle de départ si elle est neuve.
fn place(
    world: &mut World,
    id: Option<EntityId>,
    name: Option<&str>,
    default_name: &str,
    position: Option<[f64; 3]>,
    components: Vec<(&str, Value)>,
    looks: Vec<(&str, Value)>,
) -> Result<(EntityId, Vec<Command>), String> {
    if let Some(p) = position
        && !p.iter().all(|v| v.is_finite())
    {
        return Err("« position » contient un nombre infini ou invalide".to_owned());
    }
    let Some(id) = id else {
        let id = world
            .get_resource_or_insert_with(IdAllocator::default)
            .allocate();
        let mut all = std::collections::BTreeMap::new();
        all.insert("Name".to_owned(), json!(name.unwrap_or(default_name)));
        all.insert(
            "Transform3d".to_owned(),
            json!({ "translation": position.unwrap_or_default() }),
        );
        for (name, value) in looks.into_iter().chain(components) {
            all.insert(name.to_owned(), value);
        }
        // La position demandée l'emporte sur celle du modèle de départ.
        if let Some(t) = all.get_mut("Transform3d") {
            t["translation"] = json!(position.unwrap_or_default());
        }
        return Ok((
            id,
            vec![Command::CreateEntity {
                id: Some(id),
                components: all.into_iter().collect(),
                scene_order: None,
            }],
        ));
    };
    let mut commands: Vec<Command> = components
        .into_iter()
        .map(|(name, value)| set(id, name, value))
        .collect();
    if let Some(position) = position {
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let mut t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        t.set_position(position.into());
        commands.push(set(id, "Transform3d", json_of(&t)?));
    }
    if let Some(name) = name {
        commands.push(set(id, "Name", json!(name)));
    }
    Ok((id, commands))
}

/// Valeurs d'un appareil courant de ce genre.
fn usual(kind: &str) -> Result<Value, String> {
    Ok(match kind {
        "battery" => json!({ "volts": 12, "watt_hours": 720, "charge": 1 }),
        "generator" => json!({ "volts": 230, "watts": 3000 }),
        "lamp" => json!({ "volts": 230, "watts": 10 }),
        "motor" => json!({ "volts": 230, "watts": 1000, "rpm": 1500 }),
        "heater" => json!({ "volts": 230, "watts": 2000 }),
        "resistor" => json!({ "ohms": 100 }),
        "appliance" => json!({ "volts": 230, "watts": 150 }),
        "switch" => json!({ "closed": false }),
        "fuse" => json!({ "amps": 10 }),
        "breaker" => json!({ "amps": 16, "differential": 30 }),
        "transformer" => json!({ "primary": 230, "secondary": 12, "watts": 100 }),
        "electromagnet" => json!({ "volts": 12, "watts": 60, "turns": 800, "pole": 20 }),
        "socket" => json!("socket"),
        _ => {
            return Err(format!(
                "« kind » : genre « {kind} » inconnu ; possibles : {}",
                KINDS.join(", ")
            ));
        }
    })
}

/// Vérifie les valeurs d'un appareil.
fn check(device: &Device) -> Result<(), String> {
    let all = |list: &[(&str, f32)]| list.iter().try_for_each(|(n, v)| positive(n, *v));
    match *device {
        Device::Battery {
            volts,
            watt_hours,
            ohms,
            charge,
            ..
        } => {
            all(&[("volts", volts), ("watt_hours", watt_hours)])?;
            if let Some(ohms) = ohms {
                positive("ohms", ohms)?;
            }
            if !(0.0..=1.0).contains(&charge) {
                return Err(format!("« charge » : entre 0 et 1, reçu {charge}"));
            }
            Ok(())
        }
        Device::Generator { volts, watts, .. }
        | Device::Lamp { volts, watts, .. }
        | Device::Heater { volts, watts }
        | Device::Appliance { volts, watts } => all(&[("volts", volts), ("watts", watts)]),
        Device::Motor {
            volts,
            watts,
            rpm,
            load,
            ..
        } => {
            all(&[("volts", volts), ("watts", watts), ("rpm", rpm)])?;
            if load.is_finite() && load >= 0.0 {
                Ok(())
            } else {
                Err(format!(
                    "« load » : nombre positif ou nul attendu, reçu {load}"
                ))
            }
        }
        Device::Resistor { ohms } => positive("ohms", ohms),
        Device::Fuse { amps } => positive("amps", amps),
        Device::Breaker {
            amps, differential, ..
        } => {
            positive("amps", amps)?;
            differential.map_or(Ok(()), |d| positive("differential", d))
        }
        Device::Transformer {
            primary,
            secondary,
            watts,
        } => all(&[
            ("primary", primary),
            ("secondary", secondary),
            ("watts", watts),
        ]),
        Device::Electromagnet {
            volts,
            watts,
            turns,
            pole,
        } => all(&[
            ("volts", volts),
            ("watts", watts),
            ("turns", turns),
            ("pole", pole),
        ]),
        Device::Switch { .. } | Device::Socket => Ok(()),
    }
}

/// Nom d'un appareil, avec sa majuscule (« Électroaimant »).
#[must_use]
pub fn title(device: &Device) -> String {
    let mut letters = device.label().chars();
    letters
        .next()
        .map(|c| c.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// Lumière (lm) d'une lampe à sa tension prévue.
fn lumens(watts: f32, kind: BulbKind) -> f32 {
    watts
        * match kind {
            BulbKind::Filament => 14.0,
            BulbKind::Led => 100.0,
        }
}

/// Aspect de départ d'un appareil neuf : visible et reconnaissable sans rien régler.
///
/// `real` : la scène suit la vraie échelle de lumière, la lampe donne ses vrais lumens.
fn looks(device: &Device, real: bool) -> Vec<(&'static str, Value)> {
    let mut list = match device {
        Device::Lamp { watts, kind, .. } => {
            let light = lumens(*watts, *kind);
            let color = match kind {
                BulbKind::Filament => [1.0, 0.72, 0.42],
                BulbKind::Led => [1.0, 0.92, 0.82],
            };
            return vec![
                ("Transform3d", json!({ "scale": [0.12, 0.12, 0.12] })),
                ("Model3d", json!({ "model": "@sphere" })),
                (
                    "Material3d",
                    json!({ "base_color": [0.9, 0.9, 0.88, 1.0], "roughness": 0.4,
                            "emissive": color.map(|c: f32| c * 12.0) }),
                ),
                (
                    "PointLight",
                    if real {
                        json!({ "color": color, "lumens": light,
                                "range": (light.sqrt() * 0.4).clamp(2.0, 60.0) })
                    } else {
                        // 800 lumens (une ampoule courante) donnent 8, la torche du moteur.
                        json!({ "color": color, "intensity": light / 100.0,
                                "range": (light.sqrt() * 0.4).clamp(2.0, 60.0) })
                    },
                ),
            ];
        }
        _ => {
            let (size, color) = match device {
                Device::Battery { .. } => ([0.25, 0.18, 0.17], [0.05, 0.05, 0.06]),
                Device::Generator { .. } => ([0.7, 0.55, 0.45], [0.6, 0.12, 0.05]),
                Device::Motor { .. } => ([0.3, 0.2, 0.2], [0.08, 0.16, 0.32]),
                Device::Heater { .. } => ([0.8, 0.5, 0.1], [0.8, 0.8, 0.78]),
                Device::Transformer { .. } => ([0.2, 0.2, 0.2], [0.15, 0.17, 0.15]),
                Device::Electromagnet { .. } => ([0.3, 0.2, 0.3], [0.5, 0.2, 0.06]),
                _ => ([0.1, 0.1, 0.05], [0.8, 0.8, 0.78]),
            };
            vec![
                ("Transform3d", json!({ "scale": size })),
                ("Model3d", json!({ "model": "@cube" })),
                (
                    "Material3d",
                    json!({ "base_color": [color[0], color[1], color[2], 1.0], "roughness": 0.5 }),
                ),
                (
                    "Collider3d",
                    json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }),
                ),
            ]
        }
    };
    list.sort_by_key(|l| l.0);
    list
}

/// Prépare un appareil : création, réglage, marche ou réparation.
///
/// # Errors
/// Genre ou valeur inconnus, nombre hors limites, entité introuvable.
pub fn device_command(world: &mut World, request: &DeviceRequest) -> Result<Plan, String> {
    let known = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world.get::<Electric>(entity).copied()
        }
        None => None,
    };
    let old = match &known {
        Some(electric) => Some(json_of(&electric.device)?),
        None => None,
    };
    let old_kind = old.as_ref().and_then(|v| match v {
        Value::String(kind) => Some(kind.clone()),
        Value::Object(map) => map.keys().next().cloned(),
        _ => None,
    });
    let kind = request.kind.clone().or(old_kind.clone()).ok_or_else(|| {
        format!(
            "« kind » manque : genre d'appareil parmi {}",
            KINDS.join(", ")
        )
    })?;
    let mut values = match (&old, old_kind.as_deref() == Some(kind.as_str())) {
        (Some(Value::Object(map)), true) => map[&kind].clone(),
        (Some(other), true) => other.clone(),
        _ => usual(&kind)?,
    };
    if let Some(lamp) = &request.lamp {
        let Some(map) = values.as_object_mut().filter(|_| kind == "lamp") else {
            return Err(format!("« lamp » ne concerne pas « {kind} »"));
        };
        map.insert("kind".to_owned(), json!(lamp));
    }
    if !request.values.is_empty() {
        let Some(map) = values.as_object_mut() else {
            return Err(format!("« {kind} » n'a pas de réglage"));
        };
        for (name, value) in &request.values {
            if value.is_null() {
                map.remove(name);
            } else {
                map.insert(name.clone(), value.clone());
            }
        }
    }
    if request.repair
        && let Some(map) = values.as_object_mut()
    {
        match kind.as_str() {
            "breaker" => map.insert("closed".to_owned(), json!(true)),
            "generator" => map.insert("on".to_owned(), json!(true)),
            _ => None,
        };
    }
    let value = if values.is_string() {
        values
    } else {
        json!({ kind.as_str(): values })
    };
    let device: Device = serde_json::from_value(value).map_err(|e| format!("« {kind} » : {e}"))?;
    check(&device)?;
    // Une résistance posée dans une cuve est faite pour l'eau.
    let plunged = matches!(device, Device::Heater { .. })
        && request
            .id
            .and_then(|id| entity_by_id(world, id).ok())
            .is_some_and(|e| world.get::<se_ecs::LiquidTank>(e).is_some());
    let electric = Electric {
        device,
        sealed: request
            .sealed
            .unwrap_or_else(|| known.map_or(plunged, |e| e.sealed)),
        burnt: !request.repair && known.is_some_and(|e| e.burnt),
    };
    let label = device.label();
    let start = title(&device);
    let mut components = vec![("Electric", json_of(&electric)?)];
    let state = request.id.and_then(|id| {
        let entity = entity_by_id(world, id).ok()?;
        world.get::<ElectricState>(entity).copied()
    });
    // Repartir d'un appareil réparé : froid.
    if request.repair
        && let Some(state) = state
    {
        components.push((
            "ElectricState",
            json_of(&ElectricState {
                heat: 0.0,
                trip: 0.0,
                ..state
            })?,
        ));
    }
    let (id, commands) = place(
        world,
        request.id,
        request.name.as_deref(),
        &start,
        request.position,
        components,
        looks(&device, se_ecs::real_light(world)),
    )?;
    Ok(plan(id, format!("{label} {id}{}", said(&device)), commands))
}

/// Valeurs principales d'un appareil, pour l'historique.
fn said(device: &Device) -> String {
    match *device {
        Device::Battery {
            volts, watt_hours, ..
        } => format!(" : {volts} V, {watt_hours} Wh"),
        Device::Generator {
            volts, watts, on, ..
        } => format!(
            " : {volts} V, {watts} W{}",
            if on { "" } else { ", arrêté" }
        ),
        Device::Lamp { volts, watts, .. }
        | Device::Motor { volts, watts, .. }
        | Device::Heater { volts, watts }
        | Device::Appliance { volts, watts }
        | Device::Electromagnet { volts, watts, .. } => format!(" : {volts} V, {watts} W"),
        Device::Resistor { ohms } => format!(" : {ohms} Ω"),
        Device::Switch { closed } | Device::Breaker { closed, .. } => {
            if closed { " : fermé" } else { " : ouvert" }.to_owned()
        }
        Device::Fuse { amps } => format!(" : {amps} A"),
        Device::Transformer {
            primary, secondary, ..
        } => format!(" : {primary} V vers {secondary} V"),
        Device::Socket => String::new(),
    }
}

/// Distance (m) que doit couvrir un câble, d'un bout à l'autre par ses points de passage.
fn reach(world: &mut World, cable: &Cable) -> f64 {
    let mut ids = [cable.from.id, cable.to.id].map(|id| {
        entity_by_id(world, EntityId(id))
            .ok()
            .and_then(|e| world.get::<Transform3d>(e))
            .map_or(DVec3::ZERO, |t| t.position())
    });
    let mut total = 0.0;
    for p in &cable.path {
        let next = DVec3::from_array(p.map(f64::from));
        total += ids[0].distance(next);
        ids[0] = next;
    }
    total + ids[0].distance(ids[1])
}

/// Prépare un câble.
///
/// # Errors
/// Bout manquant ou introuvable, métal qui ne conduit pas, valeur hors limites.
pub fn cable_command(world: &mut World, request: &CableRequest) -> Result<Plan, String> {
    let mut cable = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world.get::<Cable>(entity).cloned().ok_or_else(|| {
                format!("l'entité {id} n'a pas de composant « Cable » : ce n'est pas un câble")
            })?
        }
        None => {
            let (Some(from), Some(to)) = (request.from, request.to) else {
                return Err("« from » et « to » manquent : les deux appareils à relier".to_owned());
            };
            let plug = |id: EntityId| Plug {
                id: id.0,
                pole: Pole::Plus,
            };
            Cable::between(plug(from), plug(to))
        }
    };
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    for (given, pole, end, source) in [
        (request.from, request.from_pole, &mut cable.from, true),
        (request.to, request.to_pole, &mut cable.to, false),
    ] {
        if let Some(id) = given {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            let electric = world.get::<Electric>(entity);
            let metal = world
                .get::<RealMaterial>(entity)
                .is_some_and(|m| library.conductor(&m.material).is_ok_and(|c| c.conducts()));
            if electric.is_none() && !metal {
                return Err(format!(
                    "l'entité {id} n'est ni un appareil électrique (« electric_device ») ni un objet en métal (« matter_apply »)"
                ));
            }
            let passes = electric.is_some_and(|e| e.device.has_output());
            *end = Plug {
                id: id.0,
                pole: if source && passes {
                    Pole::Out
                } else {
                    Pole::Plus
                },
            };
        }
        if let Some(pole) = pole {
            end.pole = pole;
        }
    }
    if cable.from == cable.to {
        return Err("« from » et « to » désignent la même borne".to_owned());
    }
    if let Some(material) = &request.material {
        let conductor = library.conductor(material).map_err(|e| e.to_string())?;
        if !conductor.conducts() {
            return Err(format!(
                "« {material} » ne conduit pas ; essayez cuivre ou aluminium"
            ));
        }
        cable.material.clone_from(&conductor.thermal.id);
    }
    if let Some(section) = request.section {
        positive("section", section)?;
        cable.section = section;
    }
    if let Some(wires) = request.wires {
        if !(1..=2).contains(&wires) {
            return Err(format!("« wires » : 1 ou 2 fils, reçu {wires}"));
        }
        cable.wires = wires;
    }
    if let Some(length) = request.length {
        positive("length", length)?;
        cable.length = Some(length);
    }
    if let Some(path) = &request.path {
        if path.len() > 256 || !path.iter().flatten().all(|v| v.is_finite()) {
            return Err("« path » : 256 points au plus, sans nombre infini".to_owned());
        }
        cable.path.clone_from(path);
    }
    if request.repair {
        cable.insulated = true;
        cable.cut = false;
        cable.broken = 0;
    }
    cable.insulated = request.insulated.unwrap_or(cable.insulated);
    cable.cut = request.cut.unwrap_or(cable.cut);
    let usual = (cable.section * STRANDS).round().clamp(1.0, 5000.0) as u16;
    match (request.flexible, request.strands) {
        (Some(false), _) => {
            cable.strands = 0;
            cable.broken = 0;
        }
        (_, Some(strands)) => cable.strands = strands.min(5000),
        (Some(true), None) if cable.strands == 0 => cable.strands = usual,
        _ => {}
    }
    if cable.strands == 0 && request.broken.is_some_and(|b| b > 0) {
        return Err("« broken » demande un cordon souple : ajoutez « flexible » : true".to_owned());
    }
    cable.broken = request.broken.unwrap_or(cable.broken).min(cable.strands);
    if cable.strands > 0 && cable.broken == cable.strands {
        cable.cut = true;
    }
    let distance = reach(world, &cable);
    if cable.strands > 0 && cable.length.is_none() {
        cable.length = Some((distance * SLACK).max(0.05) as f32);
    }
    // Un câble se range entre ses deux bouts : seuls les joueurs proches le reçoivent.
    let moved = request.id.is_none() || request.from.is_some() || request.to.is_some();
    let middle = moved.then(|| {
        let ends = [cable.from.id, cable.to.id].map(|id| {
            entity_by_id(world, EntityId(id))
                .ok()
                .and_then(|e| world.get::<Transform3d>(e))
                .map_or(DVec3::ZERO, |t| t.position())
        });
        ((ends[0] + ends[1]) * 0.5).to_array()
    });
    let mut parts = vec![("Cable", json_of(&cable)?)];
    let state = request
        .id
        .filter(|_| request.repair)
        .and_then(|id| entity_by_id(world, id).ok())
        .and_then(|e| world.get::<ElectricState>(e));
    if state.is_some() {
        parts.push(("ElectricState", json_of(&ElectricState::default())?));
    }
    let (id, commands) = place(
        world,
        request.id,
        request.name.as_deref(),
        "Câble",
        middle,
        parts,
        Vec::new(),
    )?;
    let tight = cable
        .length
        .filter(|_| cable.breakable())
        .map(|l| laws::stretch(distance, f64::from(l)))
        .filter(|s| *s > 0.0)
        .map_or_else(String::new, |s| {
            format!(", trop court : tendu de {:.0} %", (s * 100.0).max(1.0))
        });
    let summary = format!(
        "câble {id} : {} mm² de {} entre {} et {}{}{tight}",
        cable.section,
        cable.material,
        cable.from.id,
        cable.to.id,
        if cable.cut { ", coupé" } else { "" }
    );
    Ok(plan(id, summary, commands))
}

/// Prépare un aimant permanent.
///
/// # Errors
/// Entité introuvable, valeur hors limites.
pub fn magnet_command(world: &mut World, request: &MagnetRequest) -> Result<Plan, String> {
    let mut magnet = match request.id {
        Some(id) => {
            let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
            world.get::<Magnet>(entity).copied().unwrap_or_default()
        }
        None => Magnet::default(),
    };
    if let Some(tesla) = request.tesla {
        positive("tesla", tesla)?;
        if tesla > 1.6 {
            return Err(format!(
                "« tesla » : {tesla} T ; les meilleurs aimants permanents atteignent 1,5 T"
            ));
        }
        magnet.tesla = tesla;
    }
    if let Some(size) = request.size {
        positive("size", size[0])?;
        positive("size", size[1])?;
        magnet.size = size;
    }
    let [diameter, thick] = magnet.size;
    let (id, commands) = place(
        world,
        request.id,
        request.name.as_deref(),
        "Aimant",
        request.position,
        vec![("Magnet", json_of(&magnet)?)],
        vec![
            (
                "Transform3d",
                json!({ "scale": [diameter, thick, diameter] }),
            ),
            ("Model3d", json!({ "model": "@cube" })),
            (
                "Material3d",
                json!({ "base_color": [0.6, 0.05, 0.05, 1.0], "roughness": 0.4 }),
            ),
            (
                "Collider3d",
                json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }),
            ),
        ],
    )?;
    let hold = crate::magnet::magnet_pull(&magnet, 0.0, 1.0) / 9.81;
    Ok(plan(
        id,
        format!(
            "aimant {id} : {} T, retient {hold:.1} kg d'acier",
            magnet.tesla
        ),
        commands,
    ))
}

/// Prépare un coup de foudre : il tombe au prochain pas de simulation.
///
/// # Errors
/// Position absente ou invalide, courant hors limites.
pub fn strike_command(world: &mut World, request: &StrikeRequest) -> Result<Plan, String> {
    let position = request
        .position
        .ok_or("« position » manque : où descend l'éclair, [x, y, z]")?;
    let kiloamps = request.kiloamps.unwrap_or(crate::storm::MEDIAN);
    if !(1.0..=300.0).contains(&kiloamps) {
        return Err(format!(
            "« kiloamps » : entre 1 et 300 (médiane 30), reçu {kiloamps}"
        ));
    }
    let (id, commands) = place(
        world,
        None,
        None,
        "Éclair",
        Some(position),
        vec![(
            "Bolt",
            json_of(&Bolt {
                kiloamps,
                ..Bolt::default()
            })?,
        )],
        Vec::new(),
    )?;
    Ok(plan(id, format!("foudre de {kiloamps} kA"), commands))
}

fn measures(power: Option<&Power>) -> Value {
    let Some(p) = power else {
        return json!({ "measured": false });
    };
    let mut out = json!({
        "volts": p.volts,
        "amps": p.amps,
        "watts": p.watts,
        "level": p.level,
        "celsius": p.celsius,
    });
    if let Some(fault) = p.fault {
        out["fault"] = json!(fault);
        out["why"] = json!(fault.label());
    }
    out
}

/// Ce que mesure un multimètre sur chaque appareil et chaque câble. `only` : une seule entité et ce
/// qui y est relié. Au-delà de `most` lignes, seuls les totaux et les défauts restent.
pub fn describe_circuit(world: &mut World, only: Option<EntityId>, most: usize) -> Value {
    let mut query = world.query::<(Option<&EntityId>, &Cable, Option<&Power>, Option<&Name>)>();
    let mut cords: Vec<(u64, Cable)> = Vec::new();
    let mut cables: Vec<(u64, Value)> = query
        .iter(world)
        .filter(|(id, c, ..)| {
            only.is_none_or(|o| id.copied() == Some(o) || c.from.id == o.0 || c.to.id == o.0)
        })
        .map(|(id, cable, power, _)| {
            let id = id.map_or(0, |i| i.0);
            let mut row = measures(power);
            row["id"] = json!(id);
            row["from"] = json!(cable.from);
            row["to"] = json!(cable.to);
            row["section"] = json!(cable.section);
            row["insulated"] = json!(cable.insulated);
            if cable.strands > 0 {
                row["strands"] = json!(cable.strands);
                row["broken"] = json!(cable.broken);
                row["length"] = json!(cable.length);
                cords.push((id, cable.clone()));
            }
            (id, row)
        })
        .collect();
    let tensions: std::collections::HashMap<u64, (f64, f64)> = cords
        .into_iter()
        .map(|(id, c)| {
            let length = c.length.map_or(f64::MAX, f64::from);
            let pull = laws::stretch(reach(world, &c), length);
            let left = c.section * c.whole() * f32::from(c.wires);
            let force = if c.cut {
                0.0
            } else {
                laws::pull_force(f64::from(left), pull)
            };
            (id, (pull, force))
        })
        .collect();
    for (id, row) in &mut cables {
        if let Some((pull, force)) = tensions.get(id) {
            row["stretch_percent"] = json!((pull * 1000.0).round() / 10.0);
            row["tension_newtons"] = json!(force.round());
        }
    }
    cables.sort_by_key(|c| c.0);
    let linked: std::collections::BTreeSet<u64> = cables
        .iter()
        .flat_map(|(_, c)| [&c["from"]["id"], &c["to"]["id"]])
        .filter_map(Value::as_u64)
        .collect();
    let mut query = world.query::<(
        Entity,
        Option<&EntityId>,
        Option<&Name>,
        Option<&Electric>,
        Option<&Power>,
        Option<&Cable>,
    )>();
    let lost: f64 = cables.iter().filter_map(|(_, c)| c["watts"].as_f64()).sum();
    let mut supplied = 0.0;
    let mut used = 0.0;
    let mut faults = Vec::new();
    let mut devices: Vec<(u64, Value)> = Vec::new();
    for (_, id, name, electric, power, cable) in query.iter(world) {
        if cable.is_some() || (electric.is_none() && power.is_none()) {
            continue;
        }
        let number = id.map_or(0, |i| i.0);
        if only.is_some_and(|o| number != o.0 && !linked.contains(&number)) {
            continue;
        }
        if let Some(p) = power {
            supplied += f64::from((-p.watts).max(0.0));
            used += f64::from(p.watts.max(0.0));
        }
        let mut row = measures(power);
        row["id"] = json!(number);
        if let Some(name) = name {
            row["name"] = json!(name.0);
        }
        match electric {
            Some(electric) => {
                row["kind"] = json!(electric.device.label());
                row["device"] = json!(electric.device);
                if let Device::Motor {
                    volts,
                    watts,
                    rpm,
                    load,
                    blocked,
                } = electric.device
                {
                    let law = laws::MotorLaw::new(volts, watts, rpm, load, blocked);
                    let level = power.map_or(0.0, |p| f64::from(p.level));
                    row["rpm"] = json!((f64::from(rpm) * level).round());
                    row["torque_nm"] = json!(
                        (law.constant * power.map_or(0.0, |p| f64::from(p.amps)) * 100.0).round()
                            / 100.0
                    );
                }
            }
            None => row["kind"] = json!("objet en métal"),
        }
        devices.push((number, row));
    }
    devices.sort_by_key(|d| d.0);
    for (_, row) in devices.iter().chain(&cables) {
        if row.get("fault").is_some() {
            faults.push(row.clone());
        }
    }
    let mut query = world.query::<(Option<&EntityId>, &Shock)>();
    let mut shocked: Vec<Value> = query
        .iter(world)
        .filter(|(_, s)| s.milliamps > 0.0)
        .map(|(id, s)| {
            json!({ "id": id, "milliamps": s.milliamps, "locked": s.locked, "dose": s.dose })
        })
        .collect();
    shocked.sort_by_key(|s| s["id"].as_u64());
    let report = world
        .get_resource::<ElectricReport>()
        .cloned()
        .unwrap_or_default();
    let total = devices.len() + cables.len();
    let cut = total > most;
    let keep = |list: Vec<(u64, Value)>| -> Vec<Value> {
        if cut {
            Vec::new()
        } else {
            list.into_iter().map(|(_, v)| v).collect()
        }
    };
    json!({
        "devices": keep(devices),
        "cables": keep(cables),
        "listed": !cut,
        "total": { "devices": report.devices, "cables": report.cables,
                   "supplied_watts": supplied, "used_watts": used, "lost_watts": lost },
        "faults": faults.into_iter().take(most).collect::<Vec<_>>(),
        "shocked": shocked,
        "active_circuits": report.active,
        "last_strike": report.strike,
        "problems": report.problems,
    })
}
