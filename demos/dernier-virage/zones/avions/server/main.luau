--!strict
-- L'aérodrome : 3 minutes pour marquer le plus de points, en avion ou en hélicoptère.
-- Avion : passer dans les anneaux du ciel, dans l'ordre, puis se poser en douceur sur la piste.
-- Hélicoptère : se poser au centre des cibles, dans l'ordre.
--
-- Tout l'état est dans les composants « Data » : la manche dans « avions/regles », la place de
-- départ et les minuteries d'un appareil dans l'appareil, le parcours et le score d'un joueur dans
-- le joueur. Les positions partent des entités de la zone (« avions/place_1 », « avions/anneau_1 »,
-- « avions/origine »…) : déplacer ou tourner toute la zone ne demande aucun réglage.

local ROUND: number = 180 -- durée d'une manche (s)
local BREAK: number = 15 -- classement affiché entre deux manches (s)
local EMPTY: number = 12 -- un appareil vide loin de sa place y revient après ce temps (s)
local BROKEN: number = 4 -- un appareil abîmé revient au parking, pilote compris (s)
local LIMIT: number = 1600 -- au-delà, l'appareil est perdu (m)
local CRAFTS: number = 5
local RINGS: number = 13
local TARGETS: number = 4
local TARGET_RADIUS: number = 8 -- rayon d'une cible (m)

local GROUNDED: number, CRASHED: number, ENGINE_OFF: number = 1, 4, 16

-- Numéros déjà trouvés, pour ne pas parcourir la scène à chaque tick. Une simple mémoire de
-- recherche : elle se refait seule après un rechargement du script ou de la scène. Un nom absent
-- n'est cherché de nouveau qu'une fois par seconde.
local known: { [string]: number } = {}
local next_search: number = 0

local function find(name: string): number?
    local id = known[name]
    if id and entity.exists(id) then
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

local function place(name: string): ({ number }?, number)
    local id = find(name)
    if id == nil then
        return nil, 0
    end
    local t = entity.get(id, "Transform3d")
    return t.translation, if t.rotation then math.rad(t.rotation[2]) else 0
end

local function flat_distance(a: { number }, b: { number }): number
    return math.sqrt((a[1] - b[1]) ^ 2 + (a[3] - b[3]) ^ 2)
end

-- Parcours d'un joueur, gardé dans son composant Data.
local function progress(player: number): any
    local data = entity.get(player, "Data")
    return if data and data.avions then data.avions else { score = 0, step = 1, lap = -1, best = 0 }
end

local function keep(player: number, run: any)
    entity.patch(player, "Data", { avions = run })
end

local function tell(player: number, text: string, sound: string?)
    net.send(player, "avions/annonce", { text = text, sound = sound })
end

-- Remet un appareil à neuf à sa place, avec son pilote s'il en a un.
local function send_home(craft: number, data: any)
    local at, yaw = place("avions/" .. data.slot)
    if at == nil then
        return
    end
    vehicle.repair(craft)
    entity.set(craft, "VehicleState", { position = at, yaw = yaw, flags = GROUNDED })
    local t = entity.get(craft, "Transform3d")
    t.translation, t.rotation = at, { 0, math.deg(yaw), 0 }
    entity.set(craft, "Transform3d", t)
    data.idle, data.broken, data.air, data.earned, data.last = 0, 0, 0, false, nil
end

local function start_round(rules: number)
    local state = entity.get(rules, "Data")
    state.phase, state.time = "manche", ROUND
    entity.set(rules, "Data", state)
    for _, p in net.players() do
        local run = progress(p.entity)
        run.score = 0
        keep(p.entity, run)
    end
end

-- Points d'un joueur, comptés seulement pendant la manche.
local function award(rules: number, run: any, points: number)
    if entity.get(rules, "Data").phase == "manche" then
        run.score += points
    end
end

-- Fin d'un tour complet : bonus de rapidité et record du tour.
local function finish_lap(rules: number, player: number, run: any, kind: string)
    local seconds = (world.tick() - run.lap) / 20
    local bonus = math.max(100, 500 - math.floor(seconds) * 2)
    award(rules, run, bonus)
    if run.best == 0 or seconds < run.best then
        run.best = seconds
    end
    local state = entity.get(rules, "Data")
    if state["lap_" .. kind] == 0 or seconds < state["lap_" .. kind] then
        entity.patch(rules, "Data", { ["lap_" .. kind] = seconds, ["name_" .. kind] = entity.get(player, "Player").name })
    end
    run.step, run.lap = 1, -1
    tell(player, string.format("Parcours complet en %.1f s : +%d", seconds, bonus), "audio/ui_accept.ogg")
