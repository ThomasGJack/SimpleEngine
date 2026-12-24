--!strict
-- La casse : les joueurs ont 90 secondes pour briser murs, vitres, vases et caisses.
-- E sur un levier rouge tire le canon voisin, qui balaie de gauche à droite. Le clic gauche tire.
--
-- Tout l'état est dans les composants « Data » : la manche dans « casse/regles », les points d'une
-- cible dans la cible, le score d'un joueur dans le joueur. Les positions partent de
-- « casse/origine » : déplacer ou tourner toute la zone ne demande aucun réglage.

local ROUND: number = 90 -- durée d'une manche (s)
local BREAK: number = 12 -- pause avant que les cibles reviennent (s)
local RELOAD: number = 2.5 -- entre deux tirs d'un canon (s)
local SPEED: number = 30 -- vitesse du boulet (m/s)
local BALL: number = 0.15 -- rayon du boulet (m) : 110 kg d'acier
local BALL_LIFE: number = 7 -- un boulet disparaît après ce temps (s)
local LIFT: number = 5.5 -- hausse des canons (degrés) : à hauteur des vases, puis des murs
local SWEEP: number = 17 -- débattement des canons (degrés)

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

-- Position et cap (degrés) de la zone.
local function origin(): ({ number }, number)
    local id = find("casse/origine")
    if id == nil then
        return { 0, 0, 0 }, 0
    end
    local t = entity.get(id, "Transform3d")
    return t.translation, if t.rotation then t.rotation[2] else 0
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

local function nearest_player(rules: number, at: { number }): number?
    local best, best_d = nil, 4.0
    for _, id in players_inside(rules) do
        local p = entity.get(id, "Transform3d").translation
        local d = math.sqrt((p[1] - at[1]) ^ 2 + (p[3] - at[3]) ^ 2)
        if d < best_d then
            best, best_d = id, d
        end
    end
    return best
end

local function targets(): { number }
    local list = {}
    for _, id in world.query("Name", "Data") do
        if starts(entity.get(id, "Name"), "casse/cible_") then
            table.insert(list, id)
        end
    end
    return list
end

-- Place de départ de chaque cible, relevée au premier tick, quand tout est encore debout.
local function remember(rules: number)
    if entity.get(rules, "Data").remembered then
        return
    end
    entity.patch(rules, "Data", { remembered = true })
    for _, id in targets() do
        if entity.get(id, "Data").home == nil then
            entity.patch(id, "Data", { home = entity.get(id, "Transform3d") })
        end
    end
end

local function rebuild()
    for _, id in targets() do
        entity.patch(id, "Data", { broken = false })
        destruction.object({ id = id, repair = true })
        entity.set(id, "Transform3d", entity.get(id, "Data").home)
    end
end

local function start_round(rules: number)
    local state = entity.get(rules, "Data")
    state.phase, state.time, state.score, state.broken = "manche", ROUND, 0, 0
    state.total = #targets()
    entity.set(rules, "Data", state)
    for _, id in players_inside(rules) do
        entity.patch(id, "Data", { casse = 0 })
        entity.patch(id, "Weapon", { ammo = 40 })
    end
end

-- Direction d'un canon : il balaie sans s'arrêter, chacun à son rythme.
local function aim(index: number): number
    local _, turn = origin()
    local seconds = world.tick() / 20
    return turn - 90 + SWEEP * math.sin(seconds * (0.55 + 0.1 * index) + index * 2)
end

local function fire(rules: number, index: number, barrel: number, by: number?)
    local yaw = math.rad(aim(index))
    local at = entity.get(barrel, "Transform3d").translation
    local flat = math.cos(math.rad(LIFT))
    local dir = { -math.sin(yaw) * flat, math.sin(math.rad(LIFT)), -math.cos(yaw) * flat }
    local ball = entity.create({
        Name = "casse/boulet",
        Transform3d = {
            translation = { at[1] + dir[1] * 1.6, at[2] + dir[2] * 1.6, at[3] + dir[3] * 1.6 },
            scale = { BALL * 2, BALL * 2, BALL * 2 },
        },
        Model3d = { model = "@sphere" },
        Material3d = { base_color = { 0.08, 0.08, 0.09, 1 }, roughness = 0.4, metallic = 0.9 },
        Collider3d = { shape = { sphere = { radius = 0.5 } } },
        RigidBody3d = { kind = "dynamic" },
        Data = { by = by, life = BALL_LIFE },
    })
    material.apply({ entity = ball, material = "acier" })
    physics.set_velocity(ball, { dir[1] * SPEED, dir[2] * SPEED, dir[3] * SPEED })
    net.broadcast("casse/tir", { x = at[1], y = at[2], z = at[3] })
