--!strict
-- La piste d'essai : conduite du break, boîte de vitesses, boutons de l'habitacle, vues et écran
-- central. L'état est dans le composant « Data » de cet objet (« Jeu ») : les écrans le lisent.

local CAR: string = "Cévenne"
local SCREEN: string = "Écran central"
local START: { number } = { 0, 0.5, 128 }

local VIEWS: { string } = { "poursuite", "conducteur", "ecran", "suspension", "moteur", "dessous", "aerienne" }
local VIEW_NAMES: { [string]: string } = {
    poursuite = "Poursuite",
    conducteur = "Poste de conduite",
    ecran = "Écran central",
    suspension = "Roue avant gauche",
    moteur = "Moteur et boîte",
    dessous = "Sous la voiture",
    aerienne = "Vue du ciel",
}
-- Vues attachées à la voiture : place et rotation (tangage, lacet) dans son repère, angle de vue.
local MOUNTS: { [string]: { at: { number }, pitch: number, yaw: number, zoom: number } } = {
    conducteur = { at = { -0.38, 0.67, 0.33 }, pitch = -7, yaw = -2, zoom = 62 },
    ecran = { at = { -0.034, 0.508, -0.119 }, pitch = -11.3, yaw = -5.7, zoom = 34 },
    suspension = { at = { -1.75, -0.12, -2.25 }, pitch = -2, yaw = -126, zoom = 42 },
    moteur = { at = { -1.55, 0.95, -2.75 }, pitch = -31, yaw = -139, zoom = 40 },
    dessous = { at = { 0, -0.4, -2.3 }, pitch = 10, yaw = 180, zoom = 74 },
}
local SEE_THROUGH: { [string]: boolean } = { suspension = true, moteur = true, dessous = true }
local SLOW: { number } = { 1, 0.1, 0.01 }
local SELECTOR: { string } = { "P", "R", "N", "D" }
local TRACKS: { { file: string, title: string } } = {
    { file = "audio/ligne_droite.ogg", title = "Ligne droite" },
    { file = "audio/petit_matin.ogg", title = "Petit matin" },
}
local PLACES: { string } = { "fl", "fr", "rl", "rr" }
-- Roues : place au repos dans le repère de la voiture, et rayon.
local WHEELS: { { number } } =
    { { -0.7875, -0.172, -1.35 }, { 0.7875, -0.172, -1.35 }, { -0.7875, -0.172, 1.35 }, { 0.7875, -0.172, 1.35 } }
local WHEEL_RADIUS: number = 0.328
-- Repère de chaque atelier : place sur la piste, pour dire où l'on roule.
local LANES: { { name: string, x: number, half: number } } = {
    { name = "Ville", x = -90, half = 3.5 },
    { name = "Bosses alternées", x = -70, half = 3.5 },
    { name = "Pavés et tôle ondulée", x = -50, half = 3.5 },
    { name = "Tremplins", x = -28, half = 4.5 },
    { name = "Pente à 30 %", x = -4, half = 4 },
    { name = "Gué et gravier", x = 16, half = 3.8 },
    { name = "Terre et boue", x = 29, half = 4.2 },
}

-- Point du repère de la voiture vers le monde (rotation en degrés, ordre Y, X, Z).
local function to_world(place: any, p: { number }): { number }
    local r = place.rotation or { 0, 0, 0 }
    local cx, sx = math.cos(math.rad(r[1])), math.sin(math.rad(r[1]))
    local cy, sy = math.cos(math.rad(r[2])), math.sin(math.rad(r[2]))
    local cz, sz = math.cos(math.rad(r[3])), math.sin(math.rad(r[3]))
    local x, y, z = p[1] * cz - p[2] * sz, p[1] * sz + p[2] * cz, p[3]
    y, z = y * cx - z * sx, y * sx + z * cx
    x, z = x * cy + z * sy, -x * sy + z * cy
    local t = place.translation
    return { t[1] + x, t[2] + y, t[3] + z }
end

