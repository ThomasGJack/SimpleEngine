--!strict
-- La ferme du col : une équipe a deux minutes pour sauver la récolte. E fait tout : remplir
-- l'arrosoir au puits, arroser une parcelle assoiffée, récolter ce qui est mûr, poser le panier à
-- la grange. Les cerfs et les oies viennent manger : on leur court après. L'hiver, le champ dort :
-- on porte du foin aux mangeoires, on rentre le bois pris dans la glace et on chasse les loups.
--
-- Tout l'état est dans les composants « Data » : la manche dans « saisons/regles », chaque parcelle
-- et chaque mangeoire dans la sienne, la charge et les points d'un joueur dans le joueur (champ
-- « saisons »). Les lieux sont des entités : déplacer la zone ne demande aucun réglage. La date et la
-- météo sont celles de la carte ; ce script ne les change jamais.

local ROUND: number = 120 -- durée d'une manche (s)
local BREAK: number = 14 -- pause avant de recommencer (s)
local PLOTS: number = 8
local TROUGHS: number = 4
local LOGS: number = 6
local CAN: number = 3 -- parcelles arrosées avec un arrosoir plein
local BASKET: number = 2 -- parcelles dans un panier
local HAY: number = 2 -- bottes portées
local WOOD: number = 2 -- fagots portés
local DRY: number = 32 -- une parcelle assoiffée meurt après ce temps (s)
local FULL: number = 26 -- une mangeoire se vide en ce temps (s)
local CALM: number = 4 -- temps de course pour chasser un troupeau (s)
local AREA: number = 4.7 * 4.7

type Vec = { number }
type Choice = { act: string, target: number?, text: string }

-- Part récoltée de chaque culture (docs du moteur), pour que toutes donnent 10 kg par parcelle.
local SHARE: { [string]: number } = { corn = 0.5, tomato = 0.6, wheat = 0.45, sunflower = 0.3, potato = 0.75 }
local LABEL: { [string]: string } =
    { corn = "maïs", tomato = "tomates", wheat = "blé", sunflower = "tournesols", potato = "pommes de terre" }

-- Numéros déjà trouvés : une simple mémoire de recherche, qui se refait seule après un rechargement.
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

local function at(id: number): Vec
    return entity.get(id, "Transform3d").translation
end

local function gap(a: Vec, b: Vec): number
    return math.sqrt((a[1] - b[1]) ^ 2 + (a[3] - b[3]) ^ 2)
end

local function near(name: string, p: Vec): number
    local id = find(name)
    return if id then gap(at(id), p) else math.huge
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

-- Charge et points d'un joueur.
local function bag(player: number): any
    local data = entity.get(player, "Data")
    return (data and data.saisons)
        or { points = 0, water = 0, load = 0, value = 0, hay = 0, wood = 0, note = "", note_until = 0 }
end

local function keep(player: number, b: any)
    entity.patch(player, "Data", { saisons = b })
end

local function effect(kind: string, p: Vec, height: number?)
    net.broadcast("saisons/effet", { kind = kind, x = p[1], y = p[2] + (height or 0.6), z = p[3] })
end

-- Points de l'équipe et d'un joueur, avec un mot affiché chez lui.
local function award(rules: number, player: number?, points: number, note: string)
    local state = entity.get(rules, "Data")
    entity.patch(rules, "Data", { score = math.max(0, state.score + points) })
    if player and entity.exists(player) then
        local b = bag(player)
        b.points += math.max(0, points)
        b.note, b.note_until = note, world.tick() + 50
        keep(player, b)
    end
end

local function tell(player: number, note: string)
    local b = bag(player)
    b.note, b.note_until = note, world.tick() + 50
    keep(player, b)
end

-- L'hiver, ou quand la neige couvre le champ, le jeu change d'objectif.
local function season_mode(): string
    local ok, now = pcall(season.state)
    if not ok then
        return "ete"
    end
    return if now.season == "winter" or now.snow_cm > 2 then "hiver" else "ete"
end

---------------------------------------------------------------------------------------------------
-- Parcelles : de vraies plantations du moteur. Le jeu fixe leur santé à chaque étape, car une vraie
-- culture met des mois ; plants.water, plants.harvest, plants.cut et plants.sow font le travail.

