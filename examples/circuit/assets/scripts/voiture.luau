--!strict
-- La voiture : elle accélère, freine et tourne, et la caméra la suit.
--
-- Ses réglages sont dans son composant « Data » (panneau Inspecteur) :
--   max_speed    : vitesse maximale, en mètres par seconde
--   acceleration : force du moteur
--   steering     : vitesse de rotation, en degrés par seconde
--   start        : point de départ [x, y, z]
--
-- C'est une conduite simplifiée, facile à lire et à modifier. Pour une conduite simulée
-- (suspensions, passagers, jeu en ligne), voir les véhicules du moteur dans le wiki.

local ROAD_X: number = 34 -- la route est une ellipse de 34 m sur 20 m de rayon
local ROAD_Z: number = 20
local GROUND_X: number = 65 -- le terrain s'arrête à 65 m du centre dans un sens, 50 dans l'autre
local GROUND_Z: number = 50
local GRASS_SPEED: number = 7 -- vitesse maximale dans l'herbe

-- Sur l'ellipse, ce calcul donne 1 ; il s'en éloigne quand on quitte la route.
local function on_road(x: number, z: number): boolean
    local distance = math.sqrt((x / ROAD_X) ^ 2 + (z / ROAD_Z) ^ 2)
    return math.abs(distance - 1) < 0.2
end

function on_tick(self: number, dt: number)
    local data = entity.get(self, "Data")
    local transform = entity.get(self, "Transform3d")
    local p = transform.translation

    -- Touche R, ou voiture sortie du terrain : retour au départ.
    local outside = math.abs(p[1]) > GROUND_X or math.abs(p[3]) > GROUND_Z
    if input.just_pressed("restart") or outside then
        data.speed = 0
        entity.set(self, "Data", data)
        transform.translation = data.start
        transform.rotation = { 0, 0, 0 }
        entity.set(self, "Transform3d", transform)
        return
    end

    -- Moteur et frein. Sans rien toucher, la voiture ralentit.
    local pedal = input.axis("move_down", "move_up")
    if pedal ~= 0 then
        data.speed += pedal * data.acceleration * dt
    else
        data.speed -= data.speed * 0.8 * dt
    end
    local limit = if on_road(p[1], p[3]) then data.max_speed else GRASS_SPEED
    if data.speed > limit then
        data.speed += (limit - data.speed) * 4 * dt
    end
    data.speed = math.max(data.speed, -6)
    entity.set(self, "Data", data)

    -- Volant : la voiture ne tourne que si elle roule.
    local wheel = input.axis("move_left", "move_right")
    local grip = math.clamp(data.speed / 8, -1, 1)
    local yaw = transform.rotation[2] - wheel * grip * data.steering * dt
    transform.rotation = { 0, yaw, -wheel * grip * 2 }

    -- En 3D, l'avant d'un modèle est vers -Z.
    local angle = math.rad(yaw)
    local forward_x, forward_z = -math.sin(angle), -math.cos(angle)
    p[1] += forward_x * data.speed * dt
    p[3] += forward_z * data.speed * dt
    entity.set(self, "Transform3d", transform)

    -- La caméra rejoint en douceur sa place, derrière la voiture.
    local camera = world.find("camera")
    if camera ~= nil then
        local view = entity.get(camera, "Transform3d")
        local c = view.translation
        local follow = math.min(1, 5 * dt)
        c[1] += (p[1] - forward_x * 9 - c[1]) * follow
        c[2] += (p[2] + 4 - c[2]) * follow
        c[3] += (p[3] - forward_z * 9 - c[3]) * follow
        entity.set(camera, "Transform3d", view)
        local lens = entity.get(camera, "Camera3d")
        lens.target = { p[1] + forward_x * 3, p[2] + 0.8, p[3] + forward_z * 3 }
        entity.set(camera, "Camera3d", lens)
    end
end
