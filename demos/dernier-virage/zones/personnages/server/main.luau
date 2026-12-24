--!strict
-- Personnages de Dernier Virage, côté serveur : tenue, animation, chutes et accidents.
-- Le serveur le lance avec --resources zones.
--
-- Le moteur marche, court, saute, s'assoit et donne l'allure au graphe d'animation. Ici, on
-- décide seulement quand un corps cède. Tout l'état est dans le composant `Data` du joueur.

local MODELS: { string } = { "malo", "ines", "kenzo", "lea", "bastien", "awa", "henri", "tariq" }
local FOLDER: string = "models/personnages/"
local GRAPH: string = "anim/personnage.seanimgraph"
local LOCK: string = "personnages" -- signature de notre MoveLock

local CAR_HIT: number = 2.5 -- vitesse relative (m/s) à partir de laquelle une voiture renverse
local CAR_KEEP: number = 0.75 -- part de la vitesse de la voiture donnée au piéton
local CAR_HALF: { number } = { 1.0, 2.4 } -- demi-largeur et demi-longueur d'une voiture (m)
local BODY: number = 0.3 -- rayon du piéton (m)
local EJECT: number = math.huge -- le moteur éjecte déjà les occupants ; 11 m/s pour le refaire ici
local HARD_FALL: number = -8.5 -- vitesse de chute (m/s) qui fait tomber : environ 3,7 m de haut
local BLAST: number = 1.5 -- vitesse (m/s) donnée par un souffle à partir de laquelle on tombe

-- Gestes que le joueur peut demander, et os concernés (vide : tout le corps).
local GESTURES: { [string]: { string } } = {
    salut = { "torse" },
    applaudir = { "torse" },
    pouce = { "torse" },
    telephone = { "torse" },
    bras_croises = { "torse" },
    montrer = { "torse" },
    poignee_de_main = { "torse" },
    danse = {},
}

local function data_of(id: number): any
    return entity.get(id, "Data") or {}
end

