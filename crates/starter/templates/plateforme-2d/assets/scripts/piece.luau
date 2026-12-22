--!strict
-- Une pièce : elle tourne, et disparaît quand le héros la touche.
-- Pour en ajouter une, duplique une pièce dans la scène (Ctrl+D) et déplace-la.

local TURN_SPEED: number = 4 -- vitesse de rotation
local REACH: number = 0.8 -- distance de ramassage, en mètres

local function find(name: string): number?
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

function on_tick(self: number, dt: number)
    local data = entity.get(self, "Data")
    if data.taken then
        return
    end

    -- Tourner sur elle-même : la largeur suit un cosinus.
    local transform = entity.get(self, "Transform")
    local time = world.tick() * dt
    transform.scale = { math.max(0.15, math.abs(math.cos(time * TURN_SPEED))), 1 }
    entity.set(self, "Transform", transform)

    local hero = find("heros")
    if hero == nil then
        return
    end
    local p = entity.get(hero, "Transform").translation
    local dx = p[1] - transform.translation[1]
    local dy = p[2] - transform.translation[2]
    if dx * dx + dy * dy < REACH * REACH then
        data.taken = true
        entity.set(self, "Data", data)
        -- Invisible : quatrième valeur de la couleur (opacité) à 0.
        local sprite = entity.get(self, "Sprite")
        sprite.color = { 1, 1, 1, 0 }
        entity.set(self, "Sprite", sprite)
        audio.play("effects", "audio/piece.ogg")
    end
end