end

-- Passage d'un anneau entre deux ticks. L'anneau suivant compte aussi : en manquer un ne bloque pas.
local function check_rings(rules: number, player: number, run: any, data: any, now: { number })
    local before = data.last
    if before == nil then
        return
    end
    for step = run.step, math.min(run.step + 1, RINGS) do
        local at, yaw = place("avions/anneau_" .. step)
        if at then
            local fx, fz = -math.sin(yaw), -math.cos(yaw)
            local a = (before[1] - at[1]) * fx + (before[3] - at[3]) * fz
            local b = (now[1] - at[1]) * fx + (now[3] - at[3]) * fz
            if a ~= b and a * b <= 0 then
                local k = a / (a - b)
                local miss = 0
                for axis = 1, 3 do
                    miss += (before[axis] + (now[axis] - before[axis]) * k - at[axis]) ^ 2
                end
                local radius = entity.get(find("avions/anneau_" .. step) :: number, "Data").radius
                if miss <= radius * radius then
                    if run.lap < 0 then
                        run.lap = world.tick()
                    end
                    -- Plein centre : deux fois plus.
                    local points = if miss <= (radius * 0.35) ^ 2 then 200 else 100
                    award(rules, run, points)
                    data.earned = true
                    run.step = step + 1
                    if step == RINGS then
                        finish_lap(rules, player, run, "avion")
                    else
                        tell(player, if points == 200 then "Plein centre : +200" else "Anneau : +100", "audio/score.ogg")
                    end
                    return
                end
            end
        end
    end
end

-- L'appareil vient de toucher le sol. `sink` : vitesse de descente juste avant (m/s).
local function touch_down(rules: number, player: number, run: any, data: any, at: { number }, sink: number)
    local soft = if sink < 1.2 then 100 elseif sink < 2.5 then 50 else 0
    local quality = if soft == 100 then "tout en douceur" elseif soft == 50 then "correct" else "un peu dur"
    if data.kind == "helico" then
        local target = place("avions/cible_" .. run.step)
        local gap = if target then flat_distance(target, at) else math.huge
        if gap > TARGET_RADIUS then
            return
        end
        if run.lap < 0 then
            run.lap = world.tick()
        end
        local points = (if gap < 1.5 then 300 elseif gap < 3 then 200 elseif gap < 5 then 100 else 50) + soft
        award(rules, run, points)
        run.step += 1
        if run.step > TARGETS then
            finish_lap(rules, player, run, "helico")
        else
            tell(player, string.format("Posé à %.1f m du centre, %s : +%d", gap, quality, points), "audio/score.ogg")
        end
        return
    end
    -- Avion : la piste seule compte, et une fois par passage d'anneau.
    local origin, turn = place("avions/origine")
    if origin == nil or not data.earned then
        return
    end
    local dx, dz = at[1] - origin[1], at[3] - origin[3]
    local x = dx * math.cos(turn) - dz * math.sin(turn)
    local z = dx * math.sin(turn) + dz * math.cos(turn)
    if math.abs(x) <= 200 and math.abs(z) <= 20 then
        data.earned = false
        award(rules, run, 100 + soft * 2)
        tell(player, string.format("Posé sur la piste, %s : +%d", quality, 100 + soft * 2), "audio/ui_accept.ogg")
    end
end

-- Appareil inutilisable : accident, sur le dos, posé sur le flanc, à sec ou trop loin.
local function is_lost(state: any, home: { number }): boolean
    if bit32.band(state.flags, CRASHED) ~= 0 then
        return true
    end
    local tipped = math.abs(state.roll) > 0.6 or math.abs(state.pitch) > 0.7
    if tipped and bit32.band(state.flags, GROUNDED) ~= 0 then
        return true
    end
    if state.machine then
        if state.machine.used >= 0.999 then
            return true
        end
        for _, health in state.machine.health do
            if health < 25 then
                return true
            end
        end
    end
    return flat_distance(state.position, home) > LIMIT
