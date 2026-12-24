--!strict
-- Affichage de l'aérodrome chez un joueur : consigne, touches, classement, anneaux et cibles.
-- Les anneaux sont dessinés ici, chez chacun : le prochain est doré et le suivant bleu, d'après
-- son propre parcours, et ils se voient d'un bout à l'autre du ciel.

local MARK: string = "avions/repere"

local function label(role: string): number
    for _, id in world.query("UiLabel") do
        if entity.get(id, "UiLabel").role == role then
            return id
        end
    end
    return entity.create({ UiLabel = { text = "", role = role, visible = false } })
end

local function write(role: string, position: { number }, size: number, text: string, center: boolean?, color: { number }?)
    entity.set(label(role), "UiLabel", {
        text = text,
        role = role,
        position = position,
        size = size,
        color = color or { 1, 1, 1, 1 },
        visible = text ~= "",
        anchor = if center then "center" else "top_left",
        rich = true,
    })
end

-- État de l'affichage : une entité locale, pour survivre à un rechargement du script.
local function memory(): number
    for _, id in world.query("Name", "Data") do
        if entity.get(id, "Name") == "avions/affichage" then
            return id
        end
    end
    return entity.create({ Name = "avions/affichage", Data = { drawn = "" } })
end

local function clear_marks()
    for _, id in world.query("Name", "Model3d") do
        if entity.get(id, "Name") == MARK then
            entity.delete(id)
        end
    end
end

local function mark(model: string, at: { number }, rotation: { number }, size: number, color: { number }, glow: number)
    entity.create({
        Name = MARK,
        Transform3d = { translation = at, rotation = rotation, scale = { size, size, size } },
        Model3d = { model = "models/avions/" .. model .. ".glb" },
        Material3d = {
            base_color = { color[1], color[2], color[3], 1 },
            emissive = { color[1] * glow, color[2] * glow, color[3] * glow },
            roughness = 0.5,
        },
    })
end

local GOLD: { number }, BLUE: { number }, PALE: { number } = { 1, 0.55, 0.05 }, { 0.15, 0.55, 1 }, { 0.7, 0.75, 0.8 }

-- Repères du parcours, refaits seulement quand le joueur avance.
local function draw_marks(course: any, kind: string, step: number)
    clear_marks()
    if kind == "helico" then
        for i, at in course.targets do
            local next = i == step
            local color = if next then GOLD else PALE
            mark("anneau", { at[1], 0.5, at[3] }, { 90, 0, 0 }, 8.4, color, if next then 2.5 else 0.2)
            if next then
                -- Deux flèches qui montrent le centre, visibles de loin.
                mark("fleche", { at[1], 13, at[3] }, { -90, 0, 0 }, 3, GOLD, 2.5)
                mark("fleche", { at[1], 13, at[3] }, { -90, 90, 0 }, 3, GOLD, 2.5)
            end
        end
        return
    end
    for i, ring in course.rings do
        local color, glow = PALE, 0.25
        if i == step then
            color, glow = GOLD, 3
        elseif i == step + 1 then
            color, glow = BLUE, 1.5
        end
        if i >= step or kind == "" then
            mark("anneau", { ring[1], ring[2], ring[3] }, { 0, ring[4], 0 }, ring[5], color, glow)
        end
    end
end

-- Où est le prochain but, vu du poste de pilotage.
local function heading(craft: number, goal: { number }): string
    local t = entity.get(craft, "Transform3d")
    local dx, dy, dz = goal[1] - t.translation[1], goal[2] - t.translation[2], goal[3] - t.translation[3]
    local yaw = math.rad(t.rotation[2])
    local ahead = -math.sin(yaw) * dx - math.cos(yaw) * dz
    local right = math.cos(yaw) * dx - math.sin(yaw) * dz
    local angle = math.deg(math.atan2(right, ahead))
    local way = "tout droit"
    if math.abs(angle) > 120 then
        way = if angle > 0 then "derrière, par la droite >>" else "<< derrière, par la gauche"
    elseif angle > 8 then
        way = if angle > 45 then "à droite >>" else "un peu à droite >"
    elseif angle < -8 then
        way = if angle < -45 then "<< à gauche" else "< un peu à gauche"
    end
    local distance = math.sqrt(dx * dx + dy * dy + dz * dz)
    local level = ""
    if math.abs(dy) > 12 and distance < 900 then
        level = if dy > 0 then ", plus haut" else ", plus bas"
    end
    return string.format("%d m, %s%s", math.floor(distance / 10 + 0.5) * 10, way, level)
end

function on_start()
    net.on("avions/hud", "hud")
    net.on("avions/annonce", "announce")
    net.on("avions/radar", "radar")
end

