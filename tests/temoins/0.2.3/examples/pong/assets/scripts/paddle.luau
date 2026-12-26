--!strict
-- Raquette de Pong : se déplace verticalement avec les touches de son composant Data.
-- Data = { up = "w", down = "s", speed = 9, limit = 3.6 }

function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    local t = entity.get(self, "Transform")
    local dir = 0
    if input.key_down(d.up) then dir += 1 end
    if input.key_down(d.down) then dir -= 1 end
    if dir == 0 then return end
    local y = math.clamp(t.translation[2] + dir * d.speed * dt, -d.limit, d.limit)
    t.translation = { t.translation[1], y }
    entity.set(self, "Transform", t)
end
