--!strict
-- La course : les portes dans l'ordre, les tours et le chronomètre.
-- La prochaine porte est en orange. L'état est dans le composant « Data » de cet objet :
--   next : numéro de la prochaine porte, lap : tour en cours
--   time : temps du tour, best : meilleur temps (0 = aucun)

local GATE_REACH: number = 6 -- distance à laquelle une porte est franchie, en mètres
local ORANGE = { 1, 0.35, 0.03, 1 }
local TOUCH_HINT = "Manche pour conduire, passez par la porte orange"
local GREY = { 0.5, 0.5, 0.5, 1 }

-- Au doigt, la consigne parle des commandes affichées à l'écran.
local function touch_hint()
    local hint = world.find("consigne")
    if hint == nil or #input.touches() == 0 then
        return
    end
    local label = entity.get(hint, "UiLabel")
    if label.text ~= TOUCH_HINT then
        label.text = TOUCH_HINT
        entity.set(hint, "UiLabel", label)
    end
end

local function seconds(time: number): string
    return string.format("%.1f s", time)
end

function on_tick(self: number, dt: number)
    local race = entity.get(self, "Data")
    local car = world.find("voiture")
    if car == nil then
        return
    end
    if input.just_pressed("restart") then
        race.next, race.lap, race.time = 1, 1, 0
    end
    race.time += dt
    touch_hint()

    local p = entity.get(car, "Transform3d").translation
    local count = 0
    local passed = false
    for _, id in world.query("Data", "Model3d", "Transform3d") do
        local number = entity.get(id, "Data").gate
        if number ~= nil then
            count += 1
            local wanted = number == race.next
            if wanted then
                local gate = entity.get(id, "Transform3d").translation
                local dx, dz = p[1] - gate[1], p[3] - gate[3]
                passed = dx * dx + dz * dz < GATE_REACH * GATE_REACH
            end
            local model = entity.get(id, "Model3d")
            local tint = if wanted and not passed then ORANGE else GREY
            if math.abs(model.tint[1] - tint[1]) > 0.01 then
                model.tint = tint
                entity.set(id, "Model3d", model)
            end
        end
    end

    if passed then
        race.next += 1
        audio.play("effects", "audio/porte.ogg")
        if race.next > count then
            -- Dernière porte : le tour est fini.
            if race.best == 0 or race.time < race.best then
                race.best = race.time
            end
            race.next, race.lap, race.time = 1, race.lap + 1, 0
            audio.play("effects", "audio/tour.ogg")
        end
    end
    entity.set(self, "Data", race)

    local text = "Tour " .. race.lap .. "\nPorte " .. race.next .. " / " .. count .. "\n" .. seconds(race.time)
    if race.best > 0 then
        text = text .. "\nMeilleur tour : " .. seconds(race.best)
    end
    local label = entity.get(self, "UiLabel")
    label.text = text
    entity.set(self, "UiLabel", label)
end