end

function on_enter(self: number, player: number)
    if entity.get(self, "Name") ~= "casse/regles" or not entity.get(player, "Player") then
        return
    end
    entity.patch(player, "Data", { casse = 0 })
    entity.set(player, "Weapon", { damage = 0, range = 45, cooldown_ticks = 5, ammo = 40 })
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") ~= "casse/regles" or not entity.exists(player) then
        return
    end
    if entity.get(player, "Weapon") then
        entity.remove(player, "Weapon")
    end
    net.send(player, "casse/hud", { visible = false })
end

function on_break(self: number, by: number?, pieces: number, position: { number }, energy: number)
    local rules = find("casse/regles")
    if rules == nil or not starts(entity.get(self, "Name") or "", "casse/cible_") then
        return
    end
    local state = entity.get(rules, "Data")
    if state.phase ~= "manche" then
        return
    end
    -- Un même objet peut se briser en plusieurs fois : il ne compte qu'une fois par manche.
    local target = entity.get(self, "Data")
    if target.broken then
        return
    end
    entity.patch(self, "Data", { broken = true })
    local points = target.points
    state.score += points
    state.broken += 1
    entity.set(rules, "Data", state)
    -- « by » est le tireur, ou le boulet, qui connaît son canonnier.
    local author = by
    if by and entity.exists(by) and not entity.get(by, "Player") then
        local data = entity.get(by, "Data")
        author = if data then data.by else nil
    end
    if author and entity.exists(author) and entity.get(author, "Player") then
        local data = entity.get(author, "Data") or {}
        entity.patch(author, "Data", { casse = (data.casse or 0) + points })
    end
end

local function levers(rules: number, dt: number)
    local state = entity.get(rules, "Data")
    for index = 1, 3 do
        local lever, barrel = find("casse/levier_" .. index), find("casse/canon_" .. index)
        if lever and barrel then
            local t = entity.get(barrel, "Transform3d")
            if world.tick() % 2 == 0 then
                entity.patch(barrel, "Transform3d", { rotation = { LIFT, aim(index), 0 } })
            end
            local data = entity.get(barrel, "Data") or {}
            local wait = math.max(0, (data.wait or 0) - dt)
            local door = entity.get(lever, "NavDoor")
            if door.latched and wait == 0 and state.phase ~= "pause" then
                if state.phase == "attente" then
                    start_round(rules)
                    state = entity.get(rules, "Data")
                end
                fire(rules, index, barrel, nearest_player(rules, entity.get(lever, "Transform3d").translation))
                wait = RELOAD
            end
            if door.latched and wait < RELOAD - 0.6 then
                entity.patch(lever, "NavDoor", { latched = false })
            end
            if wait ~= (data.wait or 0) then
                entity.patch(barrel, "Data", { wait = wait })
            end
        end
    end
end

local function show(rules: number)
    local state = entity.get(rules, "Data")
    local inside = players_inside(rules)
    local ranking = {}
    for _, id in inside do
        local data = entity.get(id, "Data") or {}
        table.insert(ranking, { name = entity.get(id, "Player").name, score = data.casse or 0 })
    end
    table.sort(ranking, function(a, b)
        return a.score > b.score
    end)
    for _, id in inside do
        net.send(id, "casse/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            score = state.score,
            best = state.best,
            broken = state.broken,
            total = state.total,
            ranking = ranking,
        })
    end
end

-- Les boulets disparaissent au bout de quelques secondes (compté deux fois par seconde).
local function age_balls(elapsed: number)
    for _, id in world.query("Name", "RigidBody3d", "Data") do
        if entity.get(id, "Name") == "casse/boulet" then
            local life = entity.get(id, "Data").life - elapsed
            if life <= 0 then
                entity.delete(id)
            else
                entity.patch(id, "Data", { life = life })
            end
        end
    end
end

function on_tick(dt: number)
    local rules = find("casse/regles")
    if rules == nil then
        return
    end
    remember(rules)
    if world.tick() % 10 == 5 then
        age_balls(dt * 10)
    end
    levers(rules, dt)
    local state = entity.get(rules, "Data")
    if state.phase ~= "attente" then
        state.time = math.max(0, state.time - dt)
        local all = state.phase == "manche" and state.broken >= state.total
        if state.time == 0 or all then
            if state.phase == "manche" then
                state.phase, state.time = "pause", BREAK
                state.best = math.max(state.best, state.score)
            else
                state.phase = "attente"
                rebuild()
            end
        end
        entity.set(rules, "Data", state)
    end
    if world.tick() % 10 == 0 then
        show(rules)
    end
end
