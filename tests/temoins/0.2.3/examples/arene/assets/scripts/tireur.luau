--!strict
-- Un tireur : bouge, vise et tire avec les entrées de son joueur. Tout son état (points,
-- vie, visée) vit dans son composant Data ; sa caméra et ses textes sont trouvés par leur nom.

local SPEED: number = 6 -- m/s
local EYE: number = 1.6 -- hauteur des yeux (m)
local RADIUS: number = 0.4 -- largeur du corps, pour les murs (m)
local COOLDOWN: number = 0.25 -- temps entre deux tirs (s)
local RESPAWN: number = 2 -- s
local LIVES: number = 3

local function named(name: string): number?
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

-- Distance d'entrée d'un rayon dans une boîte (centre c, demi-tailles h), ou nil.
local function hit_box(o: { number }, d: { number }, c: { number }, h: { number }): number?
    local near, far = 0, math.huge
    for i = 1, 3 do
        if math.abs(d[i]) < 1e-6 then
            if math.abs(o[i] - c[i]) > h[i] then
                return nil
            end
        else
            local a = (c[i] - h[i] - o[i]) / d[i]
            local b = (c[i] + h[i] - o[i]) / d[i]
            near = math.max(near, math.min(a, b))
            far = math.min(far, math.max(a, b))
        end
    end
    return if near <= far then near else nil
end

local function half(scale: { number }): { number }
    return { scale[1] / 2, scale[2] / 2, scale[3] / 2 }
end

-- Vrai si le corps, posé en (x, z), touche un mur ou une caisse.
local function blocked(x: number, z: number): boolean
    for _, id in world.query("Data", "Transform3d") do
        if entity.get(id, "Data").wall then
            local t = entity.get(id, "Transform3d")
            if
                math.abs(x - t.translation[1]) < t.scale[1] / 2 + RADIUS
                and math.abs(z - t.translation[3]) < t.scale[3] / 2 + RADIUS
            then
                return true
            end
        end
    end
    return false
end

-- Premier objet touché par un tir : murs et caisses arrêtent la balle.
local function shoot(self: number, origin: { number }, direction: { number }): number?
    local best: number?, distance = nil, 100
    for _, id in world.query("Data", "Transform3d") do
        local t = entity.get(id, "Transform3d")
        if id ~= self and t.scale[1] > 0 then
            local d = hit_box(origin, direction, t.translation, half(t.scale))
            if d and d < distance then
                best, distance = id, d
            end
        end
    end
    return best
end

function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    local t = entity.get(self, "Transform3d")
    local player: number = d.player
    if player > input.players() then
        -- Place libre : le corps est caché.
        if t.scale[1] > 0 then
            t.scale = { 0, 0, 0 }
            entity.set(self, "Transform3d", t)
        end
        return
    end

    d.cooldown = math.max(0, d.cooldown - dt)
    if d.lives <= 0 then
        d.respawn -= dt
        if d.respawn <= 0 then
            d.lives = LIVES
            t.translation = { d.start[1], 0.7, d.start[2] }
        end
    end
    local alive = d.lives > 0
    t.scale = if alive then { 0.7, 1.4, 0.7 } else { 0, 0, 0 }

    -- Visée : degrés tournés depuis le tick précédent, à la souris comme au stick.
    d.yaw -= input.motion("look_left", "look_right", player)
    d.pitch = math.clamp(d.pitch + input.motion("look_down", "look_up", player), -80, 80)
    local yaw, pitch = math.rad(d.yaw), math.rad(d.pitch)

    if alive then
        local ahead = input.axis("move_back", "move_forward", player)
        local side = input.axis("move_left", "move_right", player)
        local length = math.max(1, math.sqrt(ahead * ahead + side * side))
        local step = SPEED * dt / length
        local x = t.translation[1] + (side * math.cos(yaw) - ahead * math.sin(yaw)) * step
        local z = t.translation[3] - (side * math.sin(yaw) + ahead * math.cos(yaw)) * step
        if not blocked(x, t.translation[3]) then
            t.translation[1] = x
        end
        if not blocked(t.translation[1], z) then
            t.translation[3] = z
        end
        t.rotation = { 0, d.yaw, 0 }
    end

    local eye = { t.translation[1], EYE, t.translation[3] }
    if alive and d.cooldown <= 0 and input.pressed("fire", player) then
        d.cooldown = COOLDOWN
        d.shots += 1
        input.rumble(0.2, 0.5, 0.08, player)
        local direction = {
            -math.sin(yaw) * math.cos(pitch),
            math.sin(pitch),
            -math.cos(yaw) * math.cos(pitch),
        }
        local target = shoot(self, eye, direction)
        if target then
            local other = entity.get(target, "Data")
            if other.target and other.hidden <= 0 then
                other.hidden = RESPAWN
                d.score += 1
                entity.set(target, "Data", other)
            elseif other.player then
                other.lives -= 1
                input.rumble(1, 0.6, 0.25, other.player)
                if other.lives <= 0 then
                    other.respawn = RESPAWN
                    d.score += 1
                end
                entity.set(target, "Data", other)
            end
        end
    end

    entity.set(self, "Data", d)
    entity.set(self, "Transform3d", t)

    local camera = named("Caméra joueur " .. player)
    if camera then
        local view = entity.get(camera, "Transform3d")
        -- Un peu devant le visage : le joueur ne voit pas son propre corps.
        view.translation = { eye[1] - math.sin(yaw) * 0.4, eye[2], eye[3] - math.cos(yaw) * 0.4 }
        view.rotation = { d.pitch, d.yaw, 0 }
        entity.set(camera, "Transform3d", view)
        local lens = entity.get(camera, "Camera3d")
        local zoom = input.motion("zoom_in", "zoom_out", player)
        if zoom ~= 0 then
            lens.fov = math.clamp(lens.fov + math.clamp(zoom, -1, 1) * 5, 25, 75)
            entity.set(camera, "Camera3d", lens)
        end
    end
    local info = named("Infos joueur " .. player)
    if info then
        local label = entity.get(info, "UiLabel")
        local text = if alive
            then string.format("Joueur %d   vie %d   points %d", player, d.lives, d.score)
            else string.format("Joueur %d   touché !   points %d", player, d.score)
        if label.text ~= text then
            label.text = text
            entity.set(info, "UiLabel", label)
        end
    end
end
