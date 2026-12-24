--!strict
-- L'atelier gaz : tenir 90 secondes pendant que les vannes de propane lâchent l'une après l'autre.
-- E sur une vanne ouverte la referme. E sur une manette bleue lance un ventilateur, qui s'arrête
-- seul. Une flamme brûle au milieu : si l'air devient inflammable, l'atelier explose.
--
-- Débits, concentration, allumage, onde de choc et murs brisés sont calculés par le moteur : ce
-- script ouvre les vannes, relie les manettes et compte. L'état est dans « gaz/regles ».

local ROUND: number = 90 -- durée d'une garde (s)
local BREAK: number = 12 -- pause après une garde (s)
local POSTS: number = 4
local FANS: number = 2
local FAN_TIME: number = 10 -- un ventilateur lancé tourne ce temps (s)
local LIMIT: number = 1.7 -- part de propane (%) à partir de laquelle l'air s'enflamme
local BOTTLE: number = 30 -- propane d'une bouteille pleine (kg)
local GAUGE: number = 3.4 -- hauteur de la jauge au seuil (m)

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

local function starts(text: string, prefix: string): boolean
    return string.sub(text, 1, string.len(prefix)) == prefix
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

local function lever_on(name: string): boolean
    local id = find(name)
    return id ~= nil and entity.get(id, "NavDoor").latched
end

local function set_lever(name: string, on: boolean)
    local id = find(name)
    if id and entity.get(id, "NavDoor").latched ~= on then
        entity.patch(id, "NavDoor", { latched = on })
    end
end

-- Part de propane dans l'air de l'atelier, 1 = il s'enflamme ; nil quand l'atelier a explosé.
local function level(): number?
    local room = find("gaz/air")
    if room == nil then
        return 0
    end
    local volume = entity.get(room, "GasVolume")
    if volume.burst then
        return nil
    end
    local propane, air = 0, 0
    for _, part in volume.contents do
        if part.gas == "propane" then
            propane += part.mass / 0.0441
        else
            air += part.mass / 0.02896
        end
    end
    return 100 * propane / math.max(0.001, propane + air) / LIMIT
end

-- Gaz qui sort d'une vanne ouverte : un nuage blanc, froid, et un voyant rouge.
local function show_leak(post: number, open: boolean)
    local lamp = find("gaz/voyant_" .. post)
    if lamp == nil or (entity.get(lamp, "Data") or {}).open == open then
        return
    end
    entity.set(lamp, "Data", { open = open })
    entity.patch(lamp, "Material3d", {
        base_color = if open then { 0.8, 0.05, 0.02, 1 } else { 0.05, 0.4, 0.08, 1 },
        emissive = if open then { 9, 0.5, 0.2 } else { 0.1, 1.6, 0.25 },
    })
    if open then
        entity.set(lamp, "ParticleEmitter", {
            rate = 110,
            max_particles = 220,
            lifetime = { 0.7, 1.6 },
            speed = { 2, 4 },
            direction = { 0, -0.15, 1 },
            spread = 14,
            gravity = { 0, -0.6, 0 },
            drag = 1.6,
            turbulence = 0.8,
            size = { 0.08, 0.7 },
            color_start = { 0.9, 0.95, 1, 0.5 },
            color_end = { 0.85, 0.92, 1, 0 },
            blend = "alpha",
            lit = true,
        })
    elseif entity.get(lamp, "ParticleEmitter") then
        entity.remove(lamp, "ParticleEmitter")
    end
end

-- Le moteur ne met pas à jour les numéros d'un « GasLink » quand une scène est chargée (défaut
-- noté dans CONSTATS.md) : les tuyaux sont rebranchés par leur nom. À retirer une fois corrigé.
local function plug(name: string, from: string, to: string?)
    local link, source = find(name), find(from)
    local target = if to then find(to) else nil
    if link and source and entity.get(link, "GasLink").from ~= source then
        entity.patch(link, "GasLink", { from = source, to = target })
    end
end

local function plug_all()
    plug("gaz/entree", "gaz/air")
    for post = 1, POSTS do
        plug("gaz/fuite_" .. post, "gaz/bouteille_" .. post, "gaz/air")
    end
    for index = 1, FANS do
        plug("gaz/extraction_" .. index, "gaz/air")
    end
end

-- Une vanne laisse passer le gaz tant que sa manette est ouverte.
local function valves(): number
    local leaks = 0
    for post = 1, POSTS do
        local open = lever_on("gaz/vanne_" .. post)
        leaks += if open then 1 else 0
        local leak = find("gaz/fuite_" .. post)
        local wanted = if open then 1 else 0
        if leak and entity.get(leak, "GasLink").open ~= wanted then
            gas.link({ id = leak, open = wanted })
        end
        show_leak(post, open)
    end
    return leaks
end

local function fans(dt: number)
    for index = 1, FANS do
        local name = "gaz/ventilateur_" .. index
        local lever, blade = find(name), find("gaz/helice_" .. index)
        local duct = find("gaz/extraction_" .. index)
        if lever and blade and duct then
            local on = lever_on(name)
            local left = (entity.get(lever, "Data") or {}).left or 0
            if on then
                left = if left <= 0 then FAN_TIME else left - dt
                if left <= 0 then
                    set_lever(name, false)
                    on = false
                end
                local t = entity.get(blade, "Transform3d")
                t.rotation = { (t.rotation[1] + 700 * dt) % 360, t.rotation[2], t.rotation[3] }
                entity.set(blade, "Transform3d", t)
                entity.set(lever, "Data", { left = left })
            elseif left ~= 0 then
                entity.set(lever, "Data", { left = 0 })
            end
            if entity.get(duct, "GasLink").pump.on ~= on then
                gas.link({ id = duct, open = if on then 1 else 0, pump = { on = on } })
            end
        end
    end
