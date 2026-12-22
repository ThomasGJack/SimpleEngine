--!strict
-- Le monde : le jour et la nuit, les loups, les feux, les buissons et l'affichage.
-- L'état est dans le composant « Data » de cet objet :
--   time : secondes écoulées dans la journée, day : numéro du jour, over : partie perdue

local DAY: number = 30 -- durée du jour, en secondes
local NIGHT: number = 20 -- durée de la nuit, en secondes
local DARK: number = 0.72 -- opacité du voile de la nuit

local function find(name: string): number?
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

local function delete_all(name: string)
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            entity.delete(id)
        end
    end
end

-- Les loups arrivent par les bords : un de plus chaque nuit.
local function spawn_wolves(count: number)
    for i = 1, count do
        local side = if i % 2 == 0 then -12 else 12
        entity.create({
            Name = "loup",
            Transform = { translation = { side, math.random(-6, 6) } },
            Sprite = { image = "images/loup.png", size = { 1.3, 1.3 } },
            Data = { bite = 0 },
            Script = { path = "loup.luau" },
        })
    end
end

local function start_again(state: any, hero: number)
    delete_all("loup")
    delete_all("feu")
    state.time, state.day, state.over = 0, 1, false
    local data = entity.get(hero, "Data")
    data.health, data.hunger, data.wood = 100, 100, 0
    entity.set(hero, "Data", data)
    entity.set(hero, "Transform", { translation = { 0, 0 } })
end

function on_tick(self: number, dt: number)
    local state = entity.get(self, "Data")
    local hero = find("heros")
    if hero == nil then
        return
    end
    if input.just_pressed("restart") then
        start_again(state, hero)
    end
    local body = entity.get(hero, "Data")
    state.over = body.health <= 0

    if not state.over then
        local was_night = state.time >= DAY
        state.time += dt
        if state.time >= DAY and not was_night then
            spawn_wolves(state.day)
        elseif state.time >= DAY + NIGHT then
            state.time = 0
            state.day += 1
            delete_all("loup")
        end
    end
    entity.set(self, "Data", state)
    local night = state.time >= DAY

    -- Voile sombre : il apparaît et disparaît en douceur.
    local veil = find("nuit")
    if veil ~= nil then
        local sprite = entity.get(veil, "Sprite")
        local wanted = if night then DARK else 0
        sprite.color[4] += (wanted - sprite.color[4]) * math.min(1, 2 * dt)
        entity.set(veil, "Sprite", sprite)
    end

    for _, id in world.query("Data", "Sprite") do
        local data = entity.get(id, "Data")
        if data.fire ~= nil then
            -- Un feu brûle son bois puis s'éteint.
            data.fire -= dt
            if data.fire <= 0 then
                entity.delete(id)
            else
                entity.set(id, "Data", data)
            end
        elseif data.berries ~= nil and (data.berries == 0 or data.regrow > 0) then
            -- Un buisson vide, plus sombre, repousse au bout de 20 secondes.
            data.regrow -= dt
            if data.regrow <= 0 then
                data.berries, data.regrow = 1, 0
            end
            entity.set(id, "Data", data)
            local sprite = entity.get(id, "Sprite")
            local light = if data.berries == 1 then 1 else 0.35
            sprite.color = { light, light, light, 1 }
            entity.set(id, "Sprite", sprite)
        end
    end

    local text: string
    if state.over then
        text = "Tu as tenu " .. state.day .. " jour(s). Appuie sur R pour recommencer"
    else
        local left = math.ceil((if night then DAY + NIGHT else DAY) - state.time)
        text = (if night then "Nuit " else "Jour ") .. state.day .. " (" .. left .. " s)"
            .. "\nSanté : " .. math.ceil(body.health)
            .. "\nFaim : " .. math.ceil(body.hunger)
            .. "\nBois : " .. body.wood
    end
    local label = entity.get(self, "UiLabel")
    if label.text ~= text then
        label.text = text
        entity.set(self, "UiLabel", label)
    end
end
