--!strict
-- Affichage de la soufflerie chez un joueur : équipe, consigne, temps, score et classement.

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
    net.on("vetements/hud", "hud")
    net.on("vetements/son", "sound")
end

-- Le serveur n'envoie pas les lampes : chaque joueur allume ici celles de la zone.
local LAMPS: { [string]: any } = {
    but_rouge = { color = { 1, 0.45, 0.3 }, intensity = 24, range = 15 },
    but_bleu = { color = { 0.4, 0.6, 1 }, intensity = 24, range = 15 },
    entree = { color = { 1, 0.78, 0.5 }, intensity = 26, range = 16 },
    jardin = { color = { 1, 0.78, 0.5 }, intensity = 14, range = 12 },
    podium = { color = { 1, 0.85, 0.7 }, intensity = 20, range = 11 },
    terrain = { color = { 1, 0.78, 0.5 }, intensity = 60, range = 28 },
}

function on_tick(dt: number)
    if world.tick() % 40 ~= 0 then
        return
    end
    for _, id in world.query("Name", "Transform3d") do
        local kind = string.match(entity.get(id, "Name"), "^vetements/lampe_(%a+_?%a*)")
        local lamp = if kind then LAMPS[kind] or LAMPS[string.match(kind, "^%a+") or ""] else nil
        if lamp and entity.get(id, "PointLight") == nil then
            entity.set(id, "PointLight", { color = lamp.color, intensity = lamp.intensity, range = lamp.range, shadows = false })
        end
    end
end

function sound(data: any)
    audio.play("effects", data.sound)
end

local function side(team: string): (string, string)
    if team == "bleu" then
        return "BLEU", "rouge"
    end
    return "ROUGE", "bleu"
end

function hud(data: any)
    if not data.visible then
        write("vetements/titre", { 24, 24 }, 22, "")
        write("vetements/score", { 24, 102 }, 18, "")
        return
    end
    local mine, other = side(data.team)
    local title = `[b]LA SOUFFLERIE[/b]\nActionne un levier du terrain (E) pour commencer`
    if data.phase == "manche" then
        local order = if data.storm then "Tornade ! Les ballons s'envolent" else `Souffle les ballons dans le but {other}. E : ventilateur`
        title = `[b]{data.time} s[/b]   Rouges {data.red} - {data.blue} Bleus\n{order}`
    elseif data.phase == "pause" then
        local winner = if data.red == data.blue then "Égalité" elseif data.red > data.blue then "Les rouges gagnent" else "Les bleus gagnent"
        title = `[b]{winner} : {data.red} - {data.blue}[/b]\nRecord {data.best}. Nouvelle manche dans {data.time} s`
    end
    write("vetements/titre", { 24, 24 }, 22, title)
    local lines = { `Ton équipe : {mine}` }
    if data.machine then
        table.insert(lines, "L'autre équipe est tenue par la machine")
    end
    if data.podium > 0 then
        table.insert(lines, `Vent du défilé : {data.podium} m/s`)
    end
    for i, player in data.ranking do
        if i <= 6 then
            table.insert(lines, `{i}. {player.name} : {player.score}`)
        end
    end
    write("vetements/score", { 24, 102 }, 18, table.concat(lines, "\n"))
end
