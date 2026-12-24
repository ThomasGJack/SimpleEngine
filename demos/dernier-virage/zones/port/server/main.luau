--!strict
-- Le trésor englouti : six coffres, quatre à la dérive et deux au fond, près de l'épave.
-- Un hors-bord ou le voilier hisse un coffre qui flotte en passant tout près ; seul le sous-marin
-- atteint ceux du fond et leur accroche un ballon qui les remonte. Un coffre compte une fois
-- ramené au quai. La manche commence dès qu'un joueur prend un bateau.
--
-- L'état est dans les composants « Data » : la manche dans « port/regles », la situation d'un
-- coffre dans le coffre, le score d'un joueur dans le joueur. Les places partent de
-- « port/origine » : déplacer ou tourner la zone ne demande aucun réglage.

local ROUND: number = 300 -- durée d'une manche (s)
local BREAK: number = 12 -- pause avant la manche suivante (s)
local WATER: number = -0.9 -- hauteur de l'eau
local FLOOR: number = -12 -- hauteur du fond
local HOIST: number = 5 -- portée d'un bateau pour hisser un coffre (m)
local HOOK: number = 7 -- portée du sous-marin pour accrocher un ballon (m)
local RISE: number = 1.5 -- vitesse de remontée d'un coffre (m/s)
local ROPE: number = 4 -- un bateau vide si près de sa place s'y amarre (m)
local LOST: number = 20 -- un bateau vide au large revient à sa place après ce temps (s)
local WRECKED: number = 5 -- un bateau coulé est renfloué après ce temps (s)
local HOLD: number = 2 -- coffres à bord d'un même bateau
local SUNK_VALUE: number = 3 -- un coffre du fond vaut trois points, les autres un

-- Où tombent les coffres : quatre flottent, les deux derniers sont au fond.
local AFLOAT: { { number } } = { { -45, -10, 25, 25 }, { 20, -8, 30, 25 }, { -20, 32, 25, 15 }, { 30, 25, 25, 20 } }
local SUNK: { { number } } = { { -40, 8, 12, 8 }, { 2, 14, 14, 14 } }

-- Mémoire de recherche des noms ; elle se refait seule après un rechargement.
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

local function position(id: number): { number }
    return entity.get(id, "Transform3d").translation
end

-- Point du monde d'une place de la zone.
local function place(x: number, y: number, z: number): { number }
    local id = find("port/origine")
    if id == nil then
        return { x, y, z }
    end
    local t = entity.get(id, "Transform3d")
    local turn = math.rad(if t.rotation then t.rotation[2] else 0)
    local c, s = math.cos(turn), math.sin(turn)
    return { t.translation[1] + x * c + z * s, t.translation[2] + y, t.translation[3] - x * s + z * c }
end

local function flat(a: { number }, b: { number }): number
    return math.sqrt((a[1] - b[1]) ^ 2 + (a[3] - b[3]) ^ 2)
end

local function chests(): { number }
    local list = {}
    for _, id in world.query("Name", "Data") do
        if entity.get(id, "Name") == "port/coffre" then
            table.insert(list, id)
        end
    end
    return list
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

local function clear()
    for _, id in chests() do
        entity.delete(id)
    end
end

-- Le ballon de levage suit son coffre et part avec lui.
local function balloon(chest: number)
    local id = entity.create({
        Name = "port/ballon",
        Transform3d = { translation = position(chest) },
        Model3d = { model = "models/port/ballon.glb" },
        RigidBody3d = { kind = "kinematic" },
    })
    entity.attach(id, chest, { translation = { 0, 0.5, 0 } })
end

local function drop(area: { number }, sunk: boolean)
    local x = area[1] + math.random() * area[3]
    local z = area[2] + math.random() * area[4]
    local id = entity.create({
        Name = "port/coffre",
        Transform3d = { translation = place(x, if sunk then FLOOR else WATER - 0.25, z), rotation = { 0, math.random() * 360, 0 } },
        Model3d = { model = "models/port/coffre.glb" },
        RigidBody3d = { kind = "kinematic" },
        Data = { state = if sunk then "fond" else "surface", value = if sunk then SUNK_VALUE else 1 },
    })
    if not sunk then
        balloon(id)
    end
end

local function pop(chest: number)
    for _, id in entity.children(chest) do
        entity.delete(id)
    end
end