type Look = { height: number, turn: number, bloom: number, fruit: number, wet: number }
local LOOKS: { [string]: Look } = {
    semis = { height = 0.3, turn = 0, bloom = 0, fruit = 0, wet = 0.5 },
    soif = { height = 0.55, turn = 0.8, bloom = 0, fruit = 0, wet = 0 },
    pousse = { height = 0.85, turn = 0, bloom = 1, fruit = 0, wet = 1 },
    mur = { height = 1, turn = 0.12, bloom = 0, fruit = 1, wet = 0.6 },
    repos = { height = 0.12, turn = 1, bloom = 0, fruit = 0, wet = 0.4 },
}

local function dress(plot: number, look: Look)
    local life = entity.get(plot, "PlantLife")
    if life == nil or life.zones[1] == nil then
        return
    end
    local area = life.zones[1]
    if area.cohorts == nil or area.cohorts[1] == nil then
        plants.sow({ entity = plot })
        life = entity.get(plot, "PlantLife")
        area = life.zones[1]
        if area.cohorts == nil or area.cohorts[1] == nil then
            return
        end
    end
    local kind = entity.get(plot, "Data").kind
    local crop = area.cohorts[1]
    -- Chaleur accumulée très basse : le moteur la croit en graine, donc ni le gel ni les jours qui
    -- passent ne changent son allure pendant la manche.
    crop.warmth, crop.leaves, crop.thirst, crop.age = -100000, 0, 0, 0
    crop.alive = 1
    crop.height, crop.turn = look.height, if kind == "wheat" and look.fruit > 0 then 1 else look.turn
    crop.bloom, crop.fruit = look.bloom, look.fruit
    crop.mass = 10000 / (SHARE[kind] * AREA)
    area.water = look.wet * 60
    entity.set(plot, "PlantLife", life)
end

-- Part de la parcelle encore debout.
local function standing(plot: number): number
    local life = entity.get(plot, "PlantLife")
    local area = life and life.zones[1]
    local crop = area and area.cohorts and area.cohorts[1]
    if not crop then
        return 0
    end
    local gone = if area.removed then #area.removed else 0
    return math.clamp((crop.count * crop.alive - gone) / math.max(1, crop.count), 0, 1)
end

local function mix(a: number, b: number, t: number): number
    return a + (b - a) * t
end

-- Montre ou cache un objet. Sa taille ne voyage pas sur le réseau, son modèle oui : on l'enlève.
local function sign(name: string, model: string?)
    local id = find(name)
    if id == nil then
        return
    end
    local now = entity.get(id, "Model3d")
    if model == nil then
        if now then
            entity.remove(id, "Model3d")
        end
        return
    end
    local path = "models/saisons/" .. model .. ".glb"
    if now == nil or now.model ~= path then
        entity.set(id, "Model3d", { model = path })
    end
end

local SIGNS: { [string]: string } = { soif = "signe_eau", mur = "signe_mur" }

local function set_plot(index: number, state: string, time: number)
    local plot = find("saisons/parcelle_" .. index)
    if plot == nil then
        return
    end
    entity.patch(plot, "Data", { state = state, t = time })
    local look = LOOKS[state]
    dress(plot, look)
    local soil = find("saisons/terre_" .. index)
    if soil then
        entity.patch(soil, "Material3d", {
            base_color = { mix(0.30, 0.075, look.wet), mix(0.19, 0.040, look.wet), mix(0.105, 0.022, look.wet), 1 },
        })
    end
    sign("saisons/signe_" .. index, SIGNS[state])
end

---------------------------------------------------------------------------------------------------
-- Bêtes : le troupeau est une entité du moteur ; ses animaux broutent autour d'elle et fuient les
-- joueurs tout seuls. Le jeu déplace seulement son centre : la lisière, la mare, ou une parcelle.

