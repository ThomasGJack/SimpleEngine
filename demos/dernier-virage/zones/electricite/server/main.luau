--!strict
-- Le hameau : garder les maisons éclairées pendant deux minutes et demie d'orage.
-- La foudre et les pics de consommation font sauter les disjoncteurs : relever la manette du
-- quartier (E). Quand un câble casse, y porter un touret pris au dépôt (E) le répare.
--
-- Tensions, coupures et foudre sont calculées par le moteur : ce script provoque les incidents,
-- relie les manettes aux disjoncteurs et compte. L'état est dans « electricite/regles ».

local ROUND: number = 150 -- durée d'une veille (s)
local BREAK: number = 12 -- pause après une veille (s)
local QUARTERS: number = 3
local POLES: number = 3
local LAMPS: number = QUARTERS * POLES
local PEAK: number = 20000 -- puissance d'un pic de consommation (W)
local REPAIR: number = 2.2 -- distance de réparation d'un câble avec un touret (m)
local WHERE: { string } = { "du fond", "du milieu", "de devant" } -- vus depuis l'entrée
local LIT: { number } = { 1, 0.62, 0.22 } -- couleur d'une fenêtre éclairée

-- Numéros déjà trouvés, pour ne pas parcourir la scène à chaque tick. Une simple mémoire de
-- recherche : elle se refait seule après un rechargement du script ou de la scène. Un nom absent
-- n'est cherché de nouveau qu'une fois par seconde.
local known: { [string]: number } = {}
local next_search: number = 0

local function find(name: string): number?
    local id = known[name]
    if id and entity.exists(id) then
        return id
    end
    if world.tick() < next_search then
        return nil
    end
    next_search = world.tick() + 20
    known = {}
    for _, other in world.query("Name", "Transform3d") do
        known[entity.get(other, "Name")] = other
    end
    return known[name]
end

local function players_inside(rules: number): { number }
    local list = {}
    for _, id in zone.inside(rules) do
        if entity.exists(id) and entity.get(id, "Player") then
            table.insert(list, id)
        end
    end
    return list
end

local function set_lever(name: string, up: boolean)
    local id = find(name)
    if id and entity.get(id, "NavDoor").latched ~= up then
        entity.patch(id, "NavDoor", { latched = up })
    end
end

local function lever_up(name: string): boolean
    local id = find(name)
    return id ~= nil and entity.get(id, "NavDoor").latched
end

local function breaker_closed(id: number): boolean
    return entity.get(id, "Electric").device.breaker.closed
end

local function middle(quarter: number, pole: number): { number }?
    local a = find(
        if pole == 1
            then `electricite/disjoncteur_{quarter}`
            else `electricite/noeud_{quarter}_{pole - 1}`
    )
    local b = find(`electricite/noeud_{quarter}_{pole}`)
    if a == nil or b == nil then
        return nil
    end
    local p, q = entity.get(a, "Transform3d").translation, entity.get(b, "Transform3d").translation
    return { (p[1] + q[1]) / 2, 0, (p[3] + q[3]) / 2 }
end

-- Câble rompu : des étincelles au sol montrent où porter le touret.
local function cut(quarter: number, pole: number)
    local line = find(`electricite/ligne_{quarter}_{pole}`)
    local at = middle(quarter, pole)
    if line == nil or at == nil or entity.get(line, "Data") then
        return
    end
    electric.cable({ id = line, cut = true })
    local origin = find("electricite/origine")
    at[2] = (if origin then entity.get(origin, "Transform3d").translation[2] else 0) + 0.3
    local spark = entity.create({
        Name = "electricite/rupture",
        Transform3d = { translation = at, scale = { 0.5, 0.06, 0.5 } },
        Model3d = { model = "@cylindre" },
        Material3d = { base_color = { 1, 0.6, 0.05, 1 }, emissive = { 6, 2.6, 0.2 } },
        RigidBody3d = { kind = "fixed" },
        PointLight = { color = { 0.6, 0.75, 1 }, intensity = 14, range = 9 },
        ParticleEmitter = {
            rate = 90,
            max_particles = 200,
            lifetime = { 0.2, 0.8 },
            speed = { 1.5, 5 },
            spread = 75,
            size = { 0.03, 0.01 },
            color_start = { 0.8, 0.9, 1, 1 },
            color_end = { 1, 0.5, 0.1, 0.4 },
            intensity = 14,
            collide = true,
            streak = 0.03,
        },
    })
    entity.set(line, "Data", { spark = spark, at = at })
end

local function mend(line: number)
    electric.cable({ id = line, cut = false })
    local data = entity.get(line, "Data")
    if data and entity.exists(data.spark) then
        entity.delete(data.spark)
    end
    entity.remove(line, "Data")
