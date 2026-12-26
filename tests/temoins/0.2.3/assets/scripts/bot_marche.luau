--!strict
-- Phase 18 : un bot 3D marche en rond autour de son point de départ.
-- Tout l'état (position, orientation, animation) vit dans l'ECS : recharger ce script
-- ne fait rien perdre.

local SPEED: number = 1.4 -- m/s (vitesse de marche)

function on_tick(self: number, dt: number)
    local t = entity.get(self, "Transform3d")
    local radius = 2 + (self % 5)
    local cx = ((self % 20) - 9.5) * 5
    local cz = (math.floor(self / 20) - 5) * 5
    local a = self * 0.7 + world.tick() * dt * SPEED / radius
    t.translation = { cx + math.cos(a) * radius, t.translation[2], cz + math.sin(a) * radius }
    -- Avant du modèle = −Z : on l'oriente selon la tangente au cercle.
    t.rotation = { 0, math.deg(math.atan2(math.sin(a), -math.cos(a))), 0 }
    entity.set(self, "Transform3d", t)
end