local TROOPS: { [string]: { herd: string, home: string, count: number, shout: string, thanks: string } } = {
    cerfs = {
        herd = "saisons/troupeau_cerfs",
        home = "saisons/repere_lisiere",
        count = 4,
        shout = "Des cerfs dans le champ ! Cours-leur après",
        thanks = "Cerfs chassés",
    },
    oies = {
        herd = "saisons/troupeau_oies",
        home = "saisons/repere_mare",
        count = 6,
        shout = "Les oies attaquent ! Cours-leur après",
        thanks = "Oies chassées",
    },
    loups = {
        herd = "saisons/troupeau_loups",
        home = "saisons/repere_loups_loin",
        count = 3,
        shout = "Des loups au pré ! Cours-leur après",
        thanks = "Loups chassés",
    },
    moutons = { herd = "saisons/troupeau_moutons", home = "saisons/repere_pre", count = 5, shout = "", thanks = "" },
}

local function place_herd(name: string, goal: Vec)
    local id = find(TROOPS[name].herd)
    if id == nil then
        return
    end
    local t = entity.get(id, "Transform3d")
    if gap(t.translation, goal) > 0.5 then
        t.translation = goal
        entity.set(id, "Transform3d", t)
    end
end

local function members(name: string): { number }
    local herd, list = find(TROOPS[name].herd), {}
    if herd then
        for _, id in world.query("HerdMember", "Transform3d") do
            if entity.get(id, "HerdMember").herd == herd then
                table.insert(list, id)
            end
        end
    end
    return list
end

-- Les troupeaux de la ferme gardent leur taille, quelle que soit l'année.
local function tend_herds()
    for name, troop in TROOPS do
        local id = find(troop.herd)
        local home = find(troop.home)
        if id and home then
            local herd = entity.get(id, "Herd")
            local count = 0
            for _, n in herd.ages do
                count += n
            end
            if count ~= troop.count or herd.condition < 0.8 then
                entity.patch(id, "Herd", { ages = { 0, 0, 0, troop.count }, condition = 1 })
            end
        end
    end
end

local function raid_target(mode: string): number?
    if mode == "hiver" then
        return find("saisons/repere_pre")
    end
    local best, best_rank = nil, -1
    for index = 1, PLOTS do
        local plot = find("saisons/parcelle_" .. index)
        if plot then
            local state = entity.get(plot, "Data").state
            local rank = (if state == "mur" then 2 elseif state == "pousse" then 1 else 0) + math.random()
            if rank > best_rank then
                best, best_rank = plot, rank
            end
        end
    end
    return best
end

local function start_raid(rules: number, state: any)
    local troop = if state.mode == "hiver" then "loups" elseif state.last_raid == "cerfs" then "oies" else "cerfs"
    local target = raid_target(state.mode)
    if target == nil then
        return
    end
    local p = at(target)
    entity.patch(rules, "Data", {
        raid = troop,
        last_raid = troop,
        raid_time = 28,
        fear = 0,
        raid_x = p[1],
        raid_y = p[2],
        raid_z = p[3],
        alert_until = world.tick() + 90,
    })
    effect("alerte", p, 2)
end

local function end_raid(rules: number, state: any, wait: number)
    entity.patch(rules, "Data", { raid = "", fear = 0, next_raid = wait })
    for index = 1, PLOTS do
        local plot = find("saisons/parcelle_" .. index)
        if plot then
            sign("saisons/signe_" .. index, SIGNS[entity.get(plot, "Data").state])
        end
    end
end

