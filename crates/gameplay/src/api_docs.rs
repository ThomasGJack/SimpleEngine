//! Phase 136 : type de retour et exemple de chaque service, pour la documentation de l'API
//! Luau. Les paramètres et l'explication viennent de [`ServiceDef`].
//!
//! Un exemple est le contenu de `on_start(self)` ; le test `api_luau` les exécute tous et
//! compare les valeurs renvoyées aux types écrits ici.

use se_script::{ApiFunction, ApiParam};

use crate::service::ServiceDef;

/// Paramètres entiers qui désignent une entité.
const ENTITY_PARAMS: &[&str] = &[
    "a",
    "b",
    "buyer",
    "entity",
    "estate",
    "from",
    "instance",
    "leader",
    "medic",
    "node",
    "npc",
    "object",
    "officer",
    "owner",
    "party",
    "responder",
    "seller",
    "shop",
    "suspect",
    "target",
    "to",
];

/// Types Luau des paramètres d'un service.
fn param_type(def: &ServiceDef) -> String {
    let fields: Vec<String> = def
        .params
        .iter()
        .map(|p| {
            let ty = match p.ty {
                "integer" if ENTITY_PARAMS.contains(&p.name) || p.doc.contains("ID") => "EntityId",
                "integer" | "number" => "number",
                "string" => "string",
                "boolean" => "boolean",
                "array" => "{any}",
                "object" => "{[string]: any}",
                _ => "any",
            };
            format!("{}: {ty}{}", p.name, if p.required { "" } else { "?" })
        })
        .collect();
    format!("{{{}}}", fields.join(", "))
}

/// Description complète d'un service pour l'API Luau ; `None` si la table ne le connaît pas
/// (le test `every_service_has_docs` l'interdit).
#[must_use]
pub fn describe(def: &ServiceDef) -> Option<ApiFunction> {
    let (_, returns, example) = DOCS.iter().find(|(tool, ..)| *tool == def.tool)?;
    let mut doc = def.description.trim_end_matches('.').to_owned();
    if def.params.is_empty() {
        doc.push('.');
    } else {
        let params: Vec<String> = def
            .params
            .iter()
            .map(|p| format!("{} = {}", p.name, p.doc))
            .collect();
        doc.push_str(&format!(". Arguments : {}.", params.join(" ; ")));
    }
    Some(ApiFunction {
        module: def.namespace.to_owned(),
        name: def.luau_function().to_owned(),
        params: Some(vec![ApiParam {
            name: "args".to_owned(),
            // Sans aucun paramètre, l'appel sans table marche aussi.
            ty: if def.params.iter().any(|p| p.required) {
                param_type(def)
            } else if def.params.is_empty() {
                "{[string]: any}?".to_owned()
            } else {
                format!("{}?", param_type(def))
            },
        }]),
        returns: (*returns).to_owned(),
        doc,
        example: (*example).to_owned(),
    })
}

