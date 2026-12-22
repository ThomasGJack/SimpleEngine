--!strict
-- Ressource officielle « mmo » (phase 53).
--
-- Classes, monstres et donjons : data/mmo.json. Les règles (groupes, instances, menace,
-- butin, hôtel des ventes) sont dans le moteur : ce script ne garde aucun état.
--
-- Une entité {"Data": {"mmo_class": "tank"}} reçoit sa classe au démarrage.

function on_start()
    data.load({ path = "mmo/data/mmo.json" })
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.mmo_class ~= nil and entity.get(id, "Combatant") == nil then
            mmo.set_class({ entity = id, class = d.mmo_class })
        end
    end
    log.info("mmo : prêt")
end