-- Deux fois par seconde : les bêtes mangent, les joueurs qui courent après leur font peur.
local function run_raid(rules: number, state: any, dt: number)
    local goal = { state.raid_x, state.raid_y, state.raid_z }
    place_herd(state.raid, goal)
    local beasts = members(state.raid)
    local places = {}
    for _, id in beasts do
        table.insert(places, at(id))
    end
    local bite = world.tick() % 20 == 0
    if state.mode == "ete" then
        for index = 1, PLOTS do
            local plot = find("saisons/parcelle_" .. index)
            if plot then
                local center, data, eaten = at(plot), entity.get(plot, "Data"), false
                for _, p in places do
                    if data.state ~= "semis" and math.abs(p[1] - center[1]) < 2.6 and math.abs(p[3] - center[3]) < 2.6 then
                        eaten = true
                        if bite then
                            plants.cut({ entity = plot, x = p[1], z = p[3], radius = 0.55 })
                            effect("miam", p, 0.5)
                        end
                    end
                end
                if eaten then
                    sign("saisons/signe_" .. index, "signe_alerte")
                    if standing(plot) < 0.12 then
                        set_plot(index, "semis", 8)
                    end
                else
                    sign("saisons/signe_" .. index, SIGNS[data.state])
                end
            end
        end
    elseif bite then
        for _, p in places do
            if gap(p, goal) < 9 then
                entity.patch(rules, "Data", { score = math.max(0, entity.get(rules, "Data").score - 1) })
                break
            end
        end
    end
    -- Elles fuient dès qu'un joueur approche ; mais seul un joueur qui court après elles leur fait
    -- assez peur pour qu'elles rentrent.
    local reach = if state.raid == "loups" then 28 else 18
    local fear = state.fear
    for _, player in players_inside(rules) do
        local p, b = at(player), bag(player)
        local before = { b.at_x or p[1], 0, b.at_z or p[3] }
        local closing = false
        for _, q in places do
            -- Il court, et vers la bête.
            if gap(p, q) < reach and gap(q, goal) < 30 and gap(p, before) > 0.6 and gap(p, q) < gap(before, q) then
                closing = true
                break
            end
        end
        if closing then
            fear += dt
            b.chase = (b.chase or 0) + dt
        end
        b.at_x, b.at_z = p[1], p[3]
        keep(player, b)
    end
    entity.patch(rules, "Data", { fear = fear, raid_time = state.raid_time - dt })
    if fear >= CALM then
        effect("bravo", goal, 1.5)
        award(rules, nil, 20, "")
        for _, player in players_inside(rules) do
            local b = bag(player)
            if (b.chase or 0) > 0 then
                b.points += 20
                b.chase, b.note, b.note_until = 0, TROOPS[state.raid].thanks .. " : +20", world.tick() + 50
                keep(player, b)
            end
        end
        end_raid(rules, state, 14 + math.random() * 6)
    elseif state.raid_time <= dt then
        end_raid(rules, state, 12)
    end
end

---------------------------------------------------------------------------------------------------
-- Hiver : mangeoires et bois.

local function set_trough(index: number, full: number, wanted: boolean)
    local trough, hay = find("saisons/mangeoire_" .. index), find("saisons/foin_" .. index)
    if trough == nil or hay == nil then
        return
    end
    if entity.get(trough, "Data").full ~= full then
        entity.patch(trough, "Data", { full = full })
    end
    -- Le tas de foin descend dans la mangeoire à mesure que les moutons mangent.
    local base = at(trough)[2] + 0.36 + 0.2 * math.ceil(full / FULL * 5) / 5
    local t = entity.get(hay, "Transform3d")
    if math.abs(t.translation[2] - base) > 0.01 then
        t.translation[2] = base
        entity.set(hay, "Transform3d", t)
    end
    sign("saisons/foin_" .. index, if full > 0 then "foin" else nil)
    sign("saisons/signe_foin_" .. index, if wanted and full <= 0 then "signe_foin" else nil)
end

local function set_log(index: number, there: boolean)
    sign("saisons/buche_" .. index, if there then "buches" else nil)
end

local function log_there(index: number): boolean
    local id = find("saisons/buche_" .. index)
    return id ~= nil and entity.get(id, "Model3d") ~= nil
end

---------------------------------------------------------------------------------------------------
-- Manche.

-- Décor entre deux manches : un beau champ mûr, ou un champ au repos sous la neige.
local function rest(mode: string)
    for index = 1, PLOTS do
        set_plot(index, if mode == "hiver" then "repos" elseif index % 3 == 0 then "pousse" else "mur", 0)
        sign("saisons/signe_" .. index, nil)
    end
    for index = 1, TROUGHS do
        set_trough(index, if mode == "hiver" then FULL else 0, false)
    end
    for index = 1, LOGS do
        set_log(index, mode == "hiver")
    end
end

local function empty_hands(player: number, points: number)
    local b = bag(player)
    keep(player, {
        points = points,
        water = 0,
        load = 0,
        value = 0,
        hay = 0,
        wood = 0,
        note = "",
        note_until = 0,
        tool = b.tool,
        tool_kind = b.tool_kind,
        carry = b.carry,
        carry_kind = b.carry_kind,
        grip = b.grip,
    })
end