local function dress(player: number, rank: number)
    local name = MODELS[(rank - 1) % #MODELS + 1]
    entity.set(player, "Model3d", { model = FOLDER .. name .. "_lod0.glb", tint = { 1, 1, 1, 1 } })
    entity.set(player, "AnimGraph", { graph = GRAPH })
    entity.set(player, "FootIk", {})
    entity.set(player, "ActiveRagdoll", {})
    entity.patch(player, "Data", { tenue = name })
end

-- Entité qui garde l'état de ces règles, retrouvée après un rechargement.
local function rules(): number
    for _, id in world.query("Name", "Data") do
        if entity.get(id, "Name") == "personnages/regles" then
            return id
        end
    end
    return entity.create({ Name = "personnages/regles", Data = { arrivees = 0 } })
end

-- Met un corps au sol avec cette vitesse (m/s).
local function knock_down(player: number, velocity: { x: number, y: number, z: number })
    entity.set(player, "MoveLock", { by = LOCK })
    anim.push(player, velocity)
end

-- Éjecte le joueur de sa voiture, par-dessus le capot.
local function eject(player: number, car: number, before: { number })
    local seated = entity.get(player, "Seated")
    local seats = entity.get(car, "Seats")
    seats.occupants[seated.seat + 1] = nil
    entity.set(car, "Seats", seats)
    entity.remove(player, "Seated")
    local place = entity.get(player, "Transform3d")
    -- Au-dessus du toit : devant, il pourrait se trouver dans le mur que la voiture a heurté.
    place.translation[2] += 1.5
    entity.set(player, "Transform3d", place)
    knock_down(player, { x = before[1] * 0.45, y = 3.5, z = before[3] * 0.45 })
end

-- Voitures : perte de vitesse brutale, puis piétons touchés.
local function update_cars(walkers: { number })
    for _, car in world.query("VehicleState", "Seats") do
        local state = entity.get(car, "VehicleState")
        local now: { number } = state.velocity
        local data = data_of(car)
        local before: { number } = data.vitesse_avant or { 0, 0, 0 }
        local lost = math.sqrt(before[1] ^ 2 + before[3] ^ 2) - math.sqrt(now[1] ^ 2 + now[3] ^ 2)
        if lost > EJECT then
            for _, player in world.query("Player", "Seated") do
                if entity.get(player, "Seated").vehicle == car then
                    eject(player, car, before)
                end
            end
        end
        local fast = math.max(math.abs(now[1]), math.abs(now[3])) > 0.5
        -- Une voiture arrêtée ne coûte rien : son souvenir est mis à zéro une seule fois.
        if fast or before[1] ~= 0 or before[3] ~= 0 then
            entity.patch(car, "Data", { vitesse_avant = if fast then now else { 0, 0, 0 } })
        end
        if fast then
            local place: { number } = entity.get(car, "Transform3d").translation
            local forward = { -math.sin(state.yaw), -math.cos(state.yaw) }
            for _, player in walkers do
                local at: { number } = entity.get(player, "Transform3d").translation
                local dx, dy, dz = at[1] - place[1], at[2] - place[2], at[3] - place[3]
                local along = dx * forward[1] + dz * forward[2]
                local side = dx * -forward[2] + dz * forward[1]
                -- Vitesse de la voiture vers le piéton.
                local reach = math.sqrt(dx * dx + dz * dz)
                local closing = (now[1] * dx + now[3] * dz) / math.max(reach, 0.1)
                if
                    math.abs(side) < CAR_HALF[1] + BODY
                    and math.abs(along) < CAR_HALF[2] + BODY + closing * 0.05
                    and math.abs(dy) < 1.8
                    and closing > CAR_HIT
                then
                    knock_down(player, {
                        x = now[1] * CAR_KEEP,
                        y = math.min(1 + closing * 0.15, 4),
                        z = now[3] * CAR_KEEP,
                    })
                end
            end
        end
    end
end

-- Explosions : le moteur ne pousse que les corps physiques, pas les joueurs. On calcule leur
-- élan ici ; un mur ne les abrite pas encore.
local function update_blasts(on_foot: { number })
    local blasts = gas.state({}).blasts
    if #blasts == 0 then
        return
    end
    local state = rules()
    local seen = data_of(state).souffle
    if blasts[#blasts].id == seen then
        return
    end
    entity.patch(state, "Data", { souffle = blasts[#blasts].id })
    for i = #blasts, 1, -1 do
        local blast = blasts[i]
        if blast.id == seen then
            break
        end
        -- Loi d'échelle de Hopkinson : l'effet dépend de la distance divisée par la racine
        -- cubique de la charge.
        local size = blast.tnt_kg ^ (1 / 3)
        for _, player in on_foot do
            local at: { number } = entity.get(player, "Transform3d").translation
            local dx, dz = at[1] - blast.position[1], at[3] - blast.position[3]
            local reach = math.max(math.sqrt(dx * dx + dz * dz + (at[2] - blast.position[2]) ^ 2), 0.3)
            local speed = math.min(22 * size * (size / reach) ^ 1.6, 14)
            if speed > BLAST then
                knock_down(player, { x = dx / reach * speed, y = speed * 0.5, z = dz / reach * speed })
            end
        end
    end
end

function on_start()
    net.on("geste", "on_gesture")
end

function on_player_join(player: number, _name: string)
    local state = rules()
    local rank = (data_of(state).arrivees or 0) + 1
    entity.patch(state, "Data", { arrivees = rank })
    dress(player, rank)
end

-- Un joueur demande un geste : { nom = "salut" }.
function on_gesture(data: any, player: number)
    local bones = if type(data) == "table" then GESTURES[data.nom] else nil
    if bones == nil or entity.get(player, "Seated") ~= nil or entity.get(player, "MoveLock") ~= nil then
        return
    end
    if #bones == 0 then
        anim.play_emote(player, data.nom)
    else
        anim.play_emote(player, data.nom, bones)
    end
end

function on_tick(_dt: number)
    local walkers: { number } = {} -- debout : une voiture les renverse
    local on_foot: { number } = {} -- même à terre : un souffle les emporte
    for _, player in world.query("Player", "ActiveRagdoll", "Transform3d") do
        local standing = anim.ragdoll_state(player) == "standing"
        local lock = entity.get(player, "MoveLock")
        if entity.get(player, "Seated") == nil then
            table.insert(on_foot, player)
        end
        if standing then
            if lock ~= nil and lock.by == LOCK and entity.get(player, "ActiveRagdoll").timer > 0.1 then
                entity.remove(player, "MoveLock")
            end
            if entity.get(player, "Seated") == nil then
                table.insert(walkers, player)
                local params = entity.get(player, "AnimGraph").params
                local rise = params["walk.rise"] or 0
                local data = data_of(player)
                if (data.chute or 0) < HARD_FALL and params["walk.grounded"] ~= 0 then
                    -- Il s'effondre vers l'avant.
                    local yaw = math.rad(entity.get(player, "Transform3d").rotation[2])
                    knock_down(player, { x = -math.sin(yaw) * 4, y = -1, z = -math.cos(yaw) * 4 })
                end
                if rise ~= (data.chute or 0) then
                    entity.patch(player, "Data", { chute = rise })
                end
            end
        elseif lock == nil and anim.ragdoll_state(player) ~= "stumbling" then
            entity.set(player, "MoveLock", { by = LOCK })
        end
    end
    update_cars(walkers)
    update_blasts(on_foot)
end
