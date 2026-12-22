--!strict
-- Le héros en 3D : il marche, il saute, et la caméra le suit.
--
-- Ses réglages sont dans son composant « Data » (panneau Inspecteur) :
--   speed : vitesse de marche, en mètres par seconde
--   jump  : force du saut
--   start : point de départ [x, y, z]
--
-- Le personnage visible est piloté par un corps physique invisible, une capsule créée au
-- lancement : c'est elle qui se cogne aux caisses et tombe des plateformes.

local HALF_HEIGHT: number = 0.9 -- du centre de la capsule aux pieds
local CAMERA_OFFSET: { number } = { 0, 6, 10 } -- place de la caméra par rapport au héros

local function find(name: string): number?
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

local function create_body(position: { number }): number
    return entity.create({
        Name = "corps du heros",
        Transform3d = { translation = { position[1], position[2] + HALF_HEIGHT, position[3] } },
        RigidBody3d = { kind = "dynamic", lock_rotation = true, gravity_scale = 2 },
        Collider3d = {
            shape = { capsule = { half_height = 0.6, radius = 0.3 } },
            friction = 0,
        },
    })
end

-- Hauteur du sol, d'une plateforme ou d'une caisse sous les pieds : vrai s'ils la touchent.
local function on_ground(body: number, p: { number }): boolean
    local feet = p[2] - HALF_HEIGHT
    for _, id in world.query("Collider3d", "Transform3d") do
        local box = entity.get(id, "Collider3d").shape.box
        if id ~= body and box ~= nil then
            local t = entity.get(id, "Transform3d")
            local size = box.half_extents
            local top = t.translation[2] + size[2] * t.scale[2]
            if
                math.abs(p[1] - t.translation[1]) < size[1] * t.scale[1] + 0.25
                and math.abs(p[3] - t.translation[3]) < size[3] * t.scale[3] + 0.25
                and math.abs(feet - top) < 0.15
            then
                return true
            end
        end
    end
    return false
end

function on_tick(self: number, dt: number)
    local settings = entity.get(self, "Data")
    local transform = entity.get(self, "Transform3d")
    local body = find("corps du heros")
    if body == nil then
        create_body(transform.translation)
        return
    end

    local physics = entity.get(body, "RigidBody3d")
    local capsule = entity.get(body, "Transform3d")
    local p = capsule.translation

    -- Tombé de l'île, ou partie relancée : retour au départ.
    if p[2] < -8 or settings.respawn then
        local start = settings.start
        capsule.translation = { start[1], start[2] + HALF_HEIGHT, start[3] }
        transform.translation = start
        physics.velocity = { 0, 0, 0 }
        settings.respawn = false
        entity.set(self, "Data", settings)
        entity.set(self, "Transform3d", transform)
        entity.set(body, "Transform3d", capsule)
        entity.set(body, "RigidBody3d", physics)
        return
    end

    -- Direction demandée au clavier ou à la manette. En 3D, l'avant est vers -Z.
    local x = input.axis("move_left", "move_right")
    local z = input.axis("move_up", "move_down")
    local length = math.sqrt(x * x + z * z)
    if length > 1 then
        x /= length
        z /= length
    end

    local vertical = physics.velocity[2]
    if input.just_pressed("jump") and on_ground(body, p) then
        vertical = settings.jump
        audio.play("effects", "audio/saut.ogg")
    end
    physics.velocity = { x * settings.speed, vertical, z * settings.speed }
    entity.set(body, "RigidBody3d", physics)

    -- Le personnage visible suit la capsule et se tourne vers sa direction.
    transform.translation = { p[1], p[2] - HALF_HEIGHT, p[3] }
    if length > 0.1 then
        transform.rotation = { 0, math.deg(math.atan2(-x, -z)), 0 }
    end
    entity.set(self, "Transform3d", transform)

    -- Animation : « marche » en mouvement, « repos » à l'arrêt.
    local animator = entity.get(self, "Animator")
    local clip = if length > 0.1 then "marche" else "repos"
    if animator.clip ~= clip then
        animator.clip = clip
        entity.set(self, "Animator", animator)
    end

    -- La caméra reste derrière le héros et le regarde.
    local camera = find("camera")
    if camera ~= nil then
        local view = entity.get(camera, "Transform3d")
        view.translation = {
            p[1] + CAMERA_OFFSET[1],
            p[2] + CAMERA_OFFSET[2],
            p[3] + CAMERA_OFFSET[3],
        }
        entity.set(camera, "Transform3d", view)
        local lens = entity.get(camera, "Camera3d")
        lens.target = { p[1], p[2], p[3] }
        entity.set(camera, "Camera3d", lens)
    end
end