local function start_round(rules: number)
    local mode = season_mode()
    entity.patch(rules, "Data", {
        phase = "manche",
        mode = mode,
        time = ROUND,
        score = 0,
        raid = "",
        last_raid = "",
        fear = 0,
        next_raid = 16,
        alert_until = 0,
    })
    if mode == "hiver" then
        local far = find("saisons/repere_loups_loin")
        if far and find(TROOPS.loups.herd) == nil then
            local p = at(far)
            animals.add({ species = "wolf", count = 3, x = p[1], y = p[2], z = p[3], range = 10, name = TROOPS.loups.herd })
            next_search = 0
        end
        for index = 1, TROUGHS do
            set_trough(index, if index == 2 then FULL * 0.6 else 0, true)
        end
        for index = 1, LOGS do
            set_log(index, true)
        end
    else
        local first = { "soif", "mur", "soif", "pousse", "mur", "soif", "pousse", "soif" }
        for index = 1, PLOTS do
            set_plot(index, first[index], if first[index] == "pousse" then 6 + index else DRY + index)
        end
    end
    for _, id in players_inside(rules) do
        empty_hands(id, 0)
    end
    local bell = find("saisons/cloche")
    if bell then
        effect("cloche", at(bell), 1.9)
    end
end

local function end_round(rules: number, state: any)
    local field = if state.mode == "hiver" then "best_winter" else "best"
    local change: { [string]: any } = { phase = "pause", time = BREAK, raid = "", fear = 0, record = state.score > state[field] }
    change[field] = math.max(state[field], state.score)
    entity.patch(rules, "Data", change)
    local wolves = find(TROOPS.loups.herd)
    if wolves then
        entity.delete(wolves)
    end
    for _, id in players_inside(rules) do
        empty_hands(id, bag(id).points)
    end
    for index = 1, PLOTS do
        sign("saisons/signe_" .. index, nil)
    end
    for index = 1, TROUGHS do
        sign("saisons/signe_foin_" .. index, nil)
    end
    local bell = find("saisons/cloche")
    if bell then
        effect("fin", at(bell), 1.9)
    end
end

-- Cinq fois par seconde : soif, pousse, et mangeoires qui se vident.
local function grow(rules: number, state: any, dt: number, count: number)
    local pace = 1 + 0.12 * (count - 1) -- plus on est, plus tout va vite
    if state.mode == "ete" then
        for index = 1, PLOTS do
            local plot = find("saisons/parcelle_" .. index)
            if plot then
                local data = entity.get(plot, "Data")
                local t = data.t - dt * pace
                if data.state == "semis" and t <= 0 then
                    set_plot(index, "soif", DRY)
                elseif data.state == "pousse" and t <= 0 then
                    set_plot(index, "mur", 0)
                    effect("mur", at(plot), 1.5)
                elseif data.state == "soif" and t <= 0 then
                    effect("sec", at(plot), 0.5)
                    set_plot(index, "semis", 7)
                elseif data.state ~= "mur" then
                    entity.patch(plot, "Data", { t = t })
                end
            end
        end
    else
        for index = 1, TROUGHS do
            local trough = find("saisons/mangeoire_" .. index)
            if trough then
                set_trough(index, math.max(0, entity.get(trough, "Data").full - dt * pace), true)
            end
        end
        for index = 1, LOGS do
            if not log_there(index) and math.random() < dt / 14 then
                set_log(index, true)
            end
        end
    end
end

---------------------------------------------------------------------------------------------------
-- La touche E : un seul choix, celui de ce qui est devant le joueur.

local function nearest(prefix: string, count: number, p: Vec, reach: number, good: (number, number) -> boolean): (number?, number?)
    local best, index_of, best_d = nil, nil, reach
    for index = 1, count do
        local id = find(prefix .. index)
        if id then
            local d = gap(at(id), p)
            if d < best_d and good(id, index) then
                best, index_of, best_d = id, index, d
            end
        end
    end
    return best, index_of
end

