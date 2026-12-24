--!strict
-- Affichage du barrage chez un joueur : consigne, temps et état des quatre maisons.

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
    net.on("eau/hud", "hud")
end

function hud(data: any)
    if not data.visible then
        write("eau/titre", { 24, 24 }, 22, "")
        write("eau/maisons", { 24, 92 }, 18, "")
        return
    end
    local title = "[b]LE BARRAGE[/b]\nTire le levier rouge (E) pour donner l'alarme"
    if data.phase == "alarme" then
        title = `[b]{data.time} s[/b] avant que le barrage cède\nE : prendre un sac, le lâcher devant une porte`
    elseif data.phase == "crue" then
        title = `[b]Le barrage a cédé ![/b]\n{data.dry} maisons sèches, encore {data.time} s`
    elseif data.phase == "bilan" then
        title = `[b]{data.dry} maisons sauvées sur 4[/b]\nRecord {data.best}. Le barrage est rebâti dans {data.time} s`
    elseif data.phase == "remise" then
        title = "[b]LE BARRAGE[/b]\nTout est remis en place"
    end
    write("eau/titre", { 24, 24 }, 22, title)
    local lines = {}
    for _, house in data.houses do
        local state = `{house.bags} / 4 sacs`
        if data.phase == "crue" or data.phase == "bilan" then
            state = if house.saved then "au sec" else `{house.cm} cm d'eau`
        end
        table.insert(lines, `Maison {house.name} : {state}`)
    end
    write("eau/maisons", { 24, 92 }, 18, table.concat(lines, "\n"))
end
