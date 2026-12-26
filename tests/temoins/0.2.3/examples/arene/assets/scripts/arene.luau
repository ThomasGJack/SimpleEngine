--!strict
-- Partie : joueurs qui arrivent et repartent, pause et réglages.

local MAX_PLAYERS: number = 4

function on_tick(self: number, dt: number)
    local count = input.players()
    for player = 1, count do
        if input.just_pressed("add_player", player) and count < MAX_PLAYERS then
            input.set_players(count + 1)
        elseif input.just_pressed("remove_player", player) and count > 1 then
            input.set_players(count - 1)
        end
    end

    -- La pause est celle du premier joueur : son menu change aussi de contexte d'entrées.
    local paused = input.context(1) == "menu"
    if input.just_pressed("pause") then
        paused = not paused
        input.set_context(if paused then "menu" else "jeu", 1)
    end
    local label = entity.get(self, "UiLabel")
    if paused then
        local sensitivity = input.mouse_sensitivity()
        if input.just_pressed("faster") then
            input.set_mouse_sensitivity(math.min(1, sensitivity + 0.02))
        elseif input.just_pressed("slower") then
            input.set_mouse_sensitivity(math.max(0.02, sensitivity - 0.02))
        elseif input.just_pressed("change_fire") then
            input.rebind("fire")
        end
        if input.rebinding() ~= nil then
            label.text = "Appuie sur la nouvelle touche de tir (Échap : garder l'ancienne)"
        else
            label.text = string.format(
                "Pause — Échap : reprendre, flèches : souris %.2f, T : touche de tir (%s)",
                sensitivity,
                table.concat(input.bindings("fire"), ", ")
            )
        end
    end
    if label.visible ~= paused or paused then
        label.visible = paused
        entity.set(self, "UiLabel", label)
    end
end
