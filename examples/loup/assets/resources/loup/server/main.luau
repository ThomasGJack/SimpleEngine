--!strict
-- Le jeu du loup. Ce script tourne sur le serveur : un joueur ne peut pas tricher en
-- modifiant son propre jeu, car le serveur décide seul de qui est touché.
--
-- L'état de la partie est dans le composant « Data » du tableau des scores :
--   wolf : identifiant du loup (0 = aucun), safe : secondes avant qu'il puisse toucher
-- Les points de chaque joueur sont dans son propre composant « Data ».

local REACH: number = 1 -- distance pour toucher quelqu'un, en mètres
local SAFE_TIME: number = 2 -- secondes pour s'éloigner du nouveau loup
local LIMIT_X: number = 11
local LIMIT_Y: number = 7

type Player = { id: number, name: string, x: number, y: number, score: number }

local function list_players(): { Player }
    local players: { Player } = {}
    for _, id in world.query("Name", "Sprite", "Transform") do
        if entity.get(id, "Sprite").image == "images/joueur.png" then
            local t = entity.get(id, "Transform")
            local x = math.clamp(t.translation[1], -LIMIT_X, LIMIT_X)
            local y = math.clamp(t.translation[2], -LIMIT_Y, LIMIT_Y)
            if x ~= t.translation[1] or y ~= t.translation[2] then
                t.translation = { x, y }
                entity.set(id, "Transform", t)
            end
            local data = entity.get(id, "Data")
            table.insert(players, {
                id = id,
                name = entity.get(id, "Name"),
                x = x,
                y = y,
                score = if data then data.score else 0,
            })
        end
    end
    return players
end

-- Le loup est rouge, les autres sont bleu clair.
local function paint(id: number, is_wolf: boolean)
    local sprite = entity.get(id, "Sprite")
    local color = if is_wolf then { 1, 0.15, 0.1, 1 } else { 0.55, 0.8, 1, 1 }
    if math.abs(sprite.color[2] - color[2]) > 0.01 then
        sprite.color = color
        entity.set(id, "Sprite", sprite)
    end
end

function on_tick(dt: number)
    local board: number? = nil
    for _, id in world.query("Name", "UiLabel", "Data") do
        if entity.get(id, "Name") == "scores" then
            board = id
        end
    end
    if board == nil then
        return
    end
    local state = entity.get(board, "Data")
    local players = list_players()

    -- Le loup est parti, ou la partie commence : le premier joueur le devient.
    local wolf: Player? = nil
    for _, player in players do
        if player.id == state.wolf then
            wolf = player
        end
    end
    if wolf == nil and #players > 0 then
        wolf = players[1]
        state.wolf = players[1].id
        state.safe = SAFE_TIME
    end
    state.safe = math.max(0, state.safe - dt)

    if wolf ~= nil and #players > 1 then
        for _, player in players do
            if player.id ~= wolf.id then
                -- Un point par seconde sans être le loup.
                player.score += dt
                entity.set(player.id, "Data", { score = player.score })
                local dx, dy = player.x - wolf.x, player.y - wolf.y
                if state.safe == 0 and dx * dx + dy * dy < REACH * REACH then
                    state.wolf = player.id
                    state.safe = SAFE_TIME
                end
            end
        end
    end
    entity.set(board, "Data", state)

    local text = "En attente d'un deuxième joueur"
    if #players > 1 then
        table.sort(players, function(a, b)
            return a.score > b.score
        end)
        text = "Échappe au loup !"
        for _, player in players do
            local mark = if player.id == state.wolf then " (loup)" else ""
            text = text .. "\n" .. player.name .. " : " .. math.floor(player.score) .. mark
        end
    end
    for _, player in players do
        paint(player.id, player.id == state.wolf)
    end
    local label = entity.get(board, "UiLabel")
    if label.text ~= text then
        label.text = text
        entity.set(board, "UiLabel", label)
    end
end
