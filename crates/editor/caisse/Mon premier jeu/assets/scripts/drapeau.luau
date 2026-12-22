--!strict
-- L'arrivée : la partie est gagnée quand le héros touche le drapeau avec toutes les pièces.

function on_tick(self: number, dt: number)
    local score: number? = nil
    local hero: number? = nil
    for _, id in world.query("Name", "Data") do
        local name = entity.get(id, "Name")
        if name == "score" then
            score = id
        elseif name == "heros" then
            hero = id
        end
    end
    if score == nil or hero == nil then
        return
    end

    local data = entity.get(score, "Data")
    if data.won or data.total == nil or data.coins < data.total then
        return
    end
    local here = entity.get(self, "Transform").translation
    local p = entity.get(hero, "Transform").translation
    if math.abs(p[1] - here[1]) < 0.9 and math.abs(p[2] - here[2]) < 1.5 then
        data.won = true
        entity.set(score, "Data", data)
        audio.play("effects", "audio/victoire.ogg")
    end
end
