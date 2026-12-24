--!strict
-- À l'oreille, chez un joueur : la sonnerie en relief, l'aide visuelle et l'affichage.
-- Le serveur dit où ça sonne ; ici on pose la source sonore, l'oreille du joueur et la matière des
-- murs, que le serveur n'envoie pas. Le moteur calcule le reste (murs, portes, écho).

local HEAD: number = 1.6 -- hauteur des oreilles (m)
local REAL: { [string]: string } = {
    chene = "wood_oak_white_white",
    verre = "glass",
    acier = "steel",
    brique = "brick",
    beton = "concrete",
    laine = "mineral_wool",
    granite = "granite",
    moquette = "carpet",
    carrelage = "ceramic_tile",
}

-- Écho de chaque salle, parmi les réglages du moteur.
local ECHO: { [string]: string } = {
    chene = "room",
    verre = "bathroom",
    acier = "hall",
    brique = "room",
    laine = "none",
    beton = "cave",
    couloir = "room",
    conteneur = "bathroom",
}

-- Couleur des lampes, que le serveur n'envoie pas non plus.
local LAMP: { [string]: { number } } = {
    chene = { 1, 0.72, 0.42 },
    verre = { 0.55, 0.9, 1 },
    acier = { 1, 0.55, 0.3 },
    brique = { 1, 0.66, 0.4 },
    laine = { 0.8, 0.45, 1 },
    beton = { 0.75, 0.85, 1 },
    couloir = { 1, 0.8, 0.55 },
}

local function named(component: string, name: string): number?
    for _, id in world.query("Name", component) do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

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

-- D'où vient le son, vu à l'écran : la caméra regarde toujours vers −Z.
local function side(from: { number }, to: { number }): string
    local x, z = to[1] - from[1], to[3] - from[3]
    local across = if x > 0 then "à droite" else "à gauche"
    local along = if z < 0 then "en haut" else "en bas"
    if math.abs(x) > 2.4 * math.abs(z) then
        return across
    elseif math.abs(z) > 2.4 * math.abs(x) then
        return along
    end
    return `{along} {across}`
end

local function strength(from: { number }, to: { number }): string
    local d = math.sqrt((to[1] - from[1]) ^ 2 + (to[3] - from[3]) ^ 2)
    return if d < 5 then "tout près" elseif d < 14 then "proche" else "loin"
end

-- Donne leur matière aux murs reçus du serveur : c'est elle qui étouffe le son et fait l'écho.
local function dress()
    for _, id in world.query("Name", "Transform3d") do
        local name = entity.get(id, "Name")
        if string.sub(name, 1, 5) == "sons/" and not entity.get(id, "RealMaterial") then
            local short = string.match(name, "^sons/acou_(%a+)_") or string.match(name, "^sons/sol_(%a+)_")
            if string.match(name, "^sons/porte_") then
                short = "chene"
            end
            if short and REAL[short] then
                entity.set(id, "RealMaterial", { material = REAL[short] })
            end
            local lamp = string.match(name, "^sons/lampe_(%a+)_")
            if lamp and LAMP[lamp] and not entity.get(id, "PointLight") then
                entity.set(id, "PointLight", { color = LAMP[lamp], intensity = 4, range = 9 })
            end
            local room = string.match(name, "^sons/salle_(%a+)_")
            if room and ECHO[room] and not entity.get(id, "ReverbZone") then
                -- La taille est dans l'échelle ; une zone tournée d'un quart de tour échange ses côtés.
                local t = entity.get(id, "Transform3d")
                local quarter = math.abs(math.sin(math.rad(if t.rotation then t.rotation[2] else 0))) > 0.7
                local size = if quarter then { t.scale[3] / t.scale[1], 1, t.scale[1] / t.scale[3] } else { 1, 1, 1 }
                entity.set(id, "ReverbZone", { size = size, preset = ECHO[room] })
            end
        end
    end
end

local function my_place(ear: number): { number }?
    local data = entity.get(ear, "Data")
    local me = if data and data.me then net.entity(data.me) else nil
    return if me then entity.get(me, "Transform3d").translation else nil
