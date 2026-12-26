--!strict
-- Ressource officielle « vie » (phase 52) : life sim façon Sims.
--
-- Activités, interactions et humeurs passagères : data/vie.json. Les règles (besoins,
-- humeur, relations, autonomie) sont dans le moteur : ce script ne garde aucun état.
--
-- {"Data": {"life_object": ["dormir"], "capacity": 2}} devient un objet utilisable ;
-- {"Data": {"life_character": true}} devient un personnage autonome.

function on_start()
    data.load({ path = "vie/data/vie.json" })
    local n = 0
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.life_object ~= nil and entity.get(id, "LifeObject") == nil then
            life.make_object({ entity = id, activities = d.life_object, capacity = d.capacity or 1 })
        end
        if d.life_character == true and entity.get(id, "Needs") == nil then
            life.spawn({ entity = id })
            n += 1
        end
    end
    log.info("vie : " .. tostring(n) .. " personnages")
end
