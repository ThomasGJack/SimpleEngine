--!strict
-- Affichage de l'incendie chez un joueur : consigne, état du chalet et résultat.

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
    net.on("feu/hud", "hud")
end

function hud(data: any)
    if not data.visible then
        write("feu/titre", { 24, 24 }, 22, "")
        return
    end
    local title = "[b]L'INCENDIE[/b]\nPrends une lance (E) pour donner l'alerte"
    if data.phase == "feu" then
        title = `[b]Chalet : {data.saved} %[/b]   {data.fires} foyer(s)   {data.limit - data.time} s\nLa lance arrose devant toi. Écarte les bouteilles de gaz (E)`
    elseif data.phase == "fini" and data.won then
        title = `[b]Feu éteint : {data.score} points[/b]\nChalet sauvé à {data.saved} %, {data.bottles} bouteille(s) à l'abri. Record {data.best}`
    elseif data.phase == "fini" then
        title = `[b]Le chalet est perdu[/b]\nIl est rebâti dans {data.time} s`
    end
    write("feu/titre", { 24, 24 }, 22, title)
end
