-- API Luau de SimpleEngine. Fichier produit par le moteur, ne pas le modifier :
-- SE_UPDATE_API=1 cargo test -p client --test api_luau

-- Numéro d'une entité (entier ≥ 1).
export type EntityId = number
-- Point ou vecteur 2D : { x, y }, en mètres.
export type Vec2 = {number}
-- Point ou vecteur 3D : { x, y, z }, en mètres, Y vers le haut.
export type Vec3 = {number}
-- Premier objet touché par un rayon : entité, distance, point touché et direction de la surface.
export type RayHit = {entity: EntityId, distance: number, point: Vec2 | Vec3, normal: Vec2 | Vec3}
-- Relevé du luxmètre : lumière reçue (lux), part directe et part venue des rebonds, lumière renvoyée vers la caméra (cd/m²), couleur et incertitude (lux).
export type LightReading = {position: Vec3, normal: Vec3, lux: number, direct_lux: number, bounce_lux: number, luminance: number, color: {number}, uncertainty: number}
-- Partie enregistrée : emplacement, titre, date (secondes Unix) et temps de jeu (s).
export type SaveInfo = {slot: string, title: string, saved_at: number, played: number}
-- Moteur d'une articulation. speed seul : tourne sans fin (°/s ou m/s) ; position : va s'y mettre (° ou m ; pour une corde, longueur de câble) ; max_force : couple (N·m) ou force (N) au-delà duquel il cale.
export type JointMotor = {speed: number?, position: number?, max_force: number?}
-- Articulation à créer : kind = "hinge" (charnière), "slider" (glissière), "ball" (rotule), "spring" (ressort), "rope" (corde) ou "fixed" (soudure) ; to = l'autre entité, ou rien pour le monde ; at, to_at et axis dans le monde.
export type Joint = {kind: string, to: EntityId?, at: (Vec2 | Vec3)?, to_at: (Vec2 | Vec3)?, axis: (Vec2 | Vec3)?, limits: {number}?, motor: JointMotor?, friction: number?, length: number?, stiffness: number?, damping: number?, break_force: number?, collide: boolean?}
-- Articulation en jeu : angle (°), déplacement ou longueur (m), force transmise (N) et écart à la position parfaite (m).
export type JointState = {kind: string, to: EntityId?, position: number, force: number, error: number}
-- Caméra du jeu : position, point regardé (3D), zoom (angle de vue en degrés en 3D, hauteur visible en mètres en 2D) et entité suivie.
export type CameraView = {entity: EntityId, position: Vec2 | Vec3, target: Vec3?, zoom: number, following: EntityId?}
-- Valeur d'un élément d'interface : interrupteur, curseur, texte ou emplacement d'inventaire.
export type UiValue = boolean | number | string | {item: string, qty: number}
-- Objets d'un même genre
export type ItemStack = {item: string, count: number}
-- Besoins vitaux (0 à 100)
export type Vitals = {health: number, hunger: number, thirst: number, stamina: number, hunger_rate: number, thirst_rate: number, dead: boolean}
-- Conversation en cours ; seulement active = false quand elle est finie
export type DialogueView = {active: boolean, dialogue: string?, node: string?, npc: EntityId?, speaker: string?, text: string?, choices: {{choice: number, text: string, ends: boolean}}?}
-- Récompense d'une quête
export type QuestReward = {items: {ItemStack}, coins: number, xp: {{skill: string, xp: number}}, flags: {string}}
-- Journal de quêtes d'un joueur
export type QuestLog = {active: {{quest: string, objectives: {{id: string, kind: string, target: string, progress: number, count: number, description: string}}}}, done: {string}, available: {string}, flags: {string}}
-- Joueur connecté.
export type NetPlayer = {entity: EntityId, name: string}

-- Entités et composants
declare entity: {
    -- Valeur d'un composant, ou nil s'il est absent.
    get: (id: EntityId, component: string) -> any,
    -- Ajoute ou remplace un composant.
    set: (id: EntityId, component: string, value: any) -> (),
    -- Change seulement les champs donnés d'un composant.
    patch: (id: EntityId, component: string, fields: {[string]: any}) -> (),
    -- Retire un composant.
    remove: (id: EntityId, component: string) -> (),
    -- Crée une entité et renvoie son numéro.
    create: (components: {[string]: any}?) -> EntityId,
    -- Supprime une entité et celles qui lui sont attachées.
    delete: (id: EntityId) -> (),
    -- Attache une entité à une autre, qu'elle suit alors. place = position dans le repère du parent ; sans elle, l'entité reste où elle est.
    attach: (id: EntityId, parent: EntityId, place: {translation: Vec3?, rotation: Vec3?, scale: Vec3?}?) -> (),
    -- Détache une entité, laissée en place ; faux si elle n'était pas attachée.
    detach: (id: EntityId) -> boolean,
    -- Entité suivie par celle-ci, ou nil.
    parent: (id: EntityId) -> EntityId?,
    -- Entités attachées directement à celle-ci.
    children: (id: EntityId) -> {EntityId},
    -- Partie d'un objet posé depuis un prefab, par son nom, ou nil. S'appelle depuis l'objet ou depuis n'importe laquelle de ses parties ; chaque objet posé trouve les siennes.
    part: (id: EntityId, name: string) -> EntityId?,
    -- Vrai si l'entité existe.
    exists: (id: EntityId) -> boolean,
}

-- Requêtes sur le monde
declare world: {
    -- Numéros des entités qui ont tous ces composants, triés.
    query: (...string) -> {EntityId},
    -- Entité qui porte ce nom, ou nil. S'il y en a plusieurs, la première.
    find: (name: string) -> EntityId?,
    -- Entités de ce nom, numérotées ou non : « piece », « piece 2 », « piece 3 ».
    find_all: (name: string) -> {EntityId},
    -- Numéro du tick courant.
    tick: () -> number,
}

-- Attendre, répéter
declare timer: {
    -- Appelle une fonction du script après une attente ; renvoie le numéro de la minuterie.
    after: (seconds: number, callback: string, data: any?) -> number,
    -- Appelle une fonction du script à intervalle régulier.
    every: (seconds: number, callback: string, data: any?) -> number,
    -- Arrête une minuterie (numéro) ou toutes celles d'une fonction (nom) ; renvoie combien.
    cancel: (timer: number | string) -> number,
    -- Secondes restantes, ou nil si aucune minuterie ne correspond.
    remaining: (timer: number | string) -> number?,
}

-- Messages entre scripts
declare message: {
    -- S'abonne : la fonction reçoit (self, donnée, expéditeur) à chaque message.
    on: (name: string, callback: string) -> (),
    -- Se désabonne d'un message ; renvoie le nombre d'abonnements retirés.
    off: (name: string, callback: string?) -> number,
    -- Envoie un message à une entité, reçu au tick suivant.
    send: (id: EntityId, name: string, data: any?) -> (),
    -- Envoie un message à tous les abonnés, reçu au tick suivant.
    broadcast: (name: string, data: any?) -> (),
}

-- Qui est dans une zone
declare zone: {
    -- Numéros des entités présentes dans la Zone d'une entité.
    inside: (id: EntityId) -> {EntityId},
    -- Nombre d'entités dans la Zone d'une entité.
    count: (id: EntityId) -> number,
}

-- Rayons, vitesses, poussées, articulations
declare physics: {
    -- Premier objet touché en partant d'un point dans une direction, ou nil. Deux nombres : monde 2D, trois : monde 3D. ignore = entité à ne pas voir (souvent self).
    raycast: (origin: Vec2 | Vec3, direction: Vec2 | Vec3, distance: number?, ignore: EntityId?) -> RayHit?,
    -- Entités (avec collider) qui touchent un cercle ou une sphère, triées.
    overlap: (center: Vec2 | Vec3, radius: number, ignore: EntityId?) -> {EntityId},
    -- Vitesse d'un corps, en mètres par seconde.
    velocity: (id: EntityId) -> Vec2 | Vec3,
    -- Change la vitesse d'un corps (m/s).
    set_velocity: (id: EntityId, velocity: Vec2 | Vec3) -> (),
    -- Ajoute une vitesse à un corps (m/s), quelle que soit sa masse : saut, recul. Pour pousser sans arrêt depuis on_tick, multiplier par dt.
    push: (id: EntityId, velocity: Vec2 | Vec3) -> (),
    -- Donne un choc à un corps (en N·s) : plus il est lourd, moins il bouge.
    impulse: (id: EntityId, impulse: Vec2 | Vec3) -> (),
    -- Masse d'un corps en kg ; nil s'il est immobile ou pas encore simulé (il l'est dès le tick suivant).
    mass: (id: EntityId) -> number?,
    -- Relie un objet à un autre, ou au monde, et rend le rang de l'articulation (1 pour la première).
    join: (id: EntityId, joint: Joint) -> number,
    -- Commande une articulation : ouvrir une porte, lever une charge ; nil coupe le moteur.
    motor: (id: EntityId, motor: JointMotor?, index: number?) -> (),
    -- Angle, longueur et force de chaque articulation de l'objet ; vide avant le premier tick.
    joints: (id: EntityId) -> {JointState},
    -- Détache un objet : une articulation, ou toutes sans index.
    unjoin: (id: EntityId, index: number?) -> (),
    -- Gravité du monde 3D, ou du monde 2D avec true (m/s²).
    gravity: (flat: boolean?) -> Vec2 | Vec3,
    -- Change la gravité : deux nombres pour le monde 2D, trois pour le monde 3D.
    set_gravity: (gravity: Vec2 | Vec3) -> (),
}

-- Vêtements taillés sur un personnage
declare clothes: {
    -- Met des vêtements simulés : un nom suffit (short, pantalon, jupe, tshirt, chemise, robe, pull, veste, blouson, cape) ; ease va de 0 (près du corps) à 2 (très ample).
    wear: (args: {id: EntityId, pieces: {string | {garment: string, fabric: string?, color: {number}?, ease: number?, length: number?, density: number?, stretch: number?, bend: number?}}, replace: boolean?}) -> string,
    -- Ôte des vêtements simulés, ou tous si garments est absent.
    remove: (args: {id: EntityId, garments: {string}?}) -> string,
    -- Vêtements simulés que porte un personnage, de la peau vers l'extérieur.
    worn: (id: EntityId) -> {{garment: string, layer: number, fabric: string, color: {number}, ease: number, length: number, density_kg_m2: number, stretch_n_m: {number}, bend_n_m: number}},
    -- Vêtements que l'on sait tailler et étoffes, avec leurs grandeurs réelles.
    catalog: () -> {garments: {{garment: string, label: string, covers: string, layer: number, fabric: string}}, fabrics: {{fabric: string, label: string, usage: string, density_kg_m2: number, stretch_n_m: {number}, shear_n_m: number, bend_n_m: number, thickness_mm: number, friction: number}}},
}

-- Prendre, donner, lancer, pousser
declare hands: {
    -- Le personnage prend un objet à portée de bras ; la prise est choisie d'après sa forme, son poids et son nom. Les ordres d'un même personnage s'enchaînent.
    take: (id: EntityId, item: EntityId, hand: "right" | "left" | nil, grip: string?) -> (),
    -- Soulève un objet lourd : dans les bras, sur l'épaule, dans le dos, ou tiré au sol ; `with` prend l'autre bout. Le poids penche, ralentit et fatigue le personnage. `hands.put` le pose, `hands.drop` le lâche.
    lift: (id: EntityId, item: EntityId, way: "arms" | "shoulder" | "back" | "drag" | nil, with: EntityId?) -> (),
    -- Donne l'objet tenu à un autre personnage, à moins de 1,35 m.
    give: (id: EntityId, to: EntityId, hand: "right" | "left" | nil) -> (),
    -- Passe l'objet tenu dans l'autre main.
    pass: (id: EntityId) -> (),
    -- Pose l'objet tenu : son origine arrive au point `at` du monde, tournée de `yaw` degrés.
    put: (id: EntityId, at: Vec3, yaw: number?, hand: "right" | "left" | nil) -> (),
    -- Lance l'objet tenu vers un point du monde, ou droit devant. La vitesse dépend du poids de l'objet.
    throw: (id: EntityId, at: Vec3?, hand: "right" | "left" | nil) -> (),
    -- Lâche l'objet tenu.
    drop: (id: EntityId, hand: "right" | "left" | nil) -> (),
    -- Pousse des deux mains l'objet placé devant le personnage : force en newtons (250), durée en secondes (1).
    push: (id: EntityId, item: EntityId, force: number?, seconds: number?) -> (),
    -- Tourne sur place un objet fixe (clé dans une serrure, levier, vanne) autour de son origine ; axe Z de l'objet par défaut.
    turn: (id: EntityId, item: EntityId, degrees: number, axis: Vec3?, seconds: number?, hand: "right" | "left" | nil) -> (),
    -- Objet tenu par une main, ou par l'une des deux ; nil si elles sont vides.
    held: (id: EntityId, hand: "right" | "left" | nil) -> EntityId?,
    -- Vrai tant qu'un geste est en cours ou attend.
    busy: (id: EntityId) -> boolean,
    -- Dernier événement des mains du personnage : taken, given, put, thrown, dropped, slipped, pushed, turned, ou failed avec la raison.
    last_event: (id: EntityId) -> {what: string, item: EntityId, tick: number, detail: string}?,
}

-- Matériaux réels : poids, frottement, son, aspect
declare material: {
    -- Donne une matière réelle à une entité : poids, frottement, rebond, son et aspect.
    apply: (args: {entity: EntityId, material: string, finish: string?, wet: boolean?}) -> {material: string, finish: string, physics: any, assumptions: {string}},
    -- Fiche d'un matériau : grandeurs avec unité, marge et source, et propriétés inconnues.
    info: (args: {material: string}) -> any,
    -- Frottement et rebond entre deux matériaux, à sec, mouillés ou lubrifiés.
    contact: (args: {a: string, b: string, surface: ("dry" | "wet" | "lubricated")?}) -> {static_friction: any, kinetic_friction: any, restitution: any},
    -- Fiche d'un élément du tableau périodique, par symbole, nom ou numéro.
    element: (args: {element: string}) -> any,
    -- Identifiants des matériaux dont le nom contient query, le plus proche d'abord.
    list: (args: {query: string?, family: string?}) -> {string},
}

-- Liquides réels : cuves, lacs, flottaison, reflets
declare liquid: {
    -- Crée ou modifie une cuve de vrais liquides, rangés par densité, et renvoie son identifiant.
    tank: (args: {id: EntityId?, position: {number}?, size: {number}?, contents: {{liquid: string, liters: number}}?, add: {{liquid: string, liters: number}}?, outlet: {diameter: number?, length: number?, height: number?, open: boolean?, into: EntityId?}?, glass: boolean?}) -> EntityId,
    -- Crée ou modifie un lac, une mer ou une rivière de n'importe quel liquide.
    surface: (args: {id: EntityId?, position: {number}?, size: {number}?, depth: number?, liquid: string?, wave_height: number?, flow: {number}?}) -> EntityId,
    -- Niveaux et débits des cuves, volume des étendues qui coulent, terrain creusé et déposé, gouttes en l'air, part immergée des objets, au dernier tick.
    state: (args: {id: EntityId?}) -> {tanks: {any}, flows: {any}, worn_grounds: {any}, drops: {any}, bodies: {any}, problems: {string}},
    -- Reflet selon l'angle (degrés) et couleur selon l'épaisseur (mètres) d'un liquide.
    optics: (args: {liquid: string, angles: {number}?, meters: {number}?}) -> any,
    -- Crée ou modifie une étendue où un liquide coule sur le sol, déborde et inonde.
    flow: (args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, cell: number?, liquid: string?, pools: {{level: number, min: {number}, max: {number}}}?, edges: any?, ground: string?, yield_stress: number?, rain: number?, absorption: number?, erosion: number?, soil: string?, reset: boolean?}) -> EntityId,
    -- Crée ou modifie une source ; un débit négatif pompe, vers la cuve ou l'entité « into ».
    source: (args: {id: EntityId?, name: string?, position: {number}?, liters_per_second: number?, radius: number?, open: boolean?, into: EntityId?, jet: {number}?, from: EntityId?, liquid: string?, celsius: number?}) -> EntityId,
    -- Crée ou modifie une vanne ; « opening » va de 0 (fermée) à 1 (levée).
    gate: (args: {id: EntityId?, name: string?, position: {number}?, yaw: number?, width: number?, height: number?, opening: number?}) -> EntityId,
    -- Verse un seau (ou en retire, si négatif) et renvoie l'étendue qui l'a reçu.
    pour: (args: {position: {number}, liters: number, radius: number?, liquid: string?, velocity: {number}?}) -> EntityId,
    -- Crée ou modifie une vraie mer, établie sous son vent (m/s) ; la hauteur des vagues ne se règle pas, le vent la donne.
    sea: (args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, depth: number?, wind: number?, toward: {number}?, fetch_km: number?, wind_hours: number?, swells: {{height: number, period: number, toward: {number}?}}?}) -> EntityId,
    -- Eau en un point, vagues comprises : sous l'eau ou non, hauteur de la surface, profondeur, courant.
    at: (position: {number}) -> {position: {number}, wet: boolean, surface: number?, depth: number?, velocity: {number}?},
}

