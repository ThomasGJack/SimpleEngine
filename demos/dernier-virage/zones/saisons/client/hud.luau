--!strict
-- La ferme du col chez un joueur : consigne, temps, score, lueur des lanternes, gerbes et
-- sons de chaque geste. Rien n'est décidé ici.

local function label(role: string): number
    for _, id in world.query("UiLabel") do
        if entity.get(id, "UiLabel").role == role then
            return id
        end
    end
    return entity.create({ UiLabel = { text = "", role = role, visible = false } })
end

local function write(role: string, position: { number }, size: number, text: string, anchor: string?, color: { number }?)
    entity.set(label(role), "UiLabel", {
        text = text,
        role = role,
        position = position,
        size = size,
        visible = text ~= "",
        rich = true,
        anchor = anchor or "top_left",
        color = color or { 1, 1, 1, 1 },
    })
end

local function memory(): number
    for _, id in world.query("Name", "Data") do
        if entity.get(id, "Name") == "saisons/memoire" then
            return id
        end
    end
    return entity.create({ Name = "saisons/memoire", Data = { inside = false } })
end

function on_start()
    net.on("saisons/hud", "hud")
    net.on("saisons/effet", "effet")
end

function on_tick()
    -- Les lampes ne voyagent pas sur le réseau : chaque joueur allume les siennes.
    if world.tick() % 40 == 0 then
        -- Fortes la nuit, simples veilleuses le jour.
        local power = 2
        for _, sky in world.query("Environment") do
            local sun = math.cos((entity.get(sky, "Environment").time_of_day - 12) * math.pi / 12)
            power = 2 + 26 * math.clamp((0.25 - sun) * 2.5, 0, 1)
        end
        local lit = {}
        for _, lamp in world.query("PointLight", "Data") do
            local post = entity.get(lamp, "Data").lantern
            if post then
                lit[post] = true
                if math.abs(entity.get(lamp, "PointLight").intensity - power) > 0.3 then
                    entity.patch(lamp, "PointLight", { intensity = power })
                end
            end
        end
        for _, post in world.query("Name", "Transform3d", "Model3d") do
            if string.sub(entity.get(post, "Name"), 1, 17) == "saisons/lanterne_" and not lit[post] then
                local t = entity.get(post, "Transform3d")
                local yaw = math.rad(t.rotation[2])
                local p = t.translation
                entity.create({
                    Data = { lantern = post },
                    Transform3d = { translation = { p[1] - 0.45 * math.sin(yaw), p[2] + 1.85, p[3] - 0.45 * math.cos(yaw) } },
                    PointLight = { color = { 1, 0.62, 0.28 }, intensity = power, range = 17, shadows = false },
                })
            end
        end
    end
end

local GOLD: { number } = { 1, 0.86, 0.45, 1 }

function hud(data: any)
    entity.patch(memory(), "Data", { inside = data.visible })
    if not data.visible then
        for _, role in { "titre", "score", "geste", "mot" } do
            write("saisons/" .. role, { 24, 24 }, 22, "")
        end
        return
    end
    local winter = data.mode == "hiver"
    local title = if winter
        then "[b]LA FERME DU COL, L'HIVER[/b]\nSonne la cloche (E) : 2 minutes pour nourrir les bêtes"
        else "[b]LA FERME DU COL[/b]\nSonne la cloche (E) : 2 minutes pour sauver la récolte"
    if data.phase == "manche" then
        title = `[b]{data.time} s[/b]   {data.score} points\n`
            .. (
                if winter
                    then "Foin de la grange aux mangeoires, bois de la mare à la grange"
                    else "Goutte bleue : arrose    Fruit doré : récolte, puis à la grange"
            )
    elseif data.phase == "pause" then
        title = `[b]Terminé : {data.score} points[/b]\n`
            .. (if data.record then "Nouveau record !" else `Record {data.best}.`)
            .. ` On recommence dans {data.time} s`
    end
    write("saisons/titre", { 24, 24 }, 22, title)
    local lines = {}
    if data.phase == "manche" and winter then
        table.insert(lines, `Foin : {data.hay} / 2    Bois : {data.wood} / 2`)
    elseif data.phase == "manche" then
        table.insert(lines, `Eau : {data.water} / 3    Panier : {data.load} / 2 ({data.value} kg)`)
    end
    for i, player in data.ranking do
        if i <= 6 then
            table.insert(lines, `{i}. {player.name} : {player.score}`)
        end
    end
    write("saisons/score", { 24, 92 }, 18, table.concat(lines, "\n"))
    write("saisons/geste", { 0, 215 }, 22, data.hint, "center")
    local word = data.note
    if data.alert ~= "" then
        word = `[b]{data.alert}[/b]` .. (if data.fear > 0 then `  {math.floor(data.fear * 100)} %` else "")
    end
    write("saisons/mot", { 0, -205 }, 24, word, "center", if data.alert ~= "" then { 1, 0.5, 0.35, 1 } else GOLD)
