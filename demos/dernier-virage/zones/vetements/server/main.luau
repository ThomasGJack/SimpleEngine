--!strict
-- La soufflerie : deux équipes ont 90 secondes pour souffler les ballons dans le but adverse.
-- E sur un levier allume ou éteint le ventilateur voisin. Un ventilateur qui souffle trop
-- longtemps chauffe et s'arrête. À mi-manche, une petite tornade traverse le terrain.
-- À côté, un levier règle le vent d'un podium où défilent des mannequins.
--
-- Tout l'état est dans les composants « Data » : la manche dans « vetements/regles », la chaleur
-- dans le ventilateur, le dernier souffleur dans le ballon, l'équipe et les points dans le joueur.
-- Les places sont écrites dans le repère de « vetements/origine » : déplacer ou tourner toute la
-- zone ne demande aucun réglage. Le vent général appartient à la carte, on n'y touche jamais.

local ROUND: number = 90 -- durée d'une manche (s)
local BREAK: number = 10 -- pause avant la remise en place (s)
local HEAT: number = 9 -- un ventilateur tient ce temps avant de surchauffer (s)
local COOL: number = 5 -- puis refroidit en ce temps (s)
local SWEEP: number = 15 -- débattement des ventilateurs (degrés)
local FANS: number = 6
local BALLS: number = 5
local BOXES: number = 6
local CX: number = -9 -- axe du terrain
local HALF: number = 18 -- demi-longueur du terrain
local STORM_FROM: number, STORM_TO: number = 55, 38 -- temps restant pendant la tornade (s)
local PODIUM: { number } = { 0, 6, 12, 20 } -- vent du podium à chaque cran (m/s)
local WALKERS: { number } = { 1, 3, 5 } -- mannequins qui défilent
local STAGE: { number } = { 11, 23.5, -19, 1.25, 0.6 } -- podium : x de début et de fin, z, écart, hauteur
local STEP: number = 0.1 -- pas de la logique : un tick sur deux (s)

-- Numéros déjà trouvés, pour ne pas parcourir la scène à chaque tick. Une simple mémoire de
-- recherche : elle se refait seule après un rechargement du script ou de la scène.
local known: { [string]: number } = {}
local next_search: number = 0

local function find(short: string): number?
    local name = "vetements/" .. short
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

type Place = { x: number, y: number, z: number, turn: number, cos: number, sin: number }

local function origin(): Place
    local id = find("origine")
    if id == nil then
        return { x = 0, y = 0, z = 0, turn = 0, cos = 1, sin = 0 }
    end
    local t = entity.get(id, "Transform3d")
    local turn = if t.rotation then t.rotation[2] else 0
    local a = math.rad(turn)
    return { x = t.translation[1], y = t.translation[2], z = t.translation[3], turn = turn, cos = math.cos(a), sin = math.sin(a) }
end

-- Du repère de la zone au monde, et retour.
local function to_world(o: Place, x: number, y: number, z: number): { number }
    return { o.x + x * o.cos + z * o.sin, o.y + y, o.z - x * o.sin + z * o.cos }
end

local function to_zone(o: Place, p: { number }): (number, number, number)
    local dx, dz = p[1] - o.x, p[3] - o.z
    return dx * o.cos - dz * o.sin, p[2] - o.y, dx * o.sin + dz * o.cos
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

local function nearest_player(players: { number }, at: { number }): number
    local best, best_d = 0, 3.5
    for _, id in players do
        local p = entity.get(id, "Transform3d").translation
        local d = math.sqrt((p[1] - at[1]) ^ 2 + (p[3] - at[3]) ^ 2)
        if d < best_d then
            best, best_d = id, d
        end
    end
    return best
end

local function team_sizes(players: { number }): { [string]: number }
    local sizes = { rouge = 0, bleu = 0 }
    for _, id in players do
        local data = entity.get(id, "Data")
        local team = if data then data.vent_team else nil
        if team == "rouge" or team == "bleu" then
            sizes[team] += 1
        end
    end
    return sizes
end

local function take_cape(player: number)
    local cape = (entity.get(player, "Data") or {}).vent_cape
    if cape and cape ~= 0 and entity.exists(cape) and entity.get(cape, "Name") == "vetements/cape" then
        entity.delete(cape)
    end
    entity.patch(player, "Data", { vent_cape = 0 })
end

-- Un joueur parti sans saluer (coupure) laisse sa cape : on la retire.
local function sweep_capes()
    for _, id in world.query("Name", "WindCloth", "Data") do
        if entity.get(id, "Name") == "vetements/cape" and not entity.exists(entity.get(id, "Data").player) then
            entity.delete(id)
        end
    end