-- Corps humain : chair, muscles, chutes de référence
declare body: {
    -- Mène un personnage à un point du monde : il marche, nage, saute, grimpe et se hisse selon ce qu'il rencontre. Sans point, il s'arrête.
    travel: (id: EntityId, to: Vec3?, speed: number?, sprint: boolean?) -> (),
    -- Ce que fait le corps d'un personnage : marche, grimpe, nage ; charge portée, fatigue, trajet en cours. nil sans CharacterController.
    state: (id: EntityId) -> {position: Vec3?, does: string, grounded: boolean, speed: number, vertical_speed: number, load: number, loaded_pace: number, lean: number, fatigue: number, winded: boolean, travel: {status: string, next: number, points: number, seconds: number, distance: number, swum_seconds: number, climbed_seconds: number, jumps: number, arrived: boolean}?}?,
    -- Monte le décor d'une chute de référence autour du personnage et le fait tomber une demi-seconde plus tard.
    fall: (id: EntityId, fall: "trip" | "push" | "faint" | "stairs" | "flat" | "jump_roll" | "slope", position: Vec3?) -> (),
    -- Règle le corps d'un personnage : épaisseur et fermeté de la chair, tonus des muscles (1 = moyens), masse en kg. Ce qui n'est pas donné reste.
    set: (id: EntityId, settings: {corpulence: number?, firmness: number?, tone: number?, mass: number?, visible: boolean?}) -> (),
    -- Montre la peau, les muscles, le squelette, la déformation de la chair ou l'intérieur du corps, et active body.measure.
    study: (id: EntityId, view: "skin" | "muscles" | "bones" | "strain" | "inside") -> (),
    -- Mesures d'un personnage étudié : force du sol (N), vitesse du bassin (m/s), déformation de la chair (mm), maintenant et au plus fort de la chute. nil avant le premier tick d'étude.
    measure: (id: EntityId) -> {seconds: number, ground_force: number, peak_ground_force: number, pelvis_speed: number, peak_pelvis_speed: number, deformation: number, peak_deformation: number}?,
}

-- Créatures qui marchent : ordres, bousculades, état
declare creature: {
    -- Dit à une créature où aller : vers un but, derrière une entité, ou à une vitesse (m/s, rad/s). Sans rien d'autre que entity, elle s'arrête.
    walk: (args: {entity: EntityId, speed: number?, aside: number?, turn: number?, goal: {number}?, follow: EntityId?, stop: number?}) -> boolean,
    -- Bouscule une créature : velocity (m/s) s'ajoute à la vitesse de tout son corps.
    push: (args: {entity: EntityId, velocity: {number}}) -> boolean,
    -- État d'une créature : debout, tombée ou en train de se relever, vitesse, chemin parcouru, arrivée à son but.
    state: (entity: EntityId) -> {stance: string, falls: number, speed: number, walked: number, arrived: boolean, legs: number, mass: number, cruise_speed: number, problem: string?},
}

-- Gaz réels : pression, fuites, vérins, explosions
declare gas: {
    -- Crée ou règle un volume de gaz réel : kind = "room", "tank", "balloon" ou "cabin" ; pression en bars au-dessus de l'air, température en °C.
    volume: (args: {id: EntityId?, name: string?, kind: string?, position: {number}?, size: {number}?, shape: string?, gas: string?, mix: {{gas: string, share: number?, mass: number?}}?, add: {{gas: string, share: number?, mass: number?}}?, pressure: number?, mass: number?, temperature: number?, heating: number?, insulated: boolean?, shell: {material: string?, thickness_mm: number?}?, breakable: boolean?, movable: boolean?}) -> EntityId,
    -- Relie deux volumes de gaz (trou, porte, tuyau, vanne, pompe) ; sans « to », le gaz fuit dans l'air autour.
    link: (args: {id: EntityId?, name: string?, from: EntityId?, to: EntityId?, position: {number}?, diameter: number?, length: number?, open: number?, one_way: boolean?, pump: {flow: number?, max_pressure: number?, on: boolean?}?}) -> EntityId,
    -- Crée un vérin et renvoie sa tige, ou la commande : drive = 1 la sort, -1 la rentre, 0 l'arrête. « flow » (L/min) en fait un vérin hydraulique.
    piston: (args: {id: EntityId?, name: string?, position: {number}?, direction: {number}?, diameter: number?, rod: number?, stroke: number?, chamber: EntityId?, pressure: number?, flow: number?, drive: number?}) -> EntityId,
    -- Allume une étincelle dans un volume ; erreur si le mélange ne peut pas brûler.
    ignite: (args: {id: EntityId}) -> EntityId,
    -- Fait exploser une charge (kg de TNT) : onde de choc, objets projetés, boule de feu.
    blast: (args: {name: string?, position: {number}?, tnt: number?}) -> EntityId,
    -- Pressions, températures, débits, forces et explosions du dernier tick.
    state: (args: {id: EntityId?}) -> {volumes: {any}, openings: {any}, pistons: {any}, blasts: {any}, problems: {string}},
    -- Pression en un point : altitude, profondeur sous l'eau ou intérieur d'un volume.
    pressure: (args: {point: {number}}) -> {point: {number}, absolute_bars: number, temperature_celsius: number, density: number, depth: number, liquid: string?, inside: EntityId?},
}

-- Chaleur et feu : allumer, éteindre, mesurer
declare heat: {
    -- Allume, chauffe ou refroidit un objet en vraie matière ou une cuve ; renvoie son identifiant.
    object: (args: {id: EntityId, ignite: boolean?, watts: number?, celsius: number?, face: string?, insulated: boolean?, seconds: number?, start_celsius: number?, stop: boolean?}) -> EntityId,
    -- Crée ou modifie l'air d'une pièce fermée : chaleur, oxygène et fumée.
    room: (args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, opening: {number}?, open: boolean?}) -> EntityId,
    -- Verse de l'eau ("water") ou de la mousse ("foam") sur un objet ou un endroit.
    spray: (args: {id: EntityId?, name: string?, target: EntityId?, position: {number}?, agent: string?, liters_per_minute: number?, radius: number?, liters: number?, on: boolean?}) -> EntityId,
    -- Températures en °C, flammes, combustible et résistance restants de tout ce qui est chaud.
    state: (args: {id: EntityId?}) -> {objects: {any}, rooms: {any}, computed: number, problems: {string}},
    -- Ce que subit quelqu'un à cet endroit ; danger : "aucun", "douloureux" ou "mortel".
    at: (position: {number}) -> {air_celsius: number, oxygen_percent: number, smoke_g_per_m3: number, radiation_kw_per_m2: number, in_flames: boolean, danger: string},
    -- Couleur d'un objet chauffé à cette température (loi de Planck).
    glow: (celsius: number) -> {celsius: number, color: {number}, luminance_cd_per_m2: number, visible: boolean},
    -- Un feu (SmokeFire) face aux lois mesurées sur de vrais feux. `measure = true` demande l'essai, prêt quand `ready` est vrai ; il faut un rendu, jamais sur un serveur sans image.
    fire_profile: (args: {id: EntityId, measure: boolean?, seconds: number?}) -> {ready: boolean, law: {flame_height: number, puffing: number}, flame_height: number?, puffing: number?, heat_kw: number?, points: {any}, checks: {any}},
}

-- Électricité : brancher, couper, réparer, mesurer
declare electric: {
    -- Crée, règle ou répare un appareil : battery, generator, lamp, motor, heater, resistor, appliance, switch, fuse, breaker, transformer, electromagnet ou socket.
    device: (args: {id: EntityId?, name: string?, position: {number}?, kind: string?, sealed: boolean?, repair: boolean?, volts: number?, watts: number?, watt_hours: number?, charge: number?, rechargeable: boolean?, ohms: number?, on: boolean?, earthed: boolean?, lamp: string?, rpm: number?, load: number?, blocked: boolean?, closed: boolean?, amps: number?, differential: number?, primary: number?, secondary: number?, turns: number?, pole: number?}) -> EntityId,
    -- Relie deux appareils (deux fils : aller et retour) ou règle un câble ; section en mm².
    cable: (args: {id: EntityId?, name: string?, from: EntityId?, to: EntityId?, from_pole: string?, to_pole: string?, material: string?, section: number?, wires: number?, length: number?, path: {{number}}?, insulated: boolean?, cut: boolean?, flexible: boolean?, strands: number?, broken: number?, repair: boolean?}) -> EntityId,
    -- Crée un aimant permanent ou aimante un objet : il tire le fer, l'acier et les autres aimants.
    magnet: (args: {id: EntityId?, name: string?, position: {number}?, tesla: number?, size: {number}?}) -> EntityId,
    -- Fait tomber la foudre autour d'un point, sur ce qui dépasse le plus ; renvoie l'éclair.
    strike: (args: {position: {number}, kiloamps: number?}) -> EntityId,
    -- Tensions, courants, puissances, températures et pannes de tous les circuits, ou d'un seul appareil.
    state: (args: {id: EntityId?}) -> {devices: {any}, cables: {any}, faults: {any}, shocked: {any}, problems: {string}, total: any, listed: boolean, active_circuits: number, last_strike: any},
}

-- Atelier de véhicules : créer, régler, réparer pièce par pièce
declare vehicle: {
    -- Crée un véhicule d'une phrase, d'un exemple ou de pièces, et le pose dans la scène.
    create: (args: {text: string?, example: string?, family: string?, parts: any?, trailers: any?, assist: number?, wear: number?, instruments: boolean?, color: string?, position: {number}?, yaw: number?, name: string?}) -> EntityId,
    -- Noms des exemples de l'atelier : un ou plusieurs par famille de véhicule.
    examples: () -> {string},
    -- Masse (kg), vitesse, énergie restante (0 à 1) et état de chaque pièce (0 à 100).
    state: (vehicle: EntityId) -> {family: string, mass: number, speed_kmh: number, energy_left: number, parts: {{name: string, kind: string, state: number}}},
    -- Règle une pièce pendant la partie, ou en ajoute une (kind, size), et renvoie la masse du véhicule (kg).
    set_part: (vehicle: EntityId, part: string, settings: any) -> number,
    -- Instruments de bord d'un aéronef : vitesse dans l'air, hauteur, montée, assiette, volets, train, rotor et alertes.
    instruments: (vehicle: EntityId) -> {airspeed_kmh: number, ground_speed_kmh: number, altitude_m: number, height_m: number, climb_ms: number, heading_deg: number, pitch_deg: number, bank_deg: number, throttle_percent: number, engine_on: boolean?, rotor_percent: number?, flaps_percent: number?, gear_percent: number?, canopy_percent: number?, stall_kmh: number?, ice_percent: number, energy_percent: number, alerts: {string}},
    -- Tient les commandes d'un véhicule sans joueur, jusqu'au prochain appel : throttle et steer valent -1, 0 ou 1 ; boutons d'un aéronef : throttle_up, throttle_down, yaw_left, yaw_right, config (volets, train, parachute), engine ; horn = true klaxonne.
    drive: (vehicle: EntityId, controls: {throttle: number?, steer: number?, buttons: {string}?, horn: boolean?}) -> (),
    -- Retire une pièce et renvoie la masse du véhicule (kg).
    remove_part: (vehicle: EntityId, part: string) -> number,
    -- Attelle des remorques ou des wagons (noms, ou tables example, count, parts), et renvoie leur nombre. Une table vide dételle.
    set_trailers: (vehicle: EntityId, trailers: any) -> number,
    -- Place tourelle et bras hydraulique (degrés par nom de pièce) et charge le bout du bras (kg). Renvoie le bout du bras et la charge que les vérins lèvent encore.
    set_arm: (vehicle: EntityId, angles: any, payload: number?) -> {tip: {number}, payload: number, lift_limit: number},
    -- Trace une voie ferrée : points {x, z} posés sur le terrain, ou {x, y, z}. Un bout posé près d'une autre voie s'y raccorde par un aiguillage ; siding_of trace seul un évitement.
    rails: (args: {points: {{number}}?, closed: boolean?, gauge: number?, name: string?, siding_of: EntityId?, position: {number}?, length: number?, right: boolean?}) -> EntityId,
    -- Manœuvre les aiguillages qui mènent à une voie : vers elle (true), tout droit (false), ou l'inverse de maintenant sans valeur. Renvoie leur nouvelle position.
    switch_rails: (track: EntityId, open: boolean?) -> boolean,
    -- Répare une pièce, ou tout le véhicule et son plein, et renvoie les pièces réparées. Pièces de l'atelier (« moteur ») ou de carrosserie, en anglais ou en français : hood, door_fl, « portière avant gauche », « vitres », body pour la tôle.
    repair: (vehicle: EntityId, part: string?) -> {string},
    -- Carrosserie d'un véhicule : enfoncements (cm), vitres et feux cassés, pièces qui pendent ou tombées, moteur (none, smoke, fire, burnt) et effet sur la conduite (%).
    damage: (vehicle: EntityId) -> {intact: boolean, unbreakable: string?, dents: {{face: string, depth_cm: number, width_cm: number, height_cm: number, at: {number}}}, broken: {string}, hanging: {string}, fallen: {string}, cracks: number, engine: string, driving_percent: {front: number, rear: number, left: number, right: number}, known_parts: {string}, on_ground: {{id: EntityId, part: string, position: {number}}}, shell: {enabled: boolean, material: string, stiffness: number, hold: number, glass: boolean, fire: boolean, fire_seconds: number, debris_seconds: number}},
    -- Frappe un véhicule comme un vrai choc, sans le déplacer, et renvoie ce qui a cassé. side : front, rear, left, right, roof, front_left, front_right, rear_left, rear_right ; width : 4 m un mur, 0.3 un poteau. trial, seul, sur une voiture neuve : essai normalisé (wall_50, wall_56, pole_front_40, pole_side_32) comparé à de vrais essais. Chaque choc, vrai ou d'essai, envoie aussi le message « vehicle_damage ».
    crash: (vehicle: EntityId, args: {side: string?, point: {number}?, direction: {number}?, speed_kmh: number?, energy_kj: number?, width: number?, trial: string?}?) -> {speed_kmh: number, energy_kj: number, face: string, depth_cm: number, broken: {string}, hanging: {string}, fallen: {string}, engine: string, jolt_kmh: number, driving_percent: {front: number, rear: number, left: number, right: number}, black_box: {[string]: any}?, trial: {trial: string, about: string, ok: boolean, rows: {{name: string, unit: string, value: number, expected: number, range: {number}, ok: boolean}}}?},
    -- Boîte noire d'un véhicule : ses quatre derniers chocs, du plus ancien au plus récent, le plus violent toujours gardé. Pic de décélération (g) et son moment, durée, rebond, force, enfoncement le plus grand puis restant, énergies ; decel_g et crush_cm sont les courbes, un point tous les 2 ms depuis le contact. Une réparation complète la vide.
    black_box: (vehicle: EntityId) -> {{tick: number, push: {number}, fixed: boolean, speed_kmh: number, change_kmh: number, peak_g: number, peak_ms: number, pulse_ms: number, stop_ms: number, rebound: number, force_kn: number, depth_cm: {number}, lost_kj: number, sheet_kj: number, rub_kj: number, parts_kj: number, decel_g: {number}, crush_cm: {number}}},
    -- Règle la casse d'un véhicule : matière et raideur de la tôle (3 : blindée, 0.3 : tôle de cinéma), tenue des pièces, verre, feu, durée des pièces au sol. Un réglage absent ne change pas.
    shell: (vehicle: EntityId, settings: {enabled: boolean?, material: string?, stiffness: number?, hold: number?, glass: boolean?, fire: boolean?, fire_seconds: number?, debris_seconds: number?}) -> (),
    -- Bateau ou sous-marin : tirant d'eau, stabilité, profondeur, eau embarquée et état de chaque compartiment.
    naval: (vehicle: EntityId) -> {draft_m: number?, freeboard_m: number?, metacentre_m: number?, capsize_deg: number?, displacement_m3: number, crush_depth_m: number?, dive_trim_deg: number?, depth_m: number?, flooded_kg: number, ballast_percent: number, air_percent: number, compartments: {{volume_m3: number, water_percent: number, hole_cm2: number}}},
    -- Perce la coque (0 bouche le trou), remplit ou vide un compartiment : 0 à l'avant, tous sans numéro.
    leak: (vehicle: EntityId, args: {compartment: number?, hole_cm2: number?, water_percent: number?}) -> (),
    -- Sonar du véhicule : "active" (par défaut) émet et mesure la distance, mais se fait entendre ; "passive" n'écoute que les bruits et ne donne qu'une direction.
    sonar: (vehicle: EntityId, mode: string?) -> {mode: string, under_water: boolean, sound_speed_ms: number, below_m: number, reach_m: number, contacts: {{id: EntityId, name: string?, bearing_deg: number, margin_db: number, range_m: number?, depth_m: number?, echo_s: number?, closing_ms: number?}}, heard_by: {EntityId}},
    -- Ouvre, règle ou commande une voiture ; un champ absent ne change pas. doors et windows : un nombre de 0 (fermé) à 1 pour toutes, ou { fl = 1 } (fl, fr, rl, rr). wipers : auto (au capteur de pluie, par défaut), off, pause, slow, fast. gearbox : automatic ou manual, puis gear : -1 marche arrière, 0 point mort, 1 à 8. cutaway : carrosserie transparente ; slow_motion : 0.01 montre le moteur cent fois plus lent. horn = true klaxonne jusqu'à horn = false. press enfonce un bouton du modèle et fait ce qu'il commande.
    equip: (vehicle: EntityId, settings: {doors: any?, windows: any?, hood: number?, trunk: number?, wipers: string?, rear_wiper: boolean?, parking_brake: boolean?, aids: boolean?, gearbox: string?, gear: number?, engine: boolean?, horn: boolean?, switches: {[string]: boolean}?, knobs: {[string]: number}?, cutaway: boolean?, slow_motion: number?, press: string?}) -> (),
    -- Équipement d'une voiture : ouvertures, boîte, boutons enfoncés (switches), et noms des boutons de son modèle (controls). mechanics : son moteur est modélisé pièce par pièce.
    equipment: (vehicle: EntityId) -> {doors: {number}, windows: {number}, hood: number, trunk: number, wipers: string, rear_wiper: boolean, parking_brake: boolean, aids: boolean, gearbox: string, gear: number, engine: boolean, horn: boolean, switches: {string}, knobs: {[string]: number}, cutaway: boolean, slow_motion: number, controls: {string}, mechanics: boolean, gears: number?},
    -- Montre et règle la mécanique d'une voiture : moteur, boîte, différentiel, échappement et roulements calculés d'après ses réglages. view : closed, hood, transparent, section ou exploded ; focus : engine, gearbox, differential, exhaust, bearings ou all ; gear : -1 à 8 ; labels : noms des pièces ; flow : trajet du couple. cylinders (1 à 16) et layout (en_ligne, v, a_plat, electrique) choisissent le moteur, gears la boîte. remove et refit démontent et remontent une pièce (refit "all" : toutes), replace la remplace par un modèle .glb. faults : pannes qui changent l'image, le bruit et la conduite ; repair remet tout à neuf.
    show_mechanics: (vehicle: EntityId, settings: {view: string?, gear: number?, slow_motion: number?, focus: string?, exploded: number?, section: boolean?, transparent: boolean?, hood: number?, labels: boolean?, flow: boolean?, bench: boolean?, cylinders: number?, layout: string?, gears: {number}?, gearbox: string?, remove: any?, refit: any?, replace: {[string]: string}?, faults: {dead_cylinders: {number}?, belt: boolean?, timing: boolean?, mount: boolean?, gear: number?}?, repair: boolean?}) -> (),
    -- État de la mécanique d'une voiture : cylindrée et ordre d'allumage, dents et démultiplications, vitesse de chaque arbre (tr/min), pannes et noms des pièces. parts : engine, gearbox, differential, exhaust, bearings ou all, donne l'état de chaque pièce (ok, removed, replaced, dead, broken) et sa vitesse.
    mechanics: (vehicle: EntityId, parts: string?) -> {engine: any, gearbox: any, rpm: {crankshaft: number, camshaft: number, input: number, countershaft: number, output: number, wheels: {number}}, health: {running: boolean, torque_percent: number, power_steering: boolean, driveline: boolean, mounts: boolean}, view: any, faults: any, removed: {string}, replaced: {[string]: string}, part_names: {[string]: {string}}?, parts: {{name: string, group: string, state: string, rpm: number?}}?},
    -- Pose un moteur complet dans une voiture, un camion ou une moto : pièce 3D, puissance, poids et bruit. describe : une phrase, ex. « un V8 6,2 L avec double sortie sport » ; block : un moteur tout prêt (v8-sport, six-a-plat, moto-v2, camion-six…) ; change : pièce par pièce (cylinders, bank_angle, firing_order, supercharger, wear, exhaust = { muffler_l, outlets… }), la puissance est recalculée ; power_kw l'impose ; celsius : température, il chauffe en tournant.
    set_engine: (vehicle: EntityId, settings: {describe: string?, block: string?, change: any?, power_kw: number?, celsius: number?}) -> (),
    -- Moteur d'un véhicule : nom, puissance, couple, poids, ordre d'allumage, température, réglages et pièces de l'échappement. Mesure aussi son bruit, ce qui prend quelques dizaines de millisecondes : à appeler une fois, pas à chaque tick.
    engine: (vehicle: EntityId) -> {engine: string, power_kw: number, power_ch: number, power_rpm: number, torque_nm: number, torque_rpm: number, engine_mass: number, firing_order: {number}?, bank_angle: number?, celsius: number, settings: any, sound: {{rpm: number, firing_hz: number, heard_hz: number, level_db: number}}, note: string?},
    -- Ce que fait chaque roue d'une voiture réaliste, dans l'ordre avant gauche, avant droite, arrière gauche, arrière droite : charge sur le sol (N, et au repos), débattement (mm), dérive et braquage (degrés), glissement (%, -100 quand elle bloque), vitesse et part de l'adhérence utilisée.
    wheels: (vehicle: EntityId) -> {{wheel: string, load_n: number, rest_n: number, travel_mm: number, slip_angle_deg: number, slip_percent: number, speed_kmh: number, angle_deg: number, grip_used_percent: number}},
    -- Refait les essais de la vidéo de référence avec cette voiture, sans toucher à la scène, et rend le tableau : accélération, passages de rapport, freinage, braquage, virage et dos-d'âne. Quelques millisecondes : à appeler une fois, pas à chaque tick.
    compare: (vehicle: EntityId) -> {ok: boolean, lines: {{trial: string, what: string, unit: string, measured: number, expected: number, low: number, high: number?, ok: boolean}}},
    -- Bouton du modèle que l'on regarde, ou portière dont on regarde la poignée, à portée de main ; nil sinon. À donner ensuite à vehicle.equip par press.
    control_at: (vehicle: EntityId, eye: {number}, direction: {number}) -> string?,
}

