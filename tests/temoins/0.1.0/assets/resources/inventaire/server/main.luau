--!strict
-- Ressource officielle « inventaire » (phase 48).
--
-- Les objets, recettes et modèles de boutiques sont dans data/objets.json (chargé au
-- démarrage du moteur, rechargé ici à chaque « restart inventaire »). Les règles
-- (inventaires, échanges atomiques, fabrication, prix dynamiques, grand livre) sont dans
-- le moteur : ce script ne garde aucun état.
--
-- Une entité qui porte {"Data": {"shop_template": "bazar"}} ouvre la boutique
-- correspondante au démarrage de la ressource.

function on_start()
    local loaded = data.load({ path = "inventaire/data/objets.json" })
    log.info("inventaire : " .. tostring(loaded.items) .. " objets, " .. tostring(loaded.recipes) .. " recettes")
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.shop_template ~= nil and entity.get(id, "Shop") == nil then
            if entity.get(id, "Inventory") == nil then
                inventory.open({ entity = id, capacity = 10 })
            end
            shop.open({ entity = id, template = d.shop_template })
        end
    end
end