local function start_round(rules: number)
    clear()
    for _, area in AFLOAT do
        drop(area, false)
    end
    for _, area in SUNK do
        drop(area, true)
    end
    entity.patch(rules, "Data", { phase = "manche", time = ROUND, saved = 0, points = 0, total = #AFLOAT + #SUNK })
    for _, id in players_inside(rules) do
        entity.patch(id, "Data", { port = 0 })
    end
end

type Crew = { driver: number, boat: number, submarine: boolean, load: number }

-- Bateaux du port conduits en ce moment.
local function crews(rules: number): { Crew }
    local list = {}
    for _, id in players_inside(rules) do
        local seat = entity.get(id, "Seated")
        if seat and seat.seat == 0 and entity.exists(seat.vehicle) then
            local name = entity.get(seat.vehicle, "Name") or ""
            if string.sub(name, 1, 5) == "port/" then
                local load = 0
                for _, child in entity.children(seat.vehicle) do
                    if entity.get(child, "Name") == "port/coffre" then
                        load += 1
                    end
                end
                table.insert(list, { driver = id, boat = seat.vehicle, submarine = string.find(name, "Nautile") ~= nil, load = load })
            end
        end
    end
    return list
end

local function tell(rules: number, text: string)
    for _, id in players_inside(rules) do
        net.send(id, "port/message", { text = text })
    end
end

-- Amarre les bateaux vides, ramène ceux qu'on a laissés au large et renfloue les épaves. La place
-- d'un bateau est son état à l'arrivée dans la partie, coque intacte.
local function harbour(rules: number, dt: number)
    local busy: { [number]: boolean } = {}
    for _, id in world.query("Seated") do
        busy[entity.get(id, "Seated").vehicle] = true
    end
    for _, id in world.query("Name", "Vehicle", "VehicleState") do
        if string.sub(entity.get(id, "Name"), 1, 5) == "port/" then
            local now = entity.get(id, "VehicleState")
            local data = entity.get(id, "Data")
            if data == nil or data.home == nil then
                data = { home = now, away = 0, sunk = 0 }
                entity.set(id, "Data", data)
            end
            local home = data.home
            local far = flat(now.position, home.position)
            local submarine = string.find(entity.get(id, "Name"), "Nautile") ~= nil
            -- Coulé, chaviré ou échoué sur le quai.
            local height = now.position[2] - home.position[2]
            local sunk = height > 1 or math.abs(now.roll) > 1.9 or (not submarine and height < -1.8)
            local lying = if sunk then data.sunk + dt else 0
            local away = if busy[id] or far < ROPE then 0 else data.away + dt
            if lying > WRECKED or away > LOST then
                entity.set(id, "VehicleState", home)
                if sunk then
                    tell(rules, `{string.sub(entity.get(id, "Name"), 6)} est perdu : il t'attend au ponton, comme neuf`)
                end
                lying, away = 0, 0
            elseif not busy[id] and far < ROPE and not sunk then
                -- L'amarre retient le bateau, qui monte et descend librement avec l'eau.
                entity.patch(id, "VehicleState", {
                    position = { home.position[1], now.position[2], home.position[3] },
                    velocity = { 0, now.velocity[2], 0 },
                    yaw = home.yaw,
                    yaw_rate = 0,
                })
            end
            if lying ~= data.sunk or away ~= data.away then
                entity.patch(id, "Data", { sunk = lying, away = away })
            end
        end
    end
end

local function near(list: { Crew }, at: { number }, submarine: boolean): Crew?
    for _, crew in list do
        if crew.submarine == submarine then
            local p = position(crew.boat)
            if submarine then
                if flat(p, at) < HOOK and math.abs(p[2] - at[2]) < HOOK then
                    return crew
                end
            elseif crew.load < HOLD and flat(p, at) < HOIST then
                return crew
            end
        end
    end
    return nil
end

local function player_name(id: number): string
    return entity.get(id, "Player").name
end

local function deliver(rules: number, chest: number, data: any)
    local state = entity.get(rules, "Data")
    entity.detach(chest)
    local depot = find("port/depot")
    local slot = (state.saved - 2.5) * 1.5
    local target = place(-3 + slot, 0, -43.2)
    if depot then
        local t = entity.get(depot, "Transform3d")
        local turn = math.rad(if t.rotation then t.rotation[2] else 0)
        target = { t.translation[1] + slot * math.cos(turn), t.translation[2], t.translation[3] - slot * math.sin(turn) }
    end
    entity.set(chest, "Transform3d", { translation = target, rotation = { 0, 180, 0 } })
    entity.patch(chest, "Data", { state = "quai" })
    entity.patch(rules, "Data", { saved = state.saved + 1, points = state.points + data.value })
    if data.by and entity.exists(data.by) and entity.get(data.by, "Player") then
        local score = entity.get(data.by, "Data") or {}
        entity.patch(data.by, "Data", { port = (score.port or 0) + data.value })
        tell(rules, `{player_name(data.by)} ramène un coffre (+{data.value})`)
    end
end

local function play(rules: number, list: { Crew }, dt: number)
    local depot = find("port/depot")
    for _, chest in chests() do
        local data = entity.get(chest, "Data")
        if data.state == "bord" then
            local boat = entity.parent(chest)
            if boat == nil then
                -- Le bateau a disparu : le coffre retourne à l'eau.
                balloon(chest)
                entity.patch(chest, "Data", { state = "monte" })
            elseif depot and flat(position(boat), position(depot)) < entity.get(depot, "Data").radius then
                deliver(rules, chest, data)
            end
        elseif data.state ~= "quai" then
            local at = position(chest)
            local level = place(0, WATER - 0.25, 0)[2]
            if data.state == "fond" then
                local crew = near(list, at, true)
                if crew then
                    balloon(chest)
                    entity.patch(chest, "Data", { state = "monte" })
                    tell(rules, `{player_name(crew.driver)} accroche un ballon : un coffre remonte !`)
                end
            elseif data.state == "monte" then
                at[2] = math.min(level, at[2] + RISE * dt)
                entity.patch(chest, "Transform3d", { translation = at })
                if at[2] >= level then
                    entity.patch(chest, "Data", { state = "surface" })
                end
            else
                local crew = near(list, at, false)
                if crew then
                    pop(chest)
                    entity.attach(chest, crew.boat, { translation = { 0, 0.55, if crew.load == 0 then -1.5 else -2.3 }, rotation = { 0, 90, 0 } })
                    entity.patch(chest, "Data", { state = "bord", by = crew.driver })
                    crew.load += 1
                    tell(rules, `{player_name(crew.driver)} hisse un coffre : au quai !`)
                else
                    at[2] = level + 0.05 * math.sin(world.tick() * 0.1 + chest)
                    entity.patch(chest, "Transform3d", { translation = at })
                end
            end
        end
    end
end

-- Coffre le plus proche que ce bateau peut prendre, et le côté où il se trouve.
local function hint(crew: Crew): string
    local p = position(crew.boat)
    if crew.load >= HOLD then
        return "Plus de place à bord : rentre au quai"
    end
    local best, best_d = nil, math.huge
    for _, chest in chests() do
        local state = entity.get(chest, "Data").state
        if state == (if crew.submarine then "fond" else "surface") then
            local d = flat(p, position(chest))
            if d < best_d then
                best, best_d = position(chest), d
            end
        end
    end
    if best == nil then
        if crew.load > 0 then
            return "Rentre au quai"
        end
        return if crew.submarine then "Plus rien au fond" else "Au sous-marin de jouer"
    end
    local yaw = math.rad(entity.get(crew.boat, "Transform3d").rotation[2])
    local dx, dz = best[1] - p[1], best[3] - p[3]
    local ahead = -dx * math.sin(yaw) - dz * math.cos(yaw)
    local right = dx * math.cos(yaw) - dz * math.sin(yaw)
    local angle = math.deg(math.atan2(right, ahead))
    local side = "derrière"
    if math.abs(angle) < 20 then
        side = "droit devant"
    elseif math.abs(angle) < 130 then
        side = if angle > 0 then "à droite" else "à gauche"
    end
    return `Coffre {side}, {math.floor(best_d + 0.5)} m`
end

local function show(rules: number, list: { Crew })
    local state = entity.get(rules, "Data")
    local inside = players_inside(rules)
    local ranking = {}
    local hints: { [number]: string } = {}
    for _, crew in list do
        hints[crew.driver] = hint(crew)
    end
    for _, id in inside do
        local data = entity.get(id, "Data") or {}
        table.insert(ranking, { name = player_name(id), score = data.port or 0 })
    end
    table.sort(ranking, function(a, b)
        return a.score > b.score
    end)
    for _, id in inside do
        net.send(id, "port/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            saved = state.saved,
            total = state.total,
            points = state.points or 0,
            best = state.best,
            hint = hints[id] or "",
            ranking = ranking,
        })
    end
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") == "port/regles" and entity.exists(player) and entity.get(player, "Player") then
        net.send(player, "port/hud", { visible = false })
    end
end

function on_tick(dt: number)
    local rules = find("port/regles")
    if rules == nil then
        return
    end
    harbour(rules, dt)
    local list = crews(rules)
    local state = entity.get(rules, "Data")
    if state.phase == "attente" then
        if #list > 0 then
            start_round(rules)
        end
    elseif state.phase == "manche" then
        play(rules, list, dt)
        state = entity.get(rules, "Data")
        state.time = math.max(0, state.time - dt)
        if state.time == 0 or state.saved >= state.total then
            state.phase, state.time = "pause", BREAK
            state.best = math.max(state.best, state.points)
        end
        entity.set(rules, "Data", state)
    else
        state.time = math.max(0, state.time - dt)
        if state.time == 0 then
            state.phase = "attente"
            clear()
        end
        entity.set(rules, "Data", state)
    end
    if world.tick() % 10 == 0 then
        show(rules, list)
    end
end
