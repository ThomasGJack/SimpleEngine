--!strict
-- Un cristal : il tourne, et disparaît quand le héros le touche.
-- Pour en ajouter un, duplique un cristal dans la scène (Ctrl+D) et déplace-le.

local TURN_SPEED: number = 90 -- degrés par seconde
local REACH: number = 1.1 -- distance de ramassage, en mètres
local SIZE: number = 0.5 -- taille du cristal, en mètres

local function find(name: string): number?
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

function on_tick(self: number, dt: number)
    local transform = entity.get(self, "Transform3d")
    local data = entity.get(self, "Data")
    if data.taken then
        return
    end

    transform.rotation = { 45, (world.tick() * dt * TURN_SPEED) % 360, 45 }
    transform.scale = { SIZE, SIZE, SIZE }

    local hero = find("heros")
    -- Une partie qui recommence replace d'abord le héros au départ (champ « respawn »).
    if hero ~= nil and not entity.get(hero, "Data").respawn then
        local p = entity.get(hero, "Transform3d").translation
        local c = transform.translation
        local dx, dy, dz = p[1] - c[1], p[2] + 0.9 - c[2], p[3] - c[3]
        if dx * dx + dy * dy + dz * dz < REACH * REACH then
            data.taken = true
            entity.set(self, "Data", data)
            -- Ramassé : trop petit pour être vu, il revient avec la touche R.
            transform.scale = { 0.001, 0.001, 0.001 }
            audio.play("effects", "audio/cristal.ogg")
        end
    end
    entity.set(self, "Transform3d", transform)
end
