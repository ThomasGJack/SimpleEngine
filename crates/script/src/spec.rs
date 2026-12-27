//! Phase 136 : source unique de l'API Luau.
//!
//! Chaque fonction est décrite une seule fois ([`ApiSpec`] pour l'API de base, [`ApiFunction`]
//! pour celles qu'ajoutent d'autres crates) : module, nom, paramètres typés, type de retour,
//! documentation et exemple. L'auto-complétion, le fichier de définitions `.d.luau`, la page
//! du wiki, l'outil MCP `script_api` et le contrôle des arguments en sont tirés. Le test
//! `crates/server/tests/api_luau.rs` compare cette table aux fonctions vraiment exposées,
//! exécute chaque exemple et contrôle les types des valeurs échangées.

use std::collections::BTreeMap;

use se_ecs::world::World;
use serde::Serialize;

use crate::ScriptExtensions;
use crate::spec_std::STD_API;

/// Fonction (ou constante) de l'API, écrite dans une table constante.
#[derive(Debug, Clone, Copy)]
pub struct ApiSpec {
    /// Table Luau (`entity`) ; vide pour une fonction globale (`print`).
    pub module: &'static str,
    /// Nom.
    pub name: &'static str,
    /// Paramètres `(nom, type)` ; `None` pour une constante (`math.pi`).
    pub params: Option<&'static [(&'static str, &'static str)]>,
    /// Type de retour ; vide si la fonction ne renvoie rien.
    pub returns: &'static str,
    /// Explication en une phrase.
    pub doc: &'static str,
    /// Exemple exécutable : corps de `on_start(self)`, ou script complet.
    pub example: &'static str,
}

/// Raccourci pour écrire les tables.
pub const fn api(
    module: &'static str,
    name: &'static str,
    params: &'static [(&'static str, &'static str)],
    returns: &'static str,
    doc: &'static str,
    example: &'static str,
) -> ApiSpec {
    ApiSpec {
        module,
        name,
        params: Some(params),
        returns,
        doc,
        example,
    }
}

/// Paramètre d'une fonction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiParam {
    /// Nom (`...` : nombre libre d'arguments).
    pub name: String,
    /// Type Luau.
    #[serde(rename = "type")]
    pub ty: String,
}

/// Fonction de l'API, quelle que soit la crate qui l'ajoute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApiFunction {
    /// Table Luau ; vide pour une fonction globale.
    pub module: String,
    /// Nom.
    pub name: String,
    /// Paramètres ; `None` pour une constante.
    pub params: Option<Vec<ApiParam>>,
    /// Type de retour ; vide si la fonction ne renvoie rien.
    pub returns: String,
    /// Explication.
    pub doc: String,
    /// Exemple exécutable.
    pub example: String,
}

impl From<&ApiSpec> for ApiFunction {
    fn from(s: &ApiSpec) -> Self {
        Self {
            module: s.module.to_owned(),
            name: s.name.to_owned(),
            params: s.params.map(|params| {
                params
                    .iter()
                    .map(|(name, ty)| ApiParam {
                        name: (*name).to_owned(),
                        ty: (*ty).to_owned(),
                    })
                    .collect()
            }),
            returns: s.returns.to_owned(),
            doc: s.doc.to_owned(),
            example: s.example.to_owned(),
        }
    }
}

impl ApiFunction {
    /// Nom complet : `entity.get`, ou `print` pour une fonction globale.
    #[must_use]
    pub fn full_name(&self) -> String {
        if self.module.is_empty() {
            self.name.clone()
        } else {
            format!("{}.{}", self.module, self.name)
        }
    }

    fn param_list(&self) -> String {
        self.params
            .iter()
            .flatten()
            .map(|p| format!("{}: {}", p.name, p.ty))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Signature lisible : `entity.get(id: EntityId, component: string): any`.
    #[must_use]
    pub fn signature(&self) -> String {
        let name = self.full_name();
        if self.params.is_none() {
            return format!("{name}: {}", self.returns);
        }
        let returns = if self.returns.is_empty() {
            String::new()
        } else {
            format!(": {}", self.returns)
        };
        format!("{name}({}){returns}", self.param_list())
    }

    /// Type Luau de la fonction : `(id: EntityId, component: string) -> any`.
    #[must_use]
    pub fn luau_type(&self) -> String {
        if self.params.is_none() {
            return self.returns.clone();
        }
        let returns = if self.returns.is_empty() {
            "()"
        } else {
            &self.returns
        };
        let params = self.param_list().replace("...: ", "...");
        format!("({params}) -> {returns}")
    }
}

/// Type nommé, utilisable dans les annotations de l'API et des scripts.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ApiType {
    /// Nom.
    pub name: &'static str,
    /// Définition Luau.
    pub definition: &'static str,
    /// Explication.
    pub doc: &'static str,
}

