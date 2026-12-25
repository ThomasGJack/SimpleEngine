--!strict
-- Les essais de la vidéo de référence, un par scène : la voiture se conduit seule comme au clavier,
-- la caméra prend la place de celle de la vidéo, et l'écran montre ce que fait chaque roue.
-- L'état est dans le composant « Data » de cet objet (« Jeu ») : les écrans le lisent.

local CAR: string = "Berline"
local TRIALS: { string } = { "acceleration", "freinage", "braquage", "virages", "dos_dane" }
local WHEELS: { string } = { "fl", "fr", "rl", "rr" }
local WHEEL_RADIUS: number = 0.32

type Step = { until_s: number, kmh: number?, throttle: number?, steer: number?, text: string }
type Trial = { kmh: number, gear: number, slow: number, cutaway: boolean, steps: { Step } }

local PLANS: { [string]: Trial } = {
    acceleration = { kmh = 0, gear = 1, slow = 1, cutaway = false, steps = {
        { until_s = 1, throttle = 0, text = "À l'arrêt : 3 300 N par roue avant, 2 850 N par roue arrière" },
        { until_s = 18, throttle = 1, text = "Pleins gaz : l'arrière s'écrase, le nez monte" },
        { until_s = 26, throttle = -1, text = "Freinage : l'avant plonge" },
    } },
    freinage = { kmh = 100, gear = 3, slow = 1, cutaway = false, steps = {
        { until_s = 0.5, throttle = 0, text = "100 km/h" },
        { until_s = 3.3, throttle = -1, text = "Freinage : l'avant plonge, l'arrière s'allège" },
        { until_s = 6, throttle = 0, text = "Arrêt : la caisse rebondit une seule fois" },
    } },
    braquage = { kmh = 0, gear = 1, slow = 1, cutaway = true, steps = {
        { until_s = 1.5, steer = -1, throttle = 0, text = "Les roues braquent à fond" },
        { until_s = 16, steer = -1, kmh = 7, text = "Les quatre roues pivotent autour du même point" },
    } },
    virages = { kmh = 54, gear = 2, slow = 1, cutaway = false, steps = {
        { until_s = 0.6, kmh = 54, text = "54 km/h, tout droit" },
        { until_s = 3.4, kmh = 54, steer = -1, text = "Virage à gauche : la caisse penche à l'extérieur, les roues droites portent la charge" },
        { until_s = 7, kmh = 54, steer = 1, text = "Virage à droite : la caisse penche à l'extérieur, les roues gauches portent la charge" },
    } },
    dos_dane = { kmh = 14.5, gear = 1, slow = 0.5, cutaway = true, steps = {
        { until_s = 4.8, kmh = 14.5, text = "Dos-d'âne : l'avant, puis l'arrière ; les roues arrière décollent" },
        { until_s = 9.5, kmh = 14.5, text = "Obstacle sous la roue droite seule : roulis et tangage combinés" },
    } },
}

-- Sans fenêtre (serveur, tests, IA), il n'y a ni touches ni écran.
local function has_player(): boolean
    return (pcall(input.pressed, "gaz"))
end

local function launch(car: number, plan: Trial)
    local v = plan.kmh / 3.6
    local state = entity.get(car, "VehicleState")
    state.position, state.velocity = { 0, 0.5, 0 }, { 0, 0, -v }
    state.yaw, state.pitch, state.roll, state.yaw_rate, state.steer, state.speed = 0, 0, 0, 0, 0, v
    if state.car ~= nil then
        local spin = v / WHEEL_RADIUS
        state.car.wheel_speed = { spin, spin, spin, spin }
        state.car.gear, state.car.pitch_rate, state.car.roll_rate = plan.gear, 0, 0
    end
    entity.set(car, "VehicleState", state)
    entity.patch(car, "Transform3d", { translation = { 0, 0.5, 0 }, rotation = { 0, 0, 0 } })
end

local function start(car: number, state: any)
    local plan = PLANS[state.essai]
    state.time, state.manual = 0, false
    state.slow = plan.slow
    state.cutaway = plan.cutaway
    scene.speed(state.slow)
    vehicle.equip(car, { cutaway = state.cutaway })
    launch(car, plan)
end

local function round(value: number, digits: number): string
    local text = string.format("%." .. digits .. "f", value)
    if tonumber(text) == 0 then
        text = string.format("%." .. digits .. "f", 0)
    end
    return (string.gsub(text, "%.", ","))
end

-- Mesures montrées à l'écran, dans les unités de la vidéo.
local function measure(car: number, state: any, motion: any, dt: number)
    local v = motion.velocity
    local yaw = motion.yaw
    local old = state.velocity or v
    local ax, az = (v[1] - old[1]) / (dt * 9.81), (v[3] - old[3]) / (dt * 9.81)
    state.velocity = v
    -- Adouci sur trois ticks : la lecture reste possible.
    state.g_long = (state.g_long or 0) * 0.6 + (-ax * math.sin(yaw) - az * math.cos(yaw)) * 0.4
    state.g_side = (state.g_side or 0) * 0.6 + (ax * math.cos(yaw) - az * math.sin(yaw)) * 0.4
    state.vitesse = round(math.abs(motion.speed) * 3.6, 0)
    state.long = round(state.g_long, 2)
    state.lateral = round(math.abs(state.g_side), 2)
    state.tangage = round(math.deg(motion.pitch), 1)
    state.roulis = round(math.abs(math.deg(motion.roll)), 1)
    state.lacet = round(math.abs(math.deg(motion.yaw_rate)), 0)
    if motion.car ~= nil then
        state.regime = round(motion.car.rpm, 0)
        state.rapport = tostring(motion.car.gear)
    end
    local wheels = vehicle.wheels(car)
    for i, name in WHEELS do
        local wheel = wheels[i]
        local share = wheel.load_n / wheel.rest_n
        state["charge_" .. name] = math.floor(wheel.load_n / 50 + 0.5) * 50
        state["etat_" .. name] = if share > 1.25 then "lourde" elseif share < 0.75 then "legere" else "normale"
        state["course_" .. name] = round(wheel.travel_mm, 0)
    end
    state.derive_av = round(math.abs(wheels[1].slip_angle_deg + wheels[2].slip_angle_deg) / 2, 1)
    state.derive_ar = round(math.abs(wheels[3].slip_angle_deg + wheels[4].slip_angle_deg) / 2, 1)
    local a, b = math.abs(wheels[1].angle_deg), math.abs(wheels[2].angle_deg)
    state.interieure, state.exterieure = round(math.max(a, b), 1), round(math.min(a, b), 1)
    -- Rayon au milieu de l'essieu arrière : la vitesse sur le lacet.
    local turn = math.abs(motion.yaw_rate)
    state.rayon = if turn > 0.05 then round(math.abs(motion.speed) / turn, 1) else "–"
