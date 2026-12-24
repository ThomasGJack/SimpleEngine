--!strict
-- Affichage du hameau chez un joueur : consigne, maisons éclairées et incidents.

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
    net.on("electricite/hud", "hud")
end

function hud(data: any)
    if not data.visible then
        write("electricite/titre", { 24, 24 }, 22, "")
        return
    end
    if data.phase == "foudroye" then
        write("electricite/choc", { 24, 96 }, 18, "[b]Foudroyé ![/b] Ton touret est tombé par terre.")
        timer.after(4, "calme")
        return
    end
    local title = "[b]LE HAMEAU[/b]\nBascule la manette jaune de la centrale (E)"
    if data.phase == "veille" then
        title = `[b]{data.lit} / {data.total} maisons éclairées[/b]   {data.time} s\n{data.news}`
    elseif data.phase == "fini" then
        title = `[b]L'orage est passé : {data.score} % de lumière[/b]\nRecord {data.best} %`
    end
    write("electricite/titre", { 24, 24 }, 22, title)
end

function calme()
    write("electricite/choc", { 24, 96 }, 18, "")
end
