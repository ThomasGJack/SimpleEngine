--!strict
-- L'incendie : prendre une lance (E) donne l'alerte, le chalet s'embrase. La lance arrose devant
-- celui qui la porte. Les bouteilles de gaz se portent aussi : loin des flammes, elles rapportent ;
-- oubliées dans le feu, elles éclatent.
--
-- Le feu, l'eau et la pression sont calculés par le moteur : ce script allume, déplace les jets et
-- compte. L'état de la partie est dans « feu/regles », le plan du chalet dans « feu/plan ».

local LIMIT: number = 240 -- durée la plus longue d'une intervention (s)
local BREAK: number = 15 -- pause avant que le chalet soit rebâti (s)
-- Reprises du feu, en secondes : chacune embrase deux tentures.
local WAVES: { number } = { 14, 28, 42, 58 }
local GRACE: number = 66 -- avant ce délai, d'autres reprises viennent (s)
local REACH: number = 8 -- portée d'une lance (m)
local LANCES: number = 4
local FLOW: number = 180 -- débit d'une lance (litres par minute)
local LOST: number = 45 -- part de bois sous laquelle le chalet est perdu (%)
local SAFE: number = 9 -- distance au chalet d'une bouteille à l'abri (m)
local WOOD: { string } = { "Transform3d", "Model3d", "Material3d", "Collider3d", "RealMaterial" }

-- Numéros déjà trouvés, pour ne pas parcourir la scène à chaque tick. Une simple mémoire de
-- recherche : elle se refait seule après un rechargement du script ou de la scène. Un nom absent
-- n'est cherché de nouveau qu'une fois par seconde.
local known: { [string]: number } = {}
local next_search: number = 0
-- Foyers vus au dernier regard, deux fois par seconde : assez pour viser et pour compter.
local fires: { number } = {}
local next_look: number = 0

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

local function starts(text: string, prefix: string): boolean
    return string.sub(text, 1, string.len(prefix)) == prefix
end

local function named(prefix: string, component: string): { number }
    local list = {}
    for _, id in world.query("Name", component) do
        if starts(entity.get(id, "Name"), prefix) then
            table.insert(list, id)
        end
    end
    return list
end

local function distance(a: { number }, b: { number }): number
    return math.sqrt((a[1] - b[1]) ^ 2 + (a[3] - b[3]) ^ 2)
end

local function position(id: number): { number }
    return entity.get(id, "Transform3d").translation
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

-- Le plan est relevé une fois, sur le chalet intact ; il sert à le rebâtir.
local function plan(): { [string]: any }
    local id = find("feu/plan")
    if id == nil then
        return {}
    end
    local data = entity.get(id, "Data")
    if data.pieces == nil then
        local pieces = {}
        for _, piece in named("feu/bois_", "Transform3d") do
            local copy: { [string]: any } = {}
            for _, component in WOOD do
                copy[component] = entity.get(piece, component)
            end
            pieces[entity.get(piece, "Name")] = copy
        end
        for _, bottle in named("feu/bouteille_", "Transform3d") do
            pieces[entity.get(bottle, "Name")] = { Transform3d = entity.get(bottle, "Transform3d") }
        end
        entity.patch(id, "Data", { pieces = pieces })
        return pieces
    end
    return data.pieces
end

local function rebuild()
    for name, piece in plan() do
        local id = find(name)
        if starts(name, "feu/bouteille_") then
            if id == nil then
                bottle(name, piece.Transform3d.translation)
            else
                entity.set(id, "Transform3d", piece.Transform3d)
                physics.set_velocity(id, { 0, 0, 0 })
            end
        elseif id == nil then
            local copy = table.clone(piece)
            copy.Name = name
            known[name] = entity.create(copy)
        elseif entity.get(id, "Heat") then
            -- Sans « Heat », la planche repart saine et froide.
            entity.remove(id, "Heat")
            for component, value in piece do
                entity.set(id, component, value)
            end
        end
    end
end

-- Bouteille de propane en acier, à porter à bout de bras.
function bottle(name: string, at: { number })
    local id = gas.volume({
        name = name,
        kind = "tank",
        shape = "cylinder",
        position = at,
        size = { 0.3, 0.6, 0.3 },
        gas = "propane",
        mass = 13,
        shell = { material = "acier", thickness_mm = 2.5 },
        movable = true,
    })
    entity.set(id, "Grabbable", { reach = 0.6 })
    known[name] = id
end

local function saved(): number
    local left, count = 0, 0
    for name in plan() do
        if starts(name, "feu/bois_") then
            local id = find(name)
            count += 1
            if id then
                local h = entity.get(id, "Heat")
                left += if h then h.remaining else 1
            end
        end
    end
    return if count > 0 then 100 * left / count else 100
end

local function burning(): { number }
    local list = {}
    for _, id in world.query("Name", "Heat") do
        if entity.get(id, "Heat").power > 0 and starts(entity.get(id, "Name"), "feu/") then
            table.insert(list, id)
        end
    end
    return list
end

local function start_fire(rules: number)
    plan()
    for index = 1, 9 do
        local id = find("feu/bois_rideau_" .. index)
        if id then
            heat.object({ id = id, ignite = true })
        end
    end
    entity.patch(rules, "Data", { phase = "feu", time = 0, saved = 100, bottles = 0, burnt = 0 })
    net.broadcast("feu/alerte", {})
end

-- Le feu reprend ailleurs : la reprise n° `wave` embrase deux tentures.
local function flare_up(wave: number)
    for index = 2 * wave - 1, 2 * wave do
        local id = find("feu/bois_tenture_" .. index)
        if id then
            heat.object({ id = id, ignite = true })
        end
    end