/// Types nommés de l'API.
pub const API_TYPES: &[ApiType] = &[
    ApiType {
        name: "EntityId",
        definition: "number",
        doc: "Numéro d'une entité (entier ≥ 1).",
    },
    ApiType {
        name: "Vec2",
        definition: "{number}",
        doc: "Point ou vecteur 2D : { x, y }, en mètres.",
    },
    ApiType {
        name: "Vec3",
        definition: "{number}",
        doc: "Point ou vecteur 3D : { x, y, z }, en mètres, Y vers le haut.",
    },
    ApiType {
        name: "RayHit",
        definition: "{entity: EntityId, distance: number, point: Vec2 | Vec3, normal: Vec2 | Vec3}",
        doc: "Premier objet touché par un rayon : entité, distance, point touché et direction \
              de la surface.",
    },
    ApiType {
        name: "LightReading",
        definition: "{position: Vec3, normal: Vec3, lux: number, direct_lux: number, \
                     bounce_lux: number, luminance: number, color: {number}, uncertainty: number}",
        doc: "Relevé du luxmètre : lumière reçue (lux), part directe et part venue des rebonds, \
              lumière renvoyée vers la caméra (cd/m²), couleur et incertitude (lux).",
    },
    ApiType {
        name: "SaveInfo",
        definition: "{slot: string, title: string, saved_at: number, played: number}",
        doc: "Partie enregistrée : emplacement, titre, date (secondes Unix) et temps de jeu (s).",
    },
    ApiType {
        name: "JointMotor",
        definition: "{speed: number?, position: number?, max_force: number?}",
        doc: "Moteur d'une articulation. speed seul : tourne sans fin (°/s ou m/s) ; position : \
              va s'y mettre (° ou m ; pour une corde, longueur de câble) ; max_force : couple \
              (N·m) ou force (N) au-delà duquel il cale.",
    },
    ApiType {
        name: "Joint",
        definition: "{kind: string, to: EntityId?, at: (Vec2 | Vec3)?, to_at: (Vec2 | Vec3)?, \
                     axis: (Vec2 | Vec3)?, limits: {number}?, motor: JointMotor?, \
                     friction: number?, length: number?, stiffness: number?, damping: number?, \
                     break_force: number?, collide: boolean?}",
        doc: "Articulation à créer : kind = \"hinge\" (charnière), \"slider\" (glissière), \
              \"ball\" (rotule), \"spring\" (ressort), \"rope\" (corde) ou \"fixed\" (soudure) ; \
              to = l'autre entité, ou rien pour le monde ; at, to_at et axis dans le monde.",
    },
    ApiType {
        name: "JointState",
        definition: "{kind: string, to: EntityId?, position: number, force: number, error: number}",
        doc: "Articulation en jeu : angle (°), déplacement ou longueur (m), force transmise (N) \
              et écart à la position parfaite (m).",
    },
    ApiType {
        name: "CameraView",
        definition: "{entity: EntityId, position: Vec2 | Vec3, target: Vec3?, zoom: number, \
                     following: EntityId?}",
        doc: "Caméra du jeu : position, point regardé (3D), zoom (angle de vue en degrés en 3D, \
              hauteur visible en mètres en 2D) et entité suivie.",
    },
    ApiType {
        name: "UiValue",
        definition: "boolean | number | string | {item: string, qty: number}",
        doc: "Valeur d'un élément d'interface : interrupteur, curseur, texte ou emplacement \
              d'inventaire.",
    },
    ApiType {
        name: "ItemStack",
        definition: "{item: string, count: number}",
        doc: "Objets d'un même genre",
    },
    ApiType {
        name: "Vitals",
        definition: "{health: number, hunger: number, thirst: number, stamina: number, hunger_rate: number, thirst_rate: number, dead: boolean}",
        doc: "Besoins vitaux (0 à 100)",
    },
    ApiType {
        name: "DialogueView",
        definition: "{active: boolean, dialogue: string?, node: string?, npc: EntityId?, speaker: string?, text: string?, choices: {{choice: number, text: string, ends: boolean}}?}",
        doc: "Conversation en cours ; seulement active = false quand elle est finie",
    },
    ApiType {
        name: "QuestReward",
        definition: "{items: {ItemStack}, coins: number, xp: {{skill: string, xp: number}}, flags: {string}}",
        doc: "Récompense d'une quête",
    },
    ApiType {
        name: "QuestLog",
        definition: "{active: {{quest: string, objectives: {{id: string, kind: string, target: string, progress: number, count: number, description: string}}}}, done: {string}, available: {string}, flags: {string}}",
        doc: "Journal de quêtes d'un joueur",
    },
    ApiType {
        name: "NetPlayer",
        definition: "{entity: EntityId, name: string}",
        doc: "Joueur connecté.",
    },
];

/// Fonction appelée par le moteur quand elle existe dans un script.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ApiEvent {
    /// Nom de la fonction à écrire dans le script.
    pub name: &'static str,
    /// Paramètres `(nom, type)` ; un script global ne reçoit pas `self`, sauf quand
    /// l'événement concerne une entité.
    pub params: &'static [(&'static str, &'static str)],
    /// Quand elle est appelée.
    pub doc: &'static str,
    /// Script complet.
    pub example: &'static str,
}

impl ApiEvent {
    /// Module de l'API auquel l'événement se rapporte (`on_ui_action` : `ui`).
    #[must_use]
    pub fn module(&self) -> Option<&'static str> {
        Some(match self.name {
            "on_contact" | "on_contact_end" => "physics",
            "on_enter" | "on_exit" => "zone",
            "on_click" => "input",
            "on_player_join" | "on_player_leave" => "net",
            "on_arrive" => "nav",
            "on_served" => "crowd",
            "on_see" | "on_lose" | "on_hear" | "on_give_up" => "senses",
            "on_anim_event" | "on_hurt" => "anim",
            "on_break" => "destruction",
            "on_ui_action" | "on_ui_change" => "ui",
            _ => return None,
        })
    }

    /// En-tête à écrire : `function on_click(self: EntityId, button: string)`.
    #[must_use]
    pub fn signature(&self) -> String {
        let params: Vec<String> = self
            .params
            .iter()
            .map(|(n, t)| format!("{n}: {t}"))
            .collect();
        format!("function {}({})", self.name, params.join(", "))
    }
}

