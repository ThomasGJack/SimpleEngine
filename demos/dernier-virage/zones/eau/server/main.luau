--!strict
-- Le barrage : le levier rouge (E) donne l'alarme. Les joueurs ont 75 secondes pour porter des sacs
-- de sable devant les portes de quatre maisons, puis le barrage cède. Chaque maison restée sèche
-- compte. Une barque attend sur la retenue.
--
-- L'eau est calculée par le moteur : elle passe entre les sacs mal posés, contourne les maisons et
-- emporte ce qui flotte. Ce script ne fait que casser le mur, ranger les sacs et mesurer.
-- L'état est dans les composants « Data » : la partie dans « eau/regles », la hauteur d'eau d'une
-- maison dans sa porte. Les positions partent de « eau/origine », tournée par quarts de tour.

local PREPARE: number = 75 -- temps pour poser les sacs (s)
local FLOOD: number = 40 -- durée de la crue (s)
local BREAK: number = 14 -- bilan, avant que tout revienne (s)
local LEAK: number = 25 -- le mur fuit quand il reste ce temps (s)
local LEVEL: number = 2.8 -- niveau de la retenue (m au-dessus de la rue)
local WET: number = 0.1 -- eau dans une maison à partir de laquelle elle est perdue (m)
local SOLID: number = 60 -- solidité du barrage avant l'heure : une barque ou une caisse ne le casse pas
local REBUILD: number = 1 -- le mur est debout avant que l'eau revienne (s)
local PER_DOOR: number = 4 -- sacs devant une porte : deux rangs de deux
local NEAR: number = 2.0 -- distance à laquelle un sac lâché se range devant la porte (m)
local HOUSES: { string } = { "bleue", "rouge", "jaune", "verte" }
local LEAKS: { { number } } = { { -2.4, 1.3 }, { 0.6, 2.0 }, { 2.5, 0.9 } }

-- Numéros déjà trouvés, pour ne pas parcourir la scène à chaque tick. Une simple mémoire de
-- recherche : elle se refait seule après un rechargement du script ou de la scène. Un nom absent
-- n'est cherché de nouveau qu'une fois par seconde.
local known: { [string]: number } = {}
local next_search: number = 0

local function find(name: string): number?
    local id = known[name]
    if id and entity.exists(id) and entity.get(id, "Name") == name then
        return id
    end
    known[name] = nil
    if world.tick() < next_search then
        return nil
    end
    next_search = world.tick() + 20
    for _, other in world.query("Name", "Transform3d") do
        known[entity.get(other, "Name")] = other
    end
    return known[name]
end

local function named(prefix: string, component: string): { number }
    local list = {}
    for _, id in world.query("Name", component) do
        if string.sub(entity.get(id, "Name"), 1, string.len(prefix)) == prefix then
            table.insert(list, id)
        end
    end
    return list
end

-- Passe d'un point de la zone à un point du monde, et donne le cap de la zone (degrés).
local function to_world(x: number, y: number, z: number): ({ number }, number)
    local id = find("eau/origine")
    if id == nil then
        return { x, y, z }, 0
    end
    local t = entity.get(id, "Transform3d")
    local yaw = if t.rotation then t.rotation[2] else 0
    local c, s = math.cos(math.rad(yaw)), math.sin(math.rad(yaw))
    local o = t.translation
    return { o[1] + x * c + z * s, o[2] + y, o[3] - x * s + z * c }, yaw
end

local function players_inside(rules: number): { number }
    local list = {}
    for _, id in zone.inside(rules) do
        if entity.exists(id) and entity.get(id, "Player") then
            table.insert(list, id)
        end
    end
    return list
end

local function moving_things(): { number }
    local list = named("eau/sac_", "Transform3d")
    for _, id in named("eau/flotte_", "Transform3d") do
        table.insert(list, id)
    end
    return list
end

