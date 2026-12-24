--!strict
-- Le voleur du marché. E sur la cloche lance une manche : un passant tiré au sort vole un étal.
-- Les marchands qui l'ont vu (ou à qui on l'a raconté) livrent chacun un détail de son
-- signalement à qui s'approche. Rester collé à un passant une seconde et demie le contrôle : le
-- voleur est arrêté, un innocent fait perdre cinq secondes. Le voleur fuit les joueurs qu'il voit.
--
-- Tout l'état est dans les composants « Data » : la manche dans « foule/regles », le contrôle en
-- cours et le score dans le joueur. Les lieux sont des entités : déplacer la zone ne demande rien.

local ROUND: number = 180 -- durée d'une manche (s)
local BREAK: number = 12 -- pause entre deux manches (s)
local FRISK: number = 1.5 -- temps à rester près d'un passant pour le contrôler (s)
local REACH: number = 1.3 -- distance de contrôle (m)
local LISTEN: number = 3.4 -- distance pour interroger un marchand (m), l'étal entre les deux
local PENALTY: number = 5 -- innocent contrôlé (s)
local FLEE: number = 3.3 -- vitesse du voleur qui fuit (m/s) ; un joueur court à 4,5
local RUMOUR: number = 10 -- la victime prévient un autre marchand tous les tant de secondes
local STEP: number = 5 -- la zone réfléchit tous les 5 ticks

-- Numéros déjà trouvés : simple mémoire de recherche, refaite après un rechargement.
local known: { [string]: number } = {}
local crowd: { number } = {}
local sellers: { number } = {}
local places: { number } = {}
local next_search: number = 0

local function starts(text: string, prefix: string): boolean
    return string.sub(text, 1, string.len(prefix)) == prefix
end

local function search()
    known, crowd, sellers, places = {}, {}, {}, {}
    for _, id in world.query("Name", "Transform3d", "Data") do
        local name = entity.get(id, "Name")
        if starts(name, "foule/passant_") then
            table.insert(crowd, id)
        elseif starts(name, "foule/marchand_") then
            table.insert(sellers, id)
        elseif starts(name, "foule/lieu_") then
            table.insert(places, id)
        elseif starts(name, "foule/") then
            known[name] = id
        end
    end
    known["foule/cloche"] = nil
    for _, id in world.query("Name", "NavDoor") do
        if entity.get(id, "Name") == "foule/cloche" then
            known["foule/cloche"] = id
        end
    end
end

local function find(name: string): number?
    local id = known[name]
    if id and entity.exists(id) then
        return id
    end
    if world.tick() >= next_search then
        next_search = world.tick() + 20
        search()
    end
    return known[name]
end

local function position(id: number): { number }
    return entity.get(id, "Transform3d").translation
end

local function distance(a: { number }, b: { number }): number
    return math.sqrt((a[1] - b[1]) ^ 2 + (a[3] - b[3]) ^ 2)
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

local function tell(rules: number, text: string, kind: string)
    entity.patch(rules, "Data", { message = text, kind = kind, shown = world.tick() })
end

-- Les passants flânent entre les lieux de la zone, où qu'elle soit posée.
local function stroll(id: number)
    local targets = {}
    for _, place in places do
        table.insert(targets, position(place))
    end
    entity.set(id, "NavWander", { targets = targets, nearest = 7, rng = id * 7919 + 1 })
    entity.patch(id, "NavAgent", { speed = 1.1 + (id % 7) * 0.09 })
end

local function release(thief: number?)
    if thief and entity.exists(thief) then
        if entity.get(thief, "Senses") then
            entity.remove(thief, "Senses")
        end
        stroll(thief)
    end
end

