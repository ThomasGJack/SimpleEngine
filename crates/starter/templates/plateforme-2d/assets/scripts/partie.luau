--!strict
-- La partie : compte les pièces, affiche le score et relance le jeu avec la touche R.
-- Le score est rangé dans le composant « Data » de cette entité, jamais dans le script.

local function restart()
    for _, id in world.query("Data") do
        local data = entity.get(id, "Data")
        if data.taken ~= nil then
            data.taken = false
            entity.set(id, "Data", data)
            local sprite = entity.get(id, "Sprite")
            sprite.color = { 1, 1, 1, 1 }
            entity.set(id, "Sprite", sprite)
        elseif data.start ~= nil then
            local transform = entity.get(id, "Transform")
            transform.translation = data.start
            entity.set(id, "Transform", transform)
        end
    end
end

function on_tick(self: number, dt: number)
    local data = entity.get(self, "Data")

    if input.just_pressed("restart") then
        restart()
        data.won = false
    end

    local coins, total = 0, 0
    for _, id in world.query("Data", "Sprite") do
        local taken = entity.get(id, "Data").taken
        if taken ~= nil then
            total += 1
            if taken then
                coins += 1
            end
        end
    end
    data.coins = coins
    data.total = total
    entity.set(self, "Data", data)

    local text = "Pièces : " .. coins .. " / " .. total
    if data.won then
        text = "Gagné ! Appuie sur R pour rejouer"
    elseif coins == total then
        text = text .. ". Rejoins le drapeau !"
    end
    local label = entity.get(self, "UiLabel")
    if label.text ~= text then
        label.text = text
        entity.set(self, "UiLabel", label)
    end
end
