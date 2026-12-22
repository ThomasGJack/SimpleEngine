--!strict
-- Les règles de l'arène. Ce script tourne sur le serveur : lui seul décide des points.
-- Les joueurs envoient leurs déplacements, le serveur envoie le résultat à tout le monde.

local POINTS_TO_WIN: number = 10
local REACH: number = 0.9 -- distance de ramassage, en mètres
local LIMIT_X: number = 11 -- demi-largeur de l'arène
local LIMIT_Y: number = 7 -- demi-hauteur de l'arène
local PAUSE: number = 5 -- secondes entre deux manches

type Player = { id: number, name: string, x: number, y: number, score: number }

-- Les joueurs connectés : les entités qui portent l'image du joueur.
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
            local data = entity.get(id, "Data") or { score = 0 }
            table.insert(players, {
                id = id,
                name = entity.get(id, "Name"),
                x = x,
                y = y,
                score = data.score or 0,
            })
        end
    end
    return players
end

local function set_score(player: Player, score: number)
    player.score = score
    entity.set(player.id, "Data", { score = score })
end

-- Déplace une pièce ramassée ailleurs dans l'arène.
local function move_coin(id: number)
    local t = entity.get(id, "Transform")
    t.translation = {
        math.random(-LIMIT_X * 10, LIMIT_X * 10) / 10,
        math.random(-LIMIT_Y * 10, LIMIT_Y * 10) / 10,
    }
    entity.set(id, "Transform", t)
end

local function show(board: number, text: string)
    local label = entity.get(board, "UiLabel")
    if label.text ~= text then
        label.text = text
        entity.set(board, "UiLabel", label)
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
    local players = list_players()

    -- Entre deux manches : on attend, puis les scores repartent de zéro.
    local state = entity.get(board, "Data")
    if state.pause > 0 then
        state.pause -= dt
        entity.set(board, "Data", state)
        if state.pause <= 0 then
            for _, player in players do
                set_score(player, 0)
            end
        end
        return
    end

    for _, coin in world.query("Name", "Sprite", "Transform") do
        if entity.get(coin, "Sprite").image == "images/piece.png" then
            local p = entity.get(coin, "Transform").translation
            for _, player in players do
                local dx, dy = player.x - p[1], player.y - p[2]
                if dx * dx + dy * dy < REACH * REACH then
                    set_score(player, player.score + 1)
                    move_coin(coin)
                    break
                end
            end
        end
    end

    table.sort(players, function(a, b)
        return a.score > b.score
    end)
    if #players == 0 then
        show(board, "En attente de joueurs")
        return
    end
    if players[1].score >= POINTS_TO_WIN then
        show(board, players[1].name .. " gagne la manche !")
        state.pause = PAUSE
        entity.set(board, "Data", state)
        return
    end
    local lines = { "Premier à " .. POINTS_TO_WIN .. " pièces" }
    for i = 1, math.min(#players, 8) do
        table.insert(lines, players[i].name .. " : " .. players[i].score)
    end
    show(board, table.concat(lines, "\n"))
end
