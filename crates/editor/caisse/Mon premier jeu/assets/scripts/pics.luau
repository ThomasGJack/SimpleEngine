--!strict
-- Des pics : le héros qui les touche revient à son point de départ.

function on_tick(self: number, dt: number)
    local here = entity.get(self, "Transform").translation
    for _, id in world.query("Name", "RigidBody", "Data") do
        if entity.get(id, "Name") == "heros" then
            local transform = entity.get(id, "Transform")
            local p = transform.translation
            if math.abs(p[1] - here[1]) < 1.1 and math.abs(p[2] - here[2]) < 0.8 then
                transform.translation = entity.get(id, "Data").start
                entity.set(id, "Transform", transform)
                local body = entity.get(id, "RigidBody")
                body.velocity = { 0, 0 }
                entity.set(id, "RigidBody", body)
                audio.play("effects", "audio/choc.ogg")
            end
        end
    end
end