-- Casse et corps mous : murs, vitres, caisses, objets déformables
declare destruction: {
    -- Crée un objet cassable (wall, pane, floor, crate, vase, block), rend cassable un objet existant ou le répare. Sa résistance est celle de sa matière réelle.
    object: (args: {id: EntityId?, kind: string?, name: string?, position: {number}?, size: {number}?, yaw: number?, material: string?, finish: string?, pieces: number?, shell: number?, anchors: string?, strength: number?, joint: number?, grain: string?, seed: number?, movable: boolean?, repair: boolean?}) -> EntityId,
    -- Frappe un objet cassable au prochain tick ; renvoie vrai s'il va céder.
    hit: (args: {id: EntityId, point: {number}?, direction: {number}?, speed: number?, mass: number?, radius: number?, material: string?, by: EntityId?}) -> boolean,
    -- Crée un objet mou (box, ball, capsule, cylinder) ou rend mou un objet existant. Il se déforme selon la rigidité réelle de sa matière, ou young (MPa).
    soft: (args: {id: EntityId?, name: string?, shape: string?, size: {number}?, position: {number}?, material: string?, young: number?, poisson: number?, density: number?, friction: number?, damping: number?, strength: number?, cells: number?, pinned: boolean?}) -> EntityId,
    -- Pose une machine d'essai qui casse une matière, courbe en direct (trial : tension, compression, bending, impact), ou relance celle de id.
    bench: (args: {id: EntityId?, of: EntityId?, name: string?, position: {number}?, yaw: number?, duration: number?, run: boolean?, progress: number?, material: string?, trial: string?, size: {number}?, notch: number?, rebar: number?, grain: number?, mass: number?, speed: number?}) -> EntityId,
    -- Essaie une matière par le calcul seul : courbe, force, contrainte et écart avec la valeur mesurée (expected).
    test: (args: {of: EntityId?, material: string?, trial: string?, size: {number}?, notch: number?, rebar: number?, grain: number?, mass: number?, speed: number?}) -> any,
    -- Résistance des objets cassables, morceaux des objets brisés, forme des objets mous, dernières cassures.
    state: (args: {id: EntityId?}) -> {breakable: {any}, broken: {any}, soft: {any}, benches: {any}, breaks: {any}, problems: {any}, totals: any},
    -- Limite les débris gardés, les morceaux par objet et le débit par joueur.
    settings: (args: {max_debris: number?, max_pieces: number?, network_kb: number?}) -> EntityId,
}

-- Sable, neige et boue : sols, dunes, traces, force du sol, essais
declare soil: {
    -- Pose une étendue de sable, de neige ou de boue où l'on s'enfonce (soil : sand, snow, mud), ou change celle de id.
    ground: (args: {id: EntityId?, name: string?, position: {number}?, size: {number}?, soil: string?, depth: number?, cell: number?, mounds: {any}?, reset: boolean?}) -> EntityId,
    -- Façonne un sol meuble : dune, hole (un trou) ou heap (un tas versé).
    shape: (args: {shape: string, position: {number}, soil: string?, radius: {number}?, height: number?, liters: number?, yaw: number?, leave: boolean?}) -> EntityId,
    -- Masse, relief et traces des sols meubles, surface à chaque point, et force reçue par tout ce qui les touche.
    state: (args: {id: EntityId?, points: {{number}}?}) -> {grounds: {any}, points: {any}, felt: {any}},
    -- Ce que le sol meuble rend à une entité : force (N), enfoncement (m), vitesse (m/s) et part de l'allure gardée (pace). Rien si elle ne touche ni sable, ni neige, ni boue.
    felt: (args: {id: EntityId}) -> {id: EntityId, by: string, soil: string, force: number, peak_force: number?, sink: number, speed: number, pace: number?, drag: number?}?,
    -- Pose un banc où un essai se rejoue en vrais grains (trial : cylinder, step, wheel, slope), ou change celui de id.
    bench: (args: {id: EntityId?, of: EntityId?, name: string?, position: {number}?, yaw: number?, trial: string?, soil: string?, load: number?, slope: number?, speed: number?, at: number?}) -> EntityId,
    -- Résultat d'un essai de sable, de neige ou de boue : forces, enfoncement, écart avec la valeur attendue. Le premier appel lance le calcul et rend progress (0 à 1) ; rappeler jusqu'à verdict.
    trial: (args: {of: EntityId?, trial: string?, soil: string?, load: number?, slope: number?}) -> any,
}

-- Budget de temps : limiter une simulation, voir ce qui est allégé
declare detail: {
    -- Limite le temps d'une image (frame_ms), des règles du jeu (game_ms) ou d'une famille de simulations (system et ms) ; 0 retire la limite. eased dit ce qui est allégé et l'erreur que cela coûte.
    settings: (args: {frame_ms: number?, game_ms: number?, system: string?, ms: number?, everything: boolean?}) -> {settings: any, pools: {any}, systems: {any}, others: {any}, tick_stages: {any}, eased: any, missed: {string}},
    -- Coût, niveau et erreur de chaque simulation à détail variable, et ce qui est allégé faute de temps.
    state: (args: {}) -> {settings: any, pools: {any}, systems: {any}, others: {any}, tick_stages: {any}, eased: any, missed: {string}},
}

-- Vaisseaux spatiaux : orbites, amarrage, passagers
declare space: {
    -- Règle le ciel : "terre", "terre_lune" ou "petite" planète, lieu du centre du monde, temps accéléré en solo.
    system: (args: {preset: string?, home: string?, latitude: number?, longitude: number?, warp: number?}) -> EntityId,
    -- Crée ou modifie un vaisseau : "rocket", "shuttle" (pilotage facile), "lander" ou "station", au sol ou en orbite.
    ship: (args: {id: EntityId?, kind: string?, name: string?, position: {number}?, orbit: {altitude: number, inclination: number?, ahead: number?}?, plan: {[string]: any}?, cabin: {[string]: any}?}) -> EntityId,
    -- Pilote un vaisseau : but de l'ordinateur de bord ("orbit", "dock", "land" au point de départ ou à `at`, "undock", "stop") ou commandes à la main.
    fly: (args: {id: EntityId, goal: string?, altitude: number?, target: EntityId?, at: {number}?, throttle: number?, slide: {number}?, turn: {number}?, hold: string?, heading: {number}?, separate: boolean?, keys: {string}?}) -> EntityId,
    -- Fait monter une entité à bord ; elle y marche normalement, en vol aussi.
    board: (who: EntityId, ship: EntityId, at: {number}?) -> EntityId,
    -- Donne les commandes du vaisseau à quelqu'un déjà à bord, ou les lui retire avec false. Un joueur connecté pilote alors au clavier, à la manette ou au doigt.
    pilot: (who: EntityId, on: boolean?) -> EntityId,
    -- Fait descendre une entité au pied de son vaisseau posé.
    leave: (who: EntityId) -> EntityId,
    -- Vaisseau à bord duquel se trouve une entité, ou nil.
    aboard: (who: EntityId) -> EntityId?,
    -- Mesures d'un vaisseau : altitude, speed, orbit, fuel, delta_v, landed, docked_to, computer, helm (pilote)…
    state: (ship: EntityId) -> {[string]: any},
}

-- Bâtiments qui portent une charge et s'effondrent, explosions, débris
declare structure: {
    -- Crée un élément porteur (post, beam, slab, wall) ou un immeuble (building), rend porteuses les constructions des joueurs (pieces) ou un objet existant, ou répare. Renvoie les éléments touchés.
    object: (args: {id: EntityId?, kind: string?, name: string?, position: {number}?, size: {number}?, yaw: number?, material: string?, finish: string?, rebar: number?, tie: number?, resting: boolean?, load: number?, strength: number?, joint: number?, shell: number?, floors: number?, bays: {number}?, bay: number?, storey: number?, cast: boolean?, repair: boolean?}) -> {EntityId},
    -- Déblaie les morceaux détachés et les éléments tombés d'une zone, d'un objet ou de la scène ; renvoie leur nombre.
    clear: (args: {id: EntityId?, position: {number}?, radius: number?}) -> number,
    -- Part de la résistance employée par chaque élément (used, 1 = rupture), éléments tombés et brisés, dernières ruptures.
    state: (args: {id: EntityId?}) -> {totals: any, most_loaded: {any}, fallen: {EntityId}, broken: {EntityId}, breaks: {any}, problems: {any}},
}

-- Vent réel : force, abris, ventilateurs, drapeaux
declare wind: {
    -- Règle le vent : force de 0 à 12 (Beaufort) et point cardinal d'où il vient, ou vitesse en m/s.
    set: (args: {beaufort: number?, from: string?, speed: number?, x: number?, z: number?, gusts: number?, ground: string?}) -> EntityId,
    -- Crée ou modifie un vent local : "fan" (ventilateur), "rotor" (hélicoptère) ou "tornado".
    source: (args: {id: EntityId?, name: string?, kind: string?, position: {number}?, direction: {number}?, radius: number?, speed: number?, height: number?, on: boolean?}) -> EntityId,
    -- Crée ou modifie un tissu dans le vent : "side" (drapeau), "top" (rideau) ou "corners" (voile) ; fabric : jersey, toile, polyester, laine, cuir ou soie.
    cloth: (args: {id: EntityId?, name: string?, position: {number}?, yaw: number?, size: {number}?, pins: string?, fabric: string?, density: number?, stretch: number?, bend: number?, colors: {{number}}?}) -> EntityId,
    -- Vent en un point (m/s) ; exposure vaut 1 à découvert et 0 à l'abri, sound donne la force du souffle, du sifflement et du feuillage (0 à 1).
    at: (position: {number}) -> {speed: number, wind: {number}, mean_speed: number, mean_wind: {number}, beaufort: number, exposure: number, storm_outflow: number, height: number, position: {number}, sound: {roar: number, whistle: number, whistle_hz: number, leaves: number}},
    -- Poussée du vent sur un objet, en newtons, avec son poids pour comparer.
    push: (id: EntityId) -> {newtons: number, weight: number, force: {number}, wind: {number}, velocity: {number}, id: EntityId},
}

-- Caméra du jeu
declare camera: {
    -- Caméra du jeu, ou nil s'il n'y en a pas encore.
    get: () -> CameraView?,
    -- Place la caméra (la crée au besoin) et arrête de suivre. En 3D, target = point regardé ; en 2D, position = centre de l'image.
    place: (position: Vec2 | Vec3, target: Vec3?) -> EntityId,
    -- La caméra suit une entité, en 2D ou en 3D. offset = place par rapport à elle ; smooth = temps de rattrapage en secondes (0 : collée).
    follow: (id: EntityId, options: {offset: (Vec2 | Vec3)?, smooth: number?}?) -> EntityId,
    -- La caméra reste où elle est.
    stop_follow: () -> (),
    -- Angle de vue en degrés (3D) ou hauteur visible en mètres (2D) : plus petit = plus proche.
    zoom: (value: number) -> (),
}

-- Cinématiques : objets, caméra et événements
declare cine: {
    -- Joue une cinématique .secine : objets, caméra et événements. Une seule à la fois. À la fin, la caméra du jeu reprend sa place (sauf restore_camera = false). Les scripts abonnés reçoivent « cine_event » ({ cine, text, time }) et « cine_end » ({ cine }).
    play: (path: string, options: {speed: number?, loop: boolean?, restore_camera: boolean?}?) -> EntityId,
    -- Arrête la cinématique en cours et rend la caméra au jeu ; true s'il y en avait une. Pour « passer » une introduction.
    stop: () -> boolean,
    -- Cinématique en cours ou finie, ou nil. status : waiting, playing, finished ou error (message dit pourquoi).
    state: () -> {cine: string, time: number, status: string, message: string}?,
}