-- Remplit la retenue et vide la rue.
local function fill()
    local a = to_world(-15, LEVEL, -27)
    local b = to_world(15, LEVEL, -13)
    local center, yaw = to_world(0, 0, 1)
    local quarter = math.floor(yaw / 90 + 0.5) % 2 == 1
    liquid.flow({
        id = find("eau/crue"),
        name = "eau/crue",
        position = center,
        size = if quarter then { 58, 55 } else { 55, 58 },
        cell = 0.4,
        ground = "concrete",
        edges = "open",
        pools = {
            {
                level = a[2],
                min = { math.min(a[1], b[1]), math.min(a[3], b[3]) },
                max = { math.max(a[1], b[1]), math.max(a[3], b[3]) },
            },
        },
        reset = find("eau/crue") ~= nil,
    })
end

local function moor()
    local old = find("eau/barque")
    if old then
        entity.delete(old)
        known["eau/barque"] = nil
    end
    local at, yaw = to_world(-10.5, LEVEL, -21)
    vehicle.create({ example = "bateau", position = at, yaw = yaw + 180, name = "eau/barque", color = "#c8452c" })
end

local function leaks(open: boolean)
    for i, leak in LEAKS do
        local id = find("eau/fuite_" .. i)
        if id then
            entity.delete(id)
            known["eau/fuite_" .. i] = nil
        end
        if open then
            local at, yaw = to_world(leak[1], leak[2], -12.6)
            local a = math.rad(yaw)
            liquid.source({
                name = "eau/fuite_" .. i,
                position = at,
                liters_per_second = 45,
                radius = 0.09,
                jet = { math.sin(a) * 4.5, 0.4, math.cos(a) * 4.5 },
            })
        end
    end
end

-- Tout remettre en place pour la partie suivante ; l'eau attend que le mur soit debout.
local function restore()
    local wall = find("eau/barrage")
    if wall then
        destruction.object({ id = wall, repair = true, strength = SOLID })
    end
    for _, id in moving_things() do
        local home = entity.get(id, "Data").home
        if home then
            entity.set(id, "Transform3d", home)
            entity.patch(id, "RigidBody3d", { kind = "dynamic", velocity = { 0, 0, 0 }, angular_velocity = { 0, 0, 0 } })
        end
        if string.find(entity.get(id, "Name"), "eau/sac_", 1, true) then
            entity.set(id, "Grabbable", { reach = 0.8 })
            entity.patch(id, "Data", { slot = 0, carried = false })
        end
    end
    for _, name in HOUSES do
        local door = find("eau/porte_" .. name)
        if door then
            entity.patch(door, "Data", { peak = 0, bags = 0 })
        end
    end
    leaks(false)
end

-- Un sac lâché près d'une porte se range à la place libre suivante.
local function stow(bag: number): boolean
    local at = entity.get(bag, "Transform3d").translation
    for _, name in HOUSES do
        local door = find("eau/porte_" .. name)
        if door then
            local data = entity.get(door, "Data")
            local spot, yaw = to_world(data.door[1], 0, data.door[2])
            local away = math.sqrt((at[1] - spot[1]) ^ 2 + (at[3] - spot[3]) ^ 2)
            local bags = data.bags or 0
            if away < NEAR and bags < PER_DOOR then
                local along = if bags % 2 == 0 then -0.37 else 0.37
                local height = 0.2 + 0.4 * math.floor(bags / 2)
                entity.patch(bag, "RigidBody3d", { kind = "fixed" })
                entity.set(bag, "Transform3d", {
                    translation = to_world(data.door[1], height, data.door[2] + along),
                    rotation = { 0, yaw + 90, 0 },
                    scale = { 0.76, 0.4, 0.5 },
                })
                entity.remove(bag, "Grabbable")
                entity.patch(bag, "Data", { slot = bags + 1, carried = false })
                entity.patch(door, "Data", { bags = bags + 1 })
                return true
            end
        end
    end
    return false
end

local function watch_bags()
    for _, bag in named("eau/sac_", "Grabbable") do
        local held = entity.get(bag, "Held") ~= nil
        local carried = entity.get(bag, "Data").carried
        if held and not carried then
            entity.patch(bag, "Data", { carried = true })
        elseif carried and not held and not stow(bag) then
            entity.patch(bag, "Data", { carried = false })
        end
    end
