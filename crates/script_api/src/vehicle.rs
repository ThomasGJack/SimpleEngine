//! `vehicle.*` : atelier de véhicules dans les scripts (phase 166). Mêmes commandes que
//! l'éditeur et les outils MCP.

use glam::Vec2;
use se_command::Command;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_script::api;
use se_vehicle::damage::tools::{
    CrashWish, black_box, crash_command, repair_command, report, shell_command, tell,
};
use se_vehicle::equipment::tools;
use se_vehicle::naval::{Damage, damage_command};
use se_vehicle::seats::vehicle_of;
use se_vehicle::sonar::{Mode, listen};
use se_vehicle::workshop::{EXAMPLES, Place, Wish, edit};
use serde_json::{Map, Value, json};

use crate::{Args, Functions, Point, json};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "vehicle",
            "create",
            &[(
                "args",
                "{text: string?, example: string?, family: string?, parts: any?, trailers: any?, assist: number?, wear: number?, instruments: boolean?, color: string?, position: {number}?, yaw: number?, name: string?}",
            )],
            "EntityId",
            "Crée un véhicule d'une phrase, d'un exemple ou de pièces, et le pose dans la scène.",
            "local auto = vehicle.create({ text = \"une berline de 1500 kg à traction\", position = { 20, 0, 0 } })\nvehicle.create({ example = \"moto\", parts = { moteur = { power_kw = 60 } }, position = { 24, 0, 0 } })\nlog.info(\"voiture\", auto)",
        ),
        create,
    ),
    (
        api(
            "vehicle",
            "examples",
            &[],
            "{string}",
            "Noms des exemples de l'atelier : un ou plusieurs par famille de véhicule.",
            "log.info(table.concat(vehicle.examples(), \", \"))",
        ),
        examples,
    ),
    (
        api(
            "vehicle",
            "state",
            &[("vehicle", "EntityId")],
            "{family: string, mass: number, speed_kmh: number, energy_left: number, parts: {{name: string, kind: string, state: number}}}",
            "Masse (kg), vitesse, énergie restante (0 à 1) et état de chaque pièce (0 à 100).",
            "local moto = vehicle.create({ example = \"moto\", position = { 20, 0, 0 } })\nfor _, piece in vehicle.state(moto).parts do\n    log.info(piece.name, piece.state)\nend",
        ),
        state,
    ),
    (
        api(
            "vehicle",
            "set_part",
            &[
                ("vehicle", "EntityId"),
                ("part", "string"),
                ("settings", "any"),
            ],
            "number",
            "Règle une pièce pendant la partie, ou en ajoute une (kind, size), et renvoie la masse du véhicule (kg).",
            "local auto = vehicle.create({ example = \"sportive\", position = { 20, 0, 0 } })\nvehicle.set_part(auto, \"moteur\", { power_kw = 300 })\nvehicle.set_part(auto, \"coffre\", { kind = \"load\", position = { 0, 0.2, 1.4 }, size = { 1, 0.4, 0.6 }, mass = 60 })",
        ),
        set_part,
    ),
    (
        api(
            "vehicle",
            "instruments",
            &[("vehicle", "EntityId")],
            "{airspeed_kmh: number, ground_speed_kmh: number, altitude_m: number, height_m: number, climb_ms: number, heading_deg: number, pitch_deg: number, bank_deg: number, throttle_percent: number, engine_on: boolean?, rotor_percent: number?, flaps_percent: number?, gear_percent: number?, canopy_percent: number?, stall_kmh: number?, ice_percent: number, energy_percent: number, alerts: {string}}",
            "Instruments de bord d'un aéronef : vitesse dans l'air, hauteur, montée, assiette, volets, train, rotor et alertes.",
            "local avion = vehicle.create({ example = \"avion\", position = { 0, 300, 0 } })\nlocal bord = vehicle.instruments(avion)\nlog.info(bord.airspeed_kmh, bord.height_m, table.concat(bord.alerts, \", \"))",
        ),
        instruments,
    ),
    (
        api(
            "vehicle",
            "drive",
            &[
                ("vehicle", "EntityId"),
                (
                    "controls",
                    "{throttle: number?, steer: number?, buttons: {string}?, horn: boolean?}",
                ),
            ],
            "",
            "Tient les commandes d'un véhicule sans joueur, jusqu'au prochain appel : throttle et steer valent -1, 0 ou 1 ; boutons d'un aéronef : throttle_up, throttle_down, yaw_left, yaw_right, config (volets, train, parachute), engine ; horn = true klaxonne.",
            "local helico = vehicle.create({ example = \"helicoptere\", position = { 0, 60, 0 } })\nvehicle.drive(helico, { throttle = 1, buttons = { \"throttle_up\" } })",
        ),
        drive,
    ),
    (
        api(
            "vehicle",
            "remove_part",
            &[("vehicle", "EntityId"), ("part", "string")],
            "number",
            "Retire une pièce et renvoie la masse du véhicule (kg).",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.set_part(auto, \"coffre\", { kind = \"load\", size = { 1, 0.4, 0.6 }, mass = 60 })\nvehicle.remove_part(auto, \"coffre\")",
        ),
        remove_part,
    ),
    (
        api(
            "vehicle",
            "set_trailers",
            &[("vehicle", "EntityId"), ("trailers", "any")],
            "number",
            "Attelle des remorques ou des wagons (noms, ou tables example, count, parts), et renvoie leur nombre. Une table vide dételle.",
            "local auto = vehicle.create({ example = \"tout-terrain\", position = { 20, 0, 0 } })\nlog.info(vehicle.set_trailers(auto, { \"caravane\" }), \"remorque attelée\")\nvehicle.set_trailers(auto, {})",
        ),
        set_trailers,
    ),
    (
        api(
            "vehicle",
            "set_arm",
            &[
                ("vehicle", "EntityId"),
                ("angles", "any"),
                ("payload", "number?"),
            ],
            "{tip: {number}, payload: number, lift_limit: number}",
            "Place tourelle et bras hydraulique (degrés par nom de pièce) et charge le bout du bras (kg). Renvoie le bout du bras et la charge que les vérins lèvent encore.",
            "local pelle = vehicle.create({ example = \"pelleteuse\", position = { 20, 0, 0 } })\nlocal bras = vehicle.set_arm(pelle, { [\"flèche\"] = 10, tourelle = 45 }, 800)\nlog.info(\"charge maximale\", bras.lift_limit)",
        ),
        set_arm,
    ),
    (
        api(
            "vehicle",
            "rails",
            &[(
                "args",
                "{points: {{number}}?, closed: boolean?, gauge: number?, name: string?, siding_of: EntityId?, position: {number}?, length: number?, right: boolean?}",
            )],
            "EntityId",
            "Trace une voie ferrée : points {x, z} posés sur le terrain, ou {x, y, z}. Un bout posé près d'une autre voie s'y raccorde par un aiguillage ; siding_of trace seul un évitement.",
            "vehicle.rails({ points = { { 0, 0 }, { 0, -200 }, { 60, -400 } } })\nvehicle.create({ example = \"train\", position = { 0, 0, -180 } })",
        ),
        rails,
    ),
    (
        api(
            "vehicle",
            "switch_rails",
            &[("track", "EntityId"), ("open", "boolean?")],
            "boolean",
            "Manœuvre les aiguillages qui mènent à une voie : vers elle (true), tout droit (false), ou l'inverse de maintenant sans valeur. Renvoie leur nouvelle position.",
            "local ligne = vehicle.rails({ points = { { 0, 0 }, { 0, -800 } } })\nlocal garage = vehicle.rails({ siding_of = ligne })\nlog.info(\"vers le garage\", vehicle.switch_rails(garage, true))",
        ),
        switch_rails,
    ),
    (
        api(
            "vehicle",
            "repair",
            &[("vehicle", "EntityId"), ("part", "string?")],
            "{string}",
            "Répare une pièce, ou tout le véhicule et son plein, et renvoie les pièces réparées. Pièces de l'atelier (« moteur ») ou de carrosserie, en anglais ou en français : hood, door_fl, « portière avant gauche », « vitres », body pour la tôle.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.repair(auto, \"moteur\")\nlog.info(#vehicle.repair(auto), \"pièces remises à neuf\")",
        ),
        repair,
    ),
    (
        api(
            "vehicle",
            "damage",
            &[("vehicle", "EntityId")],
            "{intact: boolean, unbreakable: string?, dents: {{face: string, depth_cm: number, width_cm: number, height_cm: number, at: {number}}}, broken: {string}, hanging: {string}, fallen: {string}, cracks: number, engine: string, driving_percent: {front: number, rear: number, left: number, right: number}, known_parts: {string}, on_ground: {{id: EntityId, part: string, position: {number}}}, shell: {enabled: boolean, material: string, stiffness: number, hold: number, glass: boolean, fire: boolean, fire_seconds: number, debris_seconds: number}}",
            "Carrosserie d'un véhicule : enfoncements (cm), vitres et feux cassés, pièces qui pendent ou tombées, moteur (none, smoke, fire, burnt) et effet sur la conduite (%).",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.crash(auto, { side = \"left\", speed_kmh = 40 })\nfor _, choc in vehicle.damage(auto).dents do\n    log.info(choc.face, choc.depth_cm, \"cm\")\nend",
        ),
        damage,
    ),
    (
        api(
            "vehicle",
            "crash",
            &[
                ("vehicle", "EntityId"),
                (
                    "args",
                    "{side: string?, point: {number}?, direction: {number}?, speed_kmh: number?, energy_kj: number?, width: number?, trial: string?}?",
                ),
            ],
            "{speed_kmh: number, energy_kj: number, face: string, depth_cm: number, broken: {string}, hanging: {string}, fallen: {string}, engine: string, jolt_kmh: number, driving_percent: {front: number, rear: number, left: number, right: number}, black_box: {[string]: any}?, trial: {trial: string, about: string, ok: boolean, rows: {{name: string, unit: string, value: number, expected: number, range: {number}, ok: boolean}}}?}",
            "Frappe un véhicule comme un vrai choc, sans le déplacer, et renvoie ce qui a cassé. side : front, rear, left, right, roof, front_left, front_right, rear_left, rear_right ; width : 4 m un mur, 0.3 un poteau. trial, seul, sur une voiture neuve : essai normalisé (wall_50, wall_56, pole_front_40, pole_side_32) comparé à de vrais essais. Chaque choc, vrai ou d'essai, envoie aussi le message « vehicle_damage ».",
            "function on_start(self: EntityId)\n    message.on(\"vehicle_damage\", \"choc\")\n    local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\n    vehicle.crash(auto, { side = \"front\", speed_kmh = 60, width = 0.3 })\nend\nfunction choc(self: EntityId, info: any, auto: EntityId?)\n    log.info(\"véhicule\", auto, \"moteur\", info.engine, \"pièces tombées\", #info.fallen)\nend",
        ),
        crash,
    ),
    (
        api(
            "vehicle",
            "black_box",
            &[("vehicle", "EntityId")],
            "{{tick: number, push: {number}, fixed: boolean, speed_kmh: number, change_kmh: number, peak_g: number, peak_ms: number, pulse_ms: number, stop_ms: number, rebound: number, force_kn: number, depth_cm: {number}, lost_kj: number, sheet_kj: number, rub_kj: number, parts_kj: number, decel_g: {number}, crush_cm: {number}}}",
            "Boîte noire d'un véhicule : ses quatre derniers chocs, du plus ancien au plus récent, le plus violent toujours gardé. Pic de décélération (g) et son moment, durée, rebond, force, enfoncement le plus grand puis restant, énergies ; decel_g et crush_cm sont les courbes, un point tous les 2 ms depuis le contact. Une réparation complète la vide.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.crash(auto, { speed_kmh = 50 })\nfor _, choc in vehicle.black_box(auto) do\n    log.info(choc.speed_kmh, \"km/h\", choc.peak_g, \"g à\", choc.peak_ms, \"ms\")\nend",
        ),
        recorded,
    ),
    (
        api(
            "vehicle",
            "shell",
            &[
                ("vehicle", "EntityId"),
                (
                    "settings",
                    "{enabled: boolean?, material: string?, stiffness: number?, hold: number?, glass: boolean?, fire: boolean?, fire_seconds: number?, debris_seconds: number?}",
                ),
            ],
            "",
            "Règle la casse d'un véhicule : matière et raideur de la tôle (3 : blindée, 0.3 : tôle de cinéma), tenue des pièces, verre, feu, durée des pièces au sol. Un réglage absent ne change pas.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.shell(auto, { material = \"aluminium_alloy\", stiffness = 3, fire = false })",
        ),
        shell,
    ),
    (
        api(
            "vehicle",
            "naval",
            &[("vehicle", "EntityId")],
            "{draft_m: number?, freeboard_m: number?, metacentre_m: number?, capsize_deg: number?, displacement_m3: number, crush_depth_m: number?, dive_trim_deg: number?, depth_m: number?, flooded_kg: number, ballast_percent: number, air_percent: number, compartments: {{volume_m3: number, water_percent: number, hole_cm2: number}}}",
            "Bateau ou sous-marin : tirant d'eau, stabilité, profondeur, eau embarquée et état de chaque compartiment.",
            "local sousmarin = vehicle.create({ example = \"sous-marin\", position = { 20, 0, 0 } })\nlog.info(\"cède à\", vehicle.naval(sousmarin).crush_depth_m, \"m\")",
        ),
        naval,
    ),
    (
        api(
            "vehicle",
            "leak",
            &[
                ("vehicle", "EntityId"),
                (
                    "args",
                    "{compartment: number?, hole_cm2: number?, water_percent: number?}",
                ),
            ],
            "",
            "Perce la coque (0 bouche le trou), remplit ou vide un compartiment : 0 à l'avant, tous sans numéro.",
            "local canot = vehicle.create({ example = \"bateau\", position = { 20, 0, 0 } })\nvehicle.leak(canot, { compartment = 0, hole_cm2 = 40 })\nvehicle.leak(canot, { hole_cm2 = 0, water_percent = 0 })",
        ),
        leak,
    ),
    (
        api(
            "vehicle",
            "sonar",
            &[("vehicle", "EntityId"), ("mode", "string?")],
            "{mode: string, under_water: boolean, sound_speed_ms: number, below_m: number, reach_m: number, contacts: {{id: EntityId, name: string?, bearing_deg: number, margin_db: number, range_m: number?, depth_m: number?, echo_s: number?, closing_ms: number?}}, heard_by: {EntityId}}",
            "Sonar du véhicule : \"active\" (par défaut) émet et mesure la distance, mais se fait entendre ; \"passive\" n'écoute que les bruits et ne donne qu'une direction.",
            "local sousmarin: EntityId?\n\nfunction on_start(self: EntityId)\n    entity.create({ Transform3d = { translation = { 500, 0, 0 } }, Water = { size = { 400, 400 }, depth = 60 } })\n    sousmarin = vehicle.create({ example = \"sous-marin\", position = { 500, 0, 0 } })\n    vehicle.create({ example = \"bateau\", position = { 560, 0, -90 } })\nend\n\nfunction on_tick(self: EntityId, dt: number)\n    if sousmarin then\n        for _, echo in vehicle.sonar(sousmarin, \"active\").contacts do\n            log.info(echo.name, \"à\", echo.range_m, \"m\")\n        end\n    end\nend",
        ),
        sonar,
    ),
    (
        api(
            "vehicle",
            "equip",
            &[
                ("vehicle", "EntityId"),
                (
                    "settings",
                    "{doors: any?, windows: any?, hood: number?, trunk: number?, wipers: string?, rear_wiper: boolean?, parking_brake: boolean?, aids: boolean?, gearbox: string?, gear: number?, engine: boolean?, horn: boolean?, switches: {[string]: boolean}?, knobs: {[string]: number}?, cutaway: boolean?, slow_motion: number?, press: string?}",
                ),
            ],
            "",
            "Ouvre, règle ou commande une voiture ; un champ absent ne change pas. doors et windows : un nombre de 0 (fermé) à 1 pour toutes, ou { fl = 1 } (fl, fr, rl, rr). wipers : auto (au capteur de pluie, par défaut), off, pause, slow, fast. gearbox : automatic ou manual, puis gear : -1 marche arrière, 0 point mort, 1 à 8. cutaway : carrosserie transparente ; slow_motion : 0.01 montre le moteur cent fois plus lent. horn = true klaxonne jusqu'à horn = false. press enfonce un bouton du modèle et fait ce qu'il commande.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.equip(auto, { windows = { fl = 1 }, trunk = 1 })\nvehicle.equip(auto, { gearbox = \"manual\", gear = 1 })",
        ),
        equip,
    ),
    (
        api(
            "vehicle",
            "equipment",
            &[("vehicle", "EntityId")],
            "{doors: {number}, windows: {number}, hood: number, trunk: number, wipers: string, rear_wiper: boolean, parking_brake: boolean, aids: boolean, gearbox: string, gear: number, engine: boolean, horn: boolean, switches: {string}, knobs: {[string]: number}, cutaway: boolean, slow_motion: number, controls: {string}, mechanics: boolean, gears: number?}",
            "Équipement d'une voiture : ouvertures, boîte, boutons enfoncés (switches), et noms des boutons de son modèle (controls). mechanics : son moteur est modélisé pièce par pièce.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nlog.info(vehicle.equipment(auto).gearbox, #vehicle.equipment(auto).controls, \"boutons\")",
        ),
        equipment,
    ),
    (
        api(
            "vehicle",
            "show_mechanics",
            &[
                ("vehicle", "EntityId"),
                (
                    "settings",
                    "{view: string?, gear: number?, slow_motion: number?, focus: string?, exploded: number?, section: boolean?, transparent: boolean?, hood: number?, labels: boolean?, flow: boolean?, bench: boolean?, cylinders: number?, layout: string?, gears: {number}?, gearbox: string?, remove: any?, refit: any?, replace: {[string]: string}?, faults: {dead_cylinders: {number}?, belt: boolean?, timing: boolean?, mount: boolean?, gear: number?}?, repair: boolean?}",
                ),
            ],
            "",
            "Montre et règle la mécanique d'une voiture : moteur, boîte, différentiel, échappement et roulements calculés d'après ses réglages. view : closed, hood, transparent, section ou exploded ; focus : engine, gearbox, differential, exhaust, bearings ou all ; gear : -1 à 8 ; labels : noms des pièces ; flow : trajet du couple. cylinders (1 à 16) et layout (en_ligne, v, a_plat, electrique) choisissent le moteur, gears la boîte. remove et refit démontent et remontent une pièce (refit \"all\" : toutes), replace la remplace par un modèle .glb. faults : pannes qui changent l'image, le bruit et la conduite ; repair remet tout à neuf.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.show_mechanics(auto, { view = \"exploded\", gear = 3, slow_motion = 0.02 })\nvehicle.show_mechanics(auto, { faults = { dead_cylinders = { 3 } } })",
        ),
        show_mechanics,
    ),
    (
        api(
            "vehicle",
            "mechanics",
            &[("vehicle", "EntityId"), ("parts", "string?")],
            "{engine: any, gearbox: any, rpm: {crankshaft: number, camshaft: number, input: number, countershaft: number, output: number, wheels: {number}}, health: {running: boolean, torque_percent: number, power_steering: boolean, driveline: boolean, mounts: boolean}, view: any, faults: any, removed: {string}, replaced: {[string]: string}, part_names: {[string]: {string}}?, parts: {{name: string, group: string, state: string, rpm: number?}}?}",
            "État de la mécanique d'une voiture : cylindrée et ordre d'allumage, dents et démultiplications, vitesse de chaque arbre (tr/min), pannes et noms des pièces. parts : engine, gearbox, differential, exhaust, bearings ou all, donne l'état de chaque pièce (ok, removed, replaced, dead, broken) et sa vitesse.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nlocal etat = vehicle.mechanics(auto, \"engine\")\nlog.info(etat.rpm.crankshaft, \"tr/min\")\nfor _, piece in etat.parts or {} do\n    if piece.state ~= \"ok\" then\n        log.info(piece.name, piece.state)\n    end\nend",
        ),
        mechanics,
    ),
    (
        api(
            "vehicle",
            "set_engine",
            &[
                ("vehicle", "EntityId"),
                (
                    "settings",
                    "{describe: string?, block: string?, change: any?, power_kw: number?, celsius: number?}",
                ),
            ],
            "",
            "Pose un moteur complet dans une voiture, un camion ou une moto : pièce 3D, puissance, poids et bruit. describe : une phrase, ex. « un V8 6,2 L avec double sortie sport » ; block : un moteur tout prêt (v8-sport, six-a-plat, moto-v2, camion-six…) ; change : pièce par pièce (cylinders, bank_angle, firing_order, supercharger, wear, exhaust = { muffler_l, outlets… }), la puissance est recalculée ; power_kw l'impose ; celsius : température, il chauffe en tournant.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nvehicle.set_engine(auto, { describe = \"un V8 6,2 L avec double sortie sport\" })\nvehicle.set_engine(auto, { change = { supercharger = 1, exhaust = { muffler_l = 0 } } })",
        ),
        set_engine,
    ),
    (
        api(
            "vehicle",
            "engine",
            &[("vehicle", "EntityId")],
            "{engine: string, power_kw: number, power_ch: number, power_rpm: number, torque_nm: number, torque_rpm: number, engine_mass: number, firing_order: {number}?, bank_angle: number?, celsius: number, settings: any, sound: {{rpm: number, firing_hz: number, heard_hz: number, level_db: number}}, note: string?}",
            "Moteur d'un véhicule : nom, puissance, couple, poids, ordre d'allumage, température, réglages et pièces de l'échappement. Mesure aussi son bruit, ce qui prend quelques dizaines de millisecondes : à appeler une fois, pas à chaque tick.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nlocal moteur = vehicle.engine(auto)\nlog.info(moteur.engine, moteur.power_ch, \"ch\")",
        ),
        engine,
    ),
    (
        api(
            "vehicle",
            "wheels",
            &[("vehicle", "EntityId")],
            "{{wheel: string, load_n: number, rest_n: number, travel_mm: number, slip_angle_deg: number, slip_percent: number, speed_kmh: number, angle_deg: number, grip_used_percent: number}}",
            "Ce que fait chaque roue d'une voiture réaliste, dans l'ordre avant gauche, avant droite, arrière gauche, arrière droite : charge sur le sol (N, et au repos), débattement (mm), dérive et braquage (degrés), glissement (%, -100 quand elle bloque), vitesse et part de l'adhérence utilisée.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nfor _, roue in vehicle.wheels(auto) do\n    log.info(roue.wheel, roue.load_n, \"N\")\nend",
        ),
        wheels,
    ),
    (
        api(
            "vehicle",
            "compare",
            &[("vehicle", "EntityId")],
            "{ok: boolean, lines: {{trial: string, what: string, unit: string, measured: number, expected: number, low: number, high: number?, ok: boolean}}}",
            "Refait les essais de la vidéo de référence avec cette voiture, sans toucher à la scène, et rend le tableau : accélération, passages de rapport, freinage, braquage, virage et dos-d'âne. Quelques millisecondes : à appeler une fois, pas à chaque tick.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\nfor _, ligne in vehicle.compare(auto).lines do\n    if not ligne.ok then\n        log.info(ligne.what, ligne.measured, \"au lieu de\", ligne.expected, ligne.unit)\n    end\nend",
        ),
        compare,
    ),
    (
        api(
            "vehicle",
            "control_at",
            &[
                ("vehicle", "EntityId"),
                ("eye", "{number}"),
                ("direction", "{number}"),
            ],
            "string?",
            "Bouton du modèle que l'on regarde, ou portière dont on regarde la poignée, à portée de main ; nil sinon. À donner ensuite à vehicle.equip par press.",
            "local auto = vehicle.create({ example = \"berline\", position = { 20, 0, 0 } })\n-- Un modèle dont les boutons s'appellent button_… (démo « Piste d'essai »).\nentity.set(auto, \"Model3d\", { model = \"models/voitures/cevenne.glb\" })\nlocal p = entity.get(auto, \"Transform3d\").translation\nlocal bouton = vehicle.control_at(auto, { p[1], p[2] + 0.6, p[3] + 0.1 }, { 0, -0.39, -0.56 })\nif bouton then\n    vehicle.equip(auto, { press = bouton })\nend",
        ),
        control_at,
    ),
];

fn equip(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let command = tools::equip_command(world, a.id("vehicle")?, &table(a, "settings"))?;
    run(world, registry, command)?;
    Ok(Value::Null)
}

fn equipment(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    tools::report(world, a.id("vehicle")?)
}

fn show_mechanics(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
) -> Result<Value, String> {
    let command = se_vehicle::mechanics::tools::mechanics_command(
        world,
        a.id("vehicle")?,
        &table(a, "settings"),
    )?;
    run(world, registry, command)?;
    Ok(Value::Null)
}

fn mechanics(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let parts = a.value("parts").and_then(Value::as_str);
    se_vehicle::mechanics::tools::mechanics_report(world, a.id("vehicle")?, parts)
}

fn set_engine(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
) -> Result<Value, String> {
    let command =
        se_vehicle::block::engine_command(world, a.id("vehicle")?, &table(a, "settings"))?;
    run(world, registry, command)?;
    Ok(Value::Null)
}

fn engine(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    se_vehicle::block::engine_report(world, a.id("vehicle")?)
}

fn wheels(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("vehicle")?;
    let (entity, vehicle, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let read = se_vehicle::Wheels::read(world, entity).ok_or_else(|| {
        format!(
            "le véhicule {id} est de la sorte « {} » : seule une voiture réaliste, ou en pièces, mesure ses roues",
            vehicle.kind().name()
        )
    })?;
    json(se_vehicle::WheelReport::all(&read.params, &read.wheels))
}

fn compare(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (_, vehicle, ..) = vehicle_of(world, a.id("vehicle")?).map_err(|e| e.to_string())?;
    json(se_vehicle::compare_to_reference(&vehicle.params)?)
}

fn control_at(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (eye, look) = (a.vec3("eye")?, a.vec3("direction")?);
    json(tools::control_at(world, a.id("vehicle")?, eye, look)?)
}

fn run(world: &mut World, registry: &ComponentRegistry, command: Command) -> Result<(), String> {
    command
        .apply_forward(world, registry)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn create(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let empty = Map::new();
    let mut wish = a
        .value("args")
        .and_then(Value::as_object)
        .unwrap_or(&empty)
        .clone();
    let (at, altitude) = match wish.remove("position").filter(|v| !v.is_null()) {
        None => (Vec2::ZERO, None),
        Some(v) => match Point::parse(&v).map_err(|e| format!("« position » : {e}"))? {
            Point::Plane(p) => (p, None),
            Point::Space(p) => (Vec2::new(p.x, p.z), Some(p.y)),
        },
    };
    #[allow(clippy::cast_possible_truncation)]
    let yaw = wish
        .remove("yaw")
        .and_then(|v| v.as_f64())
        .map_or(0.0, |d| (d as f32).to_radians());
    let name = wish
        .remove("name")
        .and_then(|v| v.as_str().map(str::to_owned));
    let wish: Wish = serde_json::from_value(Value::Object(wish)).map_err(|e| e.to_string())?;
    let (design, _) = wish.design()?;
    let place = Place {
        name: name.unwrap_or_else(|| wish.example.clone().unwrap_or_else(|| "Véhicule".into())),
        at,
        altitude,
        yaw,
    };
    let (command, id) = edit::create_command(world, design, &place)?;
    run(world, registry, command)?;
    json(id)
}

fn examples(_: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    json(EXAMPLES.iter().map(|e| e.name).collect::<Vec<_>>())
}

fn state(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("vehicle")?;
    let (built, state) = edit::built_of(world, id)?;
    let (_, vehicle, _, _) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let used = match vehicle.params.real_car() {
        Some(car) if car.fuel_capacity > 0.0 => state.car.fuel_used / car.fuel_capacity,
        _ => state.machine.used,
    };
    let parts: Vec<Value> = built
        .fitted
        .iter()
        .zip(state.machine.health)
        .map(|(p, h)| json!({ "name": p.name, "kind": p.kind.name(), "state": h }))
        .collect();
    Ok(json!({
        "family": built.family.name(),
        "mass": built.masses.mass,
        "speed_kmh": state.velocity.length() * 3.6,
        "energy_left": (1.0 - used).clamp(0.0, 1.0),
        "parts": parts,
    }))
}

fn change(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
    patch: &Value,
) -> Result<Value, String> {
    let (command, built) = edit::part_command(world, a.id("vehicle")?, a.text("part"), patch)?;
    run(world, registry, command)?;
    json(built.masses.mass)
}

fn set_part(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
) -> Result<Value, String> {
    match a.value("settings") {
        Some(v @ Value::Object(_)) => change(world, registry, a, v),
        _ => Err("« settings » : table de réglages attendue, ex. { power_kw = 200 }".into()),
    }
}

fn remove_part(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
) -> Result<Value, String> {
    change(world, registry, a, &Value::Null)
}

fn naval(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    json(se_vehicle::naval::status_of(world, a.id("vehicle")?)?)
}

fn leak(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let empty = Map::new();
    let args = a
        .value("args")
        .and_then(Value::as_object)
        .unwrap_or(&empty)
        .clone();
    let damage: Damage = serde_json::from_value(Value::Object(args)).map_err(|e| e.to_string())?;
    let (command, _, _) = damage_command(world, a.id("vehicle")?, damage)?;
    run(world, registry, command)?;
    Ok(Value::Null)
}

fn sonar(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let mode = Mode::parse(a.text("mode"))?;
    json(listen(world, a.id("vehicle")?, mode)?)
}

fn repair(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let part = Some(a.text("part")).filter(|p| !p.is_empty());
    let (command, repaired) = repair_command(world, a.id("vehicle")?, part)?;
    run(world, registry, command)?;
    json(repaired)
}

fn damage(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    json(report(world, a.id("vehicle")?)?)
}

fn recorded(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    json(black_box(world, a.id("vehicle")?)?)
}

/// Table d'arguments, sans les champs à `nil`.
fn table(a: &Args<'_>, name: &str) -> Map<String, Value> {
    let mut table = a
        .value(name)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    table.retain(|_, v| !v.is_null());
    table
}

fn crash(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("vehicle")?;
    let wish: CrashWish =
        serde_json::from_value(Value::Object(table(a, "args"))).map_err(|e| e.to_string())?;
    let (command, crash) = crash_command(world, id, &wish)?;
    run(world, registry, command)?;
    tell(world, id, &crash.news);
    json(crash)
}

fn shell(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let (command, _) = shell_command(world, Some(a.id("vehicle")?), &table(a, "settings"))?;
    run(world, registry, command)?;
    Ok(Value::Null)
}

fn set_trailers(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
) -> Result<Value, String> {
    let list = match a.value("trailers") {
        Some(v @ Value::Array(_)) => v.clone(),
        // En Luau, une table vide est aussi un objet vide.
        Some(Value::Object(o)) if o.is_empty() => json!([]),
        _ => return Err("« trailers » : table attendue, ex. { \"caravane\" }".into()),
    };
    let (command, built) = edit::trailers_command(world, a.id("vehicle")?, &list)?;
    run(world, registry, command)?;
    json(
        built
            .design
            .trailers
            .iter()
            .map(|t| u32::from(t.count))
            .sum::<u32>(),
    )
}

fn set_arm(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let empty = Map::new();
    let angles = a
        .value("angles")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    #[allow(clippy::cast_possible_truncation)]
    let payload = a.value("payload").and_then(Value::as_f64).map(|v| v as f32);
    let (command, report) = edit::arm_command(world, a.id("vehicle")?, angles, payload)?;
    run(world, registry, command)?;
    json(report)
}

fn rails(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let wish: edit::RailWish =
        serde_json::from_value(a.value("args").cloned().unwrap_or(json!({})))
            .map_err(|e| e.to_string())?;
    let (command, id, _) = edit::rails_command(world, None, &wish)?;
    run(world, registry, command)?;
    json(id)
}

fn switch_rails(
    world: &mut World,
    registry: &ComponentRegistry,
    a: &Args<'_>,
) -> Result<Value, String> {
    let open = a.value("open").and_then(Value::as_bool);
    let (command, open) = edit::switch_command(world, a.id("track")?, open)?;
    run(world, registry, command)?;
    json(open)
}

fn instruments(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("vehicle")?;
    let (built, state) = edit::built_of(world, id)?;
    let (entity, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let ground = se_vehicle::WorldGround::new(world, Some(entity));
    let read = se_vehicle::Instruments::read(&built, &state, &ground).ok_or_else(|| {
        format!(
            "le véhicule {id} est de la famille « {} » : seul un aéronef a ces instruments (vehicle.state pour les autres)",
            built.family.name()
        )
    })?;
    json(read)
}

fn drive(world: &mut World, registry: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = a.id("vehicle")?;
    let (entity, ..) = vehicle_of(world, id).map_err(|e| e.to_string())?;
    let empty = Map::new();
    let wanted = a
        .value("controls")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let axis = |name: &str| match wanted.get(name).filter(|v| !v.is_null()) {
        None => Ok(0i8),
        Some(v) => match v.as_f64() {
            Some(-1.0) => Ok(-1),
            Some(0.0) => Ok(0),
            Some(1.0) => Ok(1),
            _ => Err(format!("« {name} » : -1, 0 ou 1 attendu, reçu {v}")),
        },
    };
    let mut buttons = 0;
    if let Some(list) = wanted.get("buttons").filter(|v| !v.is_null()) {
        // Une table Luau vide arrive comme un objet.
        let empty = list.as_object().is_some_and(Map::is_empty);
        let names = list.as_array().map(Vec::as_slice).unwrap_or_default();
        if !empty && !list.is_array() {
            return Err(format!("« buttons » : liste de noms attendue, reçu {list}"));
        }
        for name in names {
            buttons |= se_vehicle::controls::button_bit(name.as_str().unwrap_or_default())?;
        }
    }
    let controls = se_vehicle::VehicleControls {
        throttle: axis("throttle")?,
        steer: axis("steer")?,
        buttons,
        horn: wanted.get("horn").and_then(Value::as_bool) == Some(true),
    };
    let mut commands = vec![Command::SetComponent {
        id,
        name: "VehicleControls".into(),
        value: json(controls)?,
    }];
    // Le script remplace le bot.
    if world.get::<se_vehicle::VehicleAi>(entity).is_some() {
        commands.push(Command::RemoveComponent {
            id,
            name: "VehicleAi".into(),
        });
    }
    run(
        world,
        registry,
        Command::Batch {
            label: format!("commandes du véhicule {id}"),
            commands,
        },
    )?;
    Ok(Value::Null)
}