local FAR: string = "avions/lointain_"

function radar(data: any)
    entity.patch(memory(), "Data", { radar = data.list, radar_age = 0 })
end

-- Appareils lointains : quand la place répliquée est fausse (voir « radar » du serveur) ou que
-- l'appareil n'est plus répliqué du tout, un double le remplace à la bonne place.
local function draw_far(kept: any)
    local own = if kept.me then net.entity(kept.me) else nil
    local me = if own then entity.get(own, "Transform3d").translation else nil
    local doubles: { [string]: number } = {}
    for _, id in world.query("Name", "Model3d") do
        local name = entity.get(id, "Name")
        if string.sub(name, 1, #FAR) == FAR then
            doubles[name] = id
        end
    end
    local age = kept.radar_age
    for _, item in kept.radar do
        local net_id, model, at, rotation, velocity = item[1], item[2], item[3], item[4], item[5]
        local now = { at[1] + velocity[1] * age, at[2] + velocity[2] * age, at[3] + velocity[3] * age }
        local real = net.entity(net_id)
        local seen = if real then entity.get(real, "Transform3d") else nil
        local wrong = seen == nil or math.abs(seen.translation[1] - now[1]) + math.abs(seen.translation[3] - now[3]) > 40
        if real and wrong and entity.get(real, "Model3d") then
            entity.remove(real, "Model3d")
        end
        if wrong and age < 2 then
            local name = FAR .. net_id
            -- Un peu plus grand avec la distance : à 600 m, un avion ne ferait que quelques pixels.
            local size = if me then math.clamp(math.sqrt((now[1] - me[1]) ^ 2 + (now[3] - me[3]) ^ 2) / 220, 1, 4) else 1
            local pose = { translation = now, rotation = rotation, scale = { size, size, size } }
            if doubles[name] then
                entity.set(doubles[name], "Transform3d", pose)
                doubles[name] = nil
            else
                entity.create({ Name = name, Transform3d = pose, Model3d = { model = model }, Animator = { clip = "vol", speed = 1 } })
            end
        end
    end
    -- L'appareil est de nouveau proche ou rentré au parking : le vrai reprend sa place.
    for name, id in doubles do
        local real = net.entity(tonumber(string.sub(name, #FAR + 1)) :: number)
        if real and not entity.get(real, "Model3d") then
            entity.set(real, "Model3d", { model = entity.get(id, "Model3d").model })
        end
        entity.delete(id)
    end
end

function announce(data: any)
    write("avions/annonce", { 0, -150 }, 26, data.text, true, { 1, 0.82, 0.3, 1 })
    if data.sound then
        audio.play("effects", data.sound)
    end
    entity.patch(memory(), "Data", { announce = 2.5 })
end

local KEYS: { [string]: string } = {
    avion = "[b]Maj / Ctrl[/b]  gaz + / -      [b]Z / S[/b]  monter / descendre      [b]Q / D[/b]  virer      [b]A / E[/b]  lacet\n"
        .. "[b]C[/b]  volets      [b]X[/b]  moteur      [b]F[/b]  descendre, à l'arrêt      Clavier QWERTY : W / S, A / D, Q / E",
    helico = "[b]Maj / Ctrl[/b]  monter / descendre      [b]Z / S[/b]  avancer / reculer      [b]Q / D[/b]  tourner      [b]A / E[/b]  pivoter\n"
        .. "[b]X[/b]  moteur      [b]F[/b]  descendre, au sol      Clavier QWERTY : W / S, A / D, Q / E",
}

function hud(data: any)
    local store = memory()
    if not data.visible then
        for _, role in { "avions/titre", "avions/score", "avions/guide", "avions/touches", "avions/annonce" } do
            write(role, { 24, 24 }, 20, "")
        end
        clear_marks()
        entity.set(store, "Data", { drawn = "", radar = entity.get(store, "Data").radar, radar_age = 0 })
        return
    end
    local kept = entity.get(store, "Data")
    kept.course = data.course or kept.course
    kept.me, kept.flying, kept.step = data.me, data.flying, data.step
    local kind = if data.flying then data.flying.kind else ""
    local wanted = kind .. "/" .. data.step
    if kept.course and kept.drawn ~= wanted then
        kept.drawn = wanted
        draw_marks(kept.course, kind, if kind == "" then 0 else data.step)
    end
    if data.flying == nil then
        kept.flying = nil
    end
    entity.set(store, "Data", kept)

    local title = "[b]L'AÉRODROME[/b]\nMonte dans un avion ou un hélicoptère (F)"
    if data.phase == "manche" then
        title = `[b]{data.time} s[/b]   {data.score} points`
        if kind == "avion" then
            title ..= "\nPasse dans l'anneau doré, puis pose-toi sur la piste"
        elseif kind == "helico" then
            title ..= "\nPose-toi au centre de la cible dorée"
        else
            title ..= "\nMonte dans un avion ou un hélicoptère (F)"
        end
    elseif kind ~= "" and data.phase == "attente" then
        title = "[b]L'AÉRODROME[/b]\nLa manche commence dès qu'un pilote s'installe"
    elseif data.phase == "pause" then
        local winner = data.ranking[1]
        title = if winner and winner.score > 0
            then `[b]{winner.name} gagne avec {winner.score} points[/b]\nProchaine manche dans {data.time} s`
            else `[b]Manche terminée[/b]\nProchaine manche dans {data.time} s`
    end
    write("avions/titre", { 24, 24 }, 22, title)

    local lines = {}
    if data.best > 0 then
        table.insert(lines, `Record : {data.best} ({data.best_name})`)
    end
    if data.lap_avion > 0 then
        table.insert(lines, string.format("Meilleur tour en avion : %.1f s (%s)", data.lap_avion, data.name_avion))
    end
    if data.lap_helico > 0 then
        table.insert(lines, string.format("Meilleur tour en hélico : %.1f s (%s)", data.lap_helico, data.name_helico))
    end
    for i, player in data.ranking do
        if i <= 6 then
            local lap = if player.best > 0 then string.format("  (%.1f s)", player.best) else ""
            table.insert(lines, `{i}. {player.name} : {player.score}{lap}`)
        end
    end
    write("avions/score", { 24, 104 }, 18, table.concat(lines, "\n"))
    write("avions/touches", { 0, 312 }, 16, KEYS[kind] or "", true)
end

-- Conseil du moment : une seule chose à faire à la fois.
local function advice(flying: any, course: any, step: number, craft: number): string
    if not flying.pilot then
        return "Passager : profite de la vue"
    end
    if flying.engine == false then
        return "Moteur coupé : X pour le relancer"
    end
    if flying.kind == "helico" then
        if flying.height < 0.5 then
            local goal = course.targets[step]
            return "Maintiens [b]Maj[/b] pour décoller. Cible " .. step .. " : " .. heading(craft, { goal[1], 0, goal[3] })
        end
        local goal = course.targets[step]
        local t = entity.get(craft, "Transform3d").translation
        local gap = math.sqrt((goal[1] - t[1]) ^ 2 + (goal[3] - t[3]) ^ 2)
        if gap < 8 then
            return string.format("Au-dessus de la cible, à %.1f m du centre : maintiens [b]Ctrl[/b]", gap)
        end
        return "Cible " .. step .. " : " .. heading(craft, { goal[1], math.max(t[2], 8), goal[3] })
    end
    if flying.height < 0.5 then
        if flying.gas < 90 then
            return "Maintiens [b]Maj[/b] : plein gaz"
        elseif flying.speed < flying.stall * 1.08 then
            return string.format("Roule tout droit : %d / %d km/h", flying.speed, flying.stall * 1.08)
        end
        return "Maintiens [b]Z[/b] (W) pour décoller"
    end
    if flying.speed < flying.stall * 1.12 then
        return "Trop lent : plein gaz ([b]Maj[/b]) et ailes à plat"
    end
    local ring = course.rings[step]
    return "Anneau " .. step .. " / " .. #course.rings .. " : " .. heading(craft, ring)
end

-- Chez un joueur en ligne, world.tick() reste à 0 : les durées se comptent avec dt.
function on_tick(dt: number)
    local store = memory()
    local kept = entity.get(store, "Data")
    if kept.announce then
        kept.announce -= dt
        if kept.announce <= 0 then
            write("avions/annonce", { 0, -150 }, 26, "")
            kept.announce = nil
        end
    end
    if kept.radar then
        kept.radar_age += dt
    end
    if kept.announce or kept.radar then
        entity.set(store, "Data", kept)
    end
    if kept.radar then
        draw_far(kept)
    end
    local me = if kept.me then net.entity(kept.me) else nil
    if me == nil then
        return
    end
    -- La place du pilote est derrière l'appareil : le personnage, caché, y porte la caméra.
    local camera_on = entity.get(me, "Camera3d") ~= nil
    if kept.flying and not camera_on then
        entity.set(me, "Camera3d", { fov = 58, near = 2, far = 4000 })
    elseif not kept.flying and camera_on then
        entity.remove(me, "Camera3d")
    end
    local craft = if kept.flying then net.entity(kept.flying.craft) else nil
    local text = if craft and kept.course then advice(kept.flying, kept.course, kept.step, craft) else ""
    write("avions/guide", { 0, -190 }, 22, text, true)
end