end

-- Relève l'eau dans les maisons ; renvoie le nombre de maisons sèches.
local function measure(count: boolean): (number, { any })
    local dry, list = 0, {}
    for _, name in HOUSES do
        local door = find("eau/porte_" .. name)
        if door then
            local data = entity.get(door, "Data")
            local seen = liquid.at((to_world(data.inside[1], 0.05, data.inside[2])))
            local depth = if seen.wet then seen.depth or 0 else 0
            local peak = data.peak or 0
            if count and depth > peak then
                peak = depth
                entity.patch(door, "Data", { peak = peak })
            end
            local saved = peak < WET
            if saved then
                dry += 1
            end
            local light = find("eau/temoin_" .. name)
            if light then
                local color = if saved then { 0.05, 0.9, 0.2 } else { 1.0, 0.08, 0.04 }
                if entity.get(light, "Data") == nil or entity.get(light, "Data").saved ~= saved then
                    entity.patch(light, "Material3d", { emissive = color })
                    entity.set(light, "Data", { saved = saved })
                end
            end
            table.insert(list, { name = name, bags = data.bags or 0, cm = math.floor(peak * 100 + 0.5), saved = saved })
        end
    end
    return dry, list
end

local function break_dam()
    local wall = find("eau/barrage")
    if wall == nil then
        return
    end
    entity.patch(wall, "Breakable", { strength = 1 })
    local at, yaw = to_world(0, 1.2, -13)
    local a = math.rad(yaw)
    destruction.hit({
        id = wall,
        point = at,
        direction = { math.sin(a), 0, math.cos(a) },
        speed = 18,
        mass = 3000,
        radius = 2.5,
    })
end

local function show(rules: number, dry: number, houses: { any })
    local state = entity.get(rules, "Data")
    local shown = 0
    for _, house in houses do
        shown += house.bags
    end
    for _, id in players_inside(rules) do
        net.send(id, "eau/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            best = state.best,
            dry = dry,
            houses = houses,
            bags = shown,
        })
    end
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") == "eau/regles" and entity.exists(player) and entity.get(player, "Player") then
        net.send(player, "eau/hud", { visible = false })
    end
end

local function next_phase(state: any, dry: number)
    if state.phase == "alarme" then
        state.phase, state.time = "crue", FLOOD
        break_dam()
    elseif state.phase == "crue" then
        state.phase, state.time = "bilan", BREAK
        state.saved = dry
        state.best = math.max(state.best, dry)
    elseif state.phase == "bilan" then
        state.phase, state.time = "remise", REBUILD
        restore()
    else
        state.phase, state.time = "attente", 0
        fill()
        moor()
    end
end

function on_tick(dt: number)
    local rules = find("eau/regles")
    if rules == nil then
        return
    end
    local state = entity.get(rules, "Data")
    if not state.ready then
        -- Première fois : la place de chaque chose est relevée, puis la retenue se remplit.
        for _, id in moving_things() do
            entity.patch(id, "Data", { home = entity.get(id, "Transform3d") })
        end
        entity.patch(rules, "Data", { ready = true })
        fill()
        moor()
        return
    end
    watch_bags()
    local dry, houses = 0, {}
    if world.tick() % 5 == 0 then
        dry, houses = measure(state.phase == "crue")
    end
    if state.phase == "attente" then
        local lever = find("eau/levier")
        if lever and entity.get(lever, "NavDoor").latched then
            entity.patch(lever, "NavDoor", { latched = false })
            state.phase, state.time = "alarme", PREPARE
            entity.set(rules, "Data", state)
            net.broadcast("eau/alarme", {})
        end
    else
        local before = state.time
        state.time = math.max(0, state.time - dt)
        if state.phase == "alarme" and before > LEAK and state.time <= LEAK then
            leaks(true)
        end
        if state.time == 0 then
            dry, houses = measure(false)
            next_phase(state, dry)
        end
        entity.set(rules, "Data", state)
    end
    if world.tick() % 10 == 0 then
        show(rules, dry, houses)
    end
end