end

local function join_team(rules: number, player: number)
    local sizes = team_sizes(players_inside(rules))
    local team = if sizes.bleu < sizes.rouge then "bleu" else "rouge"
    entity.patch(player, "Data", { vent_team = team, vent_points = 0 })
    local tint = if team == "rouge" then { 1, 0.45, 0.4, 1 } else { 0.45, 0.6, 1, 1 }
    entity.patch(player, "Model3d", { tint = tint })
    -- Cape aux couleurs de l'équipe, accrochée au dos : le vent du terrain la soulève.
    take_cape(player)
    local color = if team == "rouge" then { 0.6, 0.02, 0.015 } else { 0.015, 0.09, 0.5 }
    local cape = entity.create({
        Name = "vetements/cape",
        Transform3d = { translation = { 0, 0, 0 } },
        -- Sans modèle, un objet créé en cours de partie n'est pas envoyé aux joueurs : l'agrafe est obligatoire.
        Model3d = { model = "models/vetements/agrafe.glb" },
        BoneSocket = { bone = "torse" },
        WindCloth = { size = { 0.54, 1.1 }, pins = "top", density = 0.2, color = color },
        Data = { player = player },
    })
    entity.attach(cape, player, { translation = { -0.27, 0.32, 0.2 } })
    entity.patch(player, "Data", { vent_cape = cape })
end

function on_enter(self: number, player: number)
    if entity.get(self, "Name") ~= "vetements/regles" or not entity.get(player, "Player") then
        return
    end
    sweep_capes()
    entity.patch(player, "Data", { vent_team = "", vent_points = 0 })
    join_team(self, player)
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") ~= "vetements/regles" or not entity.exists(player) or not entity.get(player, "Player") then
        return
    end
    take_cape(player)
    entity.patch(player, "Data", { vent_team = "" })
    entity.patch(player, "Model3d", { tint = { 1, 1, 1, 1 } })
    net.send(player, "vetements/hud", { visible = false })
end

-- Pose un objet libre, immobile, à une place de la zone.
local function put(o: Place, id: number, x: number, y: number, z: number)
    entity.patch(id, "Transform3d", { translation = to_world(o, x, y, z), rotation = { 0, o.turn, 0 } })
    physics.set_velocity(id, { 0, 0, 0 })
end

local function reset_balls(o: Place)
    for index = 1, BALLS do
        local ball = find("ballon_" .. index)
        if ball then
            local home = entity.get(ball, "Data").home
            put(o, ball, home[1], home[2], home[3])
            entity.patch(ball, "Data", { by = 0, out = 0 })
        end
    end
end

local function start_round(rules: number, o: Place)
    entity.patch(rules, "Data", { phase = "manche", time = ROUND, red = 0, blue = 0 })
    reset_balls(o)
    for _, id in players_inside(rules) do
        entity.patch(id, "Data", { vent_points = 0 })
    end
    net.broadcast("vetements/son", { sound = "audio/ui_accept.ogg" })
end

local function set_light(name: string, color: { number }, glow: { number })
    local light = find(name)
    if light then
        entity.patch(light, "Material3d", { base_color = { color[1], color[2], color[3], 1 }, emissive = glow })
    end
end

local function set_wind(index: number, fan: number, on: boolean, speed: number)
    entity.patch(fan, "WindSource", { on = on, speed = speed })
    local blades = find("helice_" .. index)
    if blades then
        entity.patch(blades, "Animator", { speed = if on then math.min(2, speed / 9) else 0 })
    end
end

-- Sans adversaire, une équipe vide est tenue par la machine : elle allume quand un ballon
-- passe devant son ventilateur.
local function machine_wants(o: Place, fan: number): boolean
    local t = entity.get(fan, "Transform3d")
    local fx, _, fz = to_zone(o, t.translation)
    local a = math.rad(t.rotation[2] - o.turn)
    for index = 1, BALLS do
        local ball = find("ballon_" .. index)
        if ball then
            local x, _, z = to_zone(o, entity.get(ball, "Transform3d").translation)
            local dx, dz = x - fx, z - fz
            local along = dx * math.sin(a) + dz * math.cos(a)
            local across = math.abs(dx * math.cos(a) - dz * math.sin(a))
            if along > 1 and along < 17 and across < 2 then
                return true
            end
        end
    end
    return false
end

