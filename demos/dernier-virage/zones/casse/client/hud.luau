--!strict
-- Affichage de la casse chez un joueur : consigne, temps, score et classement.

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
    net.on("casse/hud", "hud")
end

function hud(data: any)
    if not data.visible then
        write("casse/titre", { 24, 24 }, 22, "")
        write("casse/score", { 24, 92 }, 18, "")
        return
    end
    local title = "[b]LA CASSE[/b]\nTire un levier rouge (E) pour commencer"
    if data.phase == "manche" then
        title = `[b]{data.time} s[/b]   {data.score} points\nE : canon    Clic : tirer`
    elseif data.phase == "pause" then
        title = `[b]Terminé : {data.score} points[/b]\nRecord {data.best}. Les cibles reviennent dans {data.time} s`
    end
    write("casse/titre", { 24, 24 }, 22, title)
    local lines = { `Brisé : {data.broken} / {data.total}` }
    for i, player in data.ranking do
        if i <= 6 then
            table.insert(lines, `{i}. {player.name} : {player.score}`)
        end
    end
    write("casse/score", { 24, 92 }, 18, table.concat(lines, "\n"))
end
