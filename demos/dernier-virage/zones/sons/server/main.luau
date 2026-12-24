--!strict
-- À l'oreille : un téléphone sonne dans une des quatorze cachettes, il faut l'ouvrir (E) avant les
-- autres. Une cachette vide coûte des points. Chaque trouvaille fait sonner une autre cachette.
-- À l'entrée, quatre leviers lâchent des barres d'acier, de chêne, de verre et de granite : le
-- moteur calcule leur note d'après leur matière et leur taille.
--
-- Tout l'état est dans les composants « Data » : la manche dans « sons/regles », le score d'un
-- joueur dans le joueur, le délai d'une trappe ou d'une barre dans la trappe ou la barre. Les
-- positions viennent des entités elles-mêmes : la zone peut être déplacée ou tournée.

local ROUND: number = 120 -- durée d'une manche (s)
local BREAK: number = 10 -- pause avant la manche suivante (s)
local FOUND: number = 10 -- points d'une trouvaille
local WRONG: number = 2 -- points perdus pour une cachette vide
local HUSH: number = 1.5 -- silence entre deux sonneries (s)
local SHOWN: number = 2.5 -- le téléphone trouvé reste visible ce temps (s)
local CLOSE: number = 2 -- une trappe se referme après ce temps (s)
local FAR: number = 9 -- distance minimale entre deux cachettes de suite (m)
local RADIUS: number = 38 -- la zone s'affiche dans ce rayon (m)
local SPOTS: number = 14
local RACKS: number = 4
local BARS: number = 6
local BEAT: number = 0.25 -- entre deux barres lâchées (s)
local REST: number = 6 -- les barres remontent après ce temps (s)

-- Numéros déjà trouvés, pour ne pas parcourir la scène à chaque tick. Une simple mémoire de
-- recherche, refaite toutes les dix secondes et après un rechargement. Un nom absent n'est cherché
-- de nouveau qu'une fois par seconde.
local known: { [string]: number } = {}
local next_search: number = 0

local function find(name: string): number?
    local id = known[name]
    if id and entity.exists(id) then
        return id
    end
    if world.tick() < next_search then
        return nil
    end
    next_search = world.tick() + 20
    for _, other in world.query("Name", "Transform3d") do
        known[entity.get(other, "Name")] = other
    end
    return known[name]
end

local function distance(a: { number }, b: { number }): number
    return math.sqrt((a[1] - b[1]) ^ 2 + (a[3] - b[3]) ^ 2)
end

-- Joueurs dans le disque de la zone. Une « Zone » du moteur suivrait aussi les quatre cents objets
-- du décor, inutiles ici.
local function players_inside(rules: number): { number }
    local center = entity.get(rules, "Transform3d").translation
    local list = {}
    for _, player in net.players() do
        local id = player.entity
        if entity.exists(id) then
            local t = entity.get(id, "Transform3d")
            if t and distance(t.translation, center) < RADIUS then
                table.insert(list, id)
            end
        end
    end
    return list
end

local function nearest_player(rules: number, at: { number }): number?
    local best, best_d = nil, 3.0
    for _, id in players_inside(rules) do
        local d = distance(entity.get(id, "Transform3d").translation, at)
        if d < best_d then
            best, best_d = id, d
        end
    end
    return best
end

local function spot_place(index: number): { number }?
    local id = find("sons/cachette_" .. index)
    return if id then entity.get(id, "Transform3d").translation else nil
end

-- Une autre cachette, assez loin de la dernière pour qu'il faille tendre l'oreille.
local function pick(last: number): number
    local from = if last > 0 then spot_place(last) else nil
    local choices = {}
    for index = 1, SPOTS do
        local place = spot_place(index)
        if index ~= last and place and (from == nil or distance(from, place) >= FAR) then
            table.insert(choices, index)
        end
    end
    return if #choices > 0 then choices[math.random(1, #choices)] else 1
end

local function add_points(player: number, points: number)
    local data = entity.get(player, "Data") or {}
    entity.patch(player, "Data", { sons = math.max(0, (data.sons or 0) + points) })
