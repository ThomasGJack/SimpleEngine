--!strict
-- Ressource officielle « mini-vie » (phase 69).
--
-- Des PNJ qui ont des besoins (faim, énergie, social), apprennent leur routine (cerveau
-- data/villageois.sebrain, entraîné par `cargo run --release -p se_brain --example
-- mini_vie_train`), se déplacent sur le navmesh et parlent (modèle de dialogue maison :
-- micro ou petit selon la machine, sinon répliques écrites).
--
-- Les règles (besoins, lieux, décisions, déplacements, dialogues) sont dans le moteur :
-- ce script ne garde aucun état. `restart mini-vie` relit le cerveau et les modèles sans
-- déconnecter personne : les PNJ gardent leurs besoins et leur position (ECS).
--
-- Dans la scène :
--   {"Data": {"mini_vie_lieu": ["faim"]}}          un lieu (entité nommée Cantine, Maisons, Place)
--   {"Data": {"mini_vie": "Rose", "metier": "…"}}   une mini vie déjà placée
--   {"Data": {"mini_vie_village": 200}}             crée 200 villageois au premier démarrage

local BRAIN = "mini-vie/data/villageois.sebrain"
local PETIT = "talk/base.setalk"
local MICRO = "talk/micro.setalk"
local ZONE = { min = { -60, -40 }, max = { 60, 40 } }

local PRENOMS = {
    "Rose", "Basile", "Lucie", "Gaston", "Mila", "Jules", "Iris", "Hugo", "Léa", "Arthur",
    "Zoé", "Victor", "Nina", "Paul", "Alba", "Louis", "Maëlle", "Simon", "Elsa", "Noé",
}
local METIERS = {
    { "boulanger", { 0.95, 0.75, 0.35, 1 } },
    { "forgeron", { 0.45, 0.45, 0.5, 1 } },
    { "jardinier", { 0.35, 0.75, 0.3, 1 } },
    { "tisserand", { 0.75, 0.4, 0.7, 1 } },
    { "pêcheur", { 0.3, 0.55, 0.9, 1 } },
}
local TRAITS = { { "jovial" }, { "bourru" }, { "curieux" }, { "timide" }, { "bavard" } }
local ECRIT = {
    "Bonjour ! Belle journée à Bourg-Tranquille.",
    "Je file, j'ai à faire.",
    "La cantine sert une bonne soupe aujourd'hui.",
    "On se retrouve sur la place ce soir ?",
}

local function persona(nom: string, metier: string, trait: { string }): { [string]: any }
    return {
        model = PETIT,
        persona = { name = nom, role = metier, home = "Bourg-Tranquille", traits = trait },
        written = ECRIT,
    }
end

-- Crée `n` villageois répartis dans le village (premier démarrage seulement).
local function peupler(n: number)
    local cote = math.ceil(math.sqrt(n))
    for i = 0, n - 1 do
        local m = METIERS[i % #METIERS + 1]
        local nom = PRENOMS[i % #PRENOMS + 1] .. " " .. tostring(i // #PRENOMS + 1)
        local x = -30 + (i % cote) * 60 / cote
        local y = -12 + (i // cote) * 24 / cote
        entity.create({
            Name = nom,
            Transform = { translation = { x, y } },
            Sprite = { image = "@white", size = { 0.9, 0.9 }, color = m[2] },
            Data = { mini_vie = nom, metier = m[1], trait = i % #TRAITS + 1 },
        })
    end
end

function on_start()
    -- Rechargement à chaud : cerveaux et modèles relus depuis le disque (ou le .sepak).
    brain.reload({ prefix = "mini-vie/" })
    talk.reload({ prefix = "talk/" })
    talk.configure({ micro_model = MICRO })
    living.setup(ZONE)
    local vivants = 0
    for _ in world.query("Living") do
        vivants += 1
    end
    local village = 0
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.mini_vie_village ~= nil then
            village = d.mini_vie_village
        end
    end
    if vivants == 0 and village > 0 then
        peupler(village)
    end
    local places, npcs = 0, 0
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.mini_vie_lieu ~= nil then
            living.place({ entity = id, satisfies = d.mini_vie_lieu })
            places += 1
        elseif d.mini_vie ~= nil then
            living.spawn({ entity = id, brain = BRAIN })
            if entity.get(id, "TalkNpc") == nil then
                entity.set(id, "TalkNpc", persona(d.mini_vie, d.metier or "villageois", TRAITS[d.trait or 1]))
            end
            npcs += 1
        end
    end
    log.info("mini-vie : " .. tostring(npcs) .. " mini vies, " .. tostring(places) .. " lieux")
end
