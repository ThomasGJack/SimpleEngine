--!strict
-- Balle de Pong : rebondit sur les murs et les raquettes, marque les points.
-- Tout l'état (vitesse, score) vit dans les composants Data, rien dans le script.

local HALF_H: number = 4.35 -- mur haut/bas (centre de la balle)
local HALF_W: number = 8.5  -- au-delà : point marqué
local SIZE: number = 0.3

local function overlap(a: number, as: number, b: number, bs: number): boolean
    return math.abs(a - b) * 2 < as + bs
end

local function score(side: string)
    for _, id in world.query("Data") do
        local d = entity.get(id, "Data")
        if d.score_left ~= nil then
            if side == "left" then d.score_left += 1 else d.score_right += 1 end
            entity.set(id, "Data", d)
            -- Un point = un petit carré sous le score du joueur.
            local n = if side == "left" then d.score_left else d.score_right
            local x = if side == "left" then -1.0 - n * 0.45 else 1.0 + n * 0.45
            entity.create({
                Name = "point_" .. side .. "_" .. n,
                Transform = { translation = { x, 3.9 } },
                Sprite = { image = "@white", size = { 0.3, 0.3 }, color = { 0.94, 0.54, 0.24, 1.0 } },
            })
            log.info("point pour", side, ":", d.score_left, "-", d.score_right)
        end
    end
end

function on_tick(self: number, dt: number)
    local d = entity.get(self, "Data")
    local t = entity.get(self, "Transform")
    local x = t.translation[1] + d.vx * dt
    local y = t.translation[2] + d.vy * dt

    if y > HALF_H then y = HALF_H; d.vy = -math.abs(d.vy) end
    if y < -HALF_H then y = -HALF_H; d.vy = math.abs(d.vy) end

    for _, id in world.query("Data", "Sprite") do
        local pd = entity.get(id, "Data")
        if pd.paddle then
            local pt = entity.get(id, "Transform")
            local ps = entity.get(id, "Sprite").size
            local px, py = pt.translation[1], pt.translation[2]
            if overlap(x, SIZE, px, ps[1]) and overlap(y, SIZE, py, ps[2]) then
                local dir = if px < 0 then 1 else -1
                d.vx = dir * math.min(math.abs(d.vx) * 1.05, 14)
                d.vy += (y - py) * 3
                x = px + dir * (ps[1] + SIZE) / 2
            end
        end
    end

    if x < -HALF_W or x > HALF_W then
        score(if x < 0 then "right" else "left")
        x, y = 0, 0
        d.vx = if d.vx > 0 then -6 else 6
        d.vy = 2.5
    end

    t.translation = { x, y }
    entity.set(self, "Transform", t)
    entity.set(self, "Data", d)
end