end

-- Range au dépôt les tourets laissés dans la zone. Leur place est notée à la première veille.
local function tidy()
    for index = 1, 3 do
        local reel = find("electricite/touret_" .. index)
        if reel then
            local data = entity.get(reel, "Data")
            if data == nil then
                entity.set(reel, "Data", { home = entity.get(reel, "Transform3d").translation })
            elseif entity.get(reel, "Held") == nil then
                entity.patch(reel, "Transform3d", { translation = data.home })
            end
        end
    end
end

local function each_line(visit: (number) -> ())
    for quarter = 1, QUARTERS do
        for pole = 1, POLES do
            local line = find(`electricite/ligne_{quarter}_{pole}`)
            if line and entity.get(line, "Data") then
                visit(line)
            end
        end
    end
end

-- Un touret porté assez près d'une rupture la répare. Il resservira pour la suivante.
local function repairs()
    each_line(function(line)
        local at = entity.get(line, "Data").at
        for index = 1, 3 do
            local reel = find("electricite/touret_" .. index)
            if reel and entity.get(reel, "Held") then
                local p = entity.get(reel, "Transform3d").translation
                if math.sqrt((p[1] - at[1]) ^ 2 + (p[3] - at[3]) ^ 2) < REPAIR then
                    mend(line)
                    return
                end
            end
        end
    end)
end

-- Voyant du coffret : vert quand le quartier est alimenté, rouge quand il faut y aller.
local function signal(quarter: number, on: boolean)
    local id = find("electricite/voyant_" .. quarter)
    if id then
        entity.patch(id, "PointLight", { color = if on then { 0.1, 1, 0.25 } else { 1, 0.12, 0.05 } })
        entity.patch(id, "Material3d", { emissive = if on then { 0.3, 4, 0.8 } else { 5, 0.4, 0.15 } })
    end
end

-- Manette relevée : le disjoncteur se referme, les lampes grillées sont changées. Disjoncteur
-- sauté : la manette retombe.
local function levers(open: boolean)
    for quarter = 1, QUARTERS do
        local breaker = find("electricite/disjoncteur_" .. quarter)
        if breaker then
            local name = "electricite/levier_" .. quarter
            local lever = find(name)
            local was = lever and (entity.get(lever, "Data") or {}).up
            local up = lever_up(name)
            local closed = breaker_closed(breaker)
            if up and not open then
                -- Avant la veille, tout part de la manette générale.
                set_lever(name, false)
                up = false
            end
            if up and not was then
                electric.device({ id = breaker, closed = true, repair = true })
                for pole = 1, POLES do
                    local lamp = find(`electricite/lampe_{quarter}_{pole}`)
                    if lamp and entity.get(lamp, "Power").fault then
                        electric.device({ id = lamp, repair = true })
                    end
                end
            elseif not up and closed then
                electric.device({ id = breaker, closed = false })
            elseif up and not closed then
                set_lever(name, false)
                up = false
            end
            if lever and was ~= up then
                entity.set(lever, "Data", { up = up })
                signal(quarter, up)
            end
        end
    end
end

local function windows(): number
    local lit = 0
    for quarter = 1, QUARTERS do
        for pole = 1, POLES do
            local lamp = find(`electricite/lampe_{quarter}_{pole}`)
            local power = lamp and entity.get(lamp, "Power")
            local on = power ~= nil and power.watts > 40
            lit += if on then 1 else 0
            if lamp and (entity.get(lamp, "Data") or {}).on ~= on then
                entity.set(lamp, "Data", { on = on })
                for _, side in { "-1.6", "1.6" } do
                    local window = find(`electricite/fenetre_{quarter}_{pole}_{side}`)
                    if window then
                        local glow = if on then { LIT[1] * 3, LIT[2] * 3, LIT[3] * 3 } else { 0, 0, 0 }
                        entity.patch(window, "Material3d", { emissive = glow })
                    end
                end
            end
        end
    end
    return lit
end

local function incident(rules: number, count: number)
    local quarter = math.random(1, QUARTERS)
    local pole = math.random(1, POLES)
    local node = find(`electricite/noeud_{quarter}_{pole}`)
    if count % 3 == 2 then
        local oven = find("electricite/four_" .. quarter)
        if oven then
            electric.device({ id = oven, watts = PEAK, repair = true })
            timer.after(6, "calm", quarter)
        end
        entity.patch(rules, "Data", { news = `Pic de consommation, quartier {WHERE[quarter]}` })
    elseif node then
        local at = entity.get(node, "Transform3d").translation
        electric.strike({ position = at, kiloamps = 25 })
        if count % 3 == 0 then
            cut(quarter, pole)
            entity.patch(rules, "Data", { news = `Câble rompu, quartier {WHERE[quarter]} : prends un touret` })
        else
            entity.patch(rules, "Data", { news = `Foudre sur le quartier {WHERE[quarter]} : relève les manettes (E)` })
        end
    end