local function choose(rules: number, state: any, player: number): Choice
    local p, b = at(player), bag(player)
    if state.phase == "attente" then
        if near("saisons/cloche", p) < 3 then
            return { act = "cloche", text = "[b]E[/b] : sonner la cloche" }
        end
        return { act = "", text = "" }
    elseif state.phase == "pause" then
        return { act = "", text = "" }
    end
    if state.mode == "hiver" then
        if near("saisons/depot", p) < 3.6 then
            if b.wood > 0 then
                return { act = "ranger", text = "[b]E[/b] : ranger le bois" }
            elseif b.hay < HAY then
                return { act = "foin", text = "[b]E[/b] : prendre du foin" }
            end
            return { act = "", text = "Porte ce foin aux mangeoires du pré" }
        end
        local trough, index = nearest("saisons/mangeoire_", TROUGHS, p, 2.6, function(id)
            return entity.get(id, "Data").full <= 0
        end)
        if trough and b.hay > 0 then
            return { act = "nourrir", target = index, text = "[b]E[/b] : remplir la mangeoire" }
        elseif trough then
            return { act = "", text = "Mangeoire vide : prends du foin à la grange" }
        end
        local log, which = nearest("saisons/buche_", LOGS, p, 2.2, function(_, i)
            return log_there(i)
        end)
        if log and b.hay == 0 and b.wood < WOOD then
            return { act = "bois", target = which, text = "[b]E[/b] : ramasser le bois" }
        elseif log then
            return { act = "", text = "Mains pleines : passe à la grange" }
        end
        return { act = "", text = "" }
    end
    if near("saisons/puits", p) < 4.2 then
        if b.water < CAN then
            return { act = "eau", text = "[b]E[/b] : remplir l'arrosoir" }
        end
        return { act = "", text = "Arrosoir plein : arrose une goutte bleue" }
    elseif near("saisons/depot", p) < 3.6 then
        if b.load > 0 then
            return { act = "poser", text = "[b]E[/b] : poser la récolte" }
        end
        return { act = "", text = "Rapporte ici ce qui est mûr" }
    end
    local plot, index = nearest("saisons/parcelle_", PLOTS, p, 3.7, function()
        return true
    end)
    if plot and index then
        local data = entity.get(plot, "Data")
        if data.state == "soif" then
            if b.water > 0 then
                return { act = "arroser", target = index, text = "[b]E[/b] : arroser" }
            end
            return { act = "", text = "Il faut de l'eau : remplis l'arrosoir au puits" }
        elseif data.state == "mur" then
            if b.load < BASKET then
                return { act = "recolter", target = index, text = "[b]E[/b] : récolter " .. LABEL[data.kind] }
            end
            return { act = "", text = "Panier plein : va à la grange" }
        end
        return { act = "", text = "Ça pousse" }
    end
    return { act = "", text = "" }
end

local function act(rules: number, player: number)
    local state = entity.get(rules, "Data")
    local choice = choose(rules, state, player)
    local b, p = bag(player), at(player)
    if choice.act == "cloche" then
        start_round(rules)
    elseif choice.act == "eau" then
        b.water = CAN
        keep(player, b)
        effect("eau", at(find("saisons/puits") :: number), 1)
        tell(player, "Arrosoir plein")
    elseif choice.act == "arroser" then
        local index = choice.target :: number
        local plot = find("saisons/parcelle_" .. index) :: number
        local poured = plants.water({ entity = plot, mm = 20 })
        b.water -= 1
        keep(player, b)
        effect("arroser", at(plot), 1.6)
        set_plot(index, "pousse", 9 + math.random() * 5)
        award(rules, player, 3, `Arrosé, {math.floor(poured.litres)} litres : +3`)
    elseif choice.act == "recolter" then
        local index = choice.target :: number
        local plot = find("saisons/parcelle_" .. index) :: number
        -- plants.harvest pèse la parcelle entière ; on retire ce que les bêtes ont mangé.
        local part = standing(plot)
        local kilos = plants.harvest({ entity = plot }).total_kg * part
        b.load += 1
        b.value += math.max(1, math.floor(kilos + 0.5))
        keep(player, b)
        effect("recolte", at(plot), 0.8)
        set_plot(index, "semis", 7 + math.random() * 4)
        tell(player, `{math.floor(kilos + 0.5)} kg de {LABEL[entity.get(plot, "Data").kind]} dans le panier`)
    elseif choice.act == "poser" then
        local value = b.value
        b.load, b.value = 0, 0
        keep(player, b)
        effect("points", p, 1.2)
        award(rules, player, value, `Récolte rentrée : +{value}`)
    elseif choice.act == "foin" then
        b.hay = HAY
        keep(player, b)
        effect("foin", p, 1)
        tell(player, "Deux bottes de foin")
    elseif choice.act == "nourrir" then
        local index = choice.target :: number
        b.hay -= 1
        keep(player, b)
        set_trough(index, FULL, true)
        effect("foin", at(find("saisons/mangeoire_" .. index) :: number), 1)
        award(rules, player, 10, "Mangeoire remplie : +10")
    elseif choice.act == "bois" then
        local index = choice.target :: number
        set_log(index, false)
        b.wood += 1
        keep(player, b)
        effect("bois", p, 0.5)
        tell(player, `Bois : {b.wood} sur {WOOD}`)
    elseif choice.act == "ranger" then
        local value = b.wood * 8
        b.wood = 0
        keep(player, b)
        effect("points", p, 1.2)
        award(rules, player, value, `Bois rentré : +{value}`)
    end