local function next_of(list: { any }, value: any): any
    return list[((table.find(list, value) or 0) % #list) + 1]
end

local function lane_at(p: { number }): string
    if p[1] * p[1] + (p[3] + 150) ^ 2 > 120 ^ 2 and p[3] < -150 then
        return "Virage relevé"
    end
    if (p[1] - 75) ^ 2 + (p[3] - 8) ^ 2 < 38 ^ 2 then
        return "Cercle de dérapage"
    end
    if p[3] > -90 and p[3] < 100 then
        for _, lane in LANES do
            if math.abs(p[1] - lane.x) <= lane.half then
                return lane.name
            end
        end
    end
    if math.abs(p[1]) > 124 or p[3] > 150 then
        return "Anneau"
    end
    return if p[3] >= 100 then "Départ" else "Prairie"
end

-- Sans fenêtre (serveur, tests, IA), il n'y a ni touches ni écran : la voiture se conduit par MCP.
local function has_player(): boolean
    return (pcall(input.pressed, "gaz"))
end

local function press(car: number, name: string)
    vehicle.equip(car, { press = name })
end

-- Boîte : la manuelle obéit au levier ; l'automatique suit le sélecteur P, R, N, D.
local function apply_gearbox(car: number, state: any)
    if state.manual then
        vehicle.equip(car, { gearbox = "manual", gear = state.gear })
    elseif state.selector == "D" then
        vehicle.equip(car, { gearbox = "automatic", parking_brake = false })
    else
        local gear = if state.selector == "R" then -1 else 0
        vehicle.equip(car, { gearbox = "manual", gear = gear, parking_brake = state.selector == "P" })
    end
end

local function change_gear(car: number, state: any, step: number)
    if state.manual then
        state.gear = math.clamp(state.gear + step, -1, 6)
    else
        local i = table.find(SELECTOR, state.selector) or 1
        state.selector = SELECTOR[math.clamp(i + step, 1, #SELECTOR)]
    end
    apply_gearbox(car, state)
end

local function show_page(state: any, page: string)
    state.page = page
    local panel = world.find(SCREEN)
    if panel ~= nil then
        entity.patch(panel, "WorldPanel", { camera = if page == "recul" then "Caméra de recul" else "" })
    end
end

local function play(state: any, track: number)
    state.track = track
    state.title = TRACKS[track].title
    state.playing = true
    audio.music(TRACKS[track].file)
end

local function toggle_music(state: any)
    if state.playing then
        state.playing = false
        audio.stop_music()
    else
        play(state, state.track)
    end
end

-- Assis dans la voiture, l'œil s'habitue à l'ombre : l'image s'éclaircit, et le dehors avec elle.
local INSIDE: { [string]: boolean } = { conducteur = true, ecran = true }

local function expose(view: string)
    local settings = world.query("RenderSettings")[1]
    if settings ~= nil then
        local more = if INSIDE[view] then 1.1 else 0
        entity.patch(settings, "RenderSettings", { exposure = { compensation = more } })
    end
end

local function set_view(car: number, state: any, view: string)
    expose(view)
    state.view = view
    state.view_name = VIEW_NAMES[view]
    state.look = { 0, 0 }
    vehicle.equip(car, { cutaway = state.cutaway or SEE_THROUGH[view] == true })
end

-- Ce que la route laisse sur la voiture : boue du bourbier, poussière du chemin, et le gué qui lave.
local function soil(car: number, state: any, at: { number }, speed: number, dt: number)
    local far = speed * dt
    local mud, dust = state.mud, state.dust
    if state.lane == "Terre et boue" and at[3] < 58 and at[3] > 14 then
        mud += far * 0.010
    elseif state.lane == "Terre et boue" then
        dust += far * 0.006
    elseif state.lane == "Gué et gravier" and at[3] < 62 and at[3] > 28 then
        mud -= far * 0.05
        dust -= far * 0.08
    end
    state.mud, state.dust = math.clamp(mud, 0, 1), math.clamp(dust, 0, 1)
    -- Par paliers : changer la matière d'un modèle à chaque pas coûterait pour rien.
    local shown = math.round(state.mud * 40) * 100 + math.round(state.dust * 40)
    if shown == state.soil then
        return
    end
    state.soil = shown
    if shown == 0 then
        entity.remove(car, "Material3d")
        return
    end
    entity.set(car, "Material3d", {
        base_color = { 1, 1, 1, 1 },
        keep_model_color = true,
        layers = {
            { kind = "dust", mask = "splash", amount = state.dust * 0.6, scale = 1.3, softness = 1 },
            {
                kind = "dirt", mask = "splash", color = { 0.075, 0.046, 0.026 },
                amount = math.min(1, state.mud * 3), scale = 0.25 + 0.85 * state.mud, softness = 0.25,
            },
        },
    })
end

local function drive(car: number, state: any, speed: number)
    local throttle = 0
    if input.pressed("gaz") then
        throttle = 1
    end
    if input.pressed("frein") then
        throttle = -1
    end
    local buttons: { string } = {}
    if input.pressed("frein_a_main") then
        table.insert(buttons, "handbrake")
    end
    -- Sur D, tenir le frein à l'arrêt ne doit pas faire reculer.
    if throttle < 0 and not state.manual and state.selector == "D" and speed < 0.4 then
        throttle = 0
        table.insert(buttons, "handbrake")
    end
    local steer = 0
    local turn = input.axis("gauche", "droite")
    if math.abs(turn) > 0.3 then
        steer = math.sign(turn)
    end
    vehicle.drive(car, { throttle = throttle, steer = steer, buttons = buttons })
end

local function place_camera(car: number, state: any, place: any, dt: number)
    local mount = MOUNTS[state.view]
    local view = camera.get()
    local id = if view ~= nil then view.entity else camera.place({ 0, 2, 136 }, { 0, 1, 128 })
    if mount ~= nil then
        if state.view == "conducteur" and has_player() and input.pressed("regarder") then
            state.look[1] = math.clamp(state.look[1] - input.motion("regard_gauche", "regard_droite") * 0.12, -110, 110)
            state.look[2] = math.clamp(state.look[2] + input.motion("regard_bas", "regard_haut") * 0.12, -50, 40)
        end
        entity.set(id, "Camera3d", { fov = mount.zoom, near = 0.03, far = 1500 })
        entity.attach(id, car, {
            translation = mount.at,
            rotation = { mount.pitch + state.look[2], mount.yaw + state.look[1], 0 },
        })
        return
    end
    if entity.parent(id) ~= nil then
        entity.detach(id)
    end
    local back, up, zoom = 6.4, 1.75, 52
    if state.view == "aerienne" then
        back, up, zoom = 16, 24, 45
    end
    local yaw = math.rad(place.rotation[2])
    -- La caméra tourne avec un léger retard, comme portée par une autre voiture.
    local gap = (yaw - state.heading + math.pi) % (2 * math.pi) - math.pi
    state.heading += gap * math.min(1, dt * 5)
    local at = place.translation
    local from = { at[1] + math.sin(state.heading) * back, at[2] + up, at[3] + math.cos(state.heading) * back }
    camera.place(from, { at[1], at[2] + 0.55, at[3] })
    camera.zoom(zoom)
end

-- Mesures montrées à l'écran central.
local function measure(car: number, state: any, place: any, motion: any)
    local kmh = math.abs(motion.speed) * 3.6
    state.speed = math.floor(kmh + 0.5)
    state.top = math.max(state.top, state.speed)
    local gauge = motion.car
    if gauge == nil then
        return
    end
    state.rpm = math.floor(gauge.rpm / 10 + 0.5) * 10
    state.fuel = math.floor(52 - gauge.fuel_used + 0.5)
    local gear = gauge.gear
    local shown = if gear == 0 then "R" elseif gear == 9 then "N" else tostring(gear)
    if state.manual then
        shown = if state.gear == -1 then "R" elseif state.gear == 0 then "N" else tostring(state.gear)
    elseif state.selector ~= "D" then
        shown = state.selector
    else
        shown = "D" .. shown
    end
    state.gear_text = if state.engine then shown else "—"
    for i = 1, 4 do
        state["temp_" .. PLACES[i]] = math.floor(gauge.tyre_temp[i] + 0.5)
        state["air_" .. PLACES[i]] = string.format("%.1f", 2.4 * gauge.tyre_air[i])
        local hub = to_world(place, WHEELS[i])
        local hit = physics.raycast({ hub[1], hub[2] + 0.4, hub[3] }, { 0, -1, 0 }, 1.2, car)
        local squash = 0
        if hit ~= nil then
            squash = (0.4 + WHEEL_RADIUS - hit.distance) * 1000
        end
        squash = math.clamp(squash, -120, 120)
        state["travel_" .. PLACES[i]] = math.floor(squash + 0.5)
        state["bar_" .. PLACES[i]] = math.floor(squash + 120)
    end
end

local function put_back(car: number, state: any)
    entity.patch(car, "VehicleState", {
        position = START, velocity = { 0, 0, 0 }, yaw = 0, pitch = 0, roll = 0, yaw_rate = 0, speed = 0, steer = 0,
    })
    entity.patch(car, "Transform3d", { translation = START, rotation = { 0, 0, 0 } })
    vehicle.repair(car)
    state.mud, state.dust = 0, 0
    state.heading = 0
end

function on_start(self: number)
    entity.set(self, "Data", {
        page = "carte", view = "poursuite", view_name = "Poursuite", look = { 0, 0 }, heading = 0,
        manual = true, gear = 0, selector = "P", engine = true, cutaway = false, slow = 1, slow_text = "",
        speed = 0, top = 0, mud = 0, dust = 0, soil = 0, rpm = 800, fuel = 52, gear_text = "N", lane = "Départ", target = "",
        track = 1, title = TRACKS[1].title, playing = false, help = true, tips = true, box = "Manuelle 6 rapports",
    })
    if has_player() then
        ui.open("hud")
    end
end

local function toggle_box(car: number, state: any)
    state.manual = not state.manual
    state.box = if state.manual then "Manuelle 6 rapports" else "Automatique P R N D"
    state.gear = if state.speed > 3 then 2 else 0
    state.selector = if state.speed > 3 then "D" else "P"
    vehicle.equip(car, { parking_brake = false })
    apply_gearbox(car, state)
end

-- Ce que commandent les boutons de l'habitacle qui parlent au jeu.
local function button(car: number, state: any, name: string)
    press(car, name)
    if name == "camera" then
        show_page(state, if state.page == "recul" then "carte" else "recul")
    elseif name == "volume" then
        audio.set_volume("music", vehicle.equipment(car).knobs.volume or 0.5)
    end
end

local function keys(car: number, state: any, place: any)
    if input.just_pressed("rapport_plus") then change_gear(car, state, 1) end
    if input.just_pressed("rapport_moins") then change_gear(car, state, -1) end
    if input.just_pressed("boite") then toggle_box(car, state) end
    if input.just_pressed("camera") then set_view(car, state, next_of(VIEWS, state.view)) end
    if input.just_pressed("transparente") then
        state.cutaway = not state.cutaway
        set_view(car, state, state.view)
    end
    if input.just_pressed("ralenti") then
        state.slow = next_of(SLOW, state.slow)
        state.slow_text = if state.slow == 1 then "" else "Mécanique ralentie " .. (1 // state.slow) .. " fois"
        vehicle.equip(car, { slow_motion = state.slow })
    end
    for i, side in PLACES do
        if input.just_pressed("porte_" .. i) then press(car, "door_" .. side) end
        if input.just_pressed("vitre_" .. i) then press(car, "window_" .. side) end
    end
    if input.just_pressed("coffre") then press(car, "trunk") end
    if input.just_pressed("capot") then press(car, "hood") end
    if input.just_pressed("feux") then press(car, "lights") end
    if input.just_pressed("warning") then press(car, "hazard") end
    if input.just_pressed("essuie") then press(car, "wipers") end
    if input.just_pressed("moteur") then press(car, "start") end
    if input.just_pressed("musique") then toggle_music(state) end
    if input.just_pressed("remettre") then put_back(car, state) end
    if input.just_pressed("aide") then state.help = not state.help end
    -- La vue rapprochée de l'écran central garde ses boutons dégagés.
    state.tips = state.help and state.view ~= "ecran"
end

function on_tick(self: number, dt: number)
    local car = world.find(CAR)
    if car == nil then
        return
    end
    local state = entity.get(self, "Data")
    local place = entity.get(car, "Transform3d")
    local motion = entity.get(car, "VehicleState")
    local player = has_player()
    if player then
        keys(car, state, place)
        drive(car, state, math.abs(motion.speed))
    end
    measure(car, state, place, motion)
    state.engine = vehicle.equipment(car).engine
    state.lane = lane_at(place.translation)
    soil(car, state, place.translation, math.abs(motion.speed), dt)
    -- Marche arrière : la caméra de recul s'affiche seule, puis la page d'avant revient.
    local reversing = state.gear_text == "R"
    if reversing and state.page ~= "recul" then
        state.before = state.page
        show_page(state, "recul")
    elseif not reversing and state.before ~= nil then
        show_page(state, state.before)
        state.before = nil
    end
    state.guide = math.clamp(math.round((motion.steer or 0) / 0.2), -2, 2)
    place_camera(car, state, place, dt)
    state.target = ""
    if state.view == "conducteur" then
        local a, b = math.rad(MOUNTS.conducteur.pitch + state.look[2]), math.rad(MOUNTS.conducteur.yaw + state.look[1])
        local at = MOUNTS.conducteur.at
        local eye = to_world(place, at)
        local ahead = to_world(place, {
            at[1] - math.sin(b) * math.cos(a), at[2] + math.sin(a), at[3] - math.cos(b) * math.cos(a),
        })
        local name = vehicle.control_at(car, eye, { ahead[1] - eye[1], ahead[2] - eye[2], ahead[3] - eye[3] })
        if name ~= nil then
            state.target = name
            if player and input.just_pressed("bouton") then
                button(car, state, name)
            end
        end
    end
    entity.set(self, "Data", state)
end

-- Boutons de l'écran central.
function on_ui_action(self: number, action: string, screen: string)
    local car = world.find(CAR)
    if car == nil then
        return
    end
    local state = entity.get(self, "Data")
    local page = string.match(action, "^page_(.+)$")
    local control = string.match(action, "^car_(.+)$")
    if page ~= nil then
        state.before = nil
        show_page(state, page)
    elseif control ~= nil then
        press(car, control)
    elseif action == "music_play" then
        toggle_music(state)
    elseif action == "music_next" then
        play(state, state.track % #TRACKS + 1)
    elseif action == "windows_down" then
        vehicle.equip(car, { windows = 1 })
    elseif action == "windows_up" then
        vehicle.equip(car, { windows = 0 })
    end
    entity.set(self, "Data", state)
end