/// Événements du moteur.
pub const API_EVENTS: &[ApiEvent] = &[
    ApiEvent {
        name: "on_start",
        params: &[("self", "EntityId")],
        doc: "Une fois, quand l'entité reçoit le script.",
        example: "function on_start(self: EntityId)\n    log.info(\"prêt\", self)\nend",
    },
    ApiEvent {
        name: "on_tick",
        params: &[("self", "EntityId"), ("dt", "number")],
        doc: "À chaque tick (20 fois par seconde) ; dt = secondes écoulées.",
        example: "function on_tick(self: EntityId, dt: number)\n    local t = entity.get(self, \"Transform3d\")\n    t.rotation[2] += 90 * dt\n    entity.set(self, \"Transform3d\", t)\nend",
    },
    ApiEvent {
        name: "on_contact",
        params: &[("self", "EntityId"), ("other", "EntityId")],
        doc: "Une autre entité commence à toucher celle-ci (colliders).",
        example: "function on_contact(self: EntityId, other: EntityId)\n    log.info(\"touché par\", other)\nend",
    },
    ApiEvent {
        name: "on_contact_end",
        params: &[("self", "EntityId"), ("other", "EntityId")],
        doc: "Une autre entité cesse de toucher celle-ci.",
        example: "function on_contact_end(self: EntityId, other: EntityId)\n    log.info(\"plus de contact avec\", other)\nend",
    },
    ApiEvent {
        name: "on_enter",
        params: &[("self", "EntityId"), ("other", "EntityId")],
        doc: "Une entité entre dans la Zone de celle-ci.",
        example: "function on_enter(self: EntityId, other: EntityId)\n    log.info(other, \"entre\")\nend",
    },
    ApiEvent {
        name: "on_exit",
        params: &[("self", "EntityId"), ("other", "EntityId")],
        doc: "Une entité sort de la Zone de celle-ci.",
        example: "function on_exit(self: EntityId, other: EntityId)\n    log.info(other, \"sort\")\nend",
    },
    ApiEvent {
        name: "on_click",
        params: &[
            ("self", "EntityId"),
            ("button", "string"),
            ("by", "EntityId?"),
        ],
        doc: "Clic sur l'entité : bouton \"left\", \"right\" ou \"middle\", et joueur s'il est connu.",
        example: "function on_click(self: EntityId, button: string, by: EntityId?)\n    if button == \"left\" then\n        log.info(\"clic\")\n    end\nend",
    },
    ApiEvent {
        name: "on_player_join",
        params: &[
            ("self", "EntityId"),
            ("player", "EntityId"),
            ("name", "string"),
        ],
        doc: "Un joueur arrive sur le serveur.",
        example: "function on_player_join(self: EntityId, player: EntityId, name: string)\n    log.info(\"bienvenue\", name)\nend",
    },
    ApiEvent {
        name: "on_player_leave",
        params: &[
            ("self", "EntityId"),
            ("player", "EntityId"),
            ("name", "string"),
        ],
        doc: "Un joueur quitte le serveur (son entité n'existe plus).",
        example: "function on_player_leave(self: EntityId, player: EntityId, name: string)\n    log.info(\"au revoir\", name)\nend",
    },
    ApiEvent {
        name: "on_arrive",
        params: &[("self", "EntityId"), ("reached", "boolean")],
        doc: "Fin d'un trajet lancé par nav.go_to : true si le but est atteint, false s'il est inaccessible.",
        example: "function on_arrive(self: EntityId, reached: boolean)\n    log.info(if reached then \"arrivé\" else \"pas de chemin\")\nend",
    },
    ApiEvent {
        name: "on_fire",
        params: &[
            ("self", "EntityId"),
            ("burning", "boolean"),
            ("position", "Vec3"),
        ],
        doc: "L'objet prend feu (true) ou s'éteint (false) ; position : centre des flammes. Un objet entièrement brûlé a déjà disparu : seuls les scripts globaux reçoivent alors l'extinction.",
        example: "function on_fire(self: EntityId, burning: boolean, position: Vec3)\n    if burning then\n        log.warn(\"au feu !\", position)\n    end\nend",
    },
    ApiEvent {
        name: "on_power",
        params: &[
            ("self", "EntityId"),
            ("on", "boolean"),
            ("fault", "string?"),
        ],
        doc: "Un appareil électrique se met en marche (true) ou s'arrête (false) ; fault : la panne en clair (fusible fondu, court-circuit, grillé…), sinon nil.",
        example: "function on_power(self: EntityId, on: boolean, fault: string?)\n    if fault then\n        log.warn(\"panne :\", fault)\n    end\nend",
    },
    ApiEvent {
        name: "on_served",
        params: &[("self", "EntityId"), ("other", "EntityId")],
        doc: "Quelqu'un en tête de la file d'attente de l'entité (crowd.queue) vient d'être servi.",
        example: "function on_served(self: EntityId, other: EntityId)\n    log.info(\"au suivant !\", other)\nend",
    },
    ApiEvent {
        name: "on_burst",
        params: &[
            ("self", "EntityId"),
            ("kind", "string"),
            ("position", "Vec3"),
            ("energy", "number"),
        ],
        doc: "Le volume de gaz ou la charge de l'entité vient d'exploser ; kind : explosion, burst (la paroi cède) ou implosion ; energy en joules.",
        example: "function on_burst(self: EntityId, kind: string, position: Vec3, energy: number)\n    log.info(kind, energy)\nend",
    },
    ApiEvent {
        name: "on_see",
        params: &[("self", "EntityId"), ("other", "EntityId?")],
        doc: "L'entité, qui porte des sens (composant Senses), vient de repérer quelqu'un.",
        example: "function on_see(self: EntityId, other: EntityId?)\n    log.info(\"halte !\", other)\nend",
    },
    ApiEvent {
        name: "on_lose",
        params: &[
            ("self", "EntityId"),
            ("other", "EntityId?"),
            ("position", "Vec3"),
        ],
        doc: "Elle ne le voit plus ; position : le dernier endroit où elle l'a vu.",
        example: "function on_lose(self: EntityId, other: EntityId?, position: Vec3)\n    nav.go_to(self, position)\nend",
    },
    ApiEvent {
        name: "on_hear",
        params: &[
            ("self", "EntityId"),
            ("kind", "string"),
            ("position", "Vec3"),
            ("source", "EntityId?"),
        ],
        doc: "Elle entend un bruit : \"step\", \"sound\", \"impact\", \"shot\" ou un genre choisi par senses.noise. La position est approximative.",
        example: "function on_hear(self: EntityId, kind: string, position: Vec3, source: EntityId?)\n    log.info(\"bruit\", kind, position[1], position[3])\nend",
    },
    ApiEvent {
        name: "on_give_up",
        params: &[("self", "EntityId")],
        doc: "Elle abandonne ses recherches et retrouve son calme.",
        example: "function on_give_up(self: EntityId)\n    log.info(\"sans doute un chat\")\nend",
    },
    ApiEvent {
        name: "on_anim_event",
        params: &[
            ("self", "EntityId"),
            ("name", "string"),
            ("data", "any"),
            ("clip", "string"),
        ],
        doc: "L'animation jouée par l'entité atteint un événement posé sur sa timeline (pas, lancer, hit…).",
        example: "function on_anim_event(self: EntityId, name: string, data: any, clip: string)\n    if name == \"pas\" then\n        log.info(\"un pas dans\", clip)\n    end\nend",
    },
    ApiEvent {
        name: "on_break",
        params: &[
            ("self", "EntityId"),
            ("by", "EntityId?"),
            ("pieces", "number"),
            ("position", "Vec3"),
            ("energy", "number"),
        ],
        doc: "L'entité (composant Breakable) vient de se briser : ce qui l'a frappée, son nombre de morceaux, le point d'impact et l'énergie du choc (J). Reçu une seule fois par objet, même si la brèche s'agrandit ; un objet réparé peut se briser de nouveau. Un objet brisé porte Rubble au lieu de Breakable : world.query(\"Rubble\") le retrouve pour le réparer.",
        example: "function on_break(self: EntityId, by: EntityId?, pieces: number, position: Vec3, energy: number)\n    log.info(\"brisé en\", pieces, \"morceaux\")\nend",
    },
    ApiEvent {
        name: "on_hurt",
        params: &[
            ("self", "EntityId"),
            ("damage", "number"),
            ("by", "EntityId?"),
        ],
        doc: "L'entité (composant Health) vient d'être blessée par le coup d'une animation ; sa vie est déjà à jour.",
        example: "function on_hurt(self: EntityId, damage: number, by: EntityId?)\n    log.info(\"touché :\", damage)\nend",
    },
    ApiEvent {
        name: "on_ui_action",
        params: &[
            ("self", "EntityId"),
            ("action", "string"),
            ("screen", "string"),
        ],
        doc: "Le joueur a activé un bouton de l'interface qui porte une action.",
        example: "function on_ui_action(self: EntityId, action: string, screen: string)\n    if action == \"play\" then\n        ui.close()\n    end\nend",
    },
    ApiEvent {
        name: "on_ui_change",
        params: &[
            ("self", "EntityId"),
            ("key", "string"),
            ("value", "UiValue"),
        ],
        doc: "Le joueur a changé une valeur de l'interface (curseur, choix, interrupteur).",
        example: "function on_ui_change(self: EntityId, key: string, value: UiValue)\n    log.info(key, value)\nend",
    },
];

const ID: (&str, &str) = ("id", "EntityId");

/// Ce que rend `anim.gait`.
const GAIT: &str = "{kind: \"standing\" | \"walking\" | \"running\", good: boolean, speed: number, cadence: number?, stride: number?, stance: number?, double_support: number?, flight: number, knees: {number}, force_mean: number?, force_peak: number, slip_cm: number, problems: {string}}?";
const COMPONENT: (&str, &str) = ("component", "string");