end

local function gauge(part: number)
    local bar = find("gaz/jauge")
    if bar == nil then
        return
    end
    local data = entity.get(bar, "Data")
    local t = entity.get(bar, "Transform3d")
    local foot = if data then data.foot else t.translation[2] - t.scale[2] / 2
    local height = math.max(0.03, GAUGE * math.min(1.05, part))
    t.scale[2] = height
    t.translation[2] = foot + height / 2
    entity.set(bar, "Transform3d", t)
    entity.set(bar, "Data", { foot = foot })
    local red = math.min(1, part * 1.3)
    entity.patch(bar, "Material3d", {
        base_color = { red, 1 - red, 0.1, 1 },
        emissive = { red * 5, (1 - red) * 3, 0.1 },
    })
end

-- Un mur brisé n'a plus de composant « Breakable » : les murs se cherchent par leur nom.
local function walls(): { number }
    local list = {}
    for _, id in world.query("Name", "Transform3d") do
        if starts(entity.get(id, "Name"), "gaz/mur_") then
            table.insert(list, id)
        end
    end
    return list
end

-- Place de départ des murs, relevée quand tout est encore debout.
local function remember()
    for _, id in walls() do
        if entity.get(id, "Data") == nil then
            entity.set(id, "Data", { home = entity.get(id, "Transform3d") })
        end
    end
end

local function rebuild()
    for _, id in walls() do
        local data = entity.get(id, "Data")
        destruction.object({ id = id, repair = true })
        if data then
            entity.set(id, "Transform3d", data.home)
        end
    end
end

-- Air pur, bouteilles pleines, tout fermé.
local function refill()
    for post = 1, POSTS do
        set_lever("gaz/vanne_" .. post, false)
        local bottle = find("gaz/bouteille_" .. post)
        if bottle then
            gas.volume({ id = bottle, gas = "propane", mass = BOTTLE, temperature = 20 })
        end
    end
    for index = 1, FANS do
        set_lever("gaz/ventilateur_" .. index, false)
    end
    local room = find("gaz/air")
    if room then
        gas.volume({ id = room, gas = "air", pressure = 0, temperature = 20 })
    end
end

-- Des vannes fermées lâchent, plus souvent et par deux à mesure que la garde avance.
local function incident(rules: number, count: number)
    local closed = {}
    for post = 1, POSTS do
        if not lever_on("gaz/vanne_" .. post) then
            table.insert(closed, post)
        end
    end
    local many = if count >= 6 then 2 else 1
    for _ = 1, math.min(many, #closed) do
        local post = table.remove(closed, math.random(1, #closed)) :: number
        set_lever("gaz/vanne_" .. post, true)
    end
end

local function show(rules: number, leaks: number)
    local state = entity.get(rules, "Data")
    for _, id in players_inside(rules) do
        net.send(id, "gaz/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            level = math.floor(100 * state.level + 0.5),
            leaks = leaks,
            score = state.score,
            best = state.best,
        })
    end
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") == "gaz/regles" and entity.exists(player) then
        net.send(player, "gaz/hud", { visible = false })
    end
end

local function finish(rules: number, phase: string, score: number)
    local best = math.max(entity.get(rules, "Data").best, score)
    entity.patch(rules, "Data", { phase = phase, time = BREAK, score = score, best = best })
    for post = 1, POSTS do
        set_lever("gaz/vanne_" .. post, false)
    end
end

function on_tick(dt: number)
    local rules = find("gaz/regles")
    if rules == nil then
        return
    end
    if world.tick() % 20 == 0 then
        plug_all()
    end
    -- Dix fois par seconde suffisent aux manettes, aux gaz et au décompte.
    if world.tick() % 2 == 1 then
        return
    end
    dt *= 2
    local leaks = valves()
    fans(dt)
    local part = level()
    if world.tick() % 4 == 0 then
        entity.patch(rules, "Data", { level = part or 1 })
        gauge(part or 1)
    end
    local state = entity.get(rules, "Data")
    if state.phase == "attente" then
        if lever_on("gaz/depart") then
            remember()
            refill()
            entity.patch(rules, "Data", { phase = "garde", time = ROUND, next = 2, events = 0 })
        end
    elseif state.phase == "garde" then
        local change: { [string]: any } = { time = state.time - dt, next = state.next - dt }
        if change.next <= 0 then
            change.events = state.events + 1
            local crew = math.min(4, #players_inside(rules))
            change.next = math.max(6, 12 - state.events * 0.6 - crew)
            incident(rules, change.events)
        end
        entity.patch(rules, "Data", change)
        if part == nil then
            finish(rules, "explosion", math.floor(ROUND - state.time))
        elseif change.time <= 0 then
            finish(rules, "gagne", ROUND)
        end
    else
        entity.patch(rules, "Data", { time = state.time - dt })
        if state.time - dt <= 0 then
            set_lever("gaz/depart", false)
            if state.phase == "explosion" then
                rebuild()
            end
            refill()
            entity.patch(rules, "Data", { phase = "attente", time = 0 })
        end
    end
    if world.tick() % 10 == 0 then
        show(rules, leaks)
    end
end
