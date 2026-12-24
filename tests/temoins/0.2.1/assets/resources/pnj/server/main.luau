--!strict
-- Ressource officielle « pnj » (phase 54).
--
-- Cerveaux, actions et évènements du directeur : data/pnj.json. Les règles (arbres de
-- comportement, utility AI, GOAP, routines, niveau de détail, directeur) sont dans le
-- moteur : ce script ne garde aucun état.
--
-- {"Data": {"npc_brain": "garde"}} devient un PNJ ; {"Data": {"npc_place": "taverne"}} un
-- lieu ; {"Data": {"npc_persona": "…"}} ajoute la mémoire conversationnelle.

function on_start()
    data.load({ path = "pnj/data/pnj.json" })
    local n = 0
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.npc_brain ~= nil and entity.get(id, "Npc") == nil then
            npc.spawn({ entity = id, brain = d.npc_brain, persona = d.npc_persona })
            n += 1
        end
        if d.npc_place ~= nil and entity.get(id, "NpcPlace") == nil then
            entity.set(id, "NpcPlace", { tag = d.npc_place })
        end
    end
    log.info("pnj : " .. tostring(n) .. " PNJ")
end