end

-- Le levier « name » vient-il d'être tiré ? Il se relève tout seul.
local function pulled(name: string): number?
    local id = find(name)
    if id and entity.get(id, "NavDoor").latched then
        entity.patch(id, "NavDoor", { latched = false })
        return id
    end
    return nil
end

local function show(rules: number)
    local state = entity.get(rules, "Data")
    local inside = players_inside(rules)
    local ranking = {}
    for _, id in inside do
        local data = entity.get(id, "Data") or {}
        table.insert(ranking, { name = entity.get(id, "Player").name, score = data.sons or 0 })
    end
    table.sort(ranking, function(a, b)
        return a.score > b.score
    end)
    local place = if state.phase == "manche" and state.source > 0 then spot_place(state.source) else nil
    for _, id in inside do
        local data = entity.get(id, "Data") or {}
        net.send(id, "sons/hud", {
            visible = true,
            me = net.id(id),
            phase = state.phase,
            time = math.ceil(state.time),
            score = data.sons or 0,
            help = data.sons_aide == true,
            found = state.found,
            best = state.best,
            best_name = state.best_name,
            ranking = ranking,
            ring = if place then { place[1], place[2] + 0.6, place[3] } else nil,
        })
    end
end

local function start_round(rules: number)
    entity.patch(rules, "Data", { phase = "manche", time = ROUND, found = 0, source = pick(0), last = 0, hush = 0 })
    for _, id in players_inside(rules) do
        entity.patch(id, "Data", { sons = 0 })
    end
    show(rules)
end

-- Le téléphone apparaît dans la cachette ouverte.
local function reveal(rules: number, index: number)
    local id = find("sons/cachette_" .. index)
    if id == nil then
        return
    end
    local t = entity.get(id, "Transform3d")
    local turn = if t.rotation then t.rotation[2] else 0
    local phone = entity.create({
        Name = "sons/telephone",
        Transform3d = {
            translation = { t.translation[1], t.translation[2] + 0.5, t.translation[3] },
            rotation = { 0, turn + 180, 0 },
            scale = { 2.2, 2.2, 2.2 },
        },
        Model3d = { model = "models/sons/telephone.glb" },
        Data = { life = SHOWN },
    })
    entity.patch(rules, "Data", { phone = phone })
end

local function opened(rules: number, index: number, place: { number })
    local state = entity.get(rules, "Data")
    if state.phase ~= "manche" or state.source == 0 then
        return
    end
    local player = nearest_player(rules, place)
    if player == nil then
        return
    end
    if index == state.source then
        add_points(player, FOUND)
        reveal(rules, index)
        entity.patch(rules, "Data", { source = 0, last = index, hush = HUSH, found = state.found + 1 })
        for _, id in players_inside(rules) do
            net.send(id, "sons/note", { good = id == player, name = entity.get(player, "Player").name, points = FOUND })
        end
    else
        add_points(player, -WRONG)
        net.send(player, "sons/note", { empty = true, points = WRONG })
    end
    show(rules)
end