/// API du moteur exposée par `se_script`.
pub const ENGINE_API: &[ApiSpec] = &[
    api(
        "entity",
        "get",
        &[ID, COMPONENT],
        "any",
        "Valeur d'un composant, ou nil s'il est absent.",
        "local t = entity.get(self, \"Transform3d\")\nlog.info(\"hauteur\", t.translation[2])",
    ),
    api(
        "entity",
        "set",
        &[ID, COMPONENT, ("value", "any")],
        "",
        "Ajoute ou remplace un composant.",
        "entity.set(self, \"Name\", \"Gardien\")",
    ),
    api(
        "entity",
        "patch",
        &[ID, COMPONENT, ("fields", "{[string]: any}")],
        "",
        "Change seulement les champs donnés d'un composant.",
        "entity.patch(self, \"Transform3d\", { translation = { 0, 2, 0 } })",
    ),
    api(
        "entity",
        "remove",
        &[ID, COMPONENT],
        "",
        "Retire un composant.",
        "entity.set(self, \"Name\", \"Provisoire\")\nentity.remove(self, \"Name\")",
    ),
    api(
        "entity",
        "create",
        &[("components", "{[string]: any}?")],
        "EntityId",
        "Crée une entité et renvoie son numéro.",
        "local caisse = entity.create({ Name = \"Caisse\", Transform3d = { translation = { 2, 0, 0 } } })\nlog.info(\"créée\", caisse)",
    ),
    api(
        "entity",
        "delete",
        &[ID],
        "",
        "Supprime une entité et celles qui lui sont attachées.",
        "local caisse = entity.create({ Name = \"Caisse\" })\nentity.delete(caisse)",
    ),
    api(
        "entity",
        "attach",
        &[
            ID,
            ("parent", "EntityId"),
            (
                "place",
                "{translation: Vec3?, rotation: Vec3?, scale: Vec3?}?",
            ),
        ],
        "",
        "Attache une entité à une autre, qu'elle suit alors. place = position dans le repère du parent ; sans elle, l'entité reste où elle est.",
        "local chapeau = entity.create({ Name = \"Chapeau\", Transform3d = { translation = { 0, 0, 0 } } })\nentity.attach(chapeau, self, { translation = { 0, 1.8, 0 } })",
    ),
    api(
        "entity",
        "detach",
        &[ID],
        "boolean",
        "Détache une entité, laissée en place ; faux si elle n'était pas attachée.",
        "local sac = entity.create({ Name = \"Sac\", Transform3d = { translation = { 0, 0, 0 } } })\nentity.attach(sac, self)\nif entity.detach(sac) then log.info(\"sac posé\") end",
    ),
    api(
        "entity",
        "parent",
        &[ID],
        "EntityId?",
        "Entité suivie par celle-ci, ou nil.",
        "local sac = entity.create({ Name = \"Sac\", Transform3d = { translation = { 0, 0, 0 } } })\nentity.attach(sac, self)\nif entity.parent(sac) == self then log.info(\"sac porté\") end",
    ),
    api(
        "entity",
        "children",
        &[ID],
        "{EntityId}",
        "Entités attachées directement à celle-ci.",
        "for _, objet in entity.children(self) do\n    log.info(\"porte\", objet)\nend",
    ),
    api(
        "entity",
        "part",
        &[ID, ("name", "string")],
        "EntityId?",
        "Partie d'un objet posé depuis un prefab, par son nom, ou nil. S'appelle depuis l'objet ou depuis n'importe laquelle de ses parties ; chaque objet posé trouve les siennes.",
        "local lampe = entity.part(self, \"lampe\")\nif lampe ~= nil then entity.patch(lampe, \"PointLight\", { intensity = 5 }) end",
    ),
    api(
        "entity",
        "exists",
        &[ID],
        "boolean",
        "Vrai si l'entité existe.",
        "if entity.exists(self) then log.info(\"présente\") end",
    ),
    api(
        "world",
        "query",
        &[("...", "string")],
        "{EntityId}",
        "Numéros des entités qui ont tous ces composants, triés.",
        "for _, id in world.query(\"Transform3d\", \"Name\") do\n    log.info(entity.get(id, \"Name\"))\nend",
    ),
    api(
        "world",
        "find",
        &[("name", "string")],
        "EntityId?",
        "Entité qui porte ce nom, ou nil. S'il y en a plusieurs, la première.",
        "local joueur = world.find(\"Joueur\")\nif joueur ~= nil then log.info(\"trouvé\", joueur) end",
    ),
    api(
        "world",
        "find_all",
        &[("name", "string")],
        "{EntityId}",
        "Entités de ce nom, numérotées ou non : « piece », « piece 2 », « piece 3 ».",
        "for _, piece in world.find_all(\"piece\") do\n    log.info(entity.get(piece, \"Name\"))\nend",
    ),
    api(
        "world",
        "tick",
        &[],
        "number",
        "Numéro du tick courant.",
        "log.info(\"tick\", world.tick())",
    ),
    api(
        "timer",
        "after",
        &[
            ("seconds", "number"),
            ("callback", "string"),
            ("data", "any?"),
        ],
        "number",
        "Appelle une fonction du script après une attente ; renvoie le numéro de la minuterie.",
        "function on_start(self: EntityId)\n    timer.after(0.5, \"sonner\", \"midi\")\nend\nfunction sonner(self: EntityId, heure: string)\n    log.info(\"il est\", heure)\nend",
    ),
    api(
        "timer",
        "every",
        &[
            ("seconds", "number"),
            ("callback", "string"),
            ("data", "any?"),
        ],
        "number",
        "Appelle une fonction du script à intervalle régulier.",
        "function on_start(self: EntityId)\n    timer.every(0.25, \"battre\")\nend\nfunction battre(self: EntityId)\n    log.info(\"tic\")\nend",
    ),
    api(
        "timer",
        "cancel",
        &[("timer", "number | string")],
        "number",
        "Arrête une minuterie (numéro) ou toutes celles d'une fonction (nom) ; renvoie combien.",
        "function on_start(self: EntityId)\n    timer.every(0.25, \"battre\")\n    timer.cancel(\"battre\")\nend\nfunction battre(self: EntityId)\n    log.info(\"tic\")\nend",
    ),
    api(
        "timer",
        "remaining",
        &[("timer", "number | string")],
        "number?",
        "Secondes restantes, ou nil si aucune minuterie ne correspond.",
        "function on_start(self: EntityId)\n    local minuterie = timer.after(3, \"finir\")\n    log.info(timer.remaining(minuterie))\nend\nfunction finir(self: EntityId) end",
    ),
    api(
        "message",
        "on",
        &[("name", "string"), ("callback", "string")],
        "",
        "S'abonne : la fonction reçoit (self, donnée, expéditeur) à chaque message.",
        "function on_start(self: EntityId)\n    message.on(\"alarme\", \"fuir\")\n    message.broadcast(\"alarme\", { niveau = 2 })\nend\nfunction fuir(self: EntityId, data: { niveau: number }, from: EntityId?)\n    log.info(\"alarme\", data.niveau)\nend",
    ),
    api(
        "message",
        "off",
        &[("name", "string"), ("callback", "string?")],
        "number",
        "Se désabonne d'un message ; renvoie le nombre d'abonnements retirés.",
        "function on_start(self: EntityId)\n    message.on(\"alarme\", \"fuir\")\n    message.off(\"alarme\")\nend\nfunction fuir(self: EntityId) end",
    ),
    api(
        "message",
        "send",
        &[ID, ("name", "string"), ("data", "any?")],
        "",
        "Envoie un message à une entité, reçu au tick suivant.",
        "message.send(self, \"soigner\", 10)",
    ),
    api(
        "message",
        "broadcast",
        &[("name", "string"), ("data", "any?")],
        "",
        "Envoie un message à tous les abonnés, reçu au tick suivant.",
        "message.broadcast(\"nuit\")",
    ),
    api(
        "zone",
        "inside",
        &[ID],
        "{EntityId}",
        "Numéros des entités présentes dans la Zone d'une entité.",
        "for _, visiteur in zone.inside(self) do\n    log.info(\"présent\", visiteur)\nend",
    ),
    api(
        "zone",
        "count",
        &[ID],
        "number",
        "Nombre d'entités dans la Zone d'une entité.",
        "log.info(zone.count(self), \"visiteur(s)\")",
    ),
    api(
        "input",
        "key_down",
        &[("key", "string")],
        "boolean",
        "Touche enfoncée, par son nom en minuscules (\"w\", \"space\"…) ; la rangée des chiffres : \"digit1\" à \"digit0\", même sur AZERTY.",
        "if input.key_down(\"space\") then log.info(\"saut\") end",
    ),
    api(
        "input",
        "mouse_position",
        &[],
        "Vec2?",
        "Point du monde 2D sous la souris ou le doigt, pour viser ; nil en 3D, sur un serveur, ou tant que la souris n'a pas bougé.",
        "local cible = input.mouse_position()\nif cible then log.info(\"visée\", cible[1], cible[2]) end",
    ),
    api(
        "input",
        "pressed",
        &[("action", "string"), ("player", "number?")],
        "boolean",
        "Action de input.toml enfoncée (joueur 1 par défaut).",
        "local nom = input.actions()[1]\nif input.pressed(nom) then log.info(nom) end",
    ),
    api(
        "input",
        "just_pressed",
        &[("action", "string"), ("player", "number?")],
        "boolean",
        "Action enfoncée pendant ce tick.",
        "local nom = input.actions()[1]\nif input.just_pressed(nom) then log.info(nom) end",
    ),
    api(
        "input",
        "just_released",
        &[("action", "string"), ("player", "number?")],
        "boolean",
        "Action relâchée pendant ce tick.",
        "local nom = input.actions()[1]\nif input.just_released(nom) then log.info(nom) end",
    ),
    api(
        "input",
        "value",
        &[("action", "string"), ("player", "number?")],
        "number",
        "Valeur analogique d'une action (0 à 1).",
        "local nom = input.actions()[1]\nlog.info(nom, input.value(nom))",
    ),
    api(
        "input",
        "axis",
        &[
            ("negative", "string"),
            ("positive", "string"),
            ("player", "number?"),
        ],
        "number",
        "Axe de -1 à 1 à partir de deux actions.",
        "local noms = input.actions()\nlog.info(\"direction\", input.axis(noms[1], noms[2]))",
    ),
    api(
        "input",
        "motion",
        &[
            ("negative", "string"),
            ("positive", "string"),
            ("player", "number?"),
        ],
        "number",
        "Visée depuis le tick précédent, en degrés (souris ou stick) ; crans pour la molette.",
        "local noms = input.actions()\nlog.info(\"tourne de\", input.motion(noms[1], noms[2]))",
    ),
    api(
        "input",
        "actions",
        &[],
        "{string}",
        "Noms des actions connues (input.toml).",
        "log.info(table.concat(input.actions(), \", \"))",
    ),
    api(
        "input",
        "context",
        &[("player", "number?")],
        "string?",
        "Contexte d'entrées du joueur (à pied, en voiture, menu…), ou nil.",
        "input.set_context(\"menu\")\nlog.info(\"contexte\", input.context())",
    ),
    api(
        "input",
        "set_context",
        &[("name", "string"), ("player", "number?")],
        "",
        "Change le contexte d'entrées du joueur (`[contexts.menu]` de input.toml) : seules ses actions répondent, avec celles valables partout.",
        "input.set_context(\"menu\")",
    ),
    api(
        "input",
        "players",
        &[],
        "number",
        "Nombre de joueurs sur cet écran.",
        "log.info(input.players(), \"joueur(s)\")",
    ),
    api(
        "input",
        "set_players",
        &[("count", "number")],
        "",
        "Change le nombre de joueurs sur cet écran (1 à 8).",
        "input.set_players(2)",
    ),
    api(
        "input",
        "device",
        &[("player", "number?")],
        "string",
        "Appareil du joueur : \"keyboard\", \"gamepad\" ou \"none\".",
        "if input.device() == \"gamepad\" then log.info(\"manette\") end",
    ),
    api(
        "input",
        "rumble",
        &[
            ("strong", "number"),
            ("weak", "number"),
            ("seconds", "number"),
            ("player", "number?"),
        ],
        "",
        "Fait vibrer la manette du joueur (forces de 0 à 1).",
        "input.rumble(0.8, 0.3, 0.2)",
    ),
    api(
        "input",
        "capture_mouse",
        &[("on", "boolean?")],
        "",
        "Cache et garde la souris dans la fenêtre ; sans argument, le contexte décide.",
        "input.capture_mouse(true)",
    ),
    api(
        "input",
        "bindings",
        &[("action", "string")],
        "{string}",
        "Touches actuelles d'une action, à afficher dans un menu.",
        "local nom = input.actions()[1]\nlog.info(nom, table.concat(input.bindings(nom), \", \"))",
    ),
    api(
        "input",
        "rebind",
        &[("action", "string"), ("player", "number?")],
        "",
        "Attend la prochaine touche du joueur pour cette action (Échap annule).",
        "input.rebind(input.actions()[1])",
    ),
    api(
        "input",
        "rebinding",
        &[],
        "string?",
        "Action dont on attend la nouvelle touche, ou nil.",
        "input.rebind(input.actions()[1])\nif input.rebinding() then log.info(\"Appuie sur une touche\") end",
    ),
    api(
        "input",
        "cancel_rebind",
        &[],
        "",
        "Abandonne le choix de touche en cours.",
        "input.cancel_rebind()",
    ),
    api(
        "input",
        "reset_bindings",
        &[],
        "",
        "Revient aux touches prévues par le jeu.",
        "input.reset_bindings()",
    ),
    api(
        "input",
        "mouse_sensitivity",
        &[],
        "number",
        "Sensibilité de la souris.",
        "log.info(\"sensibilité\", input.mouse_sensitivity())",
    ),
    api(
        "input",
        "set_mouse_sensitivity",
        &[("value", "number")],
        "",
        "Règle la sensibilité de la souris (0 à 10).",
        "input.set_mouse_sensitivity(1.5)",
    ),
    api(
        "input",
        "touches",
        &[],
        "{ { id: number, x: number, y: number } }",
        "Doigts posés sur l'écran, places de 0 à 1 depuis le coin en haut à gauche. Pour jouer, lier plutôt un geste à une action (« Touch:Tap », « Touch:SwipeLeft »…).",
        "for _, doigt in input.touches() do log.info(doigt.id, doigt.x, doigt.y) end",
    ),
    api(
        "input",
        "has_gyro",
        &[],
        "boolean",
        "L'appareil a un gyroscope pour viser.",
        "if input.has_gyro() then log.info(\"viser en tournant le téléphone\") end",
    ),
    api(
        "input",
        "touch_settings",
        &[],
        "{ [string]: any }",
        "Réglages tactiles du joueur : scale, opacity, left_handed, look_sensitivity, invert_look_y, gyro (off, on, touching), gyro_sensitivity, places. Vide sans commandes tactiles.",
        "log.info(\"taille des boutons\", input.touch_settings().scale)",
    ),
    api(
        "input",
        "set_touch_settings",
        &[("changes", "{ [string]: any }")],
        "",
        "Change des réglages tactiles, gardés chez le joueur. `gyro = \"touching\"` vise au gyroscope tant qu'un doigt tient la zone de visée.",
        "input.set_touch_settings({ scale = 1.2, gyro = \"touching\" })",
    ),
    api(
        "input",
        "edit_touch",
        &[("editing", "boolean")],
        "",
        "Laisse le joueur déplacer ses boutons du doigt (true), puis garde leur place et reprend le jeu (false).",
        "input.edit_touch(false)",
    ),
    api(
        "audio",
        "play",
        &[("bus", "string"), ("sound", "string")],
        "",
        "Joue un son sur un bus : \"music\", \"effects\", \"ui\", \"voice\", \"ambience\", \"radio\" ou un bus du jeu.",
        "audio.play(\"effects\", \"audio/bounce.ogg\")",
    ),
    api(
        "audio",
        "music",
        &[("sound", "string")],
        "",
        "Lance une musique en boucle.",
        "audio.music(\"audio/theme.ogg\")",
    ),
    api(
        "audio",
        "music_state",
        &[("state", "string"), ("hold", "number?")],
        "",
        "Demande un état de musique (ex. \"combat\"), gardé quelques secondes.",
        "audio.music_state(\"combat\", 5)",
    ),
    api(
        "audio",
        "release_music_state",
        &[("state", "string")],
        "",
        "Relâche un état de musique.",
        "audio.release_music_state(\"combat\")",
    ),
    api(
        "audio",
        "stop_music",
        &[],
        "",
        "Arrête la musique.",
        "audio.stop_music()",
    ),
    api(
        "audio",
        "set_volume",
        &[("bus", "string"), ("volume", "number")],
        "",
        "Volume d'un bus (0 à 1).",
        "audio.set_volume(\"music\", 0.5)",
    ),
    api(
        "audio",
        "volume",
        &[("bus", "string")],
        "number",
        "Volume actuel d'un bus.",
        "log.info(\"musique\", audio.volume(\"music\"))",
    ),
    api(
        "audio",
        "buses",
        &[],
        "{string}",
        "Noms des bus du jeu.",
        "log.info(table.concat(audio.buses(), \", \"))",
    ),
    api(
        "audio",
        "set_mix",
        &[("mix", "string?"), ("fade", "number?")],
        "",
        "Passe à un mixage (\"game\", \"menu\", \"pause\", \"cinematic\"…) ; nil revient à celui par défaut.",
        "audio.set_mix(\"pause\", 0.5)",
    ),
    api(
        "audio",
        "mix",
        &[],
        "string?",
        "Mixage demandé, ou nil.",
        "audio.set_mix(\"pause\")\nlog.info(\"mixage\", audio.mix() or \"par défaut\")",
    ),
    api(
        "audio",
        "set_listening",
        &[("mode", "string")],
        "",
        "Écoute du joueur : \"headphones\" (son en relief tout autour de la tête), \"speakers\" (gauche et droite) ou \"auto\" (d'après le périphérique branché).",
        "audio.set_listening(\"headphones\")",
    ),
    api(
        "i18n",
        "t",
        &[("key", "string"), ("args", "{[string]: any}?")],
        "string",
        "Texte traduit, avec ses {arguments}.",
        "log.info(i18n.t(\"score\", { points = 3 }))",
    ),
    api(
        "i18n",
        "language",
        &[],
        "string",
        "Langue courante.",
        "log.info(i18n.language())",
    ),
    api(
        "i18n",
        "languages",
        &[],
        "{string}",
        "Langues chargées.",
        "log.info(table.concat(i18n.languages(), \", \"))",
    ),
    api(
        "i18n",
        "set_language",
        &[("language", "string")],
        "",
        "Change de langue.",
        "i18n.set_language(i18n.languages()[1])",
    ),
    api(
        "log",
        "info",
        &[("...", "any")],
        "",
        "Message dans la console, avec le nom du script.",
        "log.info(\"vie\", 100)",
    ),
    api(
        "log",
        "warn",
        &[("...", "any")],
        "",
        "Avertissement dans la console.",
        "log.warn(\"presque plus de munitions\")",
    ),
    api(
        "log",
        "error",
        &[("...", "any")],
        "",
        "Erreur dans la console, sans arrêter le script.",
        "log.error(\"coffre introuvable\")",
    ),
    api(
        "anim",
        "set_param",
        &[ID, ("name", "string"), ("value", "number | boolean")],
        "",
        "Change un paramètre du graphe d'animation (AnimGraph).",
        "entity.set(self, \"AnimGraph\", { graph = \"anim/locomotion.seanimgraph\" })\nanim.set_param(self, \"speed\", 1.5)",
    ),
    api(
        "anim",
        "trigger",
        &[ID, ("name", "string")],
        "",
        "Déclenche une transition du graphe d'animation.",
        "entity.set(self, \"AnimGraph\", { graph = \"anim/locomotion.seanimgraph\" })\nanim.trigger(self, \"jump\")",
    ),
    api(
        "anim",
        "play_emote",
        &[ID, ("clip", "string"), ("mask", "{string}?")],
        "",
        "Joue une émote ; mask = os racines animés (tout le corps par défaut).",
        "anim.play_emote(self, \"wave\", { \"spine\" })",
    ),
    api(
        "anim",
        "ragdoll",
        &[ID, ("impulse", "{x: number?, y: number?, z: number?}?")],
        "",
        "Fait tomber le personnage, poussé par une vitesse en m/s.",
        "anim.ragdoll(self, { y = 2, z = -3 })",
    ),
    api(
        "anim",
        "push",
        &[
            ID,
            ("velocity", "{x: number?, y: number?, z: number?}?"),
            ("bone", "string?"),
        ],
        "",
        "Pousse le personnage : il titube, se rattrape ou tombe, puis se relève.",
        "anim.push(self, { x = 1.5 })",
    ),
    api(
        "anim",
        "trip",
        &[ID, ("direction", "{x: number?, y: number?, z: number?}?")],
        "",
        "Fait un croc-en-jambe dans une direction.",
        "anim.trip(self, { z = 2 })",
    ),
    api(
        "anim",
        "ragdoll_state",
        &[ID],
        "\"standing\" | \"stumbling\" | \"falling\" | \"down\" | \"getting_up\"",
        "Équilibre du personnage.",
        "if anim.ragdoll_state(self) == \"down\" then log.info(\"à terre\") end",
    ),
    api(
        "anim",
        "start_interaction",
        &[("a", "EntityId"), ("b", "EntityId"), ("clip", "string?")],
        "",
        "Lance une interaction entre deux personnages (poignée de main par défaut).",
        "local ami = entity.create({ Name = \"Ami\", Transform3d = { translation = { 1, 0, 0 } } })\nanim.start_interaction(self, ami)",
    ),
    api(
        "anim",
        "look_at",
        &[
            ID,
            ("target", "EntityId | {x: number, y: number, z: number}"),
        ],
        "",
        "Regarde une entité (suivie quand elle bouge) ou un point du monde. anim.release(id, \"gaze\") arrête.",
        "anim.look_at(self, { x = 0, y = 1.5, z = -4 })",
    ),
    api(
        "anim",
        "reach",
        &[
            ID,
            ("target", "EntityId | {x: number, y: number, z: number}"),
            ("hand", "(\"right\" | \"left\")?"),
        ],
        "",
        "Pose la main sur une entité ou un point du monde ; la plus proche par défaut. Elle lâche hors de portée.",
        "anim.reach(self, { x = 0.2, y = 1.1, z = -0.4 }, \"right\")",
    ),
    api(
        "anim",
        "hold",
        &[ID, ("item", "EntityId"), ("bone", "string?")],
        "",
        "Met une entité dans la main droite, ou sur un autre os (\"main_gauche\", \"tete\", \"torse\").",
        "local torche = entity.create({ Name = \"Torche\", Transform3d = { translation = { 0, 0, 0 } } })\nanim.hold(self, torche)",
    ),
    api(
        "anim",
        "release",
        &[ID, ("what", "(\"hands\" | \"gaze\" | \"items\")?")],
        "",
        "Retire les mains posées, le regard ou les objets tenus ; tout si what est absent.",
        "anim.release(self, \"hands\")",
    ),
    api(
        "anim",
        "stride",
        &[ID, ("on", "boolean?")],
        "",
        "Le personnage marche, court, tourne et monte les marches comme une vraie personne : il suffit de le déplacer. false rend la main aux clips.",
        "anim.stride(self)",
    ),
    api(
        "anim",
        "gait",
        &[ID, ("on", "boolean?")],
        GAIT,
        "Mesure la marche du personnage pendant la partie. Le premier appel commence la mesure et rend nil ; false l'arrête.",
        "function on_tick(self: EntityId)\n    local marche = anim.gait(self)\n    if marche and not marche.good then\n        log.warn(marche.problems[1])\n    end\nend",
    ),
    api(
        "net",
        "on",
        &[("name", "string"), ("callback", "string")],
        "",
        "S'abonne aux messages reçus par le réseau : la fonction reçoit (self, donnée, joueur) ; joueur vaut nil chez le client.",
        "function on_start(self: EntityId)\n    net.on(\"tirer\", \"tir_recu\")\n    net.to_server(\"tirer\", { puissance = 3 })\nend\nfunction tir_recu(self: EntityId, data: { puissance: number }, player: EntityId?)\n    log.info(\"tir\", data.puissance)\nend",
    ),
    api(
        "net",
        "off",
        &[("name", "string"), ("callback", "string?")],
        "number",
        "Se désabonne d'un message réseau ; renvoie le nombre d'abonnements retirés.",
        "function on_start(self: EntityId)\n    net.on(\"tirer\", \"tir_recu\")\n    net.off(\"tirer\")\nend\nfunction tir_recu(self: EntityId) end",
    ),
];