-- Trajets à suivre (Sillage)
declare trail: {
    -- Fait suivre un trajet .setrail à une entité 3D. mode : exact (défaut), inputs (rejoue les commandes d'une voiture) ou mixed (contourne les TrailObstacle, à clearance mètres).
    play: (id: EntityId, path: string, options: {mode: string?, loop: boolean?, clearance: number?}?) -> (),
    -- L'entité quitte son trajet et reste où elle est ; false si elle n'en suivait pas.
    stop: (id: EntityId) -> boolean,
    -- Trajet suivi par une entité, ou nil. status : waiting, following, avoiding, rejoining, finished ou error (message dit pourquoi).
    state: (id: EntityId) -> {path: string, status: string, message: string}?,
}

-- Niveau suivant, recommencer, retour au menu
declare scene: {
    -- Passe à une autre scène au tick suivant. keep = entités à emporter (le score, le héros…) ; les autres disparaissent.
    load: (path: string, keep: {EntityId}?) -> (),
    -- Recommence la scène en cours depuis le début, au tick suivant.
    restart: () -> (),
    -- Vitesse du jeu en solo : 1 normale, 0.5 deux fois plus lente, 0.1 dix fois (de 0.01 à 4). Tout ralentit ensemble, physique comprise, et le résultat reste le même. Sans effet en ligne.
    speed: (speed: number) -> (),
    -- Scène en cours (« scenes/niveau1.sescene »), ou nil si elle n'est pas enregistrée.
    current: () -> string?,
    -- Scènes du jeu, triées par nom.
    list: () -> {string},
}

-- Luxmètre : mesurer la lumière d'un endroit
declare light: {
    -- Demande une mesure de lumière. at = un objet (le luxmètre se pose au milieu de son dessus) ou un point ; avec un point, normal = direction vers laquelle tourner le capteur (vers le haut par défaut). Le relevé se lit avec light.read(name) quelques images plus tard. Pour les réglages et les essais, pas à chaque image.
    measure: (name: string, at: Vec3 | EntityId, normal: Vec3?) -> (),
    -- Dernier relevé demandé sous ce nom, ou nil s'il n'est pas prêt.
    read: (name: string) -> LightReading?,
}

-- Écran de chargement et étapes du jeu
declare loading: {
    -- Montre l'écran de chargement jusqu'à loading.hide(). Le jeu tourne derrière.
    show: () -> (),
    -- Avancement d'une étape du jeu : « 34 sur 52 ». Sans total, l'écran dit « en cours ». text = nom montré, ou @clé d'une traduction. L'écran attend loading.finish(id).
    step: (id: string, done: number, total: number?, text: string?) -> (),
    -- Termine une étape du jeu. Quand il n'en reste plus, la partie commence.
    finish: (id: string) -> (),
    -- Retire l'écran montré par loading.show().
    hide: () -> (),
    -- Vrai tant que l'écran de chargement cache le jeu.
    active: () -> boolean,
    -- Avancement de 0 à 1 ; 1 quand rien ne se charge.
    progress: () -> number,
}

-- Écrans et menus du jeu
declare ui: {
    -- Ouvre un écran .seui par-dessus les autres, ou à la place de l'écran courant. Depuis le serveur, donner le joueur : l'écran s'ouvre chez lui, et net.on("ui.action", …) dit quels boutons il presse.
    open: (screen: string, replace: boolean?, player: EntityId?) -> (),
    -- Ferme l'écran du dessus ; faux s'il n'y en avait pas. Depuis le serveur, donner le joueur.
    close: (player: EntityId?) -> boolean,
    -- Nom de l'écran du dessus, ou nil.
    current: () -> string?,
    -- Noms des écrans du jeu.
    screens: () -> {string},
    -- Valeur d'un élément de l'écran du dessus, ou dernière valeur choisie par le joueur.
    get: (key: string) -> UiValue,
    -- Change la valeur d'un élément de l'écran du dessus. Depuis le serveur, donner le joueur.
    set: (key: string, value: UiValue, player: EntityId?) -> (),
    -- Affiche la réplique d'un personnage en sous-titre, si le joueur les a gardés. Sans durée : le temps de la lire.
    subtitle: (text: string, speaker: string?, seconds: number?) -> (),
    -- Décrit un son important pour les joueurs qui n'entendent pas : montré si le joueur a demandé les légendes des sons.
    caption: (text: string, seconds: number?) -> (),
}

-- Déplacement des personnages
declare nav: {
    -- Prépare le terrain de marche sur un carré (demi-taille en mètres). Inutile pour un petit monde : nav.go_to le fait tout seul.
    build: (half_size: number, center: Vec3?) -> (),
    -- Envoie une entité à un endroit en contournant les obstacles (NavObstacle) ; on_arrive est appelé à la fin.
    go_to: (id: EntityId, target: Vec3, speed: number?) -> (),
    -- Arrête une entité là où elle est.
    stop: (id: EntityId) -> (),
    -- Où en est le trajet d'une entité.
    state: (id: EntityId) -> "idle" | "moving" | "waiting" | "arrived" | "unreachable",
    -- Points de passage d'un chemin, ou nil s'il n'y en a pas.
    path: (from: Vec3, to: Vec3) -> {Vec3}?,
    -- Point où l'on peut marcher le plus proche (10 m autour par défaut), ou nil.
    nearest: (point: Vec3, radius: number?) -> Vec3?,
    -- Point au hasard où l'on peut marcher, ou nil s'il n'y en a pas.
    random_point: (center: Vec3, radius: number) -> Vec3?,
}

-- Vue, ouïe et mémoire des PNJ
declare senses: {
    -- Donne la vue et l'ouïe à une entité, ou règle les siennes : portée en mètres (25), angle de vue en degrés (120), composants guettés ({ "Player" }).
    give: (id: EntityId, range: number?, angle: number?, detects: {string}?) -> (),
    -- État d'esprit : calme, curieux (a entendu un bruit), en alerte (voit sa cible) ou en pleine recherche.
    mood: (id: EntityId) -> "calm" | "curious" | "alert" | "searching",
    -- Ce qui occupe l'entité : dernière position connue, ancienneté en secondes, visible ou non, certitude de 0 à 1. nil si tout est calme.
    perceived: (id: EntityId) -> { entity: EntityId?, by: "sight" | "hearing", kind: string, position: Vec3, age: number, visible: boolean, certainty: number }?,
    -- Tous ses souvenirs, le plus important d'abord.
    all: (id: EntityId) -> {{ entity: EntityId?, by: "sight" | "hearing", kind: string, position: Vec3, age: number, visible: boolean }},
    -- Un lieu calculé par les sens : dernière position de la cible, prochain endroit à fouiller, poste de départ ou point de ronde. nil s'il n'y en a pas.
    place: (id: EntityId, name: "@perceived" | "@search" | "@home" | "@patrol") -> Vec3?,
    -- L'entité peut-elle voir cette autre entité en ce moment : portée, angle et obstacles compris.
    can_see: (id: EntityId, other: EntityId) -> boolean,
    -- Fait un bruit que les PNJ peuvent entendre, sans rien jouer. Niveau en décibels à 1 m : pas 50, conversation 60 (défaut), cri 85, coup de feu 140.
    noise: (position: Vec2 | Vec3, loudness: number?, kind: string?, source: EntityId?) -> (),
    -- L'entité oublie tout ce qu'elle a perçu et redevient calme.
    forget: (id: EntityId) -> (),
}

-- Messages entre le serveur et les joueurs
declare net: {
    -- S'abonne aux messages reçus par le réseau : la fonction reçoit (self, donnée, joueur) ; joueur vaut nil chez le client.
    on: (name: string, callback: string) -> (),
    -- Se désabonne d'un message réseau ; renvoie le nombre d'abonnements retirés.
    off: (name: string, callback: string?) -> number,
    -- Où tourne le script : serveur, joueur connecté, ou les deux à la fois en solo.
    role: () -> "local" | "server" | "client",
    -- Joueurs connectés (côté serveur).
    players: () -> {NetPlayer},
    -- Le serveur envoie un message aux scripts d'un joueur (reçu par net.on).
    send: (player: EntityId, name: string, data: any?) -> (),
    -- Le serveur envoie un message aux scripts de tous les joueurs.
    broadcast: (name: string, data: any?) -> (),
    -- Un joueur envoie une demande au serveur, qui la vérifie avant de décider.
    to_server: (name: string, data: any?) -> (),
    -- Numéro réseau d'une entité, le même chez tous : à mettre dans un message au lieu de son numéro local.
    id: (id: EntityId) -> number?,
    -- Entité locale qui porte ce numéro réseau, ou nil.
    entity: (net_id: number) -> EntityId?,
}

-- Parties enregistrées
declare save: {
    -- Enregistre la partie : toute la scène, l'état des scripts et `data`, au tick suivant. L'emplacement s'écrit en minuscules, chiffres, « - » et « _ ».
    write: (slot: string, title: string?, data: any?) -> (),
    -- Reprend une partie au tick suivant ; faux si l'emplacement est vide. Les scripts abonnés reçoivent ensuite le message « save_loaded » avec les données de save.write.
    load: (slot: string) -> boolean,
    -- Parties enregistrées, la plus récente d'abord.
    list: () -> {SaveInfo},
    -- Efface une partie de ce PC ; faux si l'emplacement est vide. Une copie en ligne se supprime depuis l'écran des parties.
    delete: (slot: string) -> boolean,
    -- Données de la dernière partie enregistrée ou reprise, ou nil.
    data: () -> any,
}

-- Niveaux suivis par le créateur du jeu
declare stats: {
    -- Le joueur entre dans un niveau. Le créateur voit alors où les joueurs s'arrêtent, si le joueur a accepté l'envoi. Sans appel, le niveau est le nom de la scène.
    level: (name: string) -> (),
    -- Le joueur a fini le niveau en cours.
    level_done: () -> (),
}

-- Actions du joueur (input.toml)
declare input: {
    -- Touche enfoncée, par son nom en minuscules ("w", "space"…) ; la rangée des chiffres : "digit1" à "digit0", même sur AZERTY.
    key_down: (key: string) -> boolean,
    -- Point du monde 2D sous la souris ou le doigt, pour viser ; nil en 3D, sur un serveur, ou tant que la souris n'a pas bougé.
    mouse_position: () -> Vec2?,
    -- Action de input.toml enfoncée (joueur 1 par défaut).
    pressed: (action: string, player: number?) -> boolean,
    -- Action enfoncée pendant ce tick.
    just_pressed: (action: string, player: number?) -> boolean,
    -- Action relâchée pendant ce tick.
    just_released: (action: string, player: number?) -> boolean,
    -- Valeur analogique d'une action (0 à 1).
    value: (action: string, player: number?) -> number,
    -- Axe de -1 à 1 à partir de deux actions.
    axis: (negative: string, positive: string, player: number?) -> number,
    -- Visée depuis le tick précédent, en degrés (souris ou stick) ; crans pour la molette.
    motion: (negative: string, positive: string, player: number?) -> number,
    -- Noms des actions connues (input.toml).
    actions: () -> {string},
    -- Contexte d'entrées du joueur (à pied, en voiture, menu…), ou nil.
    context: (player: number?) -> string?,
    -- Change le contexte d'entrées du joueur (`[contexts.menu]` de input.toml) : seules ses actions répondent, avec celles valables partout.
    set_context: (name: string, player: number?) -> (),
    -- Nombre de joueurs sur cet écran.
    players: () -> number,
    -- Change le nombre de joueurs sur cet écran (1 à 8).
    set_players: (count: number) -> (),
    -- Appareil du joueur : "keyboard", "gamepad" ou "none".
    device: (player: number?) -> string,
    -- Fait vibrer la manette du joueur (forces de 0 à 1).
    rumble: (strong: number, weak: number, seconds: number, player: number?) -> (),
    -- Cache et garde la souris dans la fenêtre ; sans argument, le contexte décide.
    capture_mouse: (on: boolean?) -> (),
    -- Touches actuelles d'une action, à afficher dans un menu.
    bindings: (action: string) -> {string},
    -- Attend la prochaine touche du joueur pour cette action (Échap annule).
    rebind: (action: string, player: number?) -> (),
    -- Action dont on attend la nouvelle touche, ou nil.
    rebinding: () -> string?,
    -- Abandonne le choix de touche en cours.
    cancel_rebind: () -> (),
    -- Revient aux touches prévues par le jeu.
    reset_bindings: () -> (),
    -- Sensibilité de la souris.
    mouse_sensitivity: () -> number,
    -- Règle la sensibilité de la souris (0 à 10).
    set_mouse_sensitivity: (value: number) -> (),
    -- Doigts posés sur l'écran, places de 0 à 1 depuis le coin en haut à gauche. Pour jouer, lier plutôt un geste à une action (« Touch:Tap », « Touch:SwipeLeft »…).
    touches: () -> { { id: number, x: number, y: number } },
    -- L'appareil a un gyroscope pour viser.
    has_gyro: () -> boolean,
    -- Réglages tactiles du joueur : scale, opacity, left_handed, look_sensitivity, invert_look_y, gyro (off, on, touching), gyro_sensitivity, places. Vide sans commandes tactiles.
    touch_settings: () -> { [string]: any },
    -- Change des réglages tactiles, gardés chez le joueur. `gyro = "touching"` vise au gyroscope tant qu'un doigt tient la zone de visée.
    set_touch_settings: (changes: { [string]: any }) -> (),
    -- Laisse le joueur déplacer ses boutons du doigt (true), puis garde leur place et reprend le jeu (false).
    edit_touch: (editing: boolean) -> (),
}

-- Sons et musique
declare audio: {
    -- Joue un son sur un bus : "music", "effects", "ui", "voice", "ambience", "radio" ou un bus du jeu.
    play: (bus: string, sound: string) -> (),
    -- Lance une musique en boucle.
    music: (sound: string) -> (),
    -- Demande un état de musique (ex. "combat"), gardé quelques secondes.
    music_state: (state: string, hold: number?) -> (),
    -- Relâche un état de musique.
    release_music_state: (state: string) -> (),
    -- Arrête la musique.
    stop_music: () -> (),
    -- Volume d'un bus (0 à 1).
    set_volume: (bus: string, volume: number) -> (),
    -- Volume actuel d'un bus.
    volume: (bus: string) -> number,
    -- Noms des bus du jeu.
    buses: () -> {string},
    -- Passe à un mixage ("game", "menu", "pause", "cinematic"…) ; nil revient à celui par défaut.
    set_mix: (mix: string?, fade: number?) -> (),
    -- Mixage demandé, ou nil.
    mix: () -> string?,
    -- Écoute du joueur : "headphones" (son en relief tout autour de la tête), "speakers" (gauche et droite) ou "auto" (d'après le périphérique branché).
    set_listening: (mode: string) -> (),
}

-- Traductions
declare i18n: {
    -- Texte traduit, avec ses {arguments}.
    t: (key: string, args: {[string]: any}?) -> string,
    -- Langue courante.
    language: () -> string,
    -- Langues chargées.
    languages: () -> {string},
    -- Change de langue.
    set_language: (language: string) -> (),
}

-- Animation des personnages
declare anim: {
    -- Change un paramètre du graphe d'animation (AnimGraph).
    set_param: (id: EntityId, name: string, value: number | boolean) -> (),
    -- Déclenche une transition du graphe d'animation.
    trigger: (id: EntityId, name: string) -> (),
    -- Joue une émote ; mask = os racines animés (tout le corps par défaut).
    play_emote: (id: EntityId, clip: string, mask: {string}?) -> (),
    -- Fait tomber le personnage, poussé par une vitesse en m/s.
    ragdoll: (id: EntityId, impulse: {x: number?, y: number?, z: number?}?) -> (),
    -- Pousse le personnage : il titube, se rattrape ou tombe, puis se relève.
    push: (id: EntityId, velocity: {x: number?, y: number?, z: number?}?, bone: string?) -> (),
    -- Fait un croc-en-jambe dans une direction.
    trip: (id: EntityId, direction: {x: number?, y: number?, z: number?}?) -> (),
    -- Équilibre du personnage.
    ragdoll_state: (id: EntityId) -> "standing" | "stumbling" | "falling" | "down" | "getting_up",
    -- Lance une interaction entre deux personnages (poignée de main par défaut).
    start_interaction: (a: EntityId, b: EntityId, clip: string?) -> (),
    -- Regarde une entité (suivie quand elle bouge) ou un point du monde. anim.release(id, "gaze") arrête.
    look_at: (id: EntityId, target: EntityId | {x: number, y: number, z: number}) -> (),
    -- Pose la main sur une entité ou un point du monde ; la plus proche par défaut. Elle lâche hors de portée.
    reach: (id: EntityId, target: EntityId | {x: number, y: number, z: number}, hand: ("right" | "left")?) -> (),
    -- Met une entité dans la main droite, ou sur un autre os ("main_gauche", "tete", "torse").
    hold: (id: EntityId, item: EntityId, bone: string?) -> (),
    -- Retire les mains posées, le regard ou les objets tenus ; tout si what est absent.
    release: (id: EntityId, what: ("hands" | "gaze" | "items")?) -> (),
    -- Le personnage marche, court, tourne et monte les marches comme une vraie personne : il suffit de le déplacer. false rend la main aux clips.
    stride: (id: EntityId, on: boolean?) -> (),
    -- Mesure la marche du personnage pendant la partie. Le premier appel commence la mesure et rend nil ; false l'arrête.
    gait: (id: EntityId, on: boolean?) -> {kind: "standing" | "walking" | "running", good: boolean, speed: number, cadence: number?, stride: number?, stance: number?, double_support: number?, flight: number, knees: {number}, force_mean: number?, force_peak: number, slip_cm: number, problems: {string}}?,
}

-- Console
declare log: {
    -- Message dans la console, avec le nom du script.
    info: (...any) -> (),
    -- Avertissement dans la console.
    warn: (...any) -> (),
    -- Erreur dans la console, sans arrêter le script.
    error: (...any) -> (),
}

-- Inventaires
declare inventory: {
    -- Donne (ou redimensionne) l'inventaire d'une entité : `capacity` cases (défaut 20). Arguments : entity = ID de l'entité ; capacity = nombre de cases (1 à 500).
    open: (args: {entity: EntityId, capacity: number?}) -> {entity: EntityId, capacity: number},
    -- Contenu d'un inventaire : cases (null = vide), total par objet, poids. Arguments : entity = ID de l'entité.
    get: (args: {entity: EntityId}) -> {entity: EntityId, capacity: number, used: number, weight: number, slots: {ItemStack?}, totals: {[string]: number}},
    -- Quantité d'un objet dans un inventaire. Arguments : entity = ID de l'entité ; item = identifiant de l'objet.
    count: (args: {entity: EntityId, item: string}) -> number,
    -- Vrai si l'inventaire contient tous les objets listés. Arguments : entity = ID de l'entité ; items = [{item, count}].
    has: (args: {entity: EntityId, items: {any}}) -> boolean,
    -- Fait apparaître des objets dans un inventaire (récompense, butin, admin). Refusé s'il manque de la place. Noté au grand livre de l'économie. Arguments : entity = ID de l'entité ; item = identifiant de l'objet ; count = quantité (défaut 1).
    give: (args: {entity: EntityId, item: string, count: number?}) -> {entity: EntityId, given: {ItemStack}},
    -- Détruit des objets d'un inventaire (consommation, quête). Refusé s'il n'y en a pas assez. Arguments : entity = ID de l'entité ; item = identifiant de l'objet ; count = quantité (défaut 1).
    take: (args: {entity: EntityId, item: string, count: number?}) -> {entity: EntityId, taken: {ItemStack}},
    -- Déplace des objets d'un inventaire à un autre (coffre, don), tout ou rien. Arguments : from = ID de l'entité qui donne ; to = ID de l'entité qui reçoit ; item = identifiant de l'objet ; count = quantité (défaut 1).
    transfer: (args: {from: EntityId, to: EntityId, item: string, count: number?}) -> {from: EntityId, to: EntityId, moved: {ItemStack}},
    -- Déplace une pile d'une case à une autre (échange, ou fusion si même objet). Cases numérotées à partir de 0. Arguments : entity = ID de l'entité ; from_slot = case de départ ; to_slot = case d'arrivée.
    move: (args: {entity: EntityId, from_slot: number, to_slot: number}) -> {entity: EntityId, from_slot: number, to_slot: number},
}

-- Argent
declare wallet: {
    -- Pièces d'une entité. Arguments : entity = ID de l'entité.
    get: (args: {entity: EntityId}) -> number,
    -- Crée des pièces pour une entité (récompense, salaire ; porte-monnaie ajouté si absent). Noté au grand livre. Arguments : entity = ID de l'entité ; coins = montant > 0.
    grant: (args: {entity: EntityId, coins: number}) -> {entity: EntityId, coins: number},
    -- Détruit des pièces (taxe, amende, frais). Arguments : entity = ID de l'entité ; coins = montant > 0.
    burn: (args: {entity: EntityId, coins: number}) -> {entity: EntityId, coins: number},
    -- Paiement d'une entité à une autre, refusé si le solde est insuffisant. Arguments : from = ID du payeur ; to = ID du bénéficiaire ; coins = montant > 0.
    pay: (args: {from: EntityId, to: EntityId, coins: number}) -> {from: EntityId, to: EntityId, coins: number},
}

-- Échanges
declare trade: {
    -- Échange atomique entre deux entités : a donne a_items + a_coins, b donne b_items + b_coins. Tout ou rien : jamais de duplication ni de perte. Arguments : a = ID de la première entité ; b = ID de la seconde entité ; a_items = objets donnés par a, [{item, count}] ; a_coins = pièces données par a ; b_items = objets donnés par b ; b_coins = pièces données par b.
    exchange: (args: {a: EntityId, b: EntityId, a_items: {any}?, a_coins: number?, b_items: {any}?, b_coins: number?}) -> {ok: boolean},
}

-- Boutiques
declare shop: {
    -- Ouvre une boutique tenue par une entité, depuis un modèle des données (`template`) ou une liste d'articles (`entries` : [{item, stock, price, target}]). Prix dynamiques : rare = cher. Arguments : entity = ID du marchand ; template = modèle de boutique (data_shops) ; entries = articles ; coins = caisse de départ ; buy_ratio = part du prix payée au rachat (0 à 1, défaut 0,6).
    open: (args: {entity: EntityId, template: string?, entries: {any}?, coins: number?, buy_ratio: number?}) -> {entity: EntityId, entries: number, coins: number},
    -- Articles d'une boutique avec stock, prix d'achat et de revente actuels, et caisse. Arguments : shop = ID du marchand.
    get: (args: {shop: EntityId}) -> {coins: number, entries: {{item: string, stock: number, buy_price: number, sell_price: number}}},
    -- Achat à une boutique : pièces de l'acheteur → caisse, objets → inventaire de l'acheteur. Arguments : buyer = ID de l'acheteur ; shop = ID du marchand ; item = objet ; count = quantité (défaut 1).
    buy: (args: {buyer: EntityId, shop: EntityId, item: string, count: number?}) -> {item: string, count: number, cost: number},
    -- Revente à une boutique (au prix de rachat). Arguments : seller = ID du vendeur ; shop = ID du marchand ; item = objet ; count = quantité (défaut 1).
    sell: (args: {seller: EntityId, shop: EntityId, item: string, count: number?}) -> {item: string, count: number, gain: number},
}

-- Contrôle de l'économie
declare economy: {
    -- Vérifie qu'aucun objet ni aucune pièce n'a été dupliqué ou perdu : compare ce qui existe (inventaires, boutiques, porte-monnaie…) au grand livre (créé − détruit).
    audit: (args: {[string]: any}?) -> {items_held: {[string]: number}, coins_held: number, item_mismatches: {[string]: number}, coin_mismatch: number, trades: number},
}

-- Fabrication
declare craft: {
    -- Recettes connues (ingrédients, produits, durée, poste) ; avec `entity`, ajoute `craftable` = combien de fois son inventaire permet de la fabriquer. Arguments : entity = ID de l'artisan.
    recipes: (args: {entity: EntityId?}?) -> {{id: string, inputs: {ItemStack}, outputs: {ItemStack}, duration: number, station: string?, skill: {skill: string, level: number}?, xp: number?, craftable: number?}},
    -- Fabrique une recette `times` fois : ingrédients consommés tout de suite, produits livrés tout de suite (durée 0) ou au fil du temps (file d'attente). Une recette à poste demande `station` (ID d'une entité CraftingStation à 3 m au plus). Arguments : entity = ID de l'artisan ; recipe = identifiant de la recette ; times = nombre d'exemplaires (défaut 1) ; station = ID du poste de travail.
    start: (args: {entity: EntityId, recipe: string, times: number?, station: EntityId?}) -> {recipe: string, times: number, done: boolean, outputs: {ItemStack}?, seconds: number?, queue: number?},
    -- Fabrications en cours d'une entité. Arguments : entity = ID de l'artisan.
    queue: (args: {entity: EntityId}) -> {{recipe: string, remaining: number, times: number}},
    -- Annule toutes les fabrications en cours et rend les ingrédients. Arguments : entity = ID de l'artisan.
    cancel: (args: {entity: EntityId}) -> {cancelled: number, refunded: {ItemStack}},
}

-- Définitions du jeu (objets, recettes, quêtes…)
declare data: {
    -- Charge (ou recharge) un fichier de définitions JSON relatif au dossier des ressources, ex. inventaire/data/objets.json. Sections : version, items, recipes, shops…. Arguments : path = fichier .json.
    load: (args: {path: string}) -> {path: string, items: number, recipes: number, shops: number},
    -- Fichiers de définitions chargés.
    sources: (args: {[string]: any}?) -> {root: string, files: {string}},
    -- Objets définis (id, nom, pile max, valeur, poids, étiquettes) ; filtre `tag` facultatif. Arguments : tag = étiquette.
    items: (args: {tag: string?}?) -> {{id: string, name: string, description: string?, max_stack: number, value: number, weight: number, tags: {string}?}},
    -- Modèles de boutiques définis.
    shops: (args: {[string]: any}?) -> {{id: string, coins: number, entries: {{item: string, stock: number, price: number, target: number}}}},
    -- Crée ou remplace un objet dans un fichier de définitions (créé s'il manque) ; actif tout de suite. Ex. item = {"id": "pomme", "name": "Pomme", "max_stack": 20, "value": 3, "tags": ["nourriture"]}. Arguments : file = fichier .json relatif aux ressources ; item = définition de l'objet.
    define_item: (args: {file: string, item: {[string]: any}}) -> {file: string, defined: string},
    -- Crée ou remplace une recette. Ex. recipe = {"id": "planches", "inputs": [{"item": "bois", "count": 1}], "outputs": [{"item": "planche", "count": 4}], "duration": 2, "station": "etabli"}. Arguments : file = fichier .json relatif aux ressources ; recipe = définition de la recette.
    define_recipe: (args: {file: string, recipe: {[string]: any}}) -> {file: string, defined: string},
    -- Crée ou remplace une quête. Objectifs : kind = collect (objet), craft (recette), kill (genre d'ennemi, évènement killed {killer, kind}), talk (« dialogue/nœud »), event (genre d'évènement), flag. Embranchement : `excludes` = quêtes incompatibles. Ex. {"id": "loups", "requires": ["arrivee"], "objectives": [{"id": "tuer", "kind": "kill", "target": "loup", "count": 3}], "rewards": {"coins": 20, "xp": [{"skill": "chasse", "xp": 50}]}}. Arguments : file = fichier .json relatif aux ressources ; quest = définition de la quête.
    define_quest: (args: {file: string, quest: {[string]: any}}) -> {file: string, defined: string},
    -- Crée ou remplace un dialogue : {id, start, nodes: [{id, speaker, text, actions, choices: [{text, next, conditions, actions}]}]}. Conditions : quest_done, not_quest_done, quest_active, quest_available, has_item {item, count}, skill {skill, level}, flag, not_flag. Actions : start_quest, turn_in, set_flag, give_item {item, count}, take_item, give_coins, join_job. Arguments : file = fichier .json relatif aux ressources ; dialogue = définition du dialogue.
    define_dialogue: (args: {file: string, dialogue: {[string]: any}}) -> {file: string, defined: string},
    -- Crée ou remplace une compétence {id, name, max_level, xp_base}. Arguments : file = fichier .json relatif aux ressources ; skill = définition de la compétence.
    define_skill: (args: {file: string, skill: {[string]: any}}) -> {file: string, defined: string},
    -- Crée ou remplace un métier {id, name, skill, min_level, salary, pay_every (s), xp_per_pay}. Arguments : file = fichier .json relatif aux ressources ; job = définition du métier.
    define_job: (args: {file: string, job: {[string]: any}}) -> {file: string, defined: string},
}

-- Événements de gameplay
declare events: {
    -- Publie un évènement de gameplay (ex. kind = "killed", data = {killer = id, kind = "loup"}) : les quêtes et l'IA le voient. Arguments : kind = genre ; data = détails.
    emit: (args: {kind: string, data: {[string]: any}?}) -> {emitted: string},
    -- Évènements de gameplay (objet fabriqué, échange, achat…) de numéro > `since`. Renvoie `last` à repasser au prochain appel. Arguments : since = dernier numéro déjà lu ; kind = genre d'évènement ; limit = nombre maximal (défaut 100).
    since: (args: {since: number?, kind: string?, limit: number?}?) -> {last: number, events: {{seq: number, tick: number, kind: string, data: any}}},
}

-- Quêtes
declare quest: {
    -- Quêtes définies (objectifs, prérequis, embranchements, récompenses).
    list: (args: {[string]: any}?) -> {{id: string, name: string, description: string?, requires: {string}?, excludes: {string}?, skill: {skill: string, level: number}?, objectives: {{id: string, kind: string, target: string, count: number, consume: boolean, description: string?}}, rewards: QuestReward, turn_in: boolean}},
    -- Journal d'une entité : quêtes en cours avec progression par objectif, terminées, disponibles, drapeaux. Arguments : entity = ID du joueur.
    status: (args: {entity: EntityId}) -> QuestLog,
    -- Accepte une quête disponible (prérequis terminés, aucun embranchement exclu choisi, niveau suffisant). Arguments : entity = ID du joueur ; quest = quête.
    accept: (args: {entity: EntityId, quest: string}) -> QuestLog,
    -- Abandonne une quête en cours. Arguments : entity = ID du joueur ; quest = quête.
    abandon: (args: {entity: EntityId, quest: string}) -> {abandoned: string},
    -- Rend une quête dont les objectifs sont atteints (quêtes `turn_in`) : objets consommés, récompenses données. Arguments : entity = ID du joueur ; quest = quête.
    turn_in: (args: {entity: EntityId, quest: string}) -> {quest: string, rewards: QuestReward},
    -- Fait avancer un objectif à la main (scripts : zone atteinte, énigme résolue…). Arguments : entity = ID du joueur ; quest = quête ; objective = objectif ; amount = quantité (défaut 1).
    progress: (args: {entity: EntityId, quest: string, objective: string, amount: number?}) -> QuestLog,
    -- Pose un drapeau sur le joueur (objectifs `flag`, conditions de dialogue). Arguments : entity = ID du joueur ; flag = drapeau.
    set_flag: (args: {entity: EntityId, flag: string}) -> {flag: string},
}

-- Dialogues écrits
declare dialogue: {
    -- Dialogues définis (nœuds, choix, conditions, actions).
    list: (args: {[string]: any}?) -> {{id: string, start: string, nodes: {{id: string, speaker: string?, text: string, actions: {any}?, choices: {{text: string, next: string?, conditions: {any}?, actions: {any}?}}?}}}},
    -- Commence un dialogue pour un joueur (actions du premier nœud jouées) ; renvoie le texte et les choix proposés. Arguments : entity = ID du joueur ; dialogue = dialogue ; npc = ID du PNJ interlocuteur.
    start: (args: {entity: EntityId, dialogue: string, npc: EntityId?}) -> DialogueView,
    -- Nœud courant du joueur : orateur, texte, choix proposés (numéro `choice`, conditions déjà filtrées). Arguments : entity = ID du joueur.
    view: (args: {entity: EntityId}) -> DialogueView,
    -- Prend un choix proposé (numéro `choice` de dialogue.view) : ses actions sont jouées (quête lancée, objet donné…), puis nœud suivant ou fin. Arguments : entity = ID du joueur ; choice = numéro du choix.
    choose: (args: {entity: EntityId, choice: number}) -> DialogueView,
    -- Interrompt la conversation en cours. Arguments : entity = ID du joueur.
    stop: (args: {entity: EntityId}) -> DialogueView,
}

-- Compétences
declare skill: {
    -- Compétences définies (niveau max, coût en expérience).
    list: (args: {[string]: any}?) -> {{id: string, name: string, max_level: number, xp_base: number}},
    -- Niveaux et expérience d'une entité, par compétence. Arguments : entity = ID de l'entité.
    get: (args: {entity: EntityId}) -> {[string]: {xp: number, level: number}},
    -- Donne de l'expérience dans une compétence ; renvoie le niveau (évènement skill_level_up au passage de niveau). Arguments : entity = ID de l'entité ; skill = compétence ; xp = points d'expérience.
    add_xp: (args: {entity: EntityId, skill: string, xp: number}) -> {skill: string, level: number},
}

-- Métiers
declare job: {
    -- Métiers définis (salaire, fréquence de paie, compétence, niveau minimal).
    list: (args: {[string]: any}?) -> {{id: string, name: string, skill: string?, min_level: number, salary: number, pay_every: number, xp_per_pay: number}},
    -- Embauche une entité dans un métier (remplace l'ancien) ; salaire versé automatiquement. Arguments : entity = ID de l'entité ; job = métier.
    join: (args: {entity: EntityId, job: string}) -> {entity: EntityId, job: string},
    -- Quitte le métier actuel. Arguments : entity = ID de l'entité.
    leave: (args: {entity: EntityId}) -> {entity: EntityId, left: string},
    -- Métier actuel d'une entité (null si aucun), paies reçues. Arguments : entity = ID de l'entité.
    get: (args: {entity: EntityId}) -> {job: string, next_pay: number, paychecks: number}?,
}

-- Survie : faim, récolte, culture, combat
declare survival: {
    -- Donne des besoins vitaux (santé, faim, soif, endurance à 100) et un inventaire à une entité. Arguments : entity = ID du joueur.
    spawn_player: (args: {entity: EntityId}) -> {entity: EntityId},
    -- Besoins vitaux d'une entité (0 à 100) et si elle est morte. Arguments : entity = ID de l'entité.
    status: (args: {entity: EntityId}) -> Vitals,
    -- Jour, heure (0 à 24), nuit ou non, durée d'un jour.
    time: (args: {[string]: any}?) -> {day: number, hour: number, night: boolean, day_length: number},
    -- Règle l'heure (`hour`, 0 à 24) et/ou la durée d'un jour en secondes (`day_length`). Arguments : hour = heure ; day_length = durée d'un jour (s).
    set_time: (args: {hour: number?, day_length: number?}?) -> {day: number, hour: number},
    -- Mange ou boit un objet consommable (section `consumables` des données) : faim, soif, santé, endurance rendues. Arguments : entity = ID du joueur ; item = objet.
    eat: (args: {entity: EntityId, item: string}) -> Vitals,
    -- Récolte une ressource (arbre, rocher, source…) à 3 m au plus ; outil éventuellement requis ; la ressource repousse. Arguments : entity = ID du joueur ; node = ID de la ressource.
    gather: (args: {entity: EntityId, node: EntityId}) -> {item: string, count: number},
    -- Plante une culture (consomme sa graine) à la position du joueur ; renvoie l'ID du champ. Arguments : entity = ID du joueur ; crop = culture.
    plant: (args: {entity: EntityId, crop: string}) -> {crop: EntityId},
    -- Arrose une culture (consomme 1 eau) : elle pousse à pleine vitesse 10 min. Arguments : entity = ID du joueur ; crop = ID du champ.
    water: (args: {entity: EntityId, crop: EntityId}) -> {crop: EntityId, watered: boolean},
    -- Récolte une culture mûre (le champ disparaît). Arguments : entity = ID du joueur ; crop = ID du champ.
    harvest: (args: {entity: EntityId, crop: EntityId}) -> {harvest: {ItemStack}},
    -- Frappe une créature (10 dégâts à mains nues, 25 avec une hache ou un arc ; coûte 10 d'endurance). À 0 PV : butin, XP, évènement `killed` (objectifs de quête). Arguments : entity = ID du chasseur ; target = ID de la créature ; damage = dégâts imposés.
    attack: (args: {entity: EntityId, target: EntityId, damage: number?}) -> {target: EntityId, killed: boolean, health: number?, drops: {ItemStack}?},
    -- Pose dans le monde une ressource récoltable (`what` = node, `kind` = définition) ou un terrier de créatures (`what` = spawner, `max`, `every` s). Arguments : what = node ou spawner ; kind = définition ; x = position X (m) ; y = position Y (m) ; max = spawner : nombre maximal ; every = spawner : secondes entre deux apparitions.
    place: (args: {what: string, kind: string, x: number?, y: number?, max: number?, every: number?}) -> {entity: EntityId},
    -- Ranime une entité morte (santé 50). Arguments : entity = ID de l'entité.
    revive: (args: {entity: EntityId}) -> {entity: EntityId, revived: boolean},
}

-- Logements et propriétés
declare estate: {
    -- Fait d'une entité une propriété à vendre par la ville (fermée à clé). Arguments : entity = ID de l'entité (maison, garage…) ; price = prix (défaut 1000) ; name = nom affiché.
    create: (args: {entity: EntityId, price: number?, name: string?}) -> {estate: EntityId, price: number},
    -- État d'une propriété : propriétaire, prix, à vendre, verrou, clés. Arguments : estate = ID de la propriété.
    get: (args: {estate: EntityId}) -> {name: string, price: number, owner: EntityId?, for_sale: boolean, locked: boolean, keys: {EntityId}?},
    -- Propriétés, filtrées par propriétaire et/ou mise en vente. Arguments : owner = propriétaire ; for_sale = à vendre ?.
    list: (args: {owner: EntityId?, for_sale: boolean?}?) -> {{estate: EntityId, name: string, price: number, owner: EntityId?, for_sale: boolean}},
    -- Achète une propriété à vendre : le prix va au vendeur (ou sort de l'économie si la ville vend) ; les anciennes clés sont annulées. Arguments : buyer = acheteur ; estate = propriété.
    buy: (args: {buyer: EntityId, estate: EntityId}) -> {estate: EntityId, price: number},
    -- Met en vente (ou retire de la vente) sa propriété, au prix voulu. Arguments : owner = propriétaire ; estate = propriété ; price = prix ; for_sale = à vendre (défaut vrai).
    sell: (args: {owner: EntityId, estate: EntityId, price: number?, for_sale: boolean?}) -> {estate: EntityId, price: number, for_sale: boolean},
    -- Verrouille (ou déverrouille avec locked = false) ; il faut la clé et être à 3 m. Arguments : entity = qui ; estate = propriété ; locked = défaut vrai.
    lock: (args: {entity: EntityId, estate: EntityId, locked: boolean?}) -> {estate: EntityId, locked: boolean},
    -- Donne (ou reprend avec give = false) un double des clés. Arguments : owner = propriétaire ; estate = propriété ; to = bénéficiaire ; give = défaut vrai.
    give_key: (args: {owner: EntityId, estate: EntityId, to: EntityId, give: boolean?}) -> {estate: EntityId, keys: {EntityId}},
    -- Entre dans une propriété (clé nécessaire si fermée ; force = true : perquisition, police seulement). Arguments : entity = qui ; estate = propriété ; force = entrer de force.
    enter: (args: {entity: EntityId, estate: EntityId, force: boolean?}) -> {estate: EntityId, entered: boolean, forced: boolean},
}

-- Téléphones
declare phone: {
    -- Donne un téléphone (numéro 555-XXXX) ; renvoie le numéro. Arguments : entity = ID.
    give: (args: {entity: EntityId}) -> {number: string},
    -- Numéro et derniers messages reçus. Arguments : entity = ID ; last = nombre de messages (défaut 10).
    get: (args: {entity: EntityId, last: number?}) -> {number: string, messages: number, inbox: {{from: string, text: string, tick: number}}},
    -- Envoie un SMS (280 caractères au plus) à un numéro. Arguments : entity = expéditeur ; to = numéro du destinataire ; text = message.
    sms: (args: {entity: EntityId, to: string, text: string}) -> {to: EntityId, delivered: boolean},
    -- Appelle les secours (service = police ou medic), avec un suspect éventuel : l'appel arrive à la centrale. Arguments : entity = appelant ; service = police ou medic ; suspect = suspect signalé ; text = message.
    emergency: (args: {entity: EntityId, service: string, suspect: EntityId?, text: string?}) -> {call: number},
}

-- Appels d'urgence
declare dispatch: {
    -- Appels de la centrale (status = open par défaut, accepted, closed ou all). Arguments : service = police ou medic ; status = open, accepted, closed, all.
    list: (args: {service: string?, status: string?}?) -> {calls: {{id: number, service: string, caller: EntityId, suspect: EntityId?, text: string, status: string, responder: EntityId?, tick: number}}, closed_total: number},
    -- Prend un appel ouvert (policier pour police, médecin pour medic). Arguments : responder = agent ; call = numéro d'appel.
    accept: (args: {responder: EntityId, call: number}) -> {id: number, service: string, caller: EntityId, suspect: EntityId?, text: string, status: string, responder: EntityId?, tick: number},
    -- Termine un appel qu'on a pris. Arguments : responder = agent ; call = numéro d'appel.
    close: (args: {responder: EntityId, call: number}) -> {call: number, closed: boolean},
}

-- Police
declare police: {
    -- Amende (policier, à 3 m) : les pièces sortent de l'économie, notée au casier. Arguments : officer = policier ; target = personne ; amount = montant (défaut 50) ; reason = motif.
    fine: (args: {officer: EntityId, target: EntityId, amount: number?, reason: string?}) -> {target: EntityId, amount: number},
    -- Met en prison (policier, à 3 m) pour `seconds` (1 à 1800) : plus d'achat ni d'entrée dans une propriété. Arguments : officer = policier ; target = personne ; seconds = durée (défaut 120).
    arrest: (args: {officer: EntityId, target: EntityId, seconds: number?}) -> {target: EntityId, jailed_for: number},
    -- Libère une personne. Arguments : officer = policier ; target = personne.
    release: (args: {officer: EntityId, target: EntityId}) -> {target: EntityId, released: boolean},
    -- Casier : amendes, arrestations, prison restante. Arguments : entity = personne.
    record: (args: {entity: EntityId}) -> {fines: number, arrests: number, jailed_for: number},
}

-- Médecins
declare medic: {
    -- Réanime une personne inconsciente (médecin, à 3 m) ; facture `fee` (défaut 20) payée au médecin si possible. Arguments : medic = médecin ; target = patient ; fee = facture.
    revive: (args: {medic: EntityId, target: EntityId, fee: number?}) -> {target: EntityId, revived: boolean, fee: number},
    -- Soigne (médecin, à 3 m) : santé + amount (défaut 30). Arguments : medic = médecin ; target = patient ; amount = soin.
    heal: (args: {medic: EntityId, target: EntityId, amount: number?}) -> {target: EntityId, health: number},
}

-- Simulation de vie
declare life: {
    -- Fait d'une entité un personnage : besoins (faim, énergie, hygiène, distraction, social à 80), humeur, relations ; autonome par défaut. Arguments : entity = ID ; autonomy = décide seul (défaut vrai).
    spawn: (args: {entity: EntityId, autonomy: boolean?}) -> {entity: EntityId},
    -- Besoins, humeur (-100 à 100, libellé), humeurs passagères, activité en cours, nombre de relations. Arguments : entity = ID.
    status: (args: {entity: EntityId}) -> {needs: {[string]: number}, mood: number, label: string, moodlets: {{id: string, value: number, hours: number}}, activity: {activity: string, object: EntityId?, hours_left: number}?, relations: number},
    -- Activités, interactions et humeurs passagères définies (données `activities`, `interactions`, `moodlets`).
    definitions: (args: {[string]: any}?) -> {activities: {{id: string, hours: number, gains: {[string]: number}, needs_object: boolean, moodlet: string?}}, interactions: {{id: string, friendship: number, romance: number, gains: {[string]: number}, min_friendship: number, min_mood: number, moodlet: string?, rejected_moodlet: string?}}, moodlets: {{id: string, value: number, hours: number}}},
    -- Lance une activité (dormir, manger…) ; certaines demandent un objet (`object`) libre à 3 m. Arguments : entity = personnage ; activity = activité ; object = objet utilisé.
    start: (args: {entity: EntityId, activity: string, object: EntityId?}) -> {entity: EntityId, activity: string, hours: number},
    -- Interrompt l'activité en cours (libère l'objet). Arguments : entity = personnage.
    stop: (args: {entity: EntityId}) -> {entity: EntityId, stopped: string},
    -- Interaction sociale (discuter, plaisanter, flirter, se disputer…) : acceptée selon l'amitié et l'humeur de la cible ; change amitié, amour, besoins, humeurs. Arguments : entity = initiateur ; target = cible ; interaction = interaction.
    interact: (args: {entity: EntityId, target: EntityId, interaction: string}) -> {accepted: boolean, relation: {friendship: number, romance: number, interactions: number}?},
    -- Relations d'un personnage : amitié (-100 à 100), amour (0 à 100), nombre d'interactions, par ID. Arguments : entity = personnage.
    relations: (args: {entity: EntityId}) -> {[string]: {friendship: number, romance: number, interactions: number}},
    -- Fait d'une entité un objet utilisable (lit, frigo, douche…) pour des activités, avec une capacité. Arguments : entity = ID ; activities = activités proposées ; capacity = utilisateurs simultanés (défaut 1).
    make_object: (args: {entity: EntityId, activities: {any}, capacity: number?}) -> {entity: EntityId, activities: {string}, capacity: number},
    -- Donne une humeur passagère définie dans les données. Arguments : entity = personnage ; moodlet = humeur passagère.
    add_moodlet: (args: {entity: EntityId, moodlet: string}) -> {entity: EntityId, moodlet: string},
    -- Active ou coupe l'autonomie d'un personnage. Arguments : entity = personnage ; enabled = défaut vrai.
    set_autonomy: (args: {entity: EntityId, enabled: boolean?}) -> {entity: EntityId, autonomy: boolean},
}

-- Foules : files d'attente, groupes, abris au combat, évitement
declare crowd: {
    -- Crée une file d'attente (guichet, comptoir, arrêt de bus), ou en pose une sur une entité. La file part derrière la tête et se replie contre un mur. Ensuite : crowd.join. Arguments : entity = ID d'une entité existante ; x = position X de la tête de file ; y = hauteur du sol ; z = position Z ; yaw = où regarde la tête, en degrés (0 : vers −Z ; la file part à l'opposé) ; name = nom (défaut « file ») ; spacing = écart entre deux personnes (défaut 1,1 m) ; serve_s = temps pour servir une personne (défaut 5 s ; 0 : attendre crowd.serve) ; places = places (défaut 30) ; exit = [x, y, z] où aller une fois servi (défaut : reprendre sa route).
    queue: (args: {entity: EntityId?, x: number?, y: number?, z: number?, yaw: number?, name: string?, spacing: number?, serve_s: number?, places: number?, exit: {any}?}?) -> {queue: EntityId},
    -- Envoie des PNJ faire la queue : ils prennent place dans l'ordre d'arrivée, avancent, sont servis (on_served) puis reprennent leur route. Arguments : queue = ID de la file ; entities = IDs des PNJ.
    join: (args: {queue: EntityId, entities: {any}}) -> {queue: EntityId, joined: number},
    -- Sert tout de suite la personne en tête de la file. Arguments : queue = ID de la file.
    serve: (args: {queue: EntityId}) -> {served: EntityId?, total: number},
    -- État d'une file : personnes dans l'ordre, celles qui arrivent, nombre de servis. Arguments : queue = ID de la file.
    line: (args: {queue: EntityId}) -> {waiting: {EntityId}, coming: {EntityId}, served: number},
    -- Fait marcher des PNJ ensemble : le premier mène, les autres l'entourent, passent en file dans un passage étroit, et il attend les retardataires. Diriger le chef suffit. Arguments : entities = IDs, le chef d'abord ; abreast = personnes de front (défaut 3) ; gap = écart entre deux membres (défaut 0,9 m).
    group: (args: {entities: {any}, abreast: number?, gap: number?}) -> {leader: EntityId, members: number},
    -- Met des PNJ à l'abri d'adversaires, derrière un mur, une caisse ou un talus. Ils se cachent, se montrent par moments (l'instant de tirer) et changent de place si on les contourne. Arguments : entities = IDs des PNJ ; from = IDs des adversaires ; radius = distance maximale de l'abri (défaut 20 m) ; hide_s = temps caché entre deux sorties (défaut 3 s) ; peek_s = durée d'une sortie (défaut 1,5 s ; 0 : ne jamais se montrer).
    take_cover: (args: {entities: {any}, from: {any}, radius: number?, hide_s: number?, peek_s: number?}) -> {entities: number},
    -- Cherche le meilleur abri autour d'une entité, face à des adversaires, sans la déplacer. Arguments : entity = ID de celui qui se cache ; from = IDs des adversaires ; radius = distance maximale (défaut 20 m).
    find_cover: (args: {entity: EntityId, from: {any}, radius: number?}) -> {found: boolean, position: Vec3?, peek: Vec3?, low: boolean?},
    -- Libère des PNJ : ils quittent leur file, leur groupe et leur abri, et reprennent leur allure. Arguments : entities = IDs des PNJ.
    leave: (args: {entities: {any}}) -> {left: number},
    -- Règle la façon dont les foules s'évitent, pour tout le monde. Sans argument : valeurs d'origine. Arguments : avoidance = s'écarter avant de se toucher (défaut vrai) ; horizon = secondes d'avance (défaut 2) ; body_radius = rayon d'un corps (défaut 0,25 m) ; keep_side = côté tenu face à quelqu'un : 1 à droite, -1 à gauche, 0 aucun (défaut 1).
    style: (args: {avoidance: boolean?, horizon: number?, body_radius: number?, keep_side: number?}?) -> {avoidance: boolean, horizon: number, body_radius: number, keep_side: number},
    -- Construit un lieu à remplir : une salle fermée (`room`) ou un stade avec ses gradins (`stadium`), sol, murs et sorties compris. Ensuite : crowd.fill, puis crowd.alarm. Arguments : kind = « room » (défaut) ou « stadium » ; x = centre X ; z = centre Z ; width = largeur de la salle, ou du terrain du stade (m, défaut 25 ou 40) ; depth = profondeur (m, défaut 25 ou 24) ; rows = rangées de gradins (stade, défaut 10) ; exits = sorties, réparties sur les côtés (défaut 4) ; exit_width = largeur d'une sortie (m, défaut 1,2).
    venue: (args: {kind: string?, x: number?, z: number?, width: number?, depth: number?, rows: number?, exits: number?, exit_width: number?}?) -> {kind: string, exits: {EntityId}, blocks: number, min: {number}, max: {number}},
    -- Pose une sortie au milieu d'une ouverture, ou change une sortie : largeur, ouverte, fermée (tout le monde le sait) ou bloquée (on le découvre en arrivant devant). Arguments : exit = ID d'une sortie à changer ; x = position X du milieu de l'ouverture ; y = hauteur du sol ; z = position Z ; yaw = degrés ; 0 : le passage s'étend le long de X ; width = largeur du passage (m) ; state = « open », « closed » ou « blocked » ; main = connue de tous (l'entrée principale) ; rally = [x, y, z] où vont les gens une fois dehors.
    exit: (args: {exit: EntityId?, x: number?, y: number?, z: number?, yaw: number?, width: number?, state: string?, main: boolean?, rally: {any}?}?) -> {exit: EntityId, width: number, state: string, main: boolean},
    -- Remplit un lieu de gens qui prennent de la place, se touchent et se poussent. Sans zone : entre les sorties, les gradins d'abord. Chacun connaît une sortie, le plus souvent la plus proche. Arguments : count = nombre de personnes (défaut 500, au plus 5000) ; min = [x, z] un coin de la zone ; max = [x, z] l'autre coin ; guides = guides en orange : ils montrent la bonne sortie (défaut 0) ; seed = tirage (défaut 1).
    fill: (args: {count: number?, min: {any}?, max: {any}?, guides: number?, seed: number?}?) -> {people: number, asked: number, guides: number, tiers: boolean, first: EntityId?, last: EntityId?},
    -- Déclenche l'alarme : chacun réagit, choisit une sortie et y va. Rien d'autre à régler. `active = false` l'arrête. Arguments : active = défaut vrai ; hurry = empressement : 0 calme, 0,3 pressé (défaut), 1 panique ; reaction = temps de réaction moyen (s, défaut 4).
    alarm: (args: {active: boolean?, hurry: number?, reaction: number?}?) -> {alarm: EntityId, active: boolean, people: number},
    -- Où en est l'évacuation : temps écoulé, gens dehors, temps de sortie de la moitié, de 95 % et de tous, débit de chaque sortie, chutes, blessés, endroit le plus serré. Repère de jeu, pas une étude de sécurité.
    evacuation: (args: {[string]: any}?) -> {active: boolean, elapsed_s: number, people: number, inside: number, out: number, half_s: number?, most_s: number?, total_s: number?, falls: number, hurt: number, exits: {{exit: EntityId, width: number, state: string, out: number}}, densest: {[string]: any}?, hardest: {[string]: any}?, dense_m2: number, risky_m2: number, harmful_m2: number, note: string},
    -- Carte de la foule, mètre carré par mètre carré : densité et pression, maintenant et au pire, des plus dangereux aux moins serrés. Arguments : level = niveau minimal : « dense » (défaut), « risky », « harmful » ou « free » ; limit = cases au plus (défaut 100).
    map: (args: {level: string?, limit: number?}?) -> {cells: {{position: Vec3, density: number, pressure: number, peak_density: number, peak_pressure: number, level: string}}, total: number, note: string},
}

-- Vies des habitants : logement, travail, souvenirs, rumeurs, alertes
declare lives: {
    -- Crée une ville vivante : maisons, commerces, école, places, refuge, et des familles qui y habitent, y travaillent et se connaissent (5000 habitants au plus). Même graine, même ville. Arguments : residents = habitants (défaut 40) ; x = centre X ; y = hauteur du sol ; z = centre Z ; seed = graine (défaut 1) ; name = nom de la ville ; buildings = murs et modèles 3D (défaut vrai) ; ground = dalle de sol sous la ville (défaut vrai).
    town: (args: {residents: number?, x: number?, y: number?, z: number?, seed: number?, name: string?, buildings: boolean?, ground: boolean?}?) -> {town: EntityId, residents: number, places: {[string]: number}, first_place: EntityId, first_resident: EntityId, side: number},
    -- Fait d'une entité un lieu de vie, ou en crée un à (x, y, z) : `home`, `work`, `leisure` ou `shelter`. Arguments : kind = home, work, leisure ou shelter ; name = nom avec son article, ex. « la bijouterie » ; entity = ID d'une entité existante ; x = position X ; y = position Y ; z = position Z ; capacity = lits ou postes (défaut 4) ; job = métier exercé ici ; open = heure d'ouverture (défaut 8 au travail, 0 ailleurs) ; close = heure de fermeture (défaut 18 au travail, 24 ailleurs) ; covered = à l'abri de la pluie (défaut vrai).
    place: (args: {kind: string, name: string, entity: EntityId?, x: number?, y: number?, z: number?, capacity: number?, job: string?, open: number?, close: number?, covered: boolean?}) -> {place: EntityId, kind: string},
    -- Fait d'une entité un habitant (sens, mémoire, relations, dialogue, cerveau `habitant`), ou change son logement, son travail ou son métier. Arguments : entity = ID ; home = ID du logement ; work = ID du lieu de travail ; job = métier (défaut : celui du lieu de travail) ; brain = cerveau (défaut `habitant`).
    settle: (args: {entity: EntityId, home: EntityId?, work: EntityId?, job: string?, brain: string?}) -> {resident: EntityId, home: EntityId?, work: EntityId?, job: string},
    -- Relie deux habitants, dans les deux sens : `b` est l'ami, le conjoint, l'enfant, le parent ou la fratrie de `a`. Arguments : a = habitant ; b = l'autre ; tie = ami, conjoint, enfant, parent ou fratrie.
    tie: (args: {a: EntityId, b: EntityId, tie: string}) -> {a: EntityId, b: EntityId, tie: string},
    -- Signale ce qui vient de se passer (vol, aide, cadeau, mort…). Les habitants qui le voient s'en souviennent, en parlent autour d'eux et changent d'avis sur l'auteur. Arguments : kind = theft, assault, murder, death, help, gift, fire, outage ou other ; who = ID de l'auteur ; victim = ID de la victime ou du bénéficiaire ; what = objet, ex. « un collier » ; pour other, la phrase ; x = position X (défaut : celle de l'auteur) ; y = position Y ; z = position Z ; gravity = gravité de 1 à 10 ; secret = personne ne l'a vu (défaut faux).
    report: (args: {kind: string, who: EntityId?, victim: EntityId?, what: string?, x: number?, y: number?, z: number?, gravity: number?, secret: boolean?}) -> {fact: number, witnesses: {EntityId}},
    -- Fait raconter un fait à un habitant par un autre (ou par un joueur). Arguments : to = ID de celui qui écoute ; fact = numéro du fait ; from = ID de celui qui raconte.
    tell: (args: {to: EntityId, fact: number, from: EntityId?}) -> {fact: number, to: EntityId, learned: boolean},
    -- Déclenche un incendie (`fire` : les habitants fuient, les lieux touchés brûlent) ou une panne (`outage` : les lieux touchés ferment). Arguments : kind = fire ou outage ; place = ID d'un lieu touché (sinon x, y, z) ; x = position X ; y = position Y ; z = position Z ; radius = rayon en mètres (défaut 8) ; hours = durée en heures de jeu (défaut : jusqu'à lives.end_alert).
    alert: (args: {kind: string, place: EntityId?, x: number?, y: number?, z: number?, radius: number?, hours: number?}) -> {alert: number, fact: number},
    -- Termine une alerte : le feu s'éteint et ceux qui ont perdu leur toit se relogent, ou le courant revient. Arguments : alert = numéro de l'alerte.
    end_alert: (args: {alert: number}) -> {alert: number},
    -- Répare un lieu détruit : il rouvre. Arguments : place = ID du lieu.
    repair: (args: {place: EntityId}) -> {place: EntityId, name: string},
    -- Vie d'un habitant : logement, travail, proches, besoins, activité, opinions et souvenirs en clair. Arguments : entity = ID.
    status: (args: {entity: EntityId}) -> {id: EntityId, name: string, job: string, position: Vec3?, home: any, work: any, lost_home: any, family: {{id: EntityId, name: string, tie: string}}, friends: {{id: EntityId, name: string}}, needs: {[string]: number}, doing: string, doing_text: string, dead: boolean, grieving: boolean, opinions: {{id: EntityId, name: string, opinion: number}}, memories: {string}, known_facts: {any}},
    -- Vue d'ensemble : habitants par activité, sans-abri, lieux par état, alertes, derniers faits, activité du moteur.
    overview: (args: {[string]: any}?) -> {town: string, day: number, hour: number, residents: number, dead: number, homeless: number, doing: {[string]: number}, places: {[string]: number}, damaged: {any}, alerts: {any}, facts: number, latest: {any}, engine: any},
    -- Chronique de la ville, du plus récent au plus ancien, avec le nombre d'habitants au courant. Arguments : kind = seulement ce genre de fait ; limit = nombre de faits (défaut 20).
    facts: (args: {kind: string?, limit: number?}?) -> {facts: {{fact: number, kind: string, who: EntityId?, who_name: string, victim: EntityId?, victim_name: string, what: string, place: EntityId?, place_name: string, position: Vec3, gravity: number, day: number, hour: number, known_by: number}}, total: number},
    -- Qui est au courant d'un fait, d'où il le tient, et quelle part du voisinage. Arguments : fact = numéro du fait ; radius = rayon du voisinage, en mètres (défaut 40) ; limit = habitants listés (défaut 50).
    who_knows: (args: {fact: number, radius: number?, limit: number?}) -> {fact: {fact: number, kind: string, who: EntityId?, who_name: string, victim: EntityId?, victim_name: string, what: string, place: EntityId?, place_name: string, position: Vec3, gravity: number, day: number, hour: number}, residents: number, known_by: number, neighbours: number, neighbours_aware: number, sources: {[string]: number}, who: {{id: EntityId, name: string?, via: any, knows_who: boolean, certainty: number}}},
    -- Ce que la ville pense de quelqu'un : moyenne de -100 à 100, et combien l'apprécient ou s'en méfient. Arguments : entity = ID.
    reputation: (args: {entity: EntityId}) -> {entity: EntityId, name: string, known_by: number, liked_by: number, distrusted_by: number, average: number},
    -- Phrases exactes qu'un habitant peut raconter à quelqu'un, la plus marquante d'abord. Arguments : entity = ID ; listener = ID de celui qui écoute ; limit = nombre de phrases (défaut 5).
    recall: (args: {entity: EntityId, listener: EntityId?, limit: number?}) -> {entity: EntityId, memories: {{kind: string, sentence: string, days_ago: number}}},
}

-- Saisons : date, climat, prévisions, neige et glace
declare season: {
    -- Fait vivre les saisons : date, climat, vitesse du temps. Au premier appel, crée tout avec des valeurs qui marchent (climat tempéré, 15 avril) ; ensuite, ne change que ce qui est donné. Soleil, neige, glace, plantes et animaux suivent la date. Arguments : climate = temperate, oceanic, continental, mediterranean, mountain, boreal ou tropical ; month = mois, de 1 à 12 ; day = jour du mois (défaut 1 si le mois est donné) ; year_minutes = minutes réelles pour une année entière (ex. 30) ; 0 : date figée ; défaut 8760, soit un jour en 24 minutes ; latitude = de -66 à 66 ; négative au sud ; temperature = moyenne de l'année (°C) ; rain = pluie d'une année (mm) ; weather = le climat choisit aussi la météo (défaut vrai) ; faux : seules les pluies de la scène arrosent ; active_radius = distance aux joueurs où les plantes vivent chaque jour (défaut 300 m) ; plus loin, elles rattrapent au retour ; seed = graine du temps qu'il fait.
    set: (args: {climate: string?, month: number?, day: number?, year_minutes: number?, latitude: number?, temperature: number?, rain: number?, weather: boolean?, active_radius: number?, seed: number?}?) -> {environment: EntityId, date: string, season: string, year_minutes: number, latitude: number, temperature: number, rain: number},
    -- Date, saison, temps du jour, neige au sol, glace des lacs, nombre de plantes et d'animaux.
    state: (args: {[string]: any}?) -> {date: string, year: number, season: string, year_minutes: number, daylight_hours: number, temperature: {low: number, mean: number, high: number}, rain_mm: number, snow_cm: number, runoff_mm: number, ice: {{water: EntityId, thickness_cm: number, walkable: boolean}}, plants: number, zones: number, zones_waiting: number, animals: number},
    -- Avance la date d'un coup : plantes, animaux, neige et glace rattrapent le temps passé, comme s'il s'était écoulé. Arguments : days = jours à passer (365 : un an ; 3650 au plus).
    skip: (args: {days: number}) -> {date: string, season: string},
    -- Temps des prochains jours : températures, pluie ou neige. Arguments : days = nombre de jours (défaut 7, 60 au plus).
    forecast: (args: {days: number?}?) -> {days: {{date: string, low: number, high: number, rain_mm: number, snow: boolean}}},
    -- Arrête les saisons : la scène garde sa saison actuelle, figée.
    stop: (args: {[string]: any}?) -> {season: string},
}

-- Plantes vivantes : forêts, champs, arrosage, récolte, coupe
declare plants: {
    -- Crée une forêt, un champ, un verger, une prairie ou un potager vivants : une seule entité, jusqu'à des millions de plantes. Elles germent, poussent, fleurissent, donnent, jaunissent et meurent selon l'eau, la lumière, la température et le sol. Lancer les saisons avec season.set. Arguments : kind = forest (défaut), field, orchard, meadow, garden ; x = centre X ; y = hauteur (défaut : le sol) ; z = centre Z ; width = taille sur X (m) ; length = taille sur Z (m) ; species = espèces, ex. ["oak", "birch"] (défaut selon kind et climat ; liste : plants.species) ; density = multiplie la densité habituelle (défaut 1) ; soil = sand, loam (défaut), clay ou rocky ; irrigation = arrosage par jour (mm, défaut 0) ; maturity = âge au départ : 0 semis, 1 adulte (défaut selon kind) ; rows = écart entre les rangs (m) ; 0 : naturel ; regrows = repousse seule après une coupe ou un incendie (défaut : vrai, sauf champ et potager) ; seed = graine des emplacements ; name = nom de l'entité.
    create: (args: {kind: string?, x: number?, y: number?, z: number?, width: number?, length: number?, species: {any}?, density: number?, soil: string?, irrigation: number?, maturity: number?, rows: number?, regrows: boolean?, seed: number?, name: string?}?) -> {entity: EntityId, plants: number, species: {string}, zones: number},
    -- Change l'arrosage, le sol, la repousse ou la distance d'affichage d'une plantation. Arguments : entity = ID de la plantation ; irrigation = arrosage par jour (mm) ; soil = sand, loam, clay ou rocky ; regrows = repousse seule ; draw_distance = distance d'affichage (m).
    set: (args: {entity: EntityId, irrigation: number?, soil: string?, regrows: boolean?, draw_distance: number?}) -> {irrigation: number, soil: string, regrows: boolean, draw_distance: number},
    -- Santé d'une plantation, à jour : par espèce, nombre, taille, étape (seed, growing, flowering, ripe, leafy, autumn, bare, dry), récolte possible ; eau du sol, neige, feuilles mortes. Arguments : entity = ID de la plantation ; x = limiter autour de ce point (X) ; z = limiter autour de ce point (Z) ; radius = rayon (m).
    state: (args: {entity: EntityId, x: number?, z: number?, radius: number?}) -> {entity: EntityId, species: {{species: string, label: string, plants: number, height_m: number, green: number, stage: string, product: string, harvest_kg: number}}, soil_water_percent: number, snow_cm: number, dead_leaves_g_m2: number, grass_g_m2: number, irrigation: number, fire: {burning_m2: number, burnt_percent: number, power_mw: number, killed: number, crowns: boolean}?, fire_risk: {burns_percent: number, speed_m_min: number, flame_m: number, crowns: boolean, air_c: number, humidity_percent: number}, zones: number},
    -- Arrose une plantation, en entier ou autour d'un point. Arguments : entity = ID de la plantation ; mm = eau versée (1 mm = 1 litre par m² ; défaut 20) ; x = centre X ; z = centre Z ; radius = rayon (m).
    water: (args: {entity: EntityId, mm: number?, x: number?, z: number?, radius: number?}) -> {litres: number, zones: number},
    -- Récolte ce qui est mûr, en entier ou autour d'un point, et rend les kilos par produit. Les plantes d'un an sont coupées, les arbres restent. Arguments : entity = ID de la plantation ; x = centre X ; z = centre Z ; radius = rayon (m).
    harvest: (args: {entity: EntityId, x: number?, z: number?, radius: number?}) -> {products: {[string]: number}, total_kg: number},
    -- Coupe des plantes, en entier ou autour d'un point. Une forêt ou une prairie repousse aux printemps suivants. Rend le nombre et le bois (kg). Arguments : entity = ID de la plantation ; species = seulement cette espèce ; x = centre X ; z = centre Z ; radius = rayon (m).
    cut: (args: {entity: EntityId, species: string?, x: number?, z: number?, radius: number?}) -> {plants: number, wood_kg: number},
    -- Brûle une plantation, en entier ou autour d'un point : certaines espèces résistent, le reste repousse aux printemps suivants. Arguments : entity = ID de la plantation ; x = centre X ; z = centre Z ; radius = rayon (m).
    burn: (args: {entity: EntityId, x: number?, z: number?, radius: number?}) -> {burnt: number},
    -- Met vraiment le feu : l'incendie avance seul selon l'herbe, les feuilles mortes, l'humidité, le vent et la pente, gagne les cimes des conifères, et s'arrête devant un terrain sans plantes, l'eau, la neige ou la pluie. plants.state donne fire et fire_risk. Le jeu doit tourner. Arguments : entity = ID de la plantation ; x = départ X (défaut : le centre) ; z = départ Z ; radius = rayon du départ (m, défaut 3).
    ignite: (args: {entity: EntityId, x: number?, z: number?, radius: number?}) -> {cells: number, fire_risk: {burns_percent: number, speed_m_min: number, flame_m: number, crowns: boolean, air_c: number, humidity_percent: number}},
    -- Éteint l'incendie d'une plantation, en entier ou autour d'un point. Un jet d'eau (spray.create) l'éteint aussi, comme en vrai. Arguments : entity = ID de la plantation ; x = centre X ; z = centre Z ; radius = rayon (m).
    extinguish: (args: {entity: EntityId, x: number?, z: number?, radius: number?}) -> {cells: number},
    -- Ressème une plantation à la date du jour : mêmes espèces, ou d'autres. Ce qui poussait est retourné. Arguments : entity = ID de la plantation ; species = espèces, ex. ["corn"] ; density = multiplie la densité habituelle (défaut 1).
    sow: (args: {entity: EntityId, species: {any}?, density: number?}) -> {plants: number, species: {string}},
    -- Liste des espèces : nom, taille, densité, besoins en eau, gel supporté, produit.
    species: (args: {[string]: any}?) -> {species: {{name: string, label: string, lives: string, height_m: number, per_m2: number, years_to_grow: number, frost_c: number, drought_days: number, product: string}}},
}

-- Arbres : une phrase, coups de hache, chute, bûches, repousse
declare trees: {
    -- Fait pousser un arbre à partir d'une phrase, en français ou en anglais : « un vieux sapin enneigé », « a windswept young oak in autumn ». Espèce, âge, saison, santé, neige et vent se lisent dans la phrase ; tout ce qui manque a une valeur crédible. Même phrase et même graine : même arbre. Il bouge au vent, se coupe, tombe et repousse sans autre réglage. Arguments : phrase = ce qu'on veut, en mots ; x = place X ; y = hauteur (défaut : le sol) ; z = place Z ; yaw = orientation (degrés) ; seed = graine : une autre donne un autre arbre de la même famille ; species = espèce, à la place de celle de la phrase (liste : trees.species) ; age = âge (années) ; season = spring, summer, autumn ou winter ; health = santé, de 0 (mort) à 1 ; snow = neige sur les branches (cm, 0 à 100) ; wind = force du vent qui l'a penché, de 0 à 1 ; height = hauteur imposée (m) ; défaut : celle de l'espèce à cet âge ; regrows = la souche repousse (défaut vrai) ; name = nom de l'entité.
    grow: (args: {phrase: string?, x: number?, y: number?, z: number?, yaw: number?, seed: number?, species: string?, age: number?, season: string?, health: number?, snow: number?, wind: number?, height: number?, regrows: boolean?, name: string?}?) -> {entity: EntityId, species: string, label: string, age: number, season: string, health: number, snow_cm: number, seed: number, height: number, trunk_cm: number, published: {height: {number}, trunk_cm: {number}, source: string}, stage: string, stage_label: string, cut: number, blows_left: number, wood: number, regrows_in_s: number?},
    -- Change un arbre déjà posé : une nouvelle phrase, ou seulement ce qui est donné (saison, neige, âge…). Il redevient entier et debout. Arguments : entity = ID de l'arbre ; phrase = ce qu'on veut, en mots ; seed = graine : une autre donne un autre arbre de la même famille ; species = espèce, à la place de celle de la phrase (liste : trees.species) ; age = âge (années) ; season = spring, summer, autumn ou winter ; health = santé, de 0 (mort) à 1 ; snow = neige sur les branches (cm, 0 à 100) ; wind = force du vent qui l'a penché, de 0 à 1 ; height = hauteur imposée (m) ; défaut : celle de l'espèce à cet âge ; regrows = la souche repousse (défaut vrai).
    change: (args: {entity: EntityId, phrase: string?, seed: number?, species: string?, age: number?, season: string?, health: number?, snow: number?, wind: number?, height: number?, regrows: boolean?}) -> {entity: EntityId, species: string, label: string, age: number, season: string, health: number, snow_cm: number, seed: number, height: number, trunk_cm: number, published: {height: {number}, trunk_cm: {number}, source: string}, stage: string, stage_label: string, cut: number, blows_left: number, wood: number, regrows_in_s: number?},
    -- Un arbre en détail : espèce, âge, hauteur, tronc, stade (standing, falling, lying, stump, log), part déjà coupée, bois, temps avant la repousse. Sans `entity`, la liste des arbres de la scène. Arguments : entity = ID de l'arbre.
    state: (args: {entity: EntityId?}?) -> {entity: EntityId?, count: number?, trees: {{entity: EntityId, species: string, stage: string, position: {number}}}?, species: string?, label: string?, age: number?, season: string?, health: number?, snow_cm: number?, seed: number?, height: number?, trunk_cm: number?, published: {height: {number}, trunk_cm: {number}, source: string}?, stage: string?, stage_label: string?, cut: number?, blows_left: number?, wood: number?, regrows_in_s: number?},
    -- Espèces connues, avec leur taille publiée à trois âges et la source.
    species: (args: {[string]: any}?) -> {species: {{name: string, label: string, evergreen: boolean, sizes: {{age: number, height: {number}, trunk_cm: {number}}}, source: string}}},
    -- Un coup de hache. Debout, l'arbre s'entaille là où il est frappé et tombe de ce côté quand le bois cède ; couché, il se débite en bûches ; une bûche se fend et rend du bois. Sans `entity`, frappe l'arbre le plus proche de (x, z). Arguments : entity = ID de l'arbre, du tronc couché ou de la bûche ; x = où se tient celui qui frappe (X) ; z = où se tient celui qui frappe (Z) ; reach = portée sans `entity` (m, défaut 2.5) ; height = hauteur du coup (m, défaut 1) ; damage = force du coup (défaut 25, un coup de hache) ; by = ID de celui qui frappe.
    strike: (args: {entity: EntityId?, x: number?, z: number?, reach: number?, height: number?, damage: number?, by: EntityId?}?) -> {entity: EntityId, summary: string, cut: number, piece: EntityId?, wood: number},
    -- Abat un arbre d'un coup : entaille, chute et souche. Arguments : entity = ID de l'arbre ; side = côté où il tombe (degrés, 0 : -Z, 90 : +X ; défaut 90) ; height = hauteur de coupe (m, défaut 0.6).
    fell: (args: {entity: EntityId, side: number?, height: number?}) -> {entity: EntityId, summary: string, cut: number, piece: EntityId?, wood: number},
    -- Débite un arbre couché : une bûche par appel, ou tout le tronc avec `all`. Arguments : entity = ID du tronc couché ; length = longueur des bûches (m, défaut 2) ; all = tout débiter (défaut faux).
    saw: (args: {entity: EntityId, length: number?, all: boolean?}) -> {logs: {EntityId}, left: boolean},
    -- Secoue un arbre : la neige de ses branches tombe. Arguments : entity = ID de l'arbre.
    shake: (args: {entity: EntityId}) -> {entity: EntityId, fallen_cm: number},
    -- Plante une forêt décorative, jusqu'à des millions d'arbres : un champ par phrase, chacun avec plusieurs arbres différents. Pour une forêt qui vit et change avec les saisons : plants.create. Arguments : phrases = arbres voulus, ex. ["un vieux sapin", "un bouleau"] ; count = nombre total d'arbres ; x = centre X ; z = centre Z ; width = taille sur X (m, défaut 200) ; length = taille sur Z (m, défaut 200) ; variants = arbres différents par phrase (défaut 8, 16 au plus) ; seed = graine des emplacements.
    forest: (args: {phrases: {any}, count: number, x: number?, z: number?, width: number?, length: number?, variants: number?, seed: number?}) -> {fields: {{entity: EntityId, phrase: string, species: string}}, count: number},
}

-- Troupeaux et animaux sauvages
declare animals: {
    -- Ajoute un groupe d'animaux sauvages ou d'élevage. Il broute les plantations, a des petits au printemps, souffre du froid et de la faim, migre s'il a un quartier d'hiver ; les loups chassent les autres groupes. Les animaux apparaissent autour des joueurs. Arguments : species = deer, sheep, cow, horse, rabbit, wolf ou goose ; x = centre X du domaine ; y = hauteur (défaut : le sol) ; z = centre Z du domaine ; count = animaux (défaut 12) ; range = rayon du domaine (défaut 400 m) ; winter_x = quartier d'hiver, X : le groupe y passe la mauvaise saison ; winter_z = quartier d'hiver, Z ; seed = graine ; name = nom du groupe.
    add: (args: {species: string, x: number?, y: number?, z: number?, count: number?, range: number?, winter_x: number?, winter_z: number?, seed: number?, name: string?}) -> {entity: EntityId, species: string, count: number},
    -- État d'un groupe, ou de tous : ce qu'il fait (grazes, listens, flees, hunts), nombre, petits, santé, naissances, morts, position. Arguments : entity = ID d'un groupe (défaut : tous).
    state: (args: {entity: EntityId?}?) -> {groups: {{entity: EntityId, species: string, breed: string?, doing: string, count: number, young: number, health: number, born: number, died: number, position: Vec3}}},
    -- Tue des animaux : un animal visible (son ID), ou plusieurs d'un groupe. Rend la viande (kg). Arguments : entity = ID d'un animal visible ou d'un groupe ; count = nombre, pour un groupe (défaut 1).
    hunt: (args: {entity: EntityId, count: number?}) -> {killed: number, left: number, meat_kg: number, group: EntityId},
    -- Liste des animaux : durée de vie, petits par an, nourriture, froid supporté.
    species: (args: {[string]: any}?) -> {species: {{name: string, label: string, lifespan_years: number, young_per_year: number, food_kg_per_day: number, cold_c: number, meat_kg: number, hunts: boolean}}},
    -- Crée des animaux depuis une phrase : espèces, nombres, humeur (craintifs, apprivoisés), lieu (à l'orée du bois, au bord de l'eau), espèce inventée par sa taille, sa masse, ses pattes et sa couleur. Ex. « un troupeau de cerfs à l'orée du bois », « une nuée de 2000 étourneaux », « des gloutons rouges de 2 m et 300 kg à six pattes ». Un troupeau broute, écoute et s'enfuit sans autre réglage. Rend aussi les mesures. Arguments : phrase = les animaux voulus, en français ou en anglais ; x = centre X ; y = hauteur (défaut : le sol, le ciel ou l'eau selon l'espèce) ; z = centre Z ; hunted = un rapace ou un gros poisson attaque les nuées et les bancs (défaut non) ; seed = graine.
    scene: (args: {phrase: string, x: number?, y: number?, z: number?, hunted: boolean?, seed: number?}) -> {groups: {{entity: EntityId, kind: string, species: string, label: string, count: number, position: Vec3, measures: {[string]: any}, shoulder_m: number?, mass_kg: number?, radius_m: number?}}, mood: string, wood: EntityId?, notes: {string}},
    -- Mesure les animaux de la scène, ou d'un groupe, et compare aux valeurs publiées : Froude du passage au trot et au galop, glissement des pieds posés ; pour une nuée, voisins suivis, distance au plus proche, vitesse, collisions. Prend une ou deux secondes. Arguments : entity = ID d'un groupe ou d'une nuée (défaut : tous).
    check: (args: {entity: EntityId?}?) -> {groups: {{entity: EntityId, species: string, measures: {[string]: any}}}, ok: boolean, not_measured: number},
}

-- Usure des objets : rouille, poussière, boue et rayures
declare wear: {
    -- Vieillit un objet et ce qui y est attaché ; renvoie son état avant et après.
    age: (args: {id: EntityId?, ids: {EntityId}?, radius: number?, text: string?, years: number?, place: string?, shelter: string?, scratches: number?}) -> {objects: {any}},
    -- Raye un objet avec un outil ; `mark` est absent si l'objet est trop dur.
    scratch: (args: {id: EntityId?, ids: {EntityId}?, tool: string?, hardness_mpa: number?, force: number?, side: string?, height: number?, length: number?, from: {number}?, to: {number}?}) -> {objects: {any}},
    -- Nettoie un objet : "jet", "rain", "cloth", "sand" ou "paint".
    clean: (args: {id: EntityId?, ids: {EntityId}?, radius: number?, method: string?}) -> {objects: {any}},
    -- Salit un objet de boue ("mud") ou de poussière ("dust"), en g/m².
    dirty: (args: {id: EntityId?, ids: {EntityId}?, radius: number?, with: string?, amount: number?}) -> {objects: {any}},
    -- Rouille, poussière, boue, rayures et résistance restante des objets usés.
    state: (args: {id: EntityId?}) -> {objects: {any}, settings: {[string]: any}, time_runs: boolean},
    -- Lit ou change les réglages de l'usure de toute la scène.
    settings: (args: {on: boolean?, speed: number?, place: string?, effects: boolean?}) -> {on: boolean, speed: number, place: string, effects: boolean},
}

-- Visages : émotions, paroles et muscles
declare face: {
    -- Fait dire une réplique à un personnage : bouche, sourcils et regard suivent le texte. Sans « emotion », le visage suit les mots. Renvoie la durée en secondes.
    say: (id: EntityId, text: string, emotion: string?, lang: string?) -> number,
    -- Donne une émotion au visage : joie, tristesse, peur, colère, surprise, dégoût, gêne, fatigue ; « un peu », « et » pour mélanger, « puis » pour enchaîner. Elle monte et retombe d'elle-même.
    feel: (id: EntityId, emotions: string, seconds: number?) -> (),
    -- Laisse retomber toutes les émotions d'un personnage.
    calm: (id: EntityId) -> (),
    -- Règle des muscles du visage, de 0 à 1, en plus des émotions : « sourire », « sourcil_bas_g »… 0 relâche. Les autres gardent leur réglage.
    set: (id: EntityId, muscles: {[string]: number}) -> (),
}

-- Classes et combat de groupe
declare mmo: {
    -- Donne une classe (données `classes` : points de vie, dégâts, soins, provocation) ; hors donjon. Arguments : entity = joueur ; class = classe.
    set_class: (args: {entity: EntityId, class: string}) -> {entity: EntityId, class: string, health: number},
    -- Frappe un monstre de son instance (recharge 1 s, menace = dégâts) ; à 0 PV : butin à un membre au hasard, rencontre suivante, récompense à la fin. Arguments : entity = joueur ; target = monstre.
    attack: (args: {entity: EntityId, target: EntityId}) -> {target: EntityId, killed: boolean, health: number?},
    -- Soigne un membre de son instance (classes qui soignent ; recharge 1 s). Arguments : entity = soigneur ; target = membre.
    heal: (args: {entity: EntityId, target: EntityId}) -> {target: EntityId, health: number},
    -- Provoque un monstre : il frappe ce joueur (classes qui provoquent). Arguments : entity = tank ; target = monstre.
    taunt: (args: {entity: EntityId, target: EntityId}) -> {target: EntityId, taunted: boolean},
}

-- Groupes
declare party: {
    -- Crée un groupe (5) ou un raid (40, raid = true) dont l'entité est le chef. Arguments : leader = chef ; raid = raid de 40.
    create: (args: {leader: EntityId, raid: boolean?}) -> {party: EntityId, raid: boolean},
    -- Rejoint un groupe ou un raid. Arguments : entity = joueur ; party = groupe.
    join: (args: {entity: EntityId, party: EntityId}) -> {party: EntityId, members: number},
    -- Quitte son groupe (hors donjon) ; un groupe vide disparaît. Arguments : entity = joueur.
    leave: (args: {entity: EntityId}) -> {entity: EntityId, left: EntityId},
    -- Chef, membres, raid ou groupe. Arguments : party = groupe.
    get: (args: {party: EntityId}) -> {leader: EntityId, members: {EntityId}, raid: boolean},
}

-- Donjons
declare dungeon: {
    -- Le groupe entre dans une nouvelle instance du donjon (taille du groupe vérifiée) ; renvoie l'instance et les monstres de la 1re rencontre. Arguments : party = groupe ; dungeon = donjon (données `dungeons`).
    enter: (args: {party: EntityId, dungeon: string}) -> {instance: EntityId, monsters: {EntityId}},
    -- État d'une instance : rencontre, monstres (PV), membres (PV), échecs, running/completed/failed. Arguments : instance = instance.
    status: (args: {instance: EntityId}) -> {dungeon: string, state: string, stage: number, wipes: number, monsters: {{id: EntityId, kind: string, health: number}}, members: {{id: EntityId, class: string, health: number, max: number}}},
    -- Quitte le donjon ; le dernier sorti ferme l'instance. Arguments : entity = joueur.
    leave: (args: {entity: EntityId}) -> {entity: EntityId, left: EntityId},
}

-- Hôtel des ventes
declare auction: {
    -- Met en vente un lot à l'hôtel des ventes (objets gardés, dépôt de 5 % détruit, durée `hours`, 24 par défaut). Arguments : seller = vendeur ; item = objet ; count = quantité ; price = prix du lot ; hours = durée (heures de jeu réelles).
    list: (args: {seller: EntityId, item: string, count: number, price: number, hours: number?}) -> {listing: number, deposit: number},
    -- Offres en cours, les moins chères à l'unité d'abord. Arguments : item = objet ; max_price = prix maximal ; limit = nombre (défaut 20).
    search: (args: {item: string?, max_price: number?, limit: number?}?) -> {listings: {{id: number, seller: EntityId, item: string, count: number, price: number, expires: number, expired: boolean}}, total: number, sales: number},
    -- Achète une offre : pièces au vendeur, objets à l'acheteur, tout ou rien. Arguments : buyer = acheteur ; listing = offre.
    buy: (args: {buyer: EntityId, listing: number}) -> {listing: number, item: string, count: number, price: number},
    -- Retire son offre (ou récupère une offre expirée) : les objets reviennent, le dépôt est perdu. Arguments : seller = vendeur ; listing = offre.
    cancel: (args: {seller: EntityId, listing: number}) -> {listing: number, returned: number},
}

-- Personnages non joueurs
declare npc: {
    -- Fait d'une entité un PNJ avec un cerveau (`npc_brains` : bt, utility ou goap) ; `persona` en fait un PNJ conversationnel avec mémoire. Arguments : entity = ID ; brain = cerveau ; persona = personnalité pour le LLM.
    spawn: (args: {entity: EntityId, brain: string, persona: string?}) -> {entity: EntityId, brain: string},
    -- Crée `count` PNJ (20 000 au plus) d'un cerveau, répartis dans un disque (x, y, radius), variables de départ variées (±20). Arguments : brain = cerveau ; count = nombre ; x = centre X ; y = centre Y ; radius = rayon (m, défaut 50).
    spawn_many: (args: {brain: string, count: number, x: number?, y: number?, radius: number?}) -> {brain: string, count: number, first: EntityId?},
    -- Cerveau, variables, action, plan GOAP, niveau de détail, position, actions terminées. Arguments : npc = PNJ.
    status: (args: {npc: EntityId}) -> {brain: string, vars: {[string]: number}, action: string?, plan: {string}, lod: number, target: Vec2?, position: (Vec2 | Vec3)?, mood: string?, done: number},
    -- Pose une variable (0 à 100) et force une nouvelle réflexion. Arguments : npc = PNJ ; var = variable ; value = valeur.
    set_var: (args: {npc: EntityId, var: string, value: number}) -> {npc: EntityId, var: string, value: number},
    -- Marque une entité (joueur, caméra) comme observateur : les PNJ proches passent au niveau de détail 0. Arguments : entity = ID ; enabled = défaut vrai.
    observe: (args: {entity: EntityId, enabled: boolean?}) -> {entity: EntityId},
    -- Crée un lieu étiqueté (taverne, forge, lit…) où les actions `goto` envoient les PNJ. Arguments : tag = étiquette ; x = X ; y = Y ; z = Z, pour un monde 3D.
    place: (args: {tag: string, x: number?, y: number?, z: number?}) -> {entity: EntityId, tag: string},
    -- Simulation des PNJ : nombre, répartition par niveau de détail, réflexions, actions terminées par cerveau et par action.
    stats: (args: {[string]: any}?) -> {npcs: number, lod: {number}, thinks: number, done_by_brain: {[string]: number}, done_by_action: {[string]: number}},
    -- Ajoute un souvenir à un PNJ (importance 1 à 10). Arguments : npc = PNJ ; text = souvenir ; importance = 1 à 10 (défaut 5).
    remember: (args: {npc: EntityId, text: string, importance: number?}) -> {npc: EntityId, memories: number},
    -- Personnalité et souvenirs les plus pertinents pour `query` (mots communs, importance, récence). Arguments : npc = PNJ ; query = sujet ; limit = nombre (défaut 8).
    memories: (args: {npc: EntityId, query: string?, limit: number?}) -> {persona: string, memories: {{text: string, importance: number, tick: number}}},
    -- Parle à un PNJ : il s'en souvient et renvoie le prompt (personnalité, activité, souvenirs) pour que l'IA rédige la réponse, à donner ensuite à npc_say. Arguments : npc = PNJ ; text = ce qu'on lui dit ; speaker = qui parle.
    talk: (args: {npc: EntityId, text: string, speaker: string?}) -> {npc: EntityId, prompt: string, memories_used: number},
    -- Le PNJ prononce la réplique rédigée par l'IA (évènement npc_said) et s'en souvient. Arguments : npc = PNJ ; text = réplique ; emotion = jeu du visage (« avec colère puis regrette ») ; absent : d'après les mots.
    say: (args: {npc: EntityId, text: string, emotion: string?}) -> {npc: EntityId, said: string, seconds: number?},
}

-- Directeur d'ambiance
declare director: {
    -- Directeur IA : tension (0 à 100), évènements déclenchés, pause, évènements possibles (`director_events`).
    status: (args: {[string]: any}?) -> {tension: number, fired: number, paused: boolean, last_fired: {[string]: number}, events: {string}},
    -- Règle la tension et/ou met le directeur en pause. Arguments : tension = 0 à 100 ; paused = pause.
    set: (args: {tension: number?, paused: boolean?}?) -> {tension: number, paused: boolean},
    -- Déclenche tout de suite un évènement du directeur (effet sur les PNJ compris). Arguments : event = évènement.
    trigger: (args: {event: string}) -> {event: string, npcs: number, tension: number},
}

-- Mini IA
declare brain: {
    -- Dernière décision de la mini IA d'une entité (composant Brain). Le cerveau réfléchit côté moteur, le script lit et agit.
    decide: (id: EntityId | {entity: EntityId}) -> {brain: string, choices: {[string]: string}, values: {[string]: number}, tick: number, decisions: number},
    -- Relit sur le disque les mini IA dont le chemin commence par prefix (toutes par défaut).
    reload: (args: {prefix: string?}?) -> {reloaded: {{path: string, sha256: string}}, errors: {string}},
}

-- Mini vies
declare living: {
    -- Prépare les chemins de la zone (x, z) où se promènent les mini vies. cell = précision en mètres (1 par défaut).
    setup: (args: {min: Vec2, max: Vec2, cell: number?}) -> {walkable_cells: number, tiles: number},
    -- Fait d'une entité un lieu qui satisfait des besoins. gain = points par minute, radius = portée en mètres.
    place: (args: {entity: EntityId, satisfies: {string}, gain: number?, radius: number?}) -> boolean,
    -- Donne à une entité une vie autonome : besoins, mini IA et déplacements.
    spawn: (args: {entity: EntityId, brain: string, speed: number?, needs: {[string]: number}?}) -> boolean,
}

-- Dialogues générés
declare talk: {
    -- Pose une question à un PNJ (composant TalkNpc) et renvoie sa réponse. source = "ecrit" quand une réplique écrite est utilisée.
    ask: (args: {npc: EntityId, player: EntityId, text: string}) -> {source: string, text: string, proposed: any, accepted: any?, reason: string, first_sentence_s: number, words_per_s: number, model: string, tier: string},
    -- Relit sur le disque les modèles de dialogue dont le chemin commence par prefix (tous par défaut).
    reload: (args: {prefix: string?}?) -> {reloaded: {string}},
    -- Règle les dialogues générés. tier : "auto", "petit", "micro" ou "ecrit" (répliques écrites seulement).
    configure: (args: {micro_model: string?, min_words_per_s: number?, enabled: boolean?, tier: string?}) -> {micro_model: string, tier: string},
}