end

---------------------------------------------------------------------------------------------------
-- Ce que chacun tient, visible par tous.

local function hold(player: number, b: any, slot: string, kind: string?, place: any, bone: string?): boolean
    local old = b[slot]
    if b[slot .. "_kind"] == kind and (kind == nil or (old and entity.exists(old))) then
        return false
    end
    if old and entity.exists(old) then
        entity.delete(old)
    end
    b[slot], b[slot .. "_kind"] = nil, kind
    if kind then
        local id = entity.create({
            Name = "saisons/outil",
            Transform3d = { translation = at(player) },
            Model3d = { model = "models/saisons/" .. kind .. ".glb" },
            Data = { owner = player },
        })
        entity.attach(id, player, place)
        if bone then
            entity.set(id, "BoneSocket", { bone = bone })
        end
        b[slot] = id
    end
    return true
end

local function show_tools(player: number, state: any)
    local b = bag(player)
    local tool: string?, carry: string? = nil, nil
    if state.phase == "manche" then
        if state.mode == "ete" then
            tool = "arrosoir"
            carry = if b.load > 0 then "panier" else nil
        else
            carry = if b.hay > 0 then "botte" elseif b.wood > 0 then "fagot" else nil
        end
    end
    local front = { translation = { 0, 1.05, -0.42 }, rotation = { 0, 0, 0 } }
    local a = hold(player, b, "tool", tool, { translation = { 0, 0, 0 } }, "main_droite")
    local c = if carry == "panier"
        then hold(player, b, "carry", carry, { translation = { 0, 0, 0 } }, "main_gauche")
        else hold(player, b, "carry", carry, front, nil)
    if a or c then
        keep(player, b)
    end
end

local function sweep()
    for _, id in world.query("NavDoor", "Data") do
        if entity.get(id, "Name") == "saisons/poignee" then
            local owner = entity.get(id, "Data").owner
            if not entity.exists(owner) or bag(owner).grip ~= id then
                entity.delete(id)
            end
        end
    end
    for _, id in world.query("Name", "Data", "Model3d") do
        if entity.get(id, "Name") == "saisons/outil" then
            local owner = entity.get(id, "Data").owner
            local data = if entity.exists(owner) then entity.get(owner, "Data") else nil
            local b = data and data.saisons
            if not b or (b.tool ~= id and b.carry ~= id) then
                entity.delete(id)
            end
        end
    end
end

---------------------------------------------------------------------------------------------------

-- E, en ligne, agit sur la porte (NavDoor) la plus proche : chaque joueur a donc la sienne, invisible,
-- qui le suit. Chaque changement de « latched » est un appui, et on sait toujours de qui il vient.
local GRIP = 0.05

local function drop_grip(player: number, b: any)
    if b.grip and entity.exists(b.grip) then
        entity.delete(b.grip)
    end
    b.grip = nil
end