end

-- Jet d'une lance portée : devant le porteur, attiré par le foyer le plus proche de l'axe.
local function hose(lance: number, fires: { number })
    local name = string.gsub(entity.get(lance, "Name"), "lance", "jet")
    local jet = find(name)
    local held = entity.get(lance, "Held")
    if held == nil then
        if jet then
            entity.delete(jet)
        end
        return
    end
    local holder = net.entity(held.holder)
    if holder == nil then
        return
    end
    local body = entity.get(holder, "Transform3d")
    local from = body.translation
    local yaw = math.rad(if body.rotation then body.rotation[2] else 0)
    local ahead = { -math.sin(yaw), -math.cos(yaw) }
    local target = { from[1] + ahead[1] * 5, from[2] + 1, from[3] + ahead[2] * 5 }
    local best = math.huge
    for _, id in fires do
        if not entity.exists(id) then
            continue
        end
        local at = position(id)
        local d = distance(at, from)
        local along = (at[1] - from[1]) * ahead[1] + (at[3] - from[3]) * ahead[2]
        if d < REACH and along > d * 0.6 and d < best then
            best, target = d, at
        end
    end
    local nozzle = { from[1] + ahead[1] * 0.9, from[2] + 1.2, from[3] + ahead[2] * 0.9 }
    if jet == nil then
        jet = heat.spray({ name = name, position = target, radius = 1.6, liters_per_minute = FLOW })
        known[name] = jet
    else
        entity.patch(jet, "Transform3d", { translation = target })
    end
    -- L'eau qu'on voit sort de la lance, vers l'endroit arrosé.
    local d = { target[1] - nozzle[1], target[2] - nozzle[2], target[3] - nozzle[3] }
    local length = math.max(0.5, math.sqrt(d[1] ^ 2 + d[2] ^ 2 + d[3] ^ 2))
    local speed = 13
    local flight = length / speed
    entity.set(lance, "ParticleEmitter", {
        rate = 500,
        max_particles = 900,
        lifetime = { flight, flight * 1.35 },
        speed = { speed * 0.94, speed * 1.06 },
        direction = { d[1] / length, d[2] / length + 4.9 * flight / speed, d[3] / length },
        spread = 3,
        gravity = { 0, -9.81, 0 },
        size = { 0.07, 0.34 },
        color_start = { 0.75, 0.86, 0.95, 0.75 },
        color_end = { 0.85, 0.92, 1, 0.12 },
        streak = 0.03,
        blend = "alpha",
        lit = true,
    })
end

local function finish(rules: number, won: boolean)
    local state = entity.get(rules, "Data")
    local house = find("feu/plan")
    local safe = 0
    if house then
        for _, id in named("feu/bouteille_", "GasVolume") do
            if distance(position(id), position(house)) > SAFE then
                safe += 1
            end
        end
    end
    local score = if won then math.max(0, 1000 - math.floor(4 * (state.burnt or 0))) + safe * 100 else 0
    state.phase, state.time, state.score, state.bottles = "fini", BREAK, score, safe
    state.won, state.best = won, math.max(state.best, score)
    entity.set(rules, "Data", state)
end

local function show(rules: number)
    local state = entity.get(rules, "Data")
    for _, id in players_inside(rules) do
        net.send(id, "feu/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            limit = LIMIT,
            saved = math.floor(state.saved),
            fires = state.fires or 0,
            score = state.score or 0,
            best = state.best,
            bottles = state.bottles,
            won = state.won,
        })
    end
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") == "feu/regles" and entity.exists(player) then
        net.send(player, "feu/hud", { visible = false })
    end
end

function on_tick(dt: number)
    local rules = find("feu/regles")
    if rules == nil then
        return
    end
    if world.tick() >= next_look or world.tick() < next_look - 10 then
        next_look = world.tick() + 10
        fires = burning()
    end
    local held = false
    for index = 1, LANCES do
        local lance = find("feu/lance_" .. index)
        if lance == nil then
            continue
        end
        held = held or entity.get(lance, "Held") ~= nil
        hose(lance, fires)
        if entity.get(lance, "Held") == nil and entity.get(lance, "ParticleEmitter") then
            entity.remove(lance, "ParticleEmitter")
        end
    end
    local state = entity.get(rules, "Data")
    if state.phase == "attente" then
        if held then
            start_fire(rules)
        end
    elseif state.phase == "feu" then
        local time = state.time + dt
        for wave, at in WAVES do
            if state.time < at and time >= at then
                flare_up(wave)
                net.broadcast("feu/reprise", {})
            end
        end
        local change: { [string]: any } = {
            time = time,
            fires = #fires,
            -- Foyers × secondes : plus on tarde, moins on marque.
            burnt = (state.burnt or 0) + #fires * dt,
        }
        if world.tick() % 20 == 0 then
            change.saved = saved()
        end
        entity.patch(rules, "Data", change)
        local left = change.saved or state.saved
        if time > GRACE and #fires == 0 then
            entity.patch(rules, "Data", { saved = saved() })
            finish(rules, true)
        elseif left < LOST or time > LIMIT then
            finish(rules, false)
        end
    else
        local time = state.time - dt
        entity.patch(rules, "Data", { time = time })
        if time <= 0 then
            rebuild()
            entity.patch(rules, "Data", { phase = "attente", time = 0, saved = 100 })
        end
    end
    if world.tick() % 10 == 0 then
        show(rules)
    end
end
