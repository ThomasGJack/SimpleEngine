--!strict
-- Quête « La clé du gardien » : 0 ramasser la clé, 1 ouvrir la porte, 2 parler au
-- gardien, 3 terminée. L'étape vit dans le composant Data de l'entité « quete » ;
-- l'objectif affiché est son UiLabel (lu par l'IA avec read_ui).

local REACH: number = 1.5 -- distance d'interaction (m)
local KEY_REACH: number = 4.5 -- distance pour ramasser la clé

local OBJECTIVES = {
    [0] = "Objectif : ramasse la clé",
    [1] = "Objectif : ouvre la porte",
    [2] = "Objectif : parle au gardien",
    [3] = "Quête terminée !",
}

local function find(name: string): number?
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

local function distance(a: number, b: number): number
    local pa = entity.get(a, "Transform").translation
    local pb = entity.get(b, "Transform").translation
    return math.sqrt((pa[1] - pb[1]) ^ 2 + (pa[2] - pb[2]) ^ 2)
end

local function say(text: string)
    local box = find("dialogue")
    if box then
        local l = entity.get(box, "UiLabel")
        l.text = text
        l.visible = true
        entity.set(box, "UiLabel", l)
    end
end

function on_tick(self: number, dt: number)
    if not input.just_pressed("interact") then
        return
    end
    local d = entity.get(self, "Data")
    local player = find("joueur")
    if player == nil then
        log.error("quête : entité « joueur » introuvable")
        return
    end
    local before = d.stage
    if d.stage == 0 then
        local key = find("cle")
        if key and distance(player, key) <= KEY_REACH then
            entity.delete(key)
            d.stage = 1
            say("Tu as la clé.")
        end
    elseif d.stage == 1 then
        local door = find("porte")
        if door and distance(player, door) <= REACH then
            local s = entity.get(door, "Sprite")
            s.color = { 0.1, 0.35, 0.12, 0.35 }
            entity.set(door, "Sprite", s)
            d.stage = 2
            say("La porte s'ouvre.")
        end
    elseif d.stage == 2 then
        local guard = find("gardien")
        if guard and distance(player, guard) <= REACH then
            d.stage = 3
            say("Gardien : « Merci, voyageur. Le village est sauvé ! »")
        end
    end
    if d.stage ~= before then
        entity.set(self, "Data", d)
        local l = entity.get(self, "UiLabel")
        l.text = OBJECTIVES[d.stage]
        entity.set(self, "UiLabel", l)
        log.info("quête : étape", d.stage)
    end
end