local function fans(rules: number, o: Place, players: { number })
    local state = entity.get(rules, "Data")
    local sizes = team_sizes(players)
    local seconds = world.tick() / 20
    for index = 1, FANS do
        local fan, lever, blades = find("ventilateur_" .. index), find("levier_" .. index), find("helice_" .. index)
        if fan and lever and blades then
            local data = entity.get(fan, "Data")
            local on = entity.get(fan, "WindSource").on
            local latched = entity.get(lever, "NavDoor").latched
            -- La tête balaie, chacune à son rythme.
            local yaw = o.turn + data.yaw + SWEEP * math.sin(seconds * (0.45 + 0.07 * index) + index * 2)
            entity.patch(fan, "Transform3d", { rotation = { 4, yaw, 0 } })
            entity.patch(blades, "Transform3d", { rotation = { 4, yaw, 0 } })

            local want = latched
            if state.phase == "manche" and sizes[data.team] == 0 and not data.hot then
                -- Un cran sur dix seulement : la machine réagit moins vite qu'un joueur.
                if (world.tick() + index * 4) % 40 < 2 then
                    want = machine_wants(o, fan)
                else
                    want = on
                end
            end
            if data.hot or state.phase == "pause" then
                want = false
            end
            if want ~= latched then
                entity.patch(lever, "NavDoor", { latched = want })
            end
            if want and not on and state.phase == "attente" then
                start_round(rules, o)
                state = entity.get(rules, "Data")
            end
            local changed = want ~= on
            if changed then
                set_wind(index, fan, want, data.speed)
                if want then
                    data.by = nearest_player(players, entity.get(lever, "Transform3d").translation)
                end
            end
            local was_hot = data.hot
            data.heat = math.clamp(data.heat + (if want then STEP / HEAT else -STEP / COOL), 0, 1)
            if data.heat >= 1 then
                data.hot = true
            elseif data.heat <= 0 then
                data.hot = false
            end
            local warm = data.heat > 0.7
            if changed or was_hot ~= data.hot or warm ~= (data.warm or false) then
                data.warm = warm
                if data.hot then
                    set_light("voyant_" .. index, { 0.9, 0.05, 0.02 }, { 3, 0.1, 0.05 })
                elseif want and warm then
                    set_light("voyant_" .. index, { 1, 0.45, 0.02 }, { 3, 1.2, 0.05 })
                elseif want then
                    set_light("voyant_" .. index, { 0.1, 0.8, 0.15 }, { 0.2, 2.4, 0.4 })
                else
                    set_light("voyant_" .. index, { 0.12, 0.12, 0.12 }, { 0, 0, 0 })
                end
            end
            if changed or was_hot ~= data.hot or data.heat > 0 then
                entity.set(fan, "Data", data)
            end
        end
    end
end

type Jet = { fan: number, by: number, at: { number }, axis: { number }, speed: number, radius: number }

-- Ventilateurs du terrain en marche : place, sens et force de leur jet.
local function jets(): { Jet }
    local list = {}
    for index = 1, FANS do
        local fan = find("ventilateur_" .. index)
        local source = if fan then entity.get(fan, "WindSource") else nil
        if fan and source and source.on then
            local t = entity.get(fan, "Transform3d")
            local down, yaw = math.rad(t.rotation[1]), math.rad(t.rotation[2])
            table.insert(list, {
                fan = fan,
                by = entity.get(fan, "Data").by,
                at = t.translation,
                axis = { math.sin(yaw) * math.cos(down), -math.sin(down), math.cos(yaw) * math.cos(down) },
                speed = source.speed,
                radius = source.radius,
            })
        end
    end
    return list
end

-- Souffle des ventilateurs en un point (m/s), et celui qui souffle le plus fort. Même loi que le
-- moteur : un jet rond garde sa force sur six diamètres, puis s'élargit et ralentit.
local function blow_at(list: { Jet }, p: { number }): ({ number }, Jet?)
    local sum, best, best_v = { 0, 0, 0 }, nil, 0.8
    for _, jet in list do
        local dx, dy, dz = p[1] - jet.at[1], p[2] - jet.at[2], p[3] - jet.at[3]
        local along = dx * jet.axis[1] + dy * jet.axis[2] + dz * jet.axis[3]
        if along > 0 and along < 20 * jet.radius then
            local across2 = dx * dx + dy * dy + dz * dz - along * along
            local spread = math.max(1, along / (12 * jet.radius))
            local v = jet.speed / spread * math.exp(-across2 / (2 * (jet.radius * spread) ^ 2))
            for k = 1, 3 do
                sum[k] += jet.axis[k] * v
            end
            if v > best_v then
                best, best_v = jet, v
            end
        end
    end
    return sum, best
end