end

-- `slow` : un tick sur dix, pour ce qui n'a pas besoin d'aller vite (moteur entendu, retour à sa place).
local function update_craft(rules: number, craft: number, dt: number, slow: boolean): boolean
    local occupants = entity.get(craft, "Seats").occupants
    local pilot: number? = occupants[1]
    local empty = pilot == nil and occupants[2] == nil
    if empty and not slow then
        return false
    end
    local data = entity.get(craft, "Data")
    local home = place("avions/" .. data.slot)
    if home == nil then
        return false
    end
    if not data.ready then
        -- Premier tick : la place marquée dans la scène fait foi.
        send_home(craft, data)
        data.ready = true
        entity.set(craft, "Data", data)
        return false
    end
    local state = entity.get(craft, "VehicleState")
    if slow then
        local clip = if pilot and bit32.band(state.flags, ENGINE_OFF) == 0 then "vol" else "repos"
        if entity.get(craft, "Animator").clip ~= clip then
            entity.set(craft, "Animator", { clip = clip, speed = 1 })
            entity.patch(craft, "AudioEmitter", { playing = clip == "vol" })
        end
    end
    if empty then
        data.pilot = nil
        -- Rien à faire tant qu'il est à sa place : pas d'écriture, pas de coût.
        if flat_distance(state.position, home) < 2 and not is_lost(state, home) then
            if data.idle ~= 0 or data.last then
                data.idle, data.last = 0, nil
                entity.set(craft, "Data", data)
            end
            return false
        end
        data.idle += dt * 10
        if data.idle >= EMPTY then
            send_home(craft, data)
        end
        entity.set(craft, "Data", data)
        return false
    end
    data.idle = 0
    if pilot == nil or not entity.exists(pilot) or not entity.get(pilot, "Player") then
        entity.set(craft, "Data", data)
        return false
    end
    local run = progress(pilot)
    if data.pilot ~= pilot then
        data.pilot, data.air, data.earned, data.last = pilot, 0, false, nil
        run.step, run.lap = 1, -1
    end
    local grounded = bit32.band(state.flags, GROUNDED) ~= 0
    if is_lost(state, home) then
        if data.broken == 0 then
            tell(pilot, "Appareil perdu : retour au parking", "audio/wall.ogg")
        end
        data.broken += dt
        if data.broken >= BROKEN then
            send_home(craft, data)
            run.step, run.lap = 1, -1
        end
    else
        data.broken = 0
        if data.kind == "avion" then
            check_rings(rules, pilot, run, data, state.position)
        end
        if grounded then
            if data.air >= 2 then
                touch_down(rules, pilot, run, data, state.position, data.sink or 0)
            end
            data.air = 0
        else
            data.air += dt
            data.sink = -state.velocity[2]
        end
        data.last = state.position
    end
    keep(pilot, run)
    entity.set(craft, "Data", data)
    return true
end

-- Un joueur assis porte la caméra derrière l'appareil : son personnage est caché le temps du vol,
-- le pilote qu'on voit est celui du modèle.
local function dress(player: number, crafts: { [number]: boolean }): number?
    local seated = entity.get(player, "Seated")
    local aboard = if seated and crafts[seated.vehicle] then seated.vehicle else nil
    local data = entity.get(player, "Data")
    local hidden = data and data.avions_model
    if aboard and not hidden and entity.get(player, "Model3d") then
        entity.patch(player, "Data", { avions_model = entity.get(player, "Model3d") })
        entity.remove(player, "Model3d")
    elseif hidden and aboard == nil then
        entity.set(player, "Model3d", hidden)
        data.avions_model = nil
        entity.set(player, "Data", data)
    end
    return aboard
end

-- Vraie place des appareils sortis du parking, pour tous. La réplication du moteur borne les positions
-- à 256 m du centre de la cellule du joueur : plus loin, le client dessine l'appareil d'après ceci.
local function radar()
    local list = {}
    for i = 1, CRAFTS do
        local craft = find("avions/appareil_" .. i)
        local home = place("avions/place_" .. i)
        if craft and home then
            local t = entity.get(craft, "Transform3d")
            if flat_distance(t.translation, home) > 60 then
                local v = entity.get(craft, "VehicleState").velocity
                table.insert(list, { net.id(craft), entity.get(craft, "Model3d").model, t.translation, t.rotation, v })
            end
        end
    end
    net.broadcast("avions/radar", { list = list })
