--!strict
-- Une étoile tombe. Dans le panier, elle donne un point ; par terre, elle en retire un.

local SPEED: number = 4 -- vitesse de chute, en mètres par seconde
local TOP: number = 5 -- hauteur de départ
local GROUND: number = -5 -- hauteur du sol
local LIMIT: number = 9 -- elle tombe entre -9 et 9

-- Ajoute des points et met à jour le texte. Le score est rangé dans l'objet « score ».
local function add_points(amount: number)
    local score = world.find("score")
    if score == nil then
        return
    end
    local data = entity.get(score, "Data") or { points = 0 }
    data.points = math.max(0, data.points + amount)
    entity.set(score, "Data", data)
    local label = entity.get(score, "UiLabel")
    label.text = "Score : " .. data.points
    entity.set(score, "UiLabel", label)
end

function on_tick(self: number, dt: number)
    local transform = entity.get(self, "Transform")
    local star = transform.translation
    star[2] -= SPEED * dt

    local caught = false
    local basket = world.find("panier")
    if basket ~= nil then
        local p = entity.get(basket, "Transform").translation
        caught = math.abs(star[1] - p[1]) < 1.3 and math.abs(star[2] - p[2]) < 0.6
    end

    if caught or star[2] < GROUND then
        add_points(if caught then 1 else -1)
        -- L'étoile repart d'en haut, à un endroit au hasard.
        star[1] = math.random(-LIMIT, LIMIT)
        star[2] = TOP
    end
    entity.set(self, "Transform", transform)
end