end

function on_start()
    net.on("sons/hud", "hud")
    net.on("sons/note", "note")
end

function on_tick(dt: number)
    if world.tick() % 20 == 0 then
        dress()
    end
    local ear = named("AudioListener", "sons/oreille")
    if ear == nil then
        return
    end
    local at = my_place(ear)
    if at then
        entity.set(ear, "Transform3d", { translation = { at[1], at[2] + HEAD, at[3] } })
    end
    local left = entity.get(ear, "Data").note or 0
    if left > 0 then
        entity.patch(ear, "Data", { note = left - dt })
        if left <= dt then
            write("sons/note", { 24, 250 }, 22, "")
        end
    end
end

function note(data: any)
    local text = `[b]{data.name} l'a trouvé.[/b] Il sonne ailleurs !`
    if data.empty then
        text = `[b]Cachette vide : −{data.points}[/b]`
    elseif data.good then
        text = `[b]Trouvé ! +{data.points}[/b]`
    end
    write("sons/note", { 24, 250 }, 22, text)
    local ear = named("AudioListener", "sons/oreille")
    if ear then
        entity.patch(ear, "Data", { note = 2.5 })
    end
end

local function hide()
    for _, name in { "sons/titre", "sons/score", "sons/aide", "sons/note" } do
        write(name, { 24, 24 }, 22, "")
    end
    for component, name in { AudioListener = "sons/oreille", AudioEmitter = "sons/sonnerie" } do
        local id = named(component, name)
        if id then
            entity.delete(id)
        end
    end
end

-- Pose, déplace ou coupe la sonnerie.
local function ring(place: { number }?, at: { number }?)
    local id = named("AudioEmitter", "sons/sonnerie")
    if place == nil then
        if id then
            entity.delete(id)
        end
        return
    end
    if id then
        local old = entity.get(id, "Transform3d").translation
        if old[1] == place[1] and old[3] == place[3] then
            return
        end
        entity.delete(id)
    end
    entity.create({
        Name = "sons/sonnerie",
        Transform3d = { translation = place },
        AudioEmitter = {
            sound = "audio/sons/sonnerie.ogg",
            volume = 1.0,
            min_distance = 3,
            max_distance = 60,
            caption = "Sonnerie de téléphone",
        },
    })
    if at then
        ui.caption(`Un téléphone sonne {side(at, place)}`)
    end
end

function hud(data: any)
    if not data.visible then
        hide()
        return
    end
    local ear = named("AudioListener", "sons/oreille")
    if ear == nil then
        ear = entity.create({ Name = "sons/oreille", AudioListener = { enabled = true }, Transform3d = { translation = { 0, 0, 0 } }, Data = { note = 0 } })
    end
    if ear == nil then
        return
    end
    entity.patch(ear, "Data", { me = data.me })
    local at = my_place(ear)
    ring(data.ring, at)

    local title = "[b]À L'OREILLE[/b]\nTire le levier rouge (E), puis cherche le téléphone qui sonne"
    if data.phase == "manche" then
        title = `[b]{data.time} s[/b]   {data.score} points\nÉcoute, puis ouvre la bonne cachette (E)`
    elseif data.phase == "pause" then
        title = `[b]Terminé : {data.score} points[/b]\nRecord {data.best} ({data.best_name}). Nouvelle manche possible dans {data.time} s`
    end
    write("sons/titre", { 24, 24 }, 22, title)
    local lines = { `Trouvés par tous : {data.found}` }
    for i, player in data.ranking do
        if i <= 6 then
            table.insert(lines, `{i}. {player.name} : {player.score}`)
        end
    end
    write("sons/score", { 24, 92 }, 18, table.concat(lines, "\n"))
    local help = ""
    if data.help then
        help = if data.ring and at then `Sonnerie : {side(at, data.ring)}, {strength(at, data.ring)}` else "Aide visuelle allumée"
    end
    write("sons/aide", { 24, 284 }, 18, help)
end
