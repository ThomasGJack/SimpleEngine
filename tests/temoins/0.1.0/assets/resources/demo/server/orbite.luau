--!strict
-- Script d'entité serveur (composant Script « demo/server/orbite.luau ») : fait tourner
-- le sprite autour de l'origine. L'angle vit dans l'ECS (Transform) : un rechargement
-- ne le perd pas.

local SPEED: number = 1.0 -- radians par seconde
local RADIUS: number = 2.5

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    local angle = math.atan2(t.translation[2], t.translation[1]) + SPEED * dt
    t.translation = { math.cos(angle) * RADIUS, math.sin(angle) * RADIUS }
    entity.set(self, "Transform", t)
end