-- Un passant proche d'un étal vole le marchand ; le moteur dit qui l'a vu.
local function steal(rules: number)
    local state = entity.get(rules, "Data")
    release(state.thief)
    local best, victim, best_d = nil, nil, math.huge
    local from = math.random(1, #sellers)
    for k = 0, #sellers - 1 do
        local seller = sellers[(from + k - 1) % #sellers + 1]
        for _, id in crowd do
            local d = distance(position(id), position(seller))
            if id ~= state.thief and d < best_d and d > 2 then
                best, victim, best_d = id, seller, d
            end
        end
        if best_d < 9 then
            break
        end
    end
    if best == nil or victim == nil then
        return
    end
    local loot = entity.get(victim, "Data").butin
    local fact = lives.report({ kind = "theft", who = best, victim = victim, what = loot, gravity = 7 })
    lives.tell({ to = victim, fact = fact.fact })
    entity.remove(best, "NavWander")
    entity.patch(best, "NavAgent", { speed = 1.6 })
    senses.give(best, 11, 210, { "Player" })
    entity.patch(rules, "Data", { thief = best, fact = fact.fact, victim = victim, rumour = RUMOUR, clues = {}, witnesses = #fact.witnesses })
    tell(rules, `Au voleur ! On a pris {loot} à {entity.get(victim, "Data").nom}. Interroge les marchands.`, "vol")
end

-- La nouvelle court d'étal en étal, même quand personne d'autre n'a rien vu.
local function rumour(rules: number, dt: number)
    local state = entity.get(rules, "Data")
    local wait = state.rumour - dt
    if wait <= 0 then
        wait = RUMOUR
        for _, seller in sellers do
            if lives.tell({ to = seller, fact = state.fact, from = state.victim }).learned then
                break
            end
        end
    end
    entity.patch(rules, "Data", { rumour = wait })
end

local function clue(suspect: any, index: number): string
    if index == 1 then
        return `un haut {suspect.haut}`
    elseif index == 2 then
        return `un pantalon {suspect.bas}`
    end
    return if suspect.chapeau then "un chapeau" else "la tête nue"
end

-- Un marchand au courant donne le premier détail que l'équipe n'a pas encore.
local function question(rules: number, players: { number })
    local state = entity.get(rules, "Data")
    if #state.clues >= 3 then
        return
    end
    for _, seller in sellers do
        local data = entity.get(seller, "Data")
        for _, player in players do
            if data.asked ~= state.fact and distance(position(player), position(seller)) < LISTEN then
                local aware = false
                for _, who in lives.who_knows({ fact = state.fact, radius = 80 }).who do
                    aware = aware or who.id == seller
                end
                if aware then
                    entity.patch(seller, "Data", { asked = state.fact })
                    local clues = state.clues
                    table.insert(clues, clue(entity.get(state.thief, "Data"), #clues + 1))
                    entity.patch(rules, "Data", { clues = clues })
                    tell(rules, `{data.nom}, {data.lieu} : « C'est quelqu'un avec {clues[#clues]} ! »`, "indice")
                    return
                elseif data.silent ~= state.fact then
                    entity.patch(seller, "Data", { silent = state.fact })
                    tell(rules, `{data.nom}, {data.lieu} : « Je n'ai rien vu. Repasse, les nouvelles vont vite. »`, "rien")
                    return
                end
            end
        end
    end
end

-- Le passant collé au joueur, s'il y en a un.
local function neighbour(player: number, checked: { [string]: boolean }): number?
    local best, best_d = nil, REACH
    local at = position(player)
    for _, id in crowd do
        local d = distance(at, position(id))
        if d < best_d and not checked[tostring(id)] then
            best, best_d = id, d
        end
    end
    return best
end

local function frisk(rules: number, player: number, dt: number)
    local state = entity.get(rules, "Data")
    local data = entity.get(player, "Data") or {}
    local checked = state.checked or {}
    -- On garde le même suspect tant qu'il reste à portée, même si un autre passe plus près.
    local suspect = data.foule_suspect
    local at = position(player)
    if not (suspect and entity.exists(suspect) and distance(at, position(suspect)) < REACH + 0.3) then
        -- Il faut aller vers quelqu'un : un passant qui frôle un joueur arrêté n'est pas contrôlé.
        local moved = data.foule_at and distance(at, data.foule_at) > 0.15
        suspect = if moved then neighbour(player, checked) else nil
    end
    local time = if suspect and suspect == data.foule_suspect then (data.foule_time or 0) + dt else 0
    if suspect and time >= FRISK then
        local name = entity.get(player, "Player").name
        if suspect == state.thief then
            entity.patch(player, "Data", { foule_score = (data.foule_score or 0) + 1 })
            entity.patch(rules, "Data", { caught = state.caught + 1, checked = {} })
            steal(rules)
            tell(rules, `{name} arrête le voleur ! Déjà un autre vol : interroge les marchands.`, "pris")
        else
            checked[tostring(suspect)] = true
            entity.patch(rules, "Data", { checked = checked, time = math.max(1, state.time - PENALTY) })
            tell(rules, `{name} contrôle un innocent : {PENALTY} secondes perdues.`, "erreur")
        end
        suspect, time = nil, 0
    end
    entity.patch(player, "Data", { foule_suspect = suspect or false, foule_time = time, foule_at = at })
end

-- Le voleur flâne comme les autres, et file à l'opposé des joueurs qu'il a repérés.
local function escape(rules: number, players: { number })
    local thief = entity.get(rules, "Data").thief
    if not thief or not entity.exists(thief) then
        return
    end
    local at = position(thief)
    local near, near_d = nil, 7.0
    for _, player in players do
        local d = distance(at, position(player))
        if d < near_d and senses.can_see(thief, player) then
            near, near_d = player, d
        end
    end
    local fleeing = entity.get(thief, "Data").fleeing
    local idle = nav.state(thief) ~= "moving" and nav.state(thief) ~= "waiting"
    if near and (idle or not fleeing) then
        local best, best_score = nil, -math.huge
        local threat = position(near)
        for _, place in places do
            local p = position(place)
            local score = distance(p, threat) - distance(p, at) * 0.6
            if score > best_score and distance(p, at) > 4 then
                best, best_score = p, score
            end
        end
        if best then
            nav.go_to(thief, best, FLEE)
            entity.patch(thief, "Data", { fleeing = true })
        end
    elseif idle then
        nav.go_to(thief, position(places[math.random(1, #places)]), 1.6)
        entity.patch(thief, "Data", { fleeing = false })
    end
end

local function show(rules: number, players: { number })
    local state = entity.get(rules, "Data")
    local ranking = {}
    for _, id in players do
        local data = entity.get(id, "Data") or {}
        table.insert(ranking, { name = entity.get(id, "Player").name, score = data.foule_score or 0 })
    end
    table.sort(ranking, function(a, b)
        return a.score > b.score
    end)
    local fresh = state.shown and world.tick() - state.shown < 140
    for _, id in players do
        local data = entity.get(id, "Data") or {}
        net.send(id, "foule/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            caught = state.caught,
            best = state.best,
            clues = state.clues,
            message = if fresh then state.message else "",
            kind = state.kind or "",
            frisk = if data.foule_suspect then math.min(1, (data.foule_time or 0) / FRISK) else -1,
            ranking = ranking,
        })
    end
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") == "foule/regles" and entity.exists(player) and entity.get(player, "Player") then
        net.send(player, "foule/hud", { visible = false })
    end
end

function on_tick(dt: number)
    if world.tick() % STEP ~= 0 then
        return
    end
    dt *= STEP
    local rules, bell = find("foule/regles"), find("foule/cloche")
    if rules == nil or bell == nil or #crowd == 0 or #places == 0 then
        return
    end
    local state = entity.get(rules, "Data")
    if not state.ready then
        nav.build(36, position(find("foule/origine") or rules))
        for _, id in crowd do
            stroll(id)
        end
        entity.patch(rules, "Data", { ready = true })
        return
    end
    local players = players_inside(rules)
    if state.phase == "attente" then
        if entity.get(bell, "NavDoor").latched then
            for _, id in players do
                entity.patch(id, "Data", { foule_score = 0, foule_suspect = false, foule_time = 0 })
            end
            entity.patch(rules, "Data", { phase = "manche", time = ROUND, caught = 0, checked = {} })
            steal(rules)
        end
    else
        entity.patch(rules, "Data", { time = math.max(0, state.time - dt) })
        if state.phase == "manche" then
            rumour(rules, dt)
            question(rules, players)
            for _, id in players do
                frisk(rules, id, dt)
            end
            escape(rules, players)
        end
        state = entity.get(rules, "Data")
        if state.time <= 0 then
            if state.phase == "manche" then
                release(state.thief)
                entity.patch(rules, "Data", { phase = "pause", time = BREAK, best = math.max(state.best, state.caught), thief = false })
            else
                entity.patch(rules, "Data", { phase = "attente", clues = {} })
                entity.patch(bell, "NavDoor", { latched = false })
            end
        end
    end
    if world.tick() % (STEP * 2) == 0 then
        show(rules, players)
    end
end
