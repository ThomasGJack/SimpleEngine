--!strict
-- Affichage du port chez un joueur : temps, coffres, direction du plus proche, classement.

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
    net.on("port/hud", "hud")
    net.on("port/message", "message")
end

function message(data: any)
    write("port/message", { 24, 230 }, 18, data.text)
end

function hud(data: any)
    if not data.visible then
        write("port/titre", { 24, 24 }, 22, "")
        write("port/score", { 24, 120 }, 18, "")
        write("port/message", { 24, 230 }, 18, "")
        return
    end
    local title = "[b]LE TRÉSOR ENGLOUTI[/b]\nPrends un bateau au ponton pour commencer"
    if data.phase == "manche" then
        title = `[b]{data.time // 60}:{string.format("%02d", data.time % 60)}[/b]   Coffres {data.saved} / {data.total}\n{data.hint}`
    elseif data.phase == "pause" then
        title = `[b]Terminé : {data.points} points[/b]\nRecord {data.best}. Nouvelle partie dans {data.time} s`
        write("port/message", { 24, 230 }, 18, "")
    end
    write("port/titre", { 24, 24 }, 22, title)
    local lines = {}
    for i, player in data.ranking do
        if i <= 5 then
            table.insert(lines, `{i}. {player.name} : {player.score}`)
        end
    end
    write("port/score", { 24, 120 }, 18, table.concat(lines, "\n"))
end