/// Modules : nom et description courte.
pub const API_MODULES: &[(&str, &str)] = &[
    ("entity", "Entités et composants"),
    ("world", "Requêtes sur le monde"),
    ("timer", "Attendre, répéter"),
    ("message", "Messages entre scripts"),
    ("zone", "Qui est dans une zone"),
    ("physics", "Rayons, vitesses, poussées, articulations"),
    ("clothes", "Vêtements taillés sur un personnage"),
    ("hands", "Prendre, donner, lancer, pousser"),
    (
        "material",
        "Matériaux réels : poids, frottement, son, aspect",
    ),
    (
        "liquid",
        "Liquides réels : cuves, lacs, flottaison, reflets",
    ),
    ("body", "Corps humain : chair, muscles, chutes de référence"),
    (
        "creature",
        "Créatures qui marchent : ordres, bousculades, état",
    ),
    ("gas", "Gaz réels : pression, fuites, vérins, explosions"),
    ("heat", "Chaleur et feu : allumer, éteindre, mesurer"),
    (
        "electric",
        "Électricité : brancher, couper, réparer, mesurer",
    ),
    (
        "vehicle",
        "Atelier de véhicules : créer, régler, réparer pièce par pièce",
    ),
    (
        "destruction",
        "Casse et corps mous : murs, vitres, caisses, objets déformables",
    ),
    (
        "soil",
        "Sable, neige et boue : sols, dunes, traces, force du sol, essais",
    ),
    (
        "detail",
        "Budget de temps : limiter une simulation, voir ce qui est allégé",
    ),
    ("space", "Vaisseaux spatiaux : orbites, amarrage, passagers"),
    (
        "structure",
        "Bâtiments qui portent une charge et s'effondrent, explosions, débris",
    ),
    ("wind", "Vent réel : force, abris, ventilateurs, drapeaux"),
    ("camera", "Caméra du jeu"),
    ("cine", "Cinématiques : objets, caméra et événements"),
    ("trail", "Trajets à suivre (Sillage)"),
    ("scene", "Niveau suivant, recommencer, retour au menu"),
    ("light", "Luxmètre : mesurer la lumière d'un endroit"),
    ("loading", "Écran de chargement et étapes du jeu"),
    ("ui", "Écrans et menus du jeu"),
    ("nav", "Déplacement des personnages"),
    ("senses", "Vue, ouïe et mémoire des PNJ"),
    ("net", "Messages entre le serveur et les joueurs"),
    ("save", "Parties enregistrées"),
    ("stats", "Niveaux suivis par le créateur du jeu"),
    ("input", "Actions du joueur (input.toml)"),
    ("audio", "Sons et musique"),
    ("i18n", "Traductions"),
    ("anim", "Animation des personnages"),
    ("log", "Console"),
    ("inventory", "Inventaires"),
    ("wallet", "Argent"),
    ("trade", "Échanges"),
    ("shop", "Boutiques"),
    ("economy", "Contrôle de l'économie"),
    ("craft", "Fabrication"),
    ("data", "Définitions du jeu (objets, recettes, quêtes…)"),
    ("events", "Événements de gameplay"),
    ("quest", "Quêtes"),
    ("dialogue", "Dialogues écrits"),
    ("skill", "Compétences"),
    ("job", "Métiers"),
    ("survival", "Survie : faim, récolte, culture, combat"),
    ("estate", "Logements et propriétés"),
    ("phone", "Téléphones"),
    ("dispatch", "Appels d'urgence"),
    ("police", "Police"),
    ("medic", "Médecins"),
    ("life", "Simulation de vie"),
    (
        "crowd",
        "Foules : files d'attente, groupes, abris au combat, évitement",
    ),
    (
        "lives",
        "Vies des habitants : logement, travail, souvenirs, rumeurs, alertes",
    ),
    (
        "season",
        "Saisons : date, climat, prévisions, neige et glace",
    ),
    (
        "plants",
        "Plantes vivantes : forêts, champs, arrosage, récolte, coupe",
    ),
    (
        "trees",
        "Arbres : une phrase, coups de hache, chute, bûches, repousse",
    ),
    ("animals", "Troupeaux et animaux sauvages"),
    (
        "wear",
        "Usure des objets : rouille, poussière, boue et rayures",
    ),
    ("face", "Visages : émotions, paroles et muscles"),
    ("mmo", "Classes et combat de groupe"),
    ("party", "Groupes"),
    ("dungeon", "Donjons"),
    ("auction", "Hôtel des ventes"),
    ("npc", "Personnages non joueurs"),
    ("director", "Directeur d'ambiance"),
    ("brain", "Mini IA"),
    ("living", "Mini vies"),
    ("talk", "Dialogues générés"),
    ("math", "Calculs"),
    ("string", "Textes"),
    ("table", "Listes et tables"),
    ("utf8", "Caractères accentués et symboles"),
    ("bit32", "Opérations sur les bits"),
];

