--!strict
-- Ressource officielle « survie » (phase 50).
--
-- Consommables, ressources récoltables, cultures et créatures : data/survie.json.
-- Les règles (faim, soif, santé, cycle jour/nuit, repousse, pousse, chasse) sont dans le
-- moteur : ce script ne garde aucun état et peut être rechargé à tout moment.
--
-- Une entité qui porte {"Data": {"survival_node": "arbre"}} devient une ressource
-- récoltable au démarrage ; {"Data": {"survival_spawner": "lapin"}} devient un terrier.
-- Toute entité avec un composant Player reçoit des besoins vitaux.

function on_start()
    data.load({ path = "survie/data/survie.json" })
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        local t = entity.get(id, "Transform")
        local x = if t then t.translation[1] else 0
        local y = if t then t.translation[2] else 0
        if d.survival_node ~= nil and entity.get(id, "ResourceNode") == nil then
            entity.set(id, "ResourceNode", { kind = d.survival_node, charges = 1 })
        elseif d.survival_spawner ~= nil and entity.get(id, "CreatureSpawner") == nil then
            survival.place({ what = "spawner", kind = d.survival_spawner, x = x, y = y })
        end
    end
    local t = survival.time({})
    log.info(string.format("survie : prête, jour %d, %.1f h", t.day, t.hour))
end
