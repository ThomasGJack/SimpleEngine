--!strict
-- Joueur de la quête de démo : se déplace avec les actions d'input.toml.
-- La porte fermée bloque le passage (x > 2.4) tant que la quête n'est pas à l'étape 2.

local SPEED: number = 4 -- m/s
local DOOR_X: number = 2.4

local function stage(): number
    for _, id in world.query("Data", "UiLabel") do
        local d = entity.get(id, "Data")
        if d.stage ~= nil then
            return d.stage
        end
    end
    return 0
end

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    local x = t.translation[1] + input.axis("move_left", "move_right") * SPEED * dt
    local y = t.translation[2] + input.axis("move_down", "move_up") * SPEED * dt
    if stage() < 2 and x > DOOR_X then
        x = DOOR_X
    end
    x = math.clamp(x, -11, 11)
    y = math.clamp(y, -6, 6)
    t.translation = { x, y }
    entity.set(self, "Transform", t)
end