/// Description d'un module.
#[must_use]
pub fn module_doc(module: &str) -> &'static str {
    API_MODULES
        .iter()
        .find(|(name, _)| *name == module)
        .map_or("Fonctions globales", |(_, doc)| doc)
}

/// API de base : moteur puis bibliothèque standard.
pub fn base_api() -> impl Iterator<Item = &'static ApiSpec> {
    ENGINE_API.iter().chain(STD_API)
}

/// Toute l'API d'un monde : base et extensions installées, dans l'ordre de [`API_MODULES`].
#[must_use]
pub fn api_functions(world: &World) -> Vec<ApiFunction> {
    let mut all: Vec<ApiFunction> = base_api().map(ApiFunction::from).collect();
    if let Some(ext) = world.get_resource::<ScriptExtensions>() {
        all.extend(ext.entries().iter().filter_map(|e| e.api.clone()));
    }
    let rank = |f: &ApiFunction| {
        API_MODULES
            .iter()
            .position(|(m, _)| *m == f.module)
            .unwrap_or(API_MODULES.len())
    };
    all.sort_by_key(rank);
    all
}

fn by_module(functions: &[ApiFunction]) -> Vec<(&str, Vec<&ApiFunction>)> {
    let mut order: Vec<&str> = Vec::new();
    let mut groups: BTreeMap<&str, Vec<&ApiFunction>> = BTreeMap::new();
    for f in functions {
        if !groups.contains_key(f.module.as_str()) {
            order.push(&f.module);
        }
        groups.entry(&f.module).or_default().push(f);
    }
    order
        .into_iter()
        .map(|m| (m, groups.remove(m).unwrap_or_default()))
        .collect()
}

