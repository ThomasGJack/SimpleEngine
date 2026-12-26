--!strict
-- Ressource officielle « rp » (phase 51).
--
-- Les règles (propriétés, clés, téléphone, centrale, police, soins) sont dans le moteur ;
-- ce script ne garde aucun état et peut être rechargé à tout moment.
--
-- Une entité qui porte {"Data": {"estate_price": 1500, "estate_name": "Villa"}} devient
-- une propriété à vendre ; toute entité {"Data": {"phone": true}} reçoit un téléphone.

function on_start()
    data.load({ path = "rp/data/rp.json" })
    local props = 0
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.property_price ~= nil and entity.get(id, "Estate") == nil then
            estate.create({ entity = id, price = d.property_price, name = d.property_name })
            props += 1
        end
        if d.phone == true then
            phone.give({ entity = id })
        end
    end
    log.info("rp : " .. tostring(props) .. " propriétés mises en vente")
end