-- Le vent de la carte ne doit pas décider du match : les filets l'arrêtent. On retire de la
-- poussée d'un ballon la part qui ne vient pas des ventilateurs.
local function shelter(ball: number, blow: { number })
    local push = wind.push(ball)
    local air, v = push.wind, push.velocity
    local extra = math.sqrt((air[1] - blow[1]) ^ 2 + (air[2] - blow[2]) ^ 2 + (air[3] - blow[3]) ^ 2)
    if extra < 0.4 then
        return
    end
    local now = (air[1] - v[1]) ^ 2 + (air[2] - v[2]) ^ 2 + (air[3] - v[3]) ^ 2
    local drag = if now > 0.5 then push.newtons / now else 0.2
    local wx, wy, wz = blow[1] - v[1], blow[2] - v[2], blow[3] - v[3]
    local wished = drag * math.sqrt(wx * wx + wy * wy + wz * wz)
    physics.impulse(ball, {
        (wished * wx - push.force[1]) * STEP,
        (wished * wy - push.force[2]) * STEP,
        (wished * wz - push.force[3]) * STEP,
    })
end

local function balls(rules: number, o: Place, list: { Jet })
    local state = entity.get(rules, "Data")
    local storm = state.phase == "manche" and state.time < STORM_FROM and state.time > STORM_TO
    for index = 1, BALLS do
        local ball = find("ballon_" .. index)
        if ball then
            local at = entity.get(ball, "Transform3d").translation
            local x, y, z = to_zone(o, at)
            local blow, jet = blow_at(list, at)
            if not storm then
                shelter(ball, blow)
            end
            local data = entity.get(ball, "Data")
            local lost = math.abs(x - CX) > 9.3 or math.abs(z) > 21.4 or y < -1 or y > 15
            local goal = math.abs(z) > HALF + 0.7 and math.abs(x - CX) < 3.1 and not lost
            if jet then
                data.by = jet.by
            end
            if goal and data.out == 0 and state.phase == "manche" then
                -- Le but du sud est rouge : un ballon qui y entre compte pour les bleus.
                local team = if z > 0 then "bleu" else "rouge"
                if team == "rouge" then
                    state.red += data.points
                else
                    state.blue += data.points
                end
                entity.patch(rules, "Data", { red = state.red, blue = state.blue })
                local by = data.by
                if by ~= 0 and entity.exists(by) and entity.get(by, "Player") then
                    local player = entity.get(by, "Data") or {}
                    if player.vent_team == team then
                        entity.patch(by, "Data", { vent_points = (player.vent_points or 0) + data.points })
                    end
                end
                net.broadcast("vetements/son", { sound = "audio/score.ogg" })
            end
            -- Dans un but, hors du terrain ou coincé loin du centre : retour au milieu.
            local v = physics.velocity(ball) :: any
            local stuck = math.abs(z) > 7 and v[1] ^ 2 + v[2] ^ 2 + v[3] ^ 2 < 0.05
            if goal or lost then
                data.out += STEP
            elseif stuck then
                data.out += 0.02
            else
                data.out = 0
            end
            if data.out >= 1 then
                data.out, data.by = 0, 0
                put(o, ball, CX + 5 * math.sin(world.tick() + index * 2.4), 3 + index * 0.3, 1.5 * math.cos(world.tick() * 1.7))
            end
            entity.set(ball, "Data", data)
        end
    end
end

local function tornado(rules: number, o: Place)
    local id = find("tornade")
    if id == nil then
        return
    end
    local state = entity.get(rules, "Data")
    local on = state.phase == "manche" and state.time < STORM_FROM and state.time > STORM_TO
    local source = entity.get(id, "WindSource")
    if on then
        local a = (STORM_FROM - state.time) / (STORM_FROM - STORM_TO) * math.pi * 2
        local at = to_world(o, CX + 6 * math.sin(a), 0, 11 * math.sin(a * 2))
        entity.patch(id, "Transform3d", { translation = at })
    elseif source.on then
        entity.patch(id, "Transform3d", { translation = to_world(o, CX, -30, 0) })
    end
    if on ~= source.on then
        entity.patch(id, "WindSource", { on = on })
    end
end