end

type Burst = { sound: string?, count: number, up: number, spread: number, size: number, color: { number }, fall: number, radius: number }
local BURSTS: { [string]: Burst } = {
    eau = { sound = "eau", count = 50, up = 2.6, spread = 40, size = 0.07, color = { 0.45, 0.75, 1 }, fall = -9, radius = 0.4 },
    arroser = { sound = "arroser", count = 260, up = 0.8, spread = 120, size = 0.06, color = { 0.4, 0.72, 1 }, fall = -7, radius = 2.1 },
    recolte = { sound = "recolte", count = 90, up = 3.4, spread = 50, size = 0.11, color = { 0.5, 0.85, 0.2 }, fall = -8, radius = 1.8 },
    mur = { sound = "mur", count = 60, up = 1.2, spread = 70, size = 0.08, color = { 1, 0.8, 0.25 }, fall = 0.4, radius = 1.8 },
    points = { sound = "points", count = 80, up = 3.6, spread = 45, size = 0.09, color = { 1, 0.78, 0.2 }, fall = -6, radius = 0.4 },
    bravo = { sound = "points", count = 160, up = 5, spread = 60, size = 0.12, color = { 1, 0.78, 0.2 }, fall = -5, radius = 1.5 },
    miam = { sound = "miam", count = 16, up = 1.6, spread = 60, size = 0.07, color = { 0.4, 0.62, 0.15 }, fall = -7, radius = 0.3 },
    sec = { sound = nil, count = 70, up = 0.8, spread = 80, size = 0.14, color = { 0.55, 0.42, 0.25 }, fall = 0, radius = 2 },
    foin = { sound = "recolte", count = 70, up = 2.2, spread = 60, size = 0.08, color = { 0.95, 0.74, 0.3 }, fall = -5, radius = 0.6 },
    bois = { sound = "bois", count = 40, up = 1.8, spread = 60, size = 0.08, color = { 0.85, 0.93, 1 }, fall = -6, radius = 0.4 },
    alerte = { sound = "alerte", count = 0, up = 1, spread = 10, size = 0.1, color = { 1, 0.2, 0.1 }, fall = 0, radius = 1 },
    cloche = { sound = "cloche", count = 30, up = 1.4, spread = 90, size = 0.06, color = { 1, 0.8, 0.35 }, fall = 0, radius = 0.3 },
    fin = { sound = "cloche", count = 200, up = 6, spread = 50, size = 0.12, color = { 1, 0.75, 0.25 }, fall = -5, radius = 0.4 },
}

function effet(data: any)
    local burst = BURSTS[data.kind]
    if burst == nil or not entity.get(memory(), "Data").inside then
        return
    end
    if burst.sound then
        audio.play("effects", "audio/saisons/" .. burst.sound .. ".ogg")
    end
    if burst.count == 0 then
        return
    end
    local c = burst.color
    local id = entity.create({
        Name = "saisons/gerbe",
        Transform3d = { translation = { data.x, data.y, data.z } },
        ParticleEmitter = {
            max_particles = burst.count,
            rate = 0,
            burst = burst.count,
            lifetime = { 0.5, 1.1 },
            speed = { burst.up * 0.5, burst.up },
            direction = { 0, 1, 0 },
            spread = burst.spread,
            gravity = { 0, burst.fall, 0 },
            radius = burst.radius,
            size = { burst.size, burst.size * 0.5 },
            color_start = { c[1], c[2], c[3], 1 },
            color_end = { c[1], c[2], c[3], 0 },
            lit = false,
        },
    })
    timer.after(1.6, "eteindre", id)
end

function eteindre(id: number)
    if entity.exists(id) then
        entity.delete(id)
    end
end
