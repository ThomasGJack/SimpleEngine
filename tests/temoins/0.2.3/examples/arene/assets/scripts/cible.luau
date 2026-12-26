--!strict
-- Cible qui va et vient ; touchée, elle disparaît un instant.

function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    local t = entity.get(self, "Transform3d")
    d.time += dt
    d.hidden = math.max(0, d.hidden - dt)
    t.translation[1] = d.x + math.sin(d.time * d.speed) * d.range
    t.scale = if d.hidden > 0 then { 0, 0, 0 } else { 1, 1, 0.3 }
    entity.set(self, "Data", d)
    entity.set(self, "Transform3d", t)
end
