--!strict
-- Les règles de la partie en ligne. Ce script tourne sur le serveur : lui seul décide.
-- Le serveur déplace déjà les joueurs ; ici, on dit ce qui se passe quand ils jouent.
--
-- Les scripts du jeu en solo ne tournent pas en ligne : ce qu'ils faisaient se réécrit ici.

local PICKUP: string = @PICKUP@ -- début du nom des objets à ramasser ; "" : aucun
local REACH: number = 1 -- distance de ramassage, en mètres
local BACK_AFTER: number = 5 -- secondes avant qu'un objet ramassé revienne
local START: { number } = @START@ -- où repart un joueur tombé
local FALL: number? = @FALL@ -- hauteur sous laquelle un joueur est tombé ; nil : jamais
local PLACE: string = @PLACE@ -- composant qui porte la position

-- Un objet ramassé attend très loin, hors de vue.
local AWAY: number = -5000

local function distance(a: { number }, b: { number }): number
    local dx, dy, dz = a[1] - b[1], a[2] - b[2], (a[3] or 0) - (b[3] or 0)
    return math.sqrt(dx * dx + dy * dy + dz * dz)
end

local function score_of(player: number): number
    local data = entity.get(player, "Data")
    return if data ~= nil then data.score or 0 else 0
end

local function move(id: number, position: { number })
    local place = entity.get(id, PLACE)
    place.translation = position
    entity.set(id, PLACE, place)
end

-- Les objets à ramasser : un point pour le premier joueur qui les touche.
local function update_pickups(dt: number)
    if PICKUP == "" then
        return
    end
    for _, item in world.query("Name", PLACE) do
        if string.sub(entity.get(item, "Name"), 1, #PICKUP) == PICKUP then
            local data = entity.get(item, "Data") or {}
            local here = entity.get(item, PLACE).translation
            if data.wait ~= nil then
                data.wait -= dt
                if data.wait <= 0 then
                    move(item, data.home)
                    data = {}
                end
                entity.set(item, "Data", data)
            else
                for _, player in world.query("Player", PLACE) do
                    if distance(entity.get(player, PLACE).translation, here) < REACH then
                        entity.set(player, "Data", { score = score_of(player) + 1 })
                        entity.set(item, "Data", { wait = BACK_AFTER, home = here })
                        move(item, { here[1], AWAY, here[3] })
                        break
                    end
                end
            end
        end
    end
end

-- Le tableau des joueurs, en haut à gauche.
local function update_board()
    local rows: { { name: string, score: number } } = {}
    for _, player in world.query("Player") do
        table.insert(rows, { name = entity.get(player, "Player").name, score = score_of(player) })
    end
    table.sort(rows, function(a, b)
        return a.score > b.score
    end)
    local lines: { string } = {}
    for i = 1, math.min(#rows, 8) do
        table.insert(lines, rows[i].name .. " : " .. rows[i].score)
    end
    local text = if #lines == 0 then "En attente de joueurs" else table.concat(lines, "\n")
    for _, id in world.query("Name", "UiLabel") do
        if entity.get(id, "Name") == "scores en ligne" then
            local label = entity.get(id, "UiLabel")
            if label.text ~= text then
                label.text = text
                entity.set(id, "UiLabel", label)
            end
        end
    end
end

function on_tick(dt: number)
    if FALL ~= nil then
        for _, player in world.query("Player", PLACE) do
            if entity.get(player, PLACE).translation[2] < FALL then
                move(player, START)
            end
        end
    end
    update_pickups(dt)
    update_board()
end
