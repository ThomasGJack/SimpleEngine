--!strict
-- Un loup : il court vers le survivant, mais n'approche pas d'un feu.
-- « bite » dans son composant « Data » : secondes avant de pouvoir mordre à nouveau.

local SPEED: number = 3 -- plus lent que le survivant
local FIRE_REACH: number = 4 -- distance à laquelle un feu le fait fuir, en mètres
local DAMAGE: number = 15 -- santé perdue à chaque morsure

function on_tick(self: number, dt: number)
    local transform = entity.get(self, "Transform")
    local p = transform.translation
    local data = entity.get(self, "Data")
    data.bite = math.max(0, data.bite - dt)

    local hero: number? = nil
    local away_x, away_y = 0, 0
    for _, id in world.query("Data", "Transform") do
        local other = entity.get(id, "Data")
        if other.health ~= nil then
            hero = id
        elseif other.fire ~= nil then
            local f = entity.get(id, "Transform").translation
            local dx, dy = p[1] - f[1], p[2] - f[2]
            if dx * dx + dy * dy < FIRE_REACH * FIRE_REACH then
                away_x, away_y = dx, dy
            end
        end
    end
    if hero == nil then
        return
    end

    local h = entity.get(hero, "Transform").translation
    local x, y = h[1] - p[1], h[2] - p[2]
    local distance = math.sqrt(x * x + y * y)
    if away_x ~= 0 or away_y ~= 0 then
        x, y = away_x, away_y -- le feu est plus fort que la faim
    elseif distance < 0.9 then
        if data.bite == 0 then
            data.bite = 1
            local body = entity.get(hero, "Data")
            body.health = math.max(0, body.health - DAMAGE)
            entity.set(hero, "Data", body)
            audio.play("effects", "audio/choc.ogg")
        end
        x, y = 0, 0
    end
    entity.set(self, "Data", data)

    local length = math.sqrt(x * x + y * y)
    if length > 0 then
        p[1] += x / length * SPEED * dt
        p[2] += y / length * SPEED * dt
        transform.scale = { if x < 0 then -1 else 1, 1 }
    end
    entity.set(self, "Transform", transform)
end