end

function calm(quarter: number)
    local oven = find("electricite/four_" .. quarter)
    if oven then
        electric.device({ id = oven, watts = 1, repair = true })
    end
end

-- La foudre blesse vraiment ceux qui en sont proches. Ici elle fait tomber le touret porté, pas
-- plus : le joueur est remis sur pied, et un touret lâché en l'air est reposé au sol.
local function recover(rules: number)
    for _, id in players_inside(rules) do
        local health = entity.get(id, "Health")
        if health and health.current < health.max then
            if health.current <= 0 then
                net.send(id, "electricite/hud", { visible = true, phase = "foudroye" })
            end
            entity.patch(id, "Health", { current = health.max })
        end
    end
    local origin = find("electricite/origine")
    local ground = if origin then entity.get(origin, "Transform3d").translation[2] else 0
    for index = 1, 3 do
        local reel = find("electricite/touret_" .. index)
        local data = reel and entity.get(reel, "Data")
        if reel and data and entity.get(reel, "Held") == nil then
            local p = entity.get(reel, "Transform3d").translation
            local away = math.sqrt((p[1] - data.home[1]) ^ 2 + (p[3] - data.home[3]) ^ 2)
            if away > 0.3 and p[2] > ground + 0.3 then
                entity.patch(reel, "Transform3d", { translation = { p[1], ground + 0.2, p[3] } })
            end
        end
    end
end

local function show(rules: number)
    local state = entity.get(rules, "Data")
    for _, id in players_inside(rules) do
        net.send(id, "electricite/hud", {
            visible = true,
            phase = state.phase,
            time = math.ceil(state.time),
            lit = state.lit,
            total = LAMPS,
            news = state.news or "",
            score = state.score or 0,
            best = state.best,
        })
    end
end

function on_exit(self: number, player: number)
    if entity.get(self, "Name") == "electricite/regles" and entity.exists(player) then
        net.send(player, "electricite/hud", { visible = false })
    end
end

function on_tick(dt: number)
    local rules = find("electricite/regles")
    if rules == nil then
        return
    end
    -- Chaque vérification passe quatre fois par seconde, chacune à son tick : le travail est étalé.
    local turn = world.tick() % 5
    if turn == 0 then
        repairs()
    elseif turn == 1 then
        entity.patch(rules, "Data", { lit = windows() })
    elseif turn == 2 then
        levers(entity.get(rules, "Data").phase ~= "attente")
    end
    local state = entity.get(rules, "Data")
    if state.phase == "attente" then
        if lever_up("electricite/levier_general") then
            tidy()
            for quarter = 1, QUARTERS do
                set_lever("electricite/levier_" .. quarter, true)
            end
            entity.patch(rules, "Data", {
                phase = "veille",
                time = ROUND,
                next = 9,
                events = 0,
                seconds = 0,
                news = "L'orage arrive : gardez les manettes relevées",
            })
        end
    elseif state.phase == "veille" then
        local change: { [string]: any } = {
            time = state.time - dt,
            next = state.next - dt,
            seconds = state.seconds + state.lit * dt,
        }
        if change.next <= 0 then
            change.events = state.events + 1
            -- Les incidents se rapprochent, et vont plus vite à plusieurs.
            local crew = math.min(4, #players_inside(rules))
            change.next = math.max(7, 18 - state.events * 0.6 - crew)
            incident(rules, change.events)
        end
        entity.patch(rules, "Data", change)
        if change.time <= 0 then
            local score = math.floor(100 * change.seconds / (ROUND * LAMPS))
            entity.patch(rules, "Data", {
                phase = "fini",
                time = BREAK,
                score = score,
                best = math.max(state.best, score),
            })
        end
    else
        entity.patch(rules, "Data", { time = state.time - dt })
        if state.time - dt <= 0 then
            each_line(mend)
            set_lever("electricite/levier_general", false)
            for quarter = 1, QUARTERS do
                calm(quarter)
                set_lever("electricite/levier_" .. quarter, false)
            end
            entity.patch(rules, "Data", { phase = "attente", time = 0, news = "" })
        end
    end
    local half = world.tick() % 10
    if half == 3 then
        show(rules)
    elseif half == 4 then
        recover(rules)
    end
end