local function podium(rules: number, o: Place)
    local lever = find("levier_podium")
    if lever == nil then
        return
    end
    local state = entity.get(rules, "Data")
    local latched = entity.get(lever, "NavDoor").latched
    if latched and state.calm < 0.05 then
        local level = (state.podium + 1) % #PODIUM
        local speed = PODIUM[level + 1]
        for index = FANS + 1, FANS + 2 do
            local fan = find("ventilateur_" .. index)
            if fan then
                set_wind(index, fan, speed > 0, math.max(speed, 1))
            end
        end
        local glow = level / 3
        set_light("voyant_podium", { 0.12 + 0.8 * glow, 0.12 + 0.4 * glow, 0.1 }, { 3 * glow, 1.6 * glow, 0.2 * glow })
        entity.patch(rules, "Data", { podium = level, calm = 0.6 })
    elseif state.calm > 0 then
        state.calm = math.max(0, state.calm - STEP)
        if state.calm < 0.05 and latched then
            entity.patch(lever, "NavDoor", { latched = false })
        end
        entity.patch(rules, "Data", { calm = state.calm })
    end
end

-- Les cartons à chapeau emportés reviennent quand le vent du podium est coupé, ou s'ils sont
-- partis trop loin.
local function boxes(rules: number, o: Place)
    local calm = entity.get(rules, "Data").podium == 0
    for index = 1, BOXES do
        local box = find("carton_" .. index)
        if box then
            local home = entity.get(box, "Data").home
            local x, _, z = to_zone(o, entity.get(box, "Transform3d").translation)
            local away = (x - home[1]) ^ 2 + (z - home[3]) ^ 2
            if away > 144 or (calm and away > 0.1) then
                put(o, box, home[1], home[2] + 0.02, home[3])
            end
        end
    end
end

-- Mannequins qui défilent : leur place ne dépend que de l'heure du serveur.
local function parade(o: Place)
    local x1, x2, z, gap, height = STAGE[1], STAGE[2], STAGE[3], STAGE[4], STAGE[5]
    local long, short = x2 - x1, 2 * gap
    local loop = 2 * (long + short)
    for rank, index in WALKERS do
        local id = find("mannequin_" .. index)
        if id then
            local d = (world.tick() / 20 * 1.15 + loop * rank / #WALKERS) % loop
            local px, pz, yaw
            if d < long then
                px, pz, yaw = x1 + d, z + gap, -90
            elseif d < long + short then
                px, pz, yaw = x2, z + gap - (d - long), 0
            elseif d < 2 * long + short then
                px, pz, yaw = x2 - (d - long - short), z - gap, 90
            else
                px, pz, yaw = x1, z - gap + (d - 2 * long - short), 180
            end
            entity.patch(id, "Transform3d", { translation = to_world(o, px, height, pz), rotation = { 0, o.turn + yaw + 180, 0 } })
        end
    end
end

local function show(rules: number, players: { number })
    local state = entity.get(rules, "Data")
    local ranking = {}
    for _, id in players do
        local data = entity.get(id, "Data") or {}
        table.insert(ranking, { name = entity.get(id, "Player").name, team = data.vent_team or "", score = data.vent_points or 0 })
    end
    table.sort(ranking, function(a, b)
        return a.score > b.score
    end)
    local sizes = team_sizes(players)
    for _, id in players do
        local data = entity.get(id, "Data") or {}
        net.send(id, "vetements/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            red = state.red,
            blue = state.blue,
            best = state.best,
            team = data.vent_team or "",
            machine = sizes.rouge == 0 or sizes.bleu == 0,
            storm = state.phase == "manche" and state.time < STORM_FROM + 3 and state.time > STORM_TO,
            podium = PODIUM[state.podium + 1],
            ranking = ranking,
        })
    end
end

function on_tick(dt: number)
    if world.tick() % 2 ~= 0 then
        return
    end
    local rules = find("regles")
    if rules == nil then
        return
    end
    local o = origin()
    local players = players_inside(rules)
    if #players > 0 then
        parade(o)
        podium(rules, o)
    end
    if world.tick() % 100 == 0 then
        boxes(rules, o)
    end
    fans(rules, o, players)
    local state = entity.get(rules, "Data")
    if state.phase ~= "attente" or #players > 0 then
        balls(rules, o, jets())
    end
    if state.phase ~= "attente" then
        tornado(rules, o)
        local time = math.max(0, state.time - STEP)
        entity.patch(rules, "Data", { time = time })
        if time == 0 then
            state = entity.get(rules, "Data")
            if state.phase == "manche" then
                entity.patch(rules, "Data", { phase = "pause", time = BREAK, best = math.max(state.best, state.red, state.blue) })
                net.broadcast("vetements/son", { sound = "audio/ui_accept.ogg" })
            else
                entity.patch(rules, "Data", { phase = "attente" })
                reset_balls(o)
            end
        end
    end
    if world.tick() % 10 == 0 then
        show(rules, players)
    end
end
