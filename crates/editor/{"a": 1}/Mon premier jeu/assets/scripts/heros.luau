--!strict
-- Le héros : il marche, il saute, il revient au départ s'il tombe.
--
-- Ses réglages sont dans son composant « Data » (panneau Inspecteur) :
--   speed : vitesse de marche, en mètres par seconde
--   jump  : force du saut
--   start : point de départ [x, y]

-- Vrai si le héros est posé sur une plateforme, le sol ou une caisse.
local function on_ground(self: number, x: number, y: number): boolean
    local feet = y - 0.5
    for _, id in world.query("Collider", "Transform") do
        local box = entity.get(id, "Collider").shape.box
        if id ~= self and box ~= nil then
            local p = entity.get(id, "Transform").translation
            local top = p[2] + box.half_extents[2]
            local side = box.half_extents[1] + 0.3
            if math.abs(x - p[1]) < side and math.abs(feet - top) < 0.12 then
                return true
            end
        end
    end
    return false
end

function on_tick(self: number, dt: number)
    local settings = entity.get(self, "Data")
    local transform = entity.get(self, "Transform")
    local body = entity.get(self, "RigidBody")
    local x, y = transform.translation[1], transform.translation[2]

    -- Tombé dans le vide : retour au départ.
    if y < -9 then
        transform.translation = settings.start
        body.velocity = { 0, 0 }
        entity.set(self, "Transform", transform)
        entity.set(self, "RigidBody", body)
        return
    end

    -- Marche : -1 vers la gauche, 1 vers la droite, 0 à l'arrêt.
    local direction = input.axis("move_left", "move_right")
    if (x < -13.4 and direction < 0) or (x > 13.4 and direction > 0) then
        direction = 0
    end
    local vertical = body.velocity[2]

    -- Saut : seulement les pieds au sol.
    if input.just_pressed("jump") and on_ground(self, x, y) then
        vertical = settings.jump
        audio.play("effects", "audio/saut.ogg")
    end

    body.velocity = { direction * settings.speed, vertical }
    entity.set(self, "RigidBody", body)

    -- Le héros regarde du côté où il marche.
    if direction ~= 0 then
        transform.scale = { if direction < 0 then -1 else 1, 1 }
        entity.set(self, "Transform", transform)
    end
end
