--!strict
-- Démo phase 4 : fait tourner le sprite autour de l'origine.
-- Modifiez RADIUS, SPEED ou la couleur pendant que le client tourne : le changement
-- s'applique aussitôt, et la position actuelle est conservée (elle vit dans l'ECS).

local SPEED: number = 1.5 -- radians par seconde
local RADIUS: number = 2.0

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform")
    local x, y = t.translation[1], t.translation[2]
    local angle = math.atan2(y, x) + SPEED * dt
    t.translation = { math.cos(angle) * RADIUS, math.sin(angle) * RADIUS }
    t.rotation += SPEED * dt
    entity.set(self, "Transform", t)
end
