--!strict
-- Affichage de l'atelier gaz chez un joueur : consigne, taux de gaz et résultat.

local function label(role: string): number
    for _, id in world.query("UiLabel") do
        if entity.get(id, "UiLabel").role == role then
            return id
        end
    end
    return entity.create({ UiLabel = { text = "", role = role, visible = false } })
end

local function write(role: string, position: { number }, size: number, text: string)
    entity.set(label(role), "UiLabel", {
        text = text,
        role = role,
        position = position,
        size = size,
        visible = text ~= "",
        rich = true,
    })
end

function on_start()
    net.on("gaz/hud", "hud")
end

function hud(data: any)
    if not data.visible then
        write("gaz/titre", { 24, 24 }, 22, "")
        return
    end
    local title = "[b]L'ATELIER GAZ[/b]\nBascule la manette jaune (E) pour ouvrir le gaz"
    if data.phase == "garde" then
        title = `[b]Gaz : {data.level} % du seuil[/b]   {data.time} s   {data.leaks} fuite(s)\n`
            .. "E : ferme les vannes rouges, lance les ventilateurs bleus"
    elseif data.phase == "gagne" then
        title = `[b]Atelier sauvé, {data.score} s tenues[/b]\nNouvelle garde dans {data.time} s`
    elseif data.phase == "explosion" then
        title = `[b]BOUM ! {data.score} s tenues[/b]   Record {data.best} s\n`
            .. `L'atelier est reconstruit dans {data.time} s`
    end
    write("gaz/titre", { 24, 24 }, 22, title)
end
