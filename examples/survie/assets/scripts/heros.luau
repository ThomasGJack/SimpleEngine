--!strict
-- Le survivant : il marche, mange, coupe du bois et allume des feux.
--
-- Ses jauges et ses réglages sont dans son composant « Data » (panneau Inspecteur) :
--   speed  : vitesse de marche        hunger : faim, de 0 à 100
--   health : santé, de 0 à 100        wood   : bois ramassé

local HUNGER_LOSS: number = 2 -- points de faim perdus par seconde
local STARVING: number = 5 -- santé perdue par seconde quand la faim est à 0
local BERRY: number = 35 -- points de faim rendus par un buisson
local FIRE_COST: number = 3 -- bois nécessaire pour un feu
local FIRE_TIME: number = 25 -- durée d'un feu, en secondes
local REACH: number = 1.6 -- distance pour couper ou cueillir, en mètres

-- L'arbre ou le buisson plein le plus proche, à portée de main.
local function nearest(x: number, y: number): number?
    local best: number? = nil
    local best_distance = REACH
    for _, id in world.query("Data", "Transform") do
        local data = entity.get(id, "Data")
        if data.berries == 1 or (data.wood ~= nil and data.health == nil) then
            local p = entity.get(id, "Transform").translation
            local distance = math.sqrt((p[1] - x) ^ 2 + (p[2] - y) ^ 2)
            if distance < best_distance then
                best, best_distance = id, distance
            end
        end
    end
    return best
end

function on_tick(self: number, dt: number)
    local data = entity.get(self, "Data")
    if data.health <= 0 then
        return -- perdu : le script « monde » attend la touche R
    end
    local transform = entity.get(self, "Transform")
    local p = transform.translation

    -- Déplacement, à la même vitesse en diagonale.
    local x = input.axis("move_left", "move_right")
    local y = input.axis("move_down", "move_up")
    local length = math.max(1, math.sqrt(x * x + y * y))
    p[1] = math.clamp(p[1] + x / length * data.speed * dt, -12.4, 12.4)
    p[2] = math.clamp(p[2] + y / length * data.speed * dt, -6.9, 6.9)
    entity.set(self, "Transform", transform)

    -- La faim baisse ; à zéro, c'est la santé qui baisse.
    data.hunger = math.max(0, data.hunger - HUNGER_LOSS * dt)
    if data.hunger == 0 then
        data.health = math.max(0, data.health - STARVING * dt)
    end

    if input.just_pressed("use") then
        local target = nearest(p[1], p[2])
        if target ~= nil then
            local plant = entity.get(target, "Data")
            if plant.berries ~= nil then
                plant.berries, plant.regrow = 0, 20
                entity.set(target, "Data", plant)
                data.hunger = math.min(100, data.hunger + BERRY)
                audio.play("effects", "audio/manger.ogg")
            else
                data.wood += 1
                plant.wood -= 1
                audio.play("effects", "audio/bois.ogg")
                if plant.wood == 0 then
                    entity.delete(target)
                else
                    entity.set(target, "Data", plant)
                end
            end
        end
    end

    if input.just_pressed("build") and data.wood >= FIRE_COST then
        data.wood -= FIRE_COST
        entity.create({
            Name = "feu",
            Transform = { translation = { p[1], p[2] } },
            Sprite = { image = "images/feu.png", size = { 1.2, 1.2 } },
            Data = { fire = FIRE_TIME },
        })
        audio.play("effects", "audio/feu.ogg")
    end
    entity.set(self, "Data", data)
end