local function read_keys(rules: number)
    for _, player in players_inside(rules) do
        local b, p = bag(player), at(player)
        local rest = { p[1], p[2] + 1, p[3], 0 }
        if b.grip == nil or not entity.exists(b.grip) then
            b.grip = entity.create({
                Name = "saisons/poignee",
                Transform3d = { translation = { rest[1], rest[2], rest[3] } },
                NavDoor = { half_extents = { GRIP, GRIP, GRIP }, rest = rest },
                Data = { owner = player, down = false },
            })
            keep(player, b)
        else
            local grip = b.grip
            local door = entity.get(grip, "NavDoor")
            if gap(door.rest or { 0, 0, 0 }, p) > 0.25 or math.abs((door.rest or rest)[2] - rest[2]) > 0.25 then
                entity.patch(grip, "NavDoor", { rest = rest })
                entity.patch(grip, "Transform3d", { translation = { rest[1], rest[2], rest[3] } })
            end
            if door.latched ~= entity.get(grip, "Data").down then
                entity.patch(grip, "Data", { down = door.latched })
                act(rules, player)
                show_tools(player, entity.get(rules, "Data"))
            end
        end
    end
end

function on_enter(self: number, player: number)
    if entity.get(self, "Name") == "saisons/regles" and entity.get(player, "Player") then
        empty_hands(player, 0)
    end
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") ~= "saisons/regles" or not entity.exists(player) or not entity.get(player, "Player") then
        return
    end
    local b = bag(player)
    hold(player, b, "tool", nil, nil, nil)
    hold(player, b, "carry", nil, nil, nil)
    drop_grip(player, b)
    keep(player, b)
    net.send(player, "saisons/hud", { visible = false })
end

local function show(rules: number)
    local state = entity.get(rules, "Data")
    local inside = players_inside(rules)
    local ranking = {}
    for _, id in inside do
        table.insert(ranking, { name = entity.get(id, "Player").name, score = bag(id).points })
    end
    table.sort(ranking, function(a, b)
        return a.score > b.score
    end)
    for _, id in inside do
        show_tools(id, state)
        local b = bag(id)
        net.send(id, "saisons/hud", {
            visible = true,
            phase = state.phase,
            mode = state.mode,
            time = math.ceil(state.time),
            score = state.score,
            best = if state.mode == "hiver" then state.best_winter else state.best,
            record = state.record == true,
            alert = if state.raid and state.raid ~= "" then TROOPS[state.raid].shout else "",
            fear = math.clamp((state.fear or 0) / CALM, 0, 1),
            hint = choose(rules, state, id).text,
            note = if b.note_until > world.tick() then b.note else "",
            water = b.water,
            load = b.load,
            value = b.value,
            hay = b.hay,
            wood = b.wood,
            ranking = ranking,
        })
    end
end

function on_tick(dt: number)
    local rules = find("saisons/regles")
    if rules == nil then
        return
    end
    local tick = world.tick()
    if tick % 2 == 0 then
        read_keys(rules)
    end
    local state = entity.get(rules, "Data")
    -- Un tour toutes les deux secondes : bêtes, outils perdus, saison du décor.
    if tick % 40 == 7 then
        tend_herds()
        sweep()
        if state.phase == "attente" then
            local mode = season_mode()
            if state.dressed ~= mode then
                rest(mode)
                entity.patch(rules, "Data", { dressed = mode, mode = mode })
            end
        end
    end
    if tick % 10 == 3 then
        for name, troop in TROOPS do
            local home = find(troop.home)
            if home and state.raid ~= name then
                place_herd(name, at(home))
            end
        end
    end
    if state.phase ~= "attente" then
        local left = math.max(0, state.time - dt)
        entity.patch(rules, "Data", { time = left })
        if state.phase == "manche" then
            local count = 0
            if tick % 4 == 0 then
                count = #players_inside(rules)
                grow(rules, state, dt * 4, math.max(1, count))
            end
            if tick % 10 == 0 then
                if state.raid ~= "" then
                    run_raid(rules, state, dt * 10)
                elseif state.next_raid <= 0 and left > 10 then
                    start_raid(rules, state)
                else
                    entity.patch(rules, "Data", { next_raid = state.next_raid - dt * 10 })
                end
            end
            if left == 0 then
                end_round(rules, entity.get(rules, "Data"))
            end
        elseif left == 0 then
            entity.patch(rules, "Data", { phase = "attente", dressed = "" })
        end
    end
    if tick % 5 == 0 then
        show(rules)
    end
end