/// Outil, type de retour, exemple.
const DOCS: &[(&str, &str, &str)] = &[
    (
        "craft_recipes",
        "{{id: string, inputs: {ItemStack}, outputs: {ItemStack}, duration: number, station: string?, skill: {skill: string, level: number}?, xp: number?, craftable: number?}}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 3 })
for _, recette in craft.recipes({ entity = self }) do
    log.info(recette.id, "possible", recette.craftable, "fois")
end"#,
    ),
    (
        "craft_start",
        "{recipe: string, times: number, done: boolean, outputs: {ItemStack}?, seconds: number?, queue: number?}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 2 })
craft.start({ entity = self, recipe = "planches", times = 2 })"#,
    ),
    (
        "craft_queue",
        "{{recipe: string, remaining: number, times: number}}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 1 })
craft.start({ entity = self, recipe = "planches" })
log.info("en cours", #craft.queue({ entity = self }))"#,
    ),
    (
        "craft_cancel",
        "{cancelled: number, refunded: {ItemStack}}",
        r#"inventory.open({ entity = self })
local r = craft.cancel({ entity = self })
log.info("annulées", r.cancelled)"#,
    ),
    (
        "data_load",
        "{path: string, items: number, recipes: number, shops: number}",
        r#"data.load({ path = "inventaire/data/objets.json" })"#,
    ),
    (
        "data_sources",
        "{root: string, files: {string}}",
        r"for _, fichier in data.sources({}).files do log.info(fichier) end",
    ),
    (
        "data_items",
        "{{id: string, name: string, description: string?, max_stack: number, value: number, weight: number, tags: {string}?}}",
        r#"for _, objet in data.items({ tag = "outil" }) do
    log.info(objet.name, objet.value)
end"#,
    ),
    (
        "data_shops",
        "{{id: string, coins: number, entries: {{item: string, stock: number, price: number, target: number}}}}",
        r"for _, boutique in data.shops({}) do log.info(boutique.id) end",
    ),
    (
        "data_define_item",
        "{file: string, defined: string}",
        r#"data.define_item({ file = "mon-jeu/data/objets.json", item = { id = "cristal", name = "Cristal", value = 40 } })"#,
    ),
    (
        "data_define_recipe",
        "{file: string, defined: string}",
        r#"data.define_recipe({ file = "mon-jeu/data/objets.json", recipe = {
    id = "charbon", inputs = { { item = "bois", count = 2 } }, outputs = { { item = "pierre", count = 1 } },
} })"#,
    ),
    (
        "data_define_quest",
        "{file: string, defined: string}",
        r#"data.define_quest({ file = "mon-jeu/data/quetes.json", quest = {
    id = "corvee", name = "Corvée de bois",
    objectives = { { id = "bois", kind = "collect", target = "bois", count = 3 } }, rewards = { coins = 10 },
} })"#,
    ),
    (
        "data_define_dialogue",
        "{file: string, defined: string}",
        r#"data.define_dialogue({ file = "mon-jeu/data/quetes.json", dialogue = {
    id = "garde", start = "salut", nodes = { { id = "salut", speaker = "Garde", text = "Halte !" } },
} })"#,
    ),
    (
        "data_define_skill",
        "{file: string, defined: string}",
        r#"data.define_skill({ file = "mon-jeu/data/metiers.json", skill = { id = "peche", name = "Pêche", xp_base = 50 } })"#,
    ),
    (
        "data_define_job",
        "{file: string, defined: string}",
        r#"data.define_job({ file = "mon-jeu/data/metiers.json", job = { id = "pecheur", name = "Pêcheur", salary = 6, pay_every = 60 } })"#,
    ),
    (
        "events_emit",
        "{emitted: string}",
        r#"events.emit({ kind = "killed", data = { killer = self, kind = "loup" } })"#,
    ),
    (
        "events_since",
        "{last: number, events: {{seq: number, tick: number, kind: string, data: any}}}",
        r#"events.emit({ kind = "coffre_ouvert" })
local suite = events.since({ since = 0, kind = "coffre_ouvert" })
log.info(#suite.events, "évènement(s), dernier numéro", suite.last)"#,
    ),
    (
        "dialogue_list",
        "{{id: string, start: string, nodes: {{id: string, speaker: string?, text: string, actions: {any}?, choices: {{text: string, next: string?, conditions: {any}?, actions: {any}?}}?}}}}",
        r"for _, dialogue in dialogue.list({}) do log.info(dialogue.id) end",
    ),
    (
        "dialogue_start",
        "DialogueView",
        r#"local vue = dialogue.start({ entity = self, dialogue = "ancien" })
log.info(vue.speaker, vue.text)"#,
    ),
    (
        "dialogue_view",
        "DialogueView",
        r#"dialogue.start({ entity = self, dialogue = "ancien" })
for _, choix in dialogue.view({ entity = self }).choices do
    log.info(choix.choice, choix.text)
end"#,
    ),
    (
        "dialogue_choose",
        "DialogueView",
        r#"local vue = dialogue.start({ entity = self, dialogue = "ancien" })
dialogue.choose({ entity = self, choice = vue.choices[1].choice })"#,
    ),
    (
        "dialogue_end",
        "DialogueView",
        r#"dialogue.start({ entity = self, dialogue = "ancien" })
dialogue.stop({ entity = self })"#,
    ),
    (
        "wallet_get",
        "number",
        r#"wallet.grant({ entity = self, coins = 200 })
log.info("pièces", wallet.get({ entity = self }))"#,
    ),
    (
        "wallet_grant",
        "{entity: EntityId, coins: number}",
        r"wallet.grant({ entity = self, coins = 25 })",
    ),
    (
        "wallet_burn",
        "{entity: EntityId, coins: number}",
        r"wallet.grant({ entity = self, coins = 200 })
wallet.burn({ entity = self, coins = 5 })",
    ),
    (
        "wallet_pay",
        "{from: EntityId, to: EntityId, coins: number}",
        r#"wallet.grant({ entity = self, coins = 200 })
local ami = entity.create({ Name = "Ami", Wallet = { coins = 0 } })
wallet.pay({ from = self, to = ami, coins = 30 })"#,
    ),
    (
        "trade_exchange",
        "{ok: boolean}",
        r#"wallet.grant({ entity = self, coins = 200 })
local ami = entity.create({ Name = "Ami", Wallet = { coins = 0 } })
inventory.open({ entity = self })
inventory.open({ entity = ami })
inventory.give({ entity = ami, item = "pomme", count = 3 })
trade.exchange({ a = self, b = ami, a_coins = 6, b_items = { { item = "pomme", count = 3 } } })"#,
    ),
    (
        "shop_open",
        "{entity: EntityId, entries: number, coins: number}",
        r#"shop.open({ entity = self, template = "bazar" })"#,
    ),
    (
        "shop_get",
        "{coins: number, entries: {{item: string, stock: number, buy_price: number, sell_price: number}}}",
        r#"shop.open({ entity = self, template = "bazar" })
for _, article in shop.get({ shop = self }).entries do
    log.info(article.item, article.buy_price)
end"#,
    ),
    (
        "shop_buy",
        "{item: string, count: number, cost: number}",
        r#"inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
local marchand = entity.create({ Name = "Marchand" })
shop.open({ entity = marchand, template = "bazar" })
local achat = shop.buy({ buyer = self, shop = marchand, item = "pain", count = 2 })
log.info("payé", achat.cost)"#,
    ),
    (
        "shop_sell",
        "{item: string, count: number, gain: number}",
        r#"inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
local marchand = entity.create({ Name = "Marchand" })
shop.open({ entity = marchand, template = "bazar" })
inventory.give({ entity = self, item = "bois", count = 5 })
local vente = shop.sell({ seller = self, shop = marchand, item = "bois", count = 5 })
log.info("reçu", vente.gain)"#,
    ),
    (
        "economy_audit",
        "{items_held: {[string]: number}, coins_held: number, item_mismatches: {[string]: number}, coin_mismatch: number, trades: number}",
        r#"local bilan = economy.audit({})
if bilan.coin_mismatch ~= 0 then log.warn("pièces perdues ou dupliquées") end"#,
    ),
    (
        "inventory_open",
        "{entity: EntityId, capacity: number}",
        r"inventory.open({ entity = self, capacity = 30 })",
    ),
    (
        "inventory_get",
        "{entity: EntityId, capacity: number, used: number, weight: number, slots: {ItemStack?}, totals: {[string]: number}}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
local sac = inventory.get({ entity = self })
log.info("poids", sac.weight)"#,
    ),
    (
        "inventory_count",
        "number",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
log.info("bois", inventory.count({ entity = self, item = "bois" }))"#,
    ),
    (
        "inventory_has",
        "boolean",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
if inventory.has({ entity = self, items = { { item = "bois", count = 5 } } }) then
    log.info("assez de bois")
end"#,
    ),
    (
        "inventory_give",
        "{entity: EntityId, given: {ItemStack}}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "pomme", count = 3 })"#,
    ),
    (
        "inventory_take",
        "{entity: EntityId, taken: {ItemStack}}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
inventory.take({ entity = self, item = "bois", count = 4 })"#,
    ),
    (
        "inventory_transfer",
        "{from: EntityId, to: EntityId, moved: {ItemStack}}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
local coffre = entity.create({ Name = "Coffre" })
inventory.open({ entity = coffre, capacity = 40 })
inventory.transfer({ from = self, to = coffre, item = "bois", count = 10 })"#,
    ),
    (
        "inventory_move",
        "{entity: EntityId, from_slot: number, to_slot: number}",
        r#"inventory.open({ entity = self })
inventory.give({ entity = self, item = "bois", count = 10 })
inventory.move({ entity = self, from_slot = 0, to_slot = 5 })"#,
    ),
    (
        "life_spawn",
        "{entity: EntityId}",
        r"life.spawn({ entity = self })",
    ),
    (
        "life_status",
        "{needs: {[string]: number}, mood: number, label: string, moodlets: {{id: string, value: number, hours: number}}, activity: {activity: string, object: EntityId?, hours_left: number}?, relations: number}",
        r#"life.spawn({ entity = self, autonomy = false })
local etat = life.status({ entity = self })
log.info("faim", etat.needs.hunger)"#,
    ),
    (
        "life_definitions",
        "{activities: {{id: string, hours: number, gains: {[string]: number}, needs_object: boolean, moodlet: string?}}, interactions: {{id: string, friendship: number, romance: number, gains: {[string]: number}, min_friendship: number, min_mood: number, moodlet: string?, rejected_moodlet: string?}}, moodlets: {{id: string, value: number, hours: number}}}",
        r"for _, activite in life.definitions({}).activities do log.info(activite.id) end",
    ),
    (
        "life_do",
        "{entity: EntityId, activity: string, hours: number}",
        r#"life.spawn({ entity = self, autonomy = false })
life.start({ entity = self, activity = "lire" })"#,
    ),
    (
        "life_stop",
        "{entity: EntityId, stopped: string}",
        r#"life.spawn({ entity = self, autonomy = false })
life.start({ entity = self, activity = "lire" })
life.stop({ entity = self })"#,
    ),
    (
        "life_interact",
        "{accepted: boolean, relation: {friendship: number, romance: number, interactions: number}?}",
        r#"life.spawn({ entity = self, autonomy = false })
local leo = entity.create({ Name = "Léo" })
life.spawn({ entity = leo, autonomy = false })
local r = life.interact({ entity = self, target = leo, interaction = "discuter" })
log.info("accepté", r.accepted)"#,
    ),
    (
        "life_relations",
        "{[string]: {friendship: number, romance: number, interactions: number}}",
        r#"life.spawn({ entity = self, autonomy = false })
local leo = entity.create({ Name = "Léo" })
life.spawn({ entity = leo, autonomy = false })
life.interact({ entity = self, target = leo, interaction = "discuter" })
for autre, lien in life.relations({ entity = self }) do
    log.info(autre, lien.friendship)
end"#,
    ),
    (
        "life_make_object",
        "{entity: EntityId, activities: {string}, capacity: number}",
        r#"local lit = entity.create({ Name = "Lit" })
life.make_object({ entity = lit, activities = { "dormir" } })"#,
    ),
    (
        "life_add_moodlet",
        "{entity: EntityId, moodlet: string}",
        r#"life.spawn({ entity = self, autonomy = false })
life.add_moodlet({ entity = self, moodlet = "bien_repose" })"#,
    ),
    (
        "life_set_autonomy",
        "{entity: EntityId, autonomy: boolean}",
        r"life.spawn({ entity = self, autonomy = false })
life.set_autonomy({ entity = self, enabled = true })",
    ),
    (
        "mmo_set_class",
        "{entity: EntityId, class: string, health: number}",
        r#"mmo.set_class({ entity = self, class = "guerrier" })"#,
    ),
    (
        "party_create",
        "{party: EntityId, raid: boolean}",
        r#"mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
log.info("groupe", groupe)"#,
    ),
    (
        "party_join",
        "{party: EntityId, members: number}",
        r#"mmo.set_class({ entity = self, class = "guerrier" })
local ami = entity.create({ Name = "Ami" })
mmo.set_class({ entity = ami, class = "mage" })
local groupe = party.create({ leader = self }).party
party.join({ entity = ami, party = groupe })"#,
    ),
    (
        "party_leave",
        "{entity: EntityId, left: EntityId}",
        r#"mmo.set_class({ entity = self, class = "guerrier" })
party.create({ leader = self })
party.leave({ entity = self })"#,
    ),
    (
        "party_get",
        "{leader: EntityId, members: {EntityId}, raid: boolean}",
        r#"mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
log.info(#party.get({ party = groupe }).members, "membre(s)")"#,
    ),
    (
        "dungeon_enter",
        "{instance: EntityId, monsters: {EntityId}}",
        r#"inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
log.info(#donjon.monsters, "monstre(s)")"#,
    ),
    (
        "dungeon_status",
        "{dungeon: string, state: string, stage: number, wipes: number, monsters: {{id: EntityId, kind: string, health: number}}, members: {{id: EntityId, class: string, health: number, max: number}}}",
        r#"inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
local etat = dungeon.status({ instance = donjon.instance })
log.info(etat.state, "rencontre", etat.stage)"#,
    ),
    (
        "dungeon_leave",
        "{entity: EntityId, left: EntityId}",
        r#"inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
dungeon.leave({ entity = self })"#,
    ),
    (
        "mmo_attack",
        "{target: EntityId, killed: boolean, health: number?}",
        r#"inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
local coup = mmo.attack({ entity = self, target = donjon.monsters[1] })
if coup.killed then log.info("vaincu") end"#,
    ),
    (
        "mmo_heal",
        "{target: EntityId, health: number}",
        r#"inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "soigneur" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
mmo.heal({ entity = self, target = self })"#,
    ),
    (
        "mmo_taunt",
        "{target: EntityId, taunted: boolean}",
        r#"inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "tank" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
mmo.taunt({ entity = self, target = donjon.monsters[1] })"#,
    ),
    (
        "auction_list",
        "{listing: number, deposit: number}",
        r#"inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
log.info("offre", offre.listing)"#,
    ),
    (
        "auction_search",
        "{listings: {{id: number, seller: EntityId, item: string, count: number, price: number, expires: number, expired: boolean}}, total: number, sales: number}",
        r#"inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
for _, lot in auction.search({ item = "bois", max_price = 50 }).listings do
    log.info(lot.count, lot.price)
end"#,
    ),
    (
        "auction_buy",
        "{listing: number, item: string, count: number, price: number}",
        r#"inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
local ami = entity.create({ Name = "Ami", Wallet = { coins = 100 } })
inventory.open({ entity = ami })
auction.buy({ buyer = ami, listing = offre.listing })"#,
    ),
    (
        "auction_cancel",
        "{listing: number, returned: number}",
        r#"inventory.open({ entity = self })
wallet.grant({ entity = self, coins = 200 })
inventory.give({ entity = self, item = "bois", count = 10 })
local offre = auction.list({ seller = self, item = "bois", count = 10, price = 30 })
auction.cancel({ seller = self, listing = offre.listing })"#,
    ),
    (
        "npc_spawn",
        "{entity: EntityId, brain: string}",
        r#"npc.spawn({ entity = self, brain = "garde", persona = "Garde fatigué, méfiant." })"#,
    ),
    (
        "npc_spawn_many",
        "{brain: string, count: number, first: EntityId?}",
        r#"npc.spawn_many({ brain = "villageois", count = 20, radius = 15 })"#,
    ),
    (
        "npc_status",
        "{brain: string, vars: {[string]: number}, action: string?, plan: {string}, lod: number, target: Vec2?, position: (Vec2 | Vec3)?, mood: string?, done: number}",
        r#"npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
local etat = npc.status({ npc = self })
log.info(etat.brain, etat.action)"#,
    ),
    (
        "npc_set_var",
        "{npc: EntityId, var: string, value: number}",
        r#"npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.set_var({ npc = self, var = "faim", value = 80 })"#,
    ),
    (
        "npc_observe",
        "{entity: EntityId}",
        r"npc.observe({ entity = self })",
    ),
    (
        "npc_place",
        "{entity: EntityId, tag: string}",
        r#"npc.place({ tag = "taverne", x = 12, y = -4 })"#,
    ),
    (
        "npc_stats",
        "{npcs: number, lod: {number}, thinks: number, done_by_brain: {[string]: number}, done_by_action: {[string]: number}}",
        r#"log.info("PNJ simulés", npc.stats({}).npcs)"#,
    ),
    (
        "npc_remember",
        "{npc: EntityId, memories: number}",
        r#"npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.remember({ npc = self, text = "Un voleur a fui vers le moulin", importance = 8 })"#,
    ),
    (
        "npc_memories",
        "{persona: string, memories: {{text: string, importance: number, tick: number}}}",
        r#"npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.remember({ npc = self, text = "Un voleur a fui vers le moulin" })
for _, souvenir in npc.memories({ npc = self, query = "moulin" }).memories do
    log.info(souvenir.text)
end"#,
    ),
    (
        "npc_talk",
        "{npc: EntityId, prompt: string, memories_used: number}",
        r#"npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
local demande = npc.talk({ npc = self, speaker = "Ana", text = "Il reste du pain ?" })
log.info(demande.prompt)"#,
    ),
    (
        "npc_say",
        "{npc: EntityId, said: string, seconds: number?}",
        r#"npc.spawn({ entity = self, brain = "villageois", persona = "Boulanger bavard." })
npc.say({ npc = self, text = "Il sort du four !" })"#,
    ),
    (
        "director_status",
        "{tension: number, fired: number, paused: boolean, last_fired: {[string]: number}, events: {string}}",
        r#"log.info("tension", director.status({}).tension)"#,
    ),
    (
        "director_set",
        "{tension: number, paused: boolean}",
        r"director.set({ tension = 60 })",
    ),
    (
        "director_trigger",
        "{event: string, npcs: number, tension: number}",
        r#"director.trigger({ event = "orage" })"#,
    ),
    (
        "skill_list",
        "{{id: string, name: string, max_level: number, xp_base: number}}",
        r"for _, competence in skill.list({}) do log.info(competence.name) end",
    ),
    (
        "skill_get",
        "{[string]: {xp: number, level: number}}",
        r#"skill.add_xp({ entity = self, skill = "recolte", xp = 150 })
log.info("récolte", skill.get({ entity = self }).recolte.level)"#,
    ),
    (
        "skill_add_xp",
        "{skill: string, level: number}",
        r#"local r = skill.add_xp({ entity = self, skill = "recolte", xp = 150 })
log.info("niveau", r.level)"#,
    ),
    (
        "job_list",
        "{{id: string, name: string, skill: string?, min_level: number, salary: number, pay_every: number, xp_per_pay: number}}",
        r"for _, metier in job.list({}) do log.info(metier.name, metier.salary) end",
    ),
    (
        "job_join",
        "{entity: EntityId, job: string}",
        r#"job.join({ entity = self, job = "bucheron" })"#,
    ),
    (
        "job_leave",
        "{entity: EntityId, left: string}",
        r#"job.join({ entity = self, job = "bucheron" })
job.leave({ entity = self })"#,
    ),
    (
        "job_get",
        "{job: string, next_pay: number, paychecks: number}?",
        r#"job.join({ entity = self, job = "bucheron" })
local metier = job.get({ entity = self })
if metier then log.info(metier.job) end"#,
    ),
    (
        "quest_list",
        "{{id: string, name: string, description: string?, requires: {string}?, excludes: {string}?, skill: {skill: string, level: number}?, objectives: {{id: string, kind: string, target: string, count: number, consume: boolean, description: string?}}, rewards: QuestReward, turn_in: boolean}}",
        r"for _, quete in quest.list({}) do log.info(quete.name) end",
    ),
    (
        "quest_status",
        "QuestLog",
        r#"inventory.open({ entity = self })
quest.accept({ entity = self, quest = "premiers_pas" })
for _, quete in quest.status({ entity = self }).active do
    log.info(quete.quest)
end"#,
    ),
    (
        "quest_accept",
        "QuestLog",
        r#"quest.accept({ entity = self, quest = "premiers_pas" })"#,
    ),
    (
        "quest_abandon",
        "{abandoned: string}",
        r#"inventory.open({ entity = self })
quest.accept({ entity = self, quest = "premiers_pas" })
quest.abandon({ entity = self, quest = "premiers_pas" })"#,
    ),
    (
        "quest_turn_in",
        "{quest: string, rewards: QuestReward}",
        r#"function on_start(self: EntityId)
    inventory.open({ entity = self })
    quest.accept({ entity = self, quest = "premiers_pas" })
    inventory.give({ entity = self, item = "bois", count = 5 })
    timer.after(0.5, "rendre")
end
function rendre(self: EntityId)
    quest.turn_in({ entity = self, quest = "premiers_pas" })
end"#,
    ),
    (
        "quest_progress",
        "QuestLog",
        r#"inventory.open({ entity = self })
quest.accept({ entity = self, quest = "premiers_pas" })
quest.progress({ entity = self, quest = "premiers_pas", objective = "bois", amount = 2 })"#,
    ),
    (
        "quest_set_flag",
        "{flag: string}",
        r#"quest.set_flag({ entity = self, flag = "pont_repare" })"#,
    ),
    (
        "estate_create",
        "{estate: EntityId, price: number}",
        r#"local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })"#,
    ),
    (
        "estate_get",
        "{name: string, price: number, owner: EntityId?, for_sale: boolean, locked: boolean, keys: {EntityId}?}",
        r#"local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
local maison = estate.get({ estate = villa })
log.info(maison.name, maison.price)"#,
    ),
    (
        "estate_list",
        "{{estate: EntityId, name: string, price: number, owner: EntityId?, for_sale: boolean}}",
        r#"local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
for _, maison in estate.list({ for_sale = true }) do log.info(maison.name) end"#,
    ),
    (
        "estate_buy",
        "{estate: EntityId, price: number}",
        r#"wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })"#,
    ),
    (
        "estate_sell",
        "{estate: EntityId, price: number, for_sale: boolean}",
        r#"wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
estate.sell({ owner = self, estate = villa, price = 400 })"#,
    ),
    (
        "estate_lock",
        "{estate: EntityId, locked: boolean}",
        r#"wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
estate.lock({ entity = self, estate = villa, locked = false })"#,
    ),
    (
        "estate_give_key",
        "{estate: EntityId, keys: {EntityId}}",
        r#"wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
local ami = entity.create({ Name = "Ami" })
estate.give_key({ owner = self, estate = villa, to = ami })"#,
    ),
    (
        "estate_enter",
        "{estate: EntityId, entered: boolean, forced: boolean}",
        r#"wallet.grant({ entity = self, coins = 200 })
local villa = entity.create({ Name = "Villa" })
estate.create({ entity = villa, price = 150, name = "Villa" })
estate.buy({ buyer = self, estate = villa })
estate.enter({ entity = self, estate = villa })"#,
    ),
    (
        "phone_give",
        "{number: string}",
        r#"local numero = phone.give({ entity = self }).number
log.info("numéro", numero)"#,
    ),
    (
        "phone_get",
        "{number: string, messages: number, inbox: {{from: string, text: string, tick: number}}}",
        r#"local numero = phone.give({ entity = self }).number
phone.sms({ entity = self, to = numero, text = "Penser au pain" })
for _, sms in phone.get({ entity = self, last = 5 }).inbox do
    log.info(sms.from, sms.text)
end"#,
    ),
    (
        "phone_sms",
        "{to: EntityId, delivered: boolean}",
        r#"local ami = entity.create({ Name = "Ami" })
phone.give({ entity = self })
local numero = phone.give({ entity = ami }).number
phone.sms({ entity = self, to = numero, text = "Rendez-vous à midi" })"#,
    ),
    (
        "phone_emergency",
        "{call: number}",
        r#"phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
log.info("appel numéro", appel)"#,
    ),
    (
        "dispatch_list",
        "{calls: {{id: number, service: string, caller: EntityId, suspect: EntityId?, text: string, status: string, responder: EntityId?, tick: number}}, closed_total: number}",
        r#"phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
for _, urgence in dispatch.list({ service = "police" }).calls do
    log.info(urgence.id, urgence.text)
end"#,
    ),
    (
        "dispatch_accept",
        "{id: number, service: string, caller: EntityId, suspect: EntityId?, text: string, status: string, responder: EntityId?, tick: number}",
        r#"phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
dispatch.accept({ responder = agent, call = appel })"#,
    ),
    (
        "dispatch_close",
        "{call: number, closed: boolean}",
        r#"phone.give({ entity = self })
local appel = phone.emergency({ entity = self, service = "police", text = "Vitrine brisée" }).call
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
dispatch.accept({ responder = agent, call = appel })
dispatch.close({ responder = agent, call = appel })"#,
    ),
    (
        "police_fine",
        "{target: EntityId, amount: number}",
        r#"wallet.grant({ entity = self, coins = 200 })
local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.fine({ officer = agent, target = self, amount = 80, reason = "Excès de vitesse" })"#,
    ),
    (
        "police_arrest",
        "{target: EntityId, jailed_for: number}",
        r#"local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.arrest({ officer = agent, target = self, seconds = 60 })"#,
    ),
    (
        "police_release",
        "{target: EntityId, released: boolean}",
        r#"local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.arrest({ officer = agent, target = self, seconds = 60 })
police.release({ officer = agent, target = self })"#,
    ),
    (
        "police_record",
        "{fines: number, arrests: number, jailed_for: number}",
        r#"local agent = entity.create({ Name = "Agent" })
job.join({ entity = agent, job = "policier" })
police.arrest({ officer = agent, target = self, seconds = 60 })
log.info("arrestations", police.record({ entity = self }).arrests)"#,
    ),
    (
        "medic_revive",
        "{target: EntityId, revived: boolean, fee: number}",
        r#"skill.add_xp({ entity = self, skill = "medecine", xp = 5000 })
job.join({ entity = self, job = "medecin" })
local blesse = entity.create({ Name = "Blessé", Vitals = { health = 0, dead = true } })
medic.revive({ medic = self, target = blesse })"#,
    ),
    (
        "medic_heal",
        "{target: EntityId, health: number}",
        r#"skill.add_xp({ entity = self, skill = "medecine", xp = 5000 })
job.join({ entity = self, job = "medecin" })
local blesse = entity.create({ Name = "Blessé", Vitals = { health = 40 } })
medic.heal({ medic = self, target = blesse, amount = 50 })"#,
    ),
    (
        "survival_spawn_player",
        "{entity: EntityId}",
        r"survival.spawn_player({ entity = self })",
    ),
    (
        "survival_status",
        "Vitals",
        r#"survival.spawn_player({ entity = self })
local etat = survival.status({ entity = self })
log.info("soif", etat.thirst)"#,
    ),
    (
        "survival_time",
        "{day: number, hour: number, night: boolean, day_length: number}",
        r#"local temps = survival.time({})
log.info("jour", temps.day, "heure", temps.hour)"#,
    ),
    (
        "survival_set_time",
        "{day: number, hour: number}",
        r"survival.set_time({ hour = 21, day_length = 600 })",
    ),
    (
        "survival_eat",
        "Vitals",
        r#"survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "pomme", count = 1 })
survival.eat({ entity = self, item = "pomme" })"#,
    ),
    (
        "survival_gather",
        "{item: string, count: number}",
        r#"survival.spawn_player({ entity = self })
local arbre = survival.place({ what = "node", kind = "arbre" }).entity
local recolte = survival.gather({ entity = self, node = arbre })
log.info(recolte.item, recolte.count)"#,
    ),
    (
        "survival_plant",
        "{crop: EntityId}",
        r#"survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "graine_ble", count = 1 })
local champ = survival.plant({ entity = self, crop = "ble" }).crop
log.info("champ", champ)"#,
    ),
    (
        "survival_water",
        "{crop: EntityId, watered: boolean}",
        r#"survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "graine_ble", count = 1 })
local champ = survival.plant({ entity = self, crop = "ble" }).crop
inventory.give({ entity = self, item = "eau", count = 1 })
survival.water({ entity = self, crop = champ })"#,
    ),
    (
        "survival_harvest",
        "{harvest: {ItemStack}}",
        r#"survival.spawn_player({ entity = self })
inventory.give({ entity = self, item = "graine_ble", count = 1 })
local champ = survival.plant({ entity = self, crop = "ble" }).crop
entity.patch(champ, "Crop", { growth = 1 }) -- pousse immédiate
survival.harvest({ entity = self, crop = champ })"#,
    ),
    (
        "survival_attack",
        "{target: EntityId, killed: boolean, health: number?, drops: {ItemStack}?}",
        r#"survival.spawn_player({ entity = self })
local lapin = entity.create({ Name = "Lapin", Creature = { kind = "lapin", health = 20 } })
survival.attack({ entity = self, target = lapin })"#,
    ),
    (
        "survival_place",
        "{entity: EntityId}",
        r#"survival.place({ what = "node", kind = "rocher", x = 4, y = 2 })"#,
    ),
    (
        "survival_revive",
        "{entity: EntityId, revived: boolean}",
        r#"entity.set(self, "Vitals", { health = 0, dead = true })
survival.revive({ entity = self })"#,
    ),
    (
        "crowd_queue",
        "{queue: EntityId}",
        r#"local file = crowd.queue({ x = 4, z = 2, serve_s = 3, name = "guichet" }).queue
crowd.join({ queue = file, entities = { self } })"#,
    ),
    (
        "crowd_join",
        "{queue: EntityId, joined: number}",
        r#"local file = crowd.queue({ x = 4, z = 2 }).queue
crowd.join({ queue = file, entities = { self } })"#,
    ),
    (
        "crowd_serve",
        "{served: EntityId?, total: number}",
        r#"local file = crowd.queue({ x = 4, z = 2, serve_s = 0 }).queue
local suivant = crowd.serve({ queue = file })
if suivant.served then log.info("servi", suivant.served) end"#,
    ),
    (
        "crowd_line",
        "{waiting: {EntityId}, coming: {EntityId}, served: number}",
        r#"local file = crowd.queue({ x = 4, z = 2 }).queue
log.info("personnes en attente", #crowd.line({ queue = file }).waiting)"#,
    ),
    (
        "crowd_group",
        "{leader: EntityId, members: number}",
        r#"local ami = entity.create({ Transform3d = { translation = { 1, 0, 0 } } })
crowd.group({ entities = { self, ami }, abreast = 2 })"#,
    ),
    (
        "crowd_take_cover",
        "{entities: number}",
        r#"local ennemi = entity.create({ Transform3d = { translation = { 12, 0, 0 } } })
crowd.take_cover({ entities = { self }, from = { ennemi } })"#,
    ),
    (
        "crowd_find_cover",
        "{found: boolean, position: Vec3?, peek: Vec3?, low: boolean?}",
        r#"local ennemi = entity.create({ Transform3d = { translation = { 12, 0, 0 } } })
nav.build(20)
local abri = crowd.find_cover({ entity = self, from = { ennemi } })
if abri.found then nav.go_to(self, abri.position) end"#,
    ),
    (
        "crowd_leave",
        "{left: number}",
        r#"crowd.group({ entities = { self } })
crowd.leave({ entities = { self } })"#,
    ),
    (
        "crowd_style",
        "{avoidance: boolean, horizon: number, body_radius: number, keep_side: number}",
        r#"crowd.style({ keep_side = -1 }) -- on se croise par la gauche"#,
    ),
    (
        "crowd_venue",
        "{kind: string, exits: {EntityId}, blocks: number, min: {number}, max: {number}}",
        r#"local salle = crowd.venue({ kind = "room", width = 12, depth = 12, exits = 2 })
crowd.fill({ count = 40 })
crowd.alarm()"#,
    ),
    (
        "crowd_exit",
        "{exit: EntityId, width: number, state: string, main: boolean}",
        r#"local porte = crowd.exit({ x = 6, z = 0, yaw = 90, width = 1.6 }).exit
crowd.exit({ exit = porte, state = "blocked" }) -- on le découvre en arrivant devant"#,
    ),
    (
        "crowd_fill",
        "{people: number, asked: number, guides: number, tiers: boolean, first: EntityId?, last: EntityId?}",
        r#"crowd.venue({ width = 12, depth = 12, exits = 2 })
local foule = crowd.fill({ count = 40, guides = 1 })
log.info("installés", foule.people)"#,
    ),
    (
        "crowd_alarm",
        "{alarm: EntityId, active: boolean, people: number}",
        r#"crowd.venue({ width = 12, depth = 12, exits = 2 })
crowd.fill({ count = 40 })
crowd.alarm({ hurry = 0.3 }) -- 0 calme, 1 panique"#,
    ),
    (
        "crowd_evacuation",
        "{active: boolean, elapsed_s: number, people: number, inside: number, out: number, half_s: number?, most_s: number?, total_s: number?, falls: number, hurt: number, exits: {{exit: EntityId, width: number, state: string, out: number}}, densest: {[string]: any}?, hardest: {[string]: any}?, dense_m2: number, risky_m2: number, harmful_m2: number, note: string}",
        r#"local bilan = crowd.evacuation()
if bilan.total_s then log.info("tout le monde est dehors en", bilan.total_s, "secondes") end"#,
    ),
    (
        "crowd_map",
        "{cells: {{position: Vec3, density: number, pressure: number, peak_density: number, peak_pressure: number, level: string}}, total: number, note: string}",
        r#"for _, case in crowd.map({ level = "risky", limit = 10 }).cells do
    log.info("dangereux", case.position[1], case.position[3], case.peak_density)
end"#,
    ),
    (
        "lives_town",
        "{town: EntityId, residents: number, places: {[string]: number}, first_place: EntityId, first_resident: EntityId, side: number}",
        r#"local ville = lives.town({ residents = 12, seed = 7, name = "Valbrume" })
log.info("habitants", ville.residents, "maisons", ville.places.home)"#,
    ),
    (
        "lives_place",
        "{place: EntityId, kind: string}",
        r#"local forge = lives.place({ kind = "work", name = "la forge", x = 6, z = 4, capacity = 2, job = "forgeron" })
log.info("forge", forge.place)"#,
    ),
    (
        "lives_settle",
        "{resident: EntityId, home: EntityId?, work: EntityId?, job: string}",
        r#"local maison = lives.place({ kind = "home", name = "chez Alma", x = -6, z = 2 }).place
local forge = lives.place({ kind = "work", name = "la forge", x = 6, z = 4, job = "forgeron" }).place
lives.settle({ entity = self, home = maison, work = forge })"#,
    ),
    (
        "lives_tie",
        "{a: EntityId, b: EntityId, tie: string}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
lives.settle({ entity = self })
lives.tie({ a = self, b = ville.first_resident, tie = "ami" })"#,
    ),
    (
        "lives_report",
        "{fact: number, witnesses: {EntityId}}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
local vol = lives.report({ kind = "theft", victim = ville.first_resident, what = "un collier" })
log.info("témoins", #vol.witnesses)"#,
    ),
    (
        "lives_tell",
        "{fact: number, to: EntityId, learned: boolean}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
local vol = lives.report({ kind = "theft", what = "un collier", x = 200, secret = true })
lives.tell({ to = ville.first_resident, fact = vol.fact })"#,
    ),
    (
        "lives_alert",
        "{alert: number, fact: number}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
lives.alert({ kind = "fire", place = ville.first_place, radius = 10, hours = 2 })"#,
    ),
    (
        "lives_end_alert",
        "{alert: number}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
local panne = lives.alert({ kind = "outage", x = 0, z = 0, radius = 100 })
lives.end_alert({ alert = panne.alert })"#,
    ),
    (
        "lives_repair",
        "{place: EntityId, name: string}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
local feu = lives.alert({ kind = "fire", place = ville.first_place })
lives.end_alert({ alert = feu.alert })
lives.repair({ place = ville.first_place })"#,
    ),
    (
        "lives_status",
        "{id: EntityId, name: string, job: string, position: Vec3?, home: any, work: any, lost_home: any, family: {{id: EntityId, name: string, tie: string}}, friends: {{id: EntityId, name: string}}, needs: {[string]: number}, doing: string, doing_text: string, dead: boolean, grieving: boolean, opinions: {{id: EntityId, name: string, opinion: number}}, memories: {string}, known_facts: {any}}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
local vie = lives.status({ entity = ville.first_resident })
log.info(vie.name, vie.doing_text)"#,
    ),
    (
        "lives_overview",
        "{town: string, day: number, hour: number, residents: number, dead: number, homeless: number, doing: {[string]: number}, places: {[string]: number}, damaged: {any}, alerts: {any}, facts: number, latest: {any}, engine: any}",
        r#"local ville = lives.overview({})
log.info(ville.residents, "habitants,", ville.homeless, "sans toit")"#,
    ),
    (
        "lives_facts",
        "{facts: {{fact: number, kind: string, who: EntityId?, who_name: string, victim: EntityId?, victim_name: string, what: string, place: EntityId?, place_name: string, position: Vec3, gravity: number, day: number, hour: number, known_by: number}}, total: number}",
        r#"lives.report({ kind = "other", what = "une étoile filante est passée", x = 0 })
for _, fait in lives.facts({ limit = 5 }).facts do
    log.info(fait.kind, fait.what, "su par", fait.known_by)
end"#,
    ),
    (
        "lives_who_knows",
        "{fact: {fact: number, kind: string, who: EntityId?, who_name: string, victim: EntityId?, victim_name: string, what: string, place: EntityId?, place_name: string, position: Vec3, gravity: number, day: number, hour: number}, residents: number, known_by: number, neighbours: number, neighbours_aware: number, sources: {[string]: number}, who: {{id: EntityId, name: string?, via: any, knows_who: boolean, certainty: number}}}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
local vol = lives.report({ kind = "theft", victim = ville.first_resident, what = "un collier" })
log.info("au courant", lives.who_knows({ fact = vol.fact }).known_by)"#,
    ),
    (
        "lives_reputation",
        "{entity: EntityId, name: string, known_by: number, liked_by: number, distrusted_by: number, average: number}",
        r#"log.info("réputation", lives.reputation({ entity = self }).average)"#,
    ),
    (
        "lives_recall",
        "{entity: EntityId, memories: {{kind: string, sentence: string, days_ago: number}}}",
        r#"local ville = lives.town({ residents = 4, buildings = false })
lives.report({ kind = "theft", victim = ville.first_resident, what = "un collier" })
for _, souvenir in lives.recall({ entity = ville.first_resident }).memories do
    log.info(souvenir.sentence)
end"#,
    ),
    (
        "season_set",
        "{environment: EntityId, date: string, season: string, year_minutes: number, latitude: number, temperature: number, rain: number}",
        r#"-- Une année entière passe en deux heures de jeu.
season.set({ climate = "temperate", month = 4, year_minutes = 120 })"#,
    ),
    (
        "season_state",
        "{date: string, year: number, season: string, year_minutes: number, daylight_hours: number, temperature: {low: number, mean: number, high: number}, rain_mm: number, snow_cm: number, runoff_mm: number, ice: {{water: EntityId, thickness_cm: number, walkable: boolean}}, plants: number, zones: number, zones_waiting: number, animals: number}",
        r#"season.set({ month = 1 })
local jour = season.state()
log.info(jour.date, jour.temperature.mean, "°C")"#,
    ),
    (
        "season_skip",
        "{date: string, season: string}",
        r#"season.set({ month = 5 })
log.info("trois mois plus tard :", season.skip({ days = 90 }).date)"#,
    ),
    (
        "season_forecast",
        "{days: {{date: string, low: number, high: number, rain_mm: number, snow: boolean}}}",
        r#"season.set({ month = 5 })
for _, jour in season.forecast({ days = 3 }).days do
    log.info(jour.date, jour.low, jour.high, jour.rain_mm)
end"#,
    ),
    (
        "season_stop",
        "{season: string}",
        r#"season.set({ month = 5 })
season.stop()"#,
    ),
    (
        "plants_create",
        "{entity: EntityId, plants: number, species: {string}, zones: number}",
        r#"local foret = plants.create({ kind = "forest", width = 120 })
log.info(foret.plants, "plantes")"#,
    ),
    (
        "plants_set",
        "{irrigation: number, soil: string, regrows: boolean, draw_distance: number}",
        r#"local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
plants.set({ entity = champ.entity, irrigation = 5 })"#,
    ),
    (
        "plants_state",
        "{entity: EntityId, species: {{species: string, label: string, plants: number, height_m: number, green: number, stage: string, product: string, harvest_kg: number}}, soil_water_percent: number, snow_cm: number, dead_leaves_g_m2: number, grass_g_m2: number, irrigation: number, fire: {burning_m2: number, burnt_percent: number, power_mw: number, killed: number, crowns: boolean}?, fire_risk: {burns_percent: number, speed_m_min: number, flame_m: number, crowns: boolean, air_c: number, humidity_percent: number}, zones: number}",
        r#"local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
for _, plante in plants.state({ entity = champ.entity }).species do
    log.info(plante.label, plante.stage)
end"#,
    ),
    (
        "plants_water",
        "{litres: number, zones: number}",
        r#"local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
plants.water({ entity = champ.entity, mm = 15 })"#,
    ),
    (
        "plants_harvest",
        "{products: {[string]: number}, total_kg: number}",
        r#"season.set({ month = 5 })
local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
season.skip({ days = 120 })
log.info("récolte :", plants.harvest({ entity = champ.entity }).total_kg, "kg")"#,
    ),
    (
        "plants_cut",
        "{plants: number, wood_kg: number}",
        r#"local foret = plants.create({ kind = "forest", width = 60 })
log.info("bois :", plants.cut({ entity = foret.entity }).wood_kg, "kg")"#,
    ),
    (
        "plants_burn",
        "{burnt: number}",
        r#"local foret = plants.create({ kind = "forest", width = 60 })
plants.burn({ entity = foret.entity, x = 0, z = 0, radius = 15 })"#,
    ),
    (
        "plants_ignite",
        "{cells: number, fire_risk: {burns_percent: number, speed_m_min: number, flame_m: number, crowns: boolean, air_c: number, humidity_percent: number}}",
        r#"local prairie = plants.create({ kind = "meadow", width = 120 })
local depart = plants.ignite({ entity = prairie.entity, x = 0, z = 0 })
log.info("le feu avancerait de", depart.fire_risk.speed_m_min, "m par minute")"#,
    ),
    (
        "plants_extinguish",
        "{cells: number}",
        r#"local prairie = plants.create({ kind = "meadow", width = 120 })
plants.ignite({ entity = prairie.entity })
plants.extinguish({ entity = prairie.entity })"#,
    ),
    (
        "plants_sow",
        "{plants: number, species: {string}}",
        r#"local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
plants.sow({ entity = champ.entity, species = { "wheat" } })"#,
    ),
    (
        "plants_species",
        "{species: {{name: string, label: string, lives: string, height_m: number, per_m2: number, years_to_grow: number, frost_c: number, drought_days: number, product: string}}}",
        r#"for _, espece in plants.species().species do
    log.info(espece.name, espece.label)
end"#,
    ),
    (
        "animals_add",
        "{entity: EntityId, species: string, count: number}",
        r#"animals.add({ species = "deer", count = 12 })"#,
    ),
    (
        "animals_state",
        "{groups: {{entity: EntityId, species: string, breed: string?, doing: string, count: number, young: number, health: number, born: number, died: number, position: Vec3}}}",
        r#"animals.add({ species = "sheep", count = 20 })
for _, groupe in animals.state().groups do
    log.info(groupe.species, groupe.count)
end"#,
    ),
    (
        "animals_scene",
        "{groups: {{entity: EntityId, kind: string, species: string, label: string, count: number, position: Vec3, measures: {[string]: any}, shoulder_m: number?, mass_kg: number?, radius_m: number?}}, mood: string, wood: EntityId?, notes: {string}}",
        r#"local scene = animals.scene({ phrase = "douze moutons au bord de l'eau" })
log.info(scene.groups[1].label, scene.groups[1].count)"#,
    ),
    (
        "animals_check",
        "{groups: {{entity: EntityId, species: string, measures: {[string]: any}}}, ok: boolean, not_measured: number}",
        r#"local cerfs = animals.add({ species = "deer", count = 12 })
local essai = animals.check({ entity = cerfs.entity })
log.info(essai.ok, essai.groups[1].measures.slip_mm.value, "mm")"#,
    ),
    (
        "animals_hunt",
        "{killed: number, left: number, meat_kg: number, group: EntityId}",
        r#"local cerfs = animals.add({ species = "deer", count = 12 })
log.info("viande :", animals.hunt({ entity = cerfs.entity }).meat_kg, "kg")"#,
    ),
    (
        "animals_species",
        "{species: {{name: string, label: string, lifespan_years: number, young_per_year: number, food_kg_per_day: number, cold_c: number, meat_kg: number, hunts: boolean}}}",
        r#"for _, espece in animals.species().species do
    log.info(espece.name, espece.label)
end"#,
    ),
    (
        "trees_grow",
        "{entity: EntityId, species: string, label: string, age: number, season: string, health: number, snow_cm: number, seed: number, height: number, trunk_cm: number, published: {height: {number}, trunk_cm: {number}, source: string}, stage: string, stage_label: string, cut: number, blows_left: number, wood: number, regrows_in_s: number?}",
        r#"local arbre = trees.grow({ phrase = "un vieux sapin enneigé", x = 4, z = 2 })
log.info(arbre.label, arbre.height, "m")"#,
    ),
    (
        "trees_change",
        "{entity: EntityId, species: string, label: string, age: number, season: string, health: number, snow_cm: number, seed: number, height: number, trunk_cm: number, published: {height: {number}, trunk_cm: {number}, source: string}, stage: string, stage_label: string, cut: number, blows_left: number, wood: number, regrows_in_s: number?}",
        r#"local arbre = trees.grow({ phrase = "un chêne" })
trees.change({ entity = arbre.entity, season = "autumn" })"#,
    ),
    (
        "trees_state",
        "{entity: EntityId?, count: number?, trees: {{entity: EntityId, species: string, stage: string, position: {number}}}?, species: string?, label: string?, age: number?, season: string?, health: number?, snow_cm: number?, seed: number?, height: number?, trunk_cm: number?, published: {height: {number}, trunk_cm: {number}, source: string}?, stage: string?, stage_label: string?, cut: number?, blows_left: number?, wood: number?, regrows_in_s: number?}",
        r#"local arbre = trees.grow({ phrase = "un bouleau" })
log.info(trees.state({ entity = arbre.entity }).stage_label)"#,
    ),
    (
        "trees_species",
        "{species: {{name: string, label: string, evergreen: boolean, sizes: {{age: number, height: {number}, trunk_cm: {number}}}, source: string}}}",
        r#"for _, espece in trees.species().species do
    log.info(espece.name, espece.label)
end"#,
    ),
    (
        "trees_strike",
        "{entity: EntityId, summary: string, cut: number, piece: EntityId?, wood: number}",
        r#"local arbre = trees.grow({ phrase = "un pin" })
local coup = trees.strike({ entity = arbre.entity, x = 3, z = 0 })
log.info(coup.summary)"#,
    ),
    (
        "trees_fell",
        "{entity: EntityId, summary: string, cut: number, piece: EntityId?, wood: number}",
        r#"local arbre = trees.grow({ phrase = "un sapin" })
local tronc = trees.fell({ entity = arbre.entity, side = 90 }).piece"#,
    ),
    (
        "trees_saw",
        "{logs: {EntityId}, left: boolean}",
        r#"function on_start(self: EntityId)
    local arbre = trees.grow({ phrase = "un jeune pin", x = 6 })
    trees.fell({ entity = arbre.entity })
    timer.after(15, "debiter")
end
-- Le temps qu'il tombe et se couche.
function debiter(self: EntityId)
    for _, arbre in trees.state().trees or {} do
        if arbre.stage == "lying" then
            trees.saw({ entity = arbre.entity, length = 2, all = true })
        end
    end
end"#,
    ),
    (
        "trees_shake",
        "{entity: EntityId, fallen_cm: number}",
        r#"local arbre = trees.grow({ phrase = "un sapin enneigé" })
trees.shake({ entity = arbre.entity })"#,
    ),
    (
        "trees_forest",
        "{fields: {{entity: EntityId, phrase: string, species: string}}, count: number}",
        r#"trees.forest({ phrases = { "un vieux sapin", "un bouleau" }, count = 20000, width = 800, length = 800 })"#,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_service_has_docs() {
        let services = crate::services();
        for def in &services {
            assert!(describe(def).is_some(), "{} : à décrire ici", def.tool);
        }
        assert_eq!(services.len(), DOCS.len(), "service décrit mais disparu");
    }
}