end

local function show(rules: number, aboard: { [number]: number })
    local state = entity.get(rules, "Data")
    local inside: { [number]: boolean } = {}
    for _, id in zone.inside(rules) do
        inside[id] = true
    end
    local ranking = {}
    local list = net.players()
    for _, p in list do
        local run = progress(p.entity)
        if aboard[p.entity] or inside[p.entity] or run.score > 0 then
            table.insert(ranking, { name = p.name, score = run.score, best = run.best })
        end
    end
    table.sort(ranking, function(a, b)
        return a.score > b.score
    end)
    local course = nil
    if world.tick() % 40 == 0 then
        -- Le parcours, renvoyé toutes les 2 s : un joueur qui arrive le reçoit aussi.
        course = { rings = {}, targets = {} }
        for i = 1, RINGS do
            local at, yaw = place("avions/anneau_" .. i)
            local id = find("avions/anneau_" .. i)
            if at and id then
                table.insert(course.rings, { at[1], at[2], at[3], math.deg(yaw), entity.get(id, "Data").radius })
            end
        end
        for i = 1, TARGETS do
            table.insert(course.targets, (place("avions/cible_" .. i)))
        end
    end
    for _, p in list do
        local craft = aboard[p.entity]
        local data = entity.get(p.entity, "Data") or {}
        if craft or inside[p.entity] then
            if not data.avions_hud then
                entity.patch(p.entity, "Data", { avions_hud = true })
            end
            local run = progress(p.entity)
            local flying = nil
            if craft then
                local panel = vehicle.instruments(craft)
                local own = entity.get(craft, "Data")
                flying = {
                    craft = net.id(craft),
                    kind = own.kind,
                    pilot = own.pilot == p.entity,
                    speed = panel.airspeed_kmh,
                    stall = panel.stall_kmh or 0,
                    gas = panel.throttle_percent,
                    height = panel.height_m,
                    engine = panel.engine_on,
                    lap = if run.lap >= 0 then (world.tick() - run.lap) / 20 else -1,
                }
            end
            net.send(p.entity, "avions/hud", {
                visible = true,
                me = net.id(p.entity),
                phase = state.phase,
                time = math.ceil(state.time),
                score = run.score,
                step = run.step,
                best = state.best,
                best_name = state.best_name,
                lap_avion = state.lap_avion,
                name_avion = state.name_avion,
                lap_helico = state.lap_helico,
                name_helico = state.name_helico,
                ranking = ranking,
                flying = flying,
                course = course,
            })
        elseif data.avions_hud then
            data.avions_hud = nil
            entity.set(p.entity, "Data", data)
            net.send(p.entity, "avions/hud", { visible = false })
        end
    end
end

function on_tick(dt: number)
    local rules = find("avions/regles")
    if rules == nil then
        return
    end
    local crafts: { [number]: boolean } = {}
    local flying = false
    for i = 1, CRAFTS do
        local craft = find("avions/appareil_" .. i)
        if craft then
            crafts[craft] = true
            flying = update_craft(rules, craft, dt, (world.tick() + i) % 10 == 0) or flying
        end
    end
    local aboard: { [number]: number } = {}
    for _, p in net.players() do
        local craft = dress(p.entity, crafts)
        if craft then
            aboard[p.entity] = craft
        end
    end
    local state = entity.get(rules, "Data")
    if state.phase == "attente" then
        if flying then
            start_round(rules)
        end
    else
        state.time = math.max(0, state.time - dt)
        if state.time == 0 then
            if state.phase == "manche" then
                state.phase, state.time = "pause", BREAK
                for _, p in net.players() do
                    local score = progress(p.entity).score
                    if score > state.best then
                        state.best, state.best_name = score, p.name
                    end
                end
            else
                state.phase = "attente"
            end
        end
        entity.set(rules, "Data", state)
    end
    if world.tick() % 5 == 0 then
        show(rules, aboard)
    elseif world.tick() % 5 == 2 then
        radar()
    end
end