-- Une trappe sur deux à chaque passage : 0,2 s de retard au plus, deux fois moins de calcul.
local function trapdoors(rules: number, dt: number)
    for index = 1 + (world.tick() // 2) % 2, SPOTS, 2 do
        local id = find("sons/trappe_" .. index)
        if id then
            local latched = entity.get(id, "NavDoor").latched
            local data = entity.get(id, "Data") or {}
            local wait = data.wait or 0
            if latched and wait == 0 then
                entity.patch(id, "Data", { wait = CLOSE })
                opened(rules, index, entity.get(id, "Transform3d").translation)
            elseif wait > 0 then
                wait = math.max(0, wait - dt)
                entity.patch(id, "Data", { wait = wait })
                if wait == 0 and latched then
                    entity.patch(id, "NavDoor", { latched = false })
                end
            end
        end
    end
end

-- Un râtelier lâche ses barres l'une après l'autre, puis les raccroche.
local function orchestra(dt: number)
    for rack = 1, RACKS do
        local lever = find("sons/levier_" .. rack)
        if lever then
            local before = (entity.get(lever, "Data") or {}).time or 0
            if pulled("sons/levier_" .. rack) and before == 0 then
                before = REST
                entity.patch(lever, "Data", { time = REST })
            elseif before > 0 then
                local now = math.max(0, before - dt)
                entity.patch(lever, "Data", { time = now })
                for bar = 1, BARS do
                    local id = find(`sons/barre_{rack}_{bar}`)
                    local due = REST - bar * BEAT
                    if id and before > due and now <= due then
                        entity.patch(id, "Data", { home = entity.get(id, "Transform3d") })
                        entity.patch(id, "RigidBody3d", { kind = "dynamic" })
                        -- Un peu de travers : un bout touche avant l'autre.
                        physics.set_velocity(id, { 0, -0.5, 0.15 })
                    elseif id and now == 0 then
                        local home = entity.get(id, "Data").home
                        if home then
                            entity.patch(id, "RigidBody3d", { kind = "kinematic", velocity = { 0, 0, 0 }, angular_velocity = { 0, 0, 0 } })
                            entity.set(id, "Transform3d", home)
                        end
                    end
                end
            end
        end
    end
end

-- Éteint le son et l'affichage de ceux qui viennent de sortir.
local function farewell(rules: number)
    local inside = {}
    for _, id in players_inside(rules) do
        inside[id] = true
    end
    for _, player in net.players() do
        local id = player.entity
        local data = if entity.exists(id) then entity.get(id, "Data") or {} else {}
        if inside[id] and not data.sons_ici then
            entity.patch(id, "Data", { sons_ici = true, sons = 0 })
        elseif data.sons_ici and not inside[id] then
            entity.patch(id, "Data", { sons_ici = false })
            net.send(id, "sons/hud", { visible = false })
        end
    end
end

function on_tick(tick_dt: number)
    if world.tick() % 200 == 0 then
        known = {}
    end
    -- Dix fois par seconde suffisent pour des leviers et des trappes.
    if world.tick() % 2 == 1 then
        return
    end
    local dt = tick_dt * 2
    local rules = find("sons/regles")
    if rules == nil then
        return
    end
    orchestra(dt)
    trapdoors(rules, dt * 2)
    local phone = entity.get(rules, "Data").phone or 0
    if phone > 0 then
        local life = if entity.exists(phone) then (entity.get(phone, "Data") or {}).life else nil
        if life and life > dt then
            entity.patch(phone, "Data", { life = life - dt })
        else
            if life then
                entity.delete(phone)
            end
            entity.patch(rules, "Data", { phone = 0 })
        end
    end
    local help = pulled("sons/levier_aide")
    if help then
        local player = nearest_player(rules, entity.get(help, "Transform3d").translation)
        if player then
            local data = entity.get(player, "Data") or {}
            entity.patch(player, "Data", { sons_aide = not data.sons_aide })
            show(rules)
        end
    end
    local start = pulled("sons/levier_depart")
    local state = entity.get(rules, "Data")
    if state.phase == "attente" then
        if start then
            start_round(rules)
        end
    else
        local time = math.max(0, state.time - dt)
        local hush = math.max(0, (state.hush or 0) - dt)
        entity.patch(rules, "Data", { time = time, hush = hush })
        if state.phase == "manche" and state.source == 0 and hush == 0 then
            entity.patch(rules, "Data", { source = pick(state.last or 0) })
            show(rules)
        end
        if time == 0 and state.phase == "manche" then
            local best, name = state.best, state.best_name
            for _, id in players_inside(rules) do
                local score = (entity.get(id, "Data") or {}).sons or 0
                if score > best then
                    best, name = score, entity.get(id, "Player").name
                end
            end
            entity.patch(rules, "Data", { phase = "pause", time = BREAK, source = 0, best = best, best_name = name })
            show(rules)
        elseif time == 0 then
            entity.patch(rules, "Data", { phase = "attente" })
            show(rules)
        end
    end
    if world.tick() % 10 == 0 then
        farewell(rules)
        show(rules)
    end
end
