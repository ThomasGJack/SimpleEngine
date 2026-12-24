--!strict
-- Affichage du village chez un joueur : consigne, temps, signalement, contrôle et classement.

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
    net.on("foule/hud", "hud")
end

function hud(data: any)
    if not data.visible then
        write("foule/titre", { 24, 24 }, 22, "")
        write("foule/score", { 24, 96 }, 18, "")
        write("foule/message", { 24, 230 }, 20, "")
        return
    end
    local title = "[b]LE VOLEUR DU MARCHÉ[/b]\nSonne la cloche (E) pour commencer"
    if data.phase == "manche" then
        title = `[b]{data.time} s[/b]   Voleurs arrêtés : {data.caught}\nReste collé au suspect pour l'arrêter`
    elseif data.phase == "pause" then
        title = `[b]Terminé : {data.caught} voleur(s) arrêté(s)[/b]\nRecord {data.best}. Nouvelle manche dans {data.time} s`
    end
    write("foule/titre", { 24, 24 }, 22, title)
    local lines = {}
    if data.phase == "manche" then
        local clues = if #data.clues > 0 then table.concat(data.clues, ", ") else "inconnu, va voir les marchands"
        table.insert(lines, `Signalement : [b]{clues}[/b]`)
    end
    for i, player in data.ranking do
        if i <= 6 then
            table.insert(lines, `{i}. {player.name} : {player.score}`)
        end
    end
    write("foule/score", { 24, 96 }, 18, table.concat(lines, "\n"))
    local message = data.message
    if data.frisk >= 0 and data.phase == "manche" then
        local done = math.floor(data.frisk * 10)
        message = `Contrôle {string.rep("|", done)}{string.rep(".", 10 - done)}`
    end
    write("foule/message", { 24, 230 }, 20, message)
end
