--!strict
-- Le panier suit les flèches gauche et droite.

local SPEED: number = 10 -- vitesse, en mètres par seconde
local LIMIT: number = 9 -- il s'arrête au bord du décor

function on_tick(self: number, dt: number)
    local transform = entity.get(self, "Transform")
    local direction = input.axis("move_left", "move_right")
    local x = transform.translation[1] + direction * SPEED * dt
    transform.translation[1] = math.clamp(x, -LIMIT, LIMIT)
    entity.set(self, "Transform", transform)
end
