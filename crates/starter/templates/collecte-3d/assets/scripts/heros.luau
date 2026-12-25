--!strict
-- Le héros en 3D : il marche, il saute, et la caméra le suit.
--
-- Ses réglages sont dans deux composants (panneau Inspecteur) :
--   « Data »                    speed : vitesse, en mètres par seconde
--                               start : point de départ [x, y, z]
--   « Déplacement du personnage » (CharacterController) : taille, saut, pente, et façon de
--                               bouger. motion = "nervous" obéit tout de suite aux touches ;
--                               motion = "realistic" prend de l'élan et ralentit avant de tourner.
--
-- Le moteur s'occupe du reste : murs, caisses poussées, escaliers, saut et chute. Le composant
-- « Marche réaliste » (Stride) pose les pieds au sol et choisit entre la marche et la course.

local CAMERA_OFFSET: { number } = { 0, 6, 10 } -- place de la caméra par rapport au héros

function on_tick(self: number, dt: number)
    local settings = entity.get(self, "Data")
    local transform = entity.get(self, "Transform3d")
    local controller = entity.get(self, "CharacterController")
    local p = transform.translation

    -- Tombé de l'île, ou partie relancée : retour au départ.
    if p[2] < -8 or settings.respawn then
        transform.translation = settings.start
        controller.input.wish = { 0, 0, 0 }
        settings.respawn = false
        entity.set(self, "Data", settings)
        entity.set(self, "Transform3d", transform)
        entity.set(self, "CharacterController", controller)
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

    controller.input.wish = { x * settings.speed, 0, z * settings.speed }
    controller.input.jump = input.just_pressed("jump")
    if controller.input.jump and controller.state.grounded then
        audio.play("effects", "audio/saut.ogg")
    end
    entity.set(self, "CharacterController", controller)

    -- La caméra reste derrière le héros et le regarde.
    local camera = world.find("camera")
    if camera ~= nil then
        local view = entity.get(camera, "Transform3d")
        view.translation = {
            p[1] + CAMERA_OFFSET[1],
            p[2] + 0.9 + CAMERA_OFFSET[2],
            p[3] + CAMERA_OFFSET[3],
        }
        entity.set(camera, "Transform3d", view)
        local lens = entity.get(camera, "Camera3d")
        lens.target = { p[1], p[2] + 0.9, p[3] }
        entity.set(camera, "Camera3d", lens)
    end
end
