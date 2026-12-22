--!strict
-- Pilote un vaisseau au clavier, en solo. À mettre sur le vaisseau (composant Script).
-- Espace : avancer ; X : reculer ; Z/S (W/S) : baisser ou lever le nez ; Q/D (A/D) : pencher à
-- gauche ou à droite ; A/E (Q/E) : tourner sur soi ; F : larguer un étage ;
-- O : l'ordinateur va en orbite ; G : il rentre se poser au point de départ.

local function axis(minus: string, plus: string): number
    return (if input.key_down(plus) then 1 else 0) - (if input.key_down(minus) then 1 else 0)
end

local function remember(self: number, busy: boolean)
    local data = entity.get(self, "Data")
    if ((data and data.busy) == true) ~= busy then
        entity.patch(self, "Data", { busy = busy })
    end
end

function on_tick(self: number)
    if input.key_down("o") or input.key_down("g") then
        space.fly({ id = self, goal = if input.key_down("o") then "orbit" else "land" })
        remember(self, false)
        return
    end
    local push = if input.key_down("space") then 1 else 0
    local back = if input.key_down("x") then -1 else 0
    local drop = input.key_down("f")
    local turn = { axis("w", "s"), axis("e", "q"), axis("d", "a") }
    local busy = push ~= 0 or back ~= 0 or drop or turn[1] ~= 0 or turn[2] ~= 0 or turn[3] ~= 0
    local data = entity.get(self, "Data")
    -- Tout lâcher ne se dit qu'une fois : l'ordinateur de bord garde ensuite la main.
    if busy or (data and data.busy) then
        space.fly({ id = self, throttle = push, slide = { 0, back, 0 }, turn = turn, hold = "steady", separate = drop })
    end
    remember(self, busy)
end