/// Fichier de définitions Luau (`.d.luau`) pour les éditeurs externes (luau-lsp). La
/// bibliothèque standard n'y est pas : ces outils la connaissent déjà.
#[must_use]
pub fn definitions(functions: &[ApiFunction]) -> String {
    let standard = |f: &ApiFunction| {
        STD_API
            .iter()
            .any(|s| s.module == f.module && s.name == f.name)
    };
    let mut out = String::from(
        "-- API Luau de SimpleEngine. Fichier produit par le moteur, ne pas le modifier :\n\
         -- SE_UPDATE_API=1 cargo test -p client --test api_luau\n\n",
    );
    for t in API_TYPES {
        out.push_str(&format!(
            "-- {}\nexport type {} = {}\n",
            t.doc, t.name, t.definition
        ));
    }
    let own: Vec<ApiFunction> = functions.iter().filter(|f| !standard(f)).cloned().collect();
    for (module, list) in by_module(&own) {
        out.push_str(&format!(
            "\n-- {}\ndeclare {module}: {{\n",
            module_doc(module)
        ));
        for f in list {
            out.push_str(&format!(
                "    -- {}\n    {}: {},\n",
                f.doc.replace('\n', " "),
                f.name,
                f.luau_type()
            ));
        }
        out.push_str("}\n");
    }
    out
}