end

-- Point à `ahead` mètres devant la voiture, `right` à sa droite et `up` au-dessus du sol.
local function near(place: any, yaw: number, ahead: number, right: number, up: number): { number }
    local p = place.translation
    local s, c = math.sin(yaw), math.cos(yaw)
    return { p[1] - s * ahead + c * right, up, p[3] - c * ahead - s * right }
end

local function film(state: any, place: any, motion: any)
    -- L'horizon suit la voiture : on roule sans jamais l'atteindre.
    local wall = world.find("Horizon")
    if wall ~= nil then
        entity.patch(wall, "Transform3d", { translation = { place.translation[1], 0, place.translation[3] } })
    end
    local yaw = motion.yaw
    local trial = state.essai
    if state.manual then
        camera.place(near(place, yaw, -7, 0, 2.2), near(place, yaw, 1, 0, 0.6))
        camera.zoom(45)
    elseif trial == "braquage" then
        -- Vue de dessus, qui tourne avec la voiture : le centre de rotation reste à sa place.
        camera.place(near(place, yaw, -0.5, -2.3, 13.5), near(place, yaw, -0.2, -2.3, 0))
        camera.zoom(35)
    elseif trial == "virages" then
        camera.place(near(place, yaw, 7.2, -0.7, 1.55), near(place, yaw, 0, 0.1, 0.75))
        camera.zoom(35)
    elseif trial == "dos_dane" then
        camera.place(near(place, yaw, 2.6, 4.9, 1.3), near(place, yaw, 0.15, 0, 0.42))
        camera.zoom(35)
    else
        camera.place(near(place, yaw, 0.6, 6.7, 1.1), near(place, yaw, -0.15, 0, 0.5))
        camera.zoom(35)
    end
end

local function by_hand(): boolean
    return input.pressed("gaz") or input.pressed("frein") or input.pressed("gauche") or input.pressed("droite")
end

local function keys(car: number, state: any)
    for i, name in TRIALS do
        if input.just_pressed("essai_" .. i) then
            ui.close()
            scene.load("scenes/" .. name .. ".sescene")
        end
    end
    if input.just_pressed("recommencer") then start(car, state) end
    if input.just_pressed("aide") then state.aide = not state.aide end
    if input.just_pressed("ralenti") then
        state.slow = if state.slow == 1 then 0.5 elseif state.slow == 0.5 then 0.1 else 1
        scene.speed(state.slow)
    end
    if input.just_pressed("transparente") then
        state.cutaway = not state.cutaway
        vehicle.equip(car, { cutaway = state.cutaway })
    end
    if not state.manual and by_hand() then
        state.manual = true
        state.phrase = "À toi de conduire. R recommence l'essai"
    end
end

local function drive_by_hand(car: number)
    local throttle = if input.pressed("gaz") then 1 elseif input.pressed("frein") then -1 else 0
    local turn = input.axis("gauche", "droite")
    local steer = if math.abs(turn) > 0.3 then math.sign(turn) else 0
    local buttons = if input.pressed("frein_a_main") then { "handbrake" } else {}
    vehicle.drive(car, { throttle = throttle, steer = steer, buttons = buttons })
end

local function drive_alone(car: number, state: any, motion: any)
    local steps = PLANS[state.essai].steps
    for _, step in steps do
        if state.time < step.until_s then
            local throttle = step.throttle or 0
            if step.kmh ~= nil then
                throttle = if motion.speed * 3.6 < step.kmh then 1 else 0
            end
            state.phrase = step.text
            vehicle.drive(car, { throttle = throttle, steer = step.steer or 0 })
            return
        end
    end
    start(car, state)
end

function on_start(self: number)
    local state = entity.get(self, "Data")
    state.aide, state.phrase = true, ""
    local car = world.find(CAR)
    if car ~= nil then start(car, state) end
    entity.set(self, "Data", state)
    if has_player() then ui.open(state.essai) end
end

function on_tick(self: number, dt: number)
    local car = world.find(CAR)
    if car == nil then
        return
    end
    local state = entity.get(self, "Data")
    if has_player() then keys(car, state) end
    local motion = entity.get(car, "VehicleState")
    if state.manual then
        drive_by_hand(car)
    else
        drive_alone(car, state, motion)
    end
    state.time += dt
    motion = entity.get(car, "VehicleState")
    measure(car, state, motion, dt)
    film(state, entity.get(car, "Transform3d"), motion)
    entity.set(self, "Data", state)
end
