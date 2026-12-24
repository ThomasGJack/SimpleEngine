--!strict
-- Porte de chronométrage (serveur). Data = { index = 0, count = 8 } : la porte 0 est la ligne
-- de départ et d'arrivée. La porte porte une Zone qui détecte « Player ».
-- La course de chaque joueur est rangée dans Data.course de son personnage.

local TICKS_PER_SECOND: number = 20

local function seconds(ticks: number): number
    return math.floor(ticks * 1000 / TICKS_PER_SECOND + 0.5) / 1000
end

local function save(player: EntityId, course: any)
    local data = entity.get(player, "Data") or {}
    data.course = course
    entity.set(player, "Data", data)
end

function on_enter(self: EntityId, other: EntityId)
    -- Seul le conducteur est chronométré : ni les piétons, ni les passagers.
    local seated = entity.get(other, "Seated")
    if seated == nil or seated.seat ~= 0 then
        return
    end
    local gate = entity.get(self, "Data")
    local now = world.tick()
    local data = entity.get(other, "Data")
    local course = if data then data.course else nil

    if gate.index ~= 0 then
        -- Une porte manquée ou prise à l'envers n'avance pas la course.
        if course ~= nil and course.vehicle == seated.vehicle and course.next == gate.index then
            course.next = (gate.index + 1) % gate.count
            save(other, course)
            net.send(other, "porte", { index = gate.index, time = seconds(now - course.start) })
        end
        return
    end

    local best: number? = if course then course.best else nil
    if course ~= nil and course.next == 0 and course.vehicle == seated.vehicle then
        local time = seconds(now - course.start)
        local record = best == nil or time < best
        if record then
            best = time
        end
        local player = entity.get(other, "Player")
        local name = if player then player.name else "Pilote"
        net.broadcast("tour", { name = name, time = time, record = record })
        log.info("tour", name, time)
    end
    -- La ligne relance toujours un tour ; changer de voiture en route annule le précédent.
    save(other, { start = now, next = 1 % gate.count, vehicle = seated.vehicle, best = best })
    net.send(other, "depart", { gates = gate.count })
end
