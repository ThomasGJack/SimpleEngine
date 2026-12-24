--!strict
-- Gestes du joueur : touches 1 à 8. Le serveur décide et tout le monde les voit.

local GESTURES: { string } =
    { "salut", "applaudir", "pouce", "telephone", "bras_croises", "montrer", "poignee_de_main", "danse" }

-- Touche tenue à l'image précédente (rien à garder après un rechargement).
local held: number = 0

function on_tick(_dt: number)
    local down = 0
    for i = 1, #GESTURES do
        if input.key_down("Digit" .. i) then
            down = i
        end
    end
    if down ~= 0 and down ~= held then
        net.to_server("geste", { nom = GESTURES[down] })
    end
    held = down
end
