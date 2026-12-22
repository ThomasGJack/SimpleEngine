--!strict
-- La partie : compte les cristaux, affiche le score et relance le jeu avec la touche R.
-- Le score est rangé dans le composant « Data » de cette entité, jamais dans le script.

function on_tick(self: number, dt: number)
    local data = entity.get(self, "Data")
    local restart = input.just_pressed("restart")

    local crystals, total = 0, 0
    for _, id in world.query("Data") do
        local other = entity.get(id, "Data")
        if other.taken ~= nil then
            total += 1
            if restart and other.taken then
                other.taken = false
                entity.set(id, "Data", other)
            elseif other.taken then
                crystals += 1
            end
        elseif other.start ~= nil and restart then
            other.respawn = true
            entity.set(id, "Data", other)
        end
    end

    if restart then
        data.won = false
    elseif total > 0 and crystals == total and not data.won then
        data.won = true
        audio.play("effects", "audio/victoire.ogg")
    end
    data.crystals = crystals
    entity.set(self, "Data", data)

    local text = "Cristaux : " .. crystals .. " / " .. total
    if data.won then
        text = "Gagné ! Appuie sur R pour rejouer"
    end
    local label = entity.get(self, "UiLabel")
    if label.text ~= text then
        label.text = text
        entity.set(self, "UiLabel", label)
    end
end
