--!strict
-- Affichage du chrono de la route du col : temps, porte suivante, dernier tour.

local ROLE: string = "chrono/temps"
local GIVE_UP: number = 120 -- secondes sans porte avant de cacher le chrono

local running = false
local time = 0
local since_gate = 0
local gates = 0
local next_gate = 0
local notice = ""
local notice_left = 0
local shown = ""

local function clock(seconds: number): string
    local minutes = math.floor(seconds / 60)
    return string.format("%d:%04.1f", minutes, math.floor((seconds - minutes * 60) * 10) / 10)
end

local function write(text: string)
    if text == shown then
        return
    end
    shown = text
    local target: number? = nil
    for _, id in world.query("UiLabel") do
        if entity.get(id, "UiLabel").role == ROLE then
            target = id
        end
    end
    entity.set(target or entity.create({ UiLabel = { text = "", role = ROLE, visible = false } }), "UiLabel", {
        text = text,
        role = ROLE,
        position = { 24, 210 },
        size = 22,
        visible = text ~= "",
        rich = true,
    })
end

local function tell(text: string)
    notice = text
    notice_left = 8
end

function on_start()
    net.on("depart", "depart")
    net.on("porte", "porte")
    net.on("tour", "tour")
end

function depart(data: any)
    running, time, since_gate = true, 0, 0
    gates = data.gates
    next_gate = 1 % gates
end

function porte(data: any)
    time, since_gate = data.time, 0
    next_gate = (data.index + 1) % gates
end

function tour(data: any)
    tell(`{data.name} : {clock(data.time)}{if data.record then ", son record" else ""}`)
end

function on_tick(dt: number)
    if running then
        time += dt
        since_gate += dt
        running = since_gate < GIVE_UP
    end
    notice_left = math.max(0, notice_left - dt)
    local lines: { string } = {}
    if running then
        local goal = if next_gate == 0 then "la ligne d'arrivée" else `porte {next_gate} sur {gates - 1}`
        table.insert(lines, `[b]Chrono {clock(time)}[/b]\nEnsuite : {goal}`)
    end
    if notice_left > 0 then
        table.insert(lines, notice)
    end
    write(table.concat(lines, "\n"))
end