/// Page Markdown de référence : événements, types puis fonctions par module.
#[must_use]
pub fn markdown(functions: &[ApiFunction]) -> String {
    let code = |s: &str| format!("```lua\n{s}\n```\n");
    let mut out = String::from(
        "# API Luau\n\n\
         Toutes les fonctions utilisables dans un script, avec leurs types et un exemple. \
         Cette page est produite par le moteur : chaque exemple est exécuté par les tests.\n\n\
         Un exemple sans `function` est le contenu de `on_start(self)`. Pour apprendre à écrire \
         un script, commencer par [Scripts Luau](Scripts-Luau).\n\n## Modules\n\n",
    );
    let groups = by_module(functions);
    let title = |m: &str| {
        if m.is_empty() {
            "globales".to_owned()
        } else {
            m.to_owned()
        }
    };
    for (module, list) in &groups {
        out.push_str(&format!(
            "- [{0}](#{0}) : {1} ({2})\n",
            title(module),
            module_doc(module),
            list.len()
        ));
    }
    out.push_str(
        "\n## Événements\n\nÉcrire une de ces fonctions dans un script suffit : le moteur \
         l'appelle au bon moment. Un script global (de ressource) reçoit les mêmes arguments \
         sans `self`, sauf pour les événements d'une entité (contact, zone, clic, arrivée) où \
         `self` est l'entité concernée.\n",
    );
    for e in API_EVENTS {
        out.push_str(&format!(
            "\n### {}\n\n{}\n\n{}",
            e.name,
            e.doc,
            code(e.example)
        ));
    }
    out.push_str("\n## Types\n\n| Type | Définition | Sens |\n|---|---|---|\n");
    for t in API_TYPES {
        out.push_str(&format!(
            "| `{}` | `{}` | {} |\n",
            t.name,
            t.definition.replace('|', "\\|"),
            t.doc
        ));
    }
    for (module, list) in groups {
        out.push_str(&format!(
            "\n## {}\n\n{}.\n",
            title(module),
            module_doc(module)
        ));
        for f in list {
            out.push_str(&format!(
                "\n### {}\n\n`{}`\n\n{}\n\n{}",
                f.full_name(),
                f.signature(),
                f.doc,
                code(&f.example)
            ));
        }
    }
    out
}
