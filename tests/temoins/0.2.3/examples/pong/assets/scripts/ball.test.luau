--!strict
-- Tests de la balle de Pong (outil MCP run_script_tests ou panneau Code > Tests).
local ball = use_script("ball.luau")

local function new_ball(x: number, y: number, vx: number, vy: number): number
    return entity.create({
        Name = "balle",
        Transform = { translation = { x, y } },
        Data = { vx = vx, vy = vy },
    })
end

test("la balle avance selon sa vitesse", function()
    local id = new_ball(0, 0, 6, 0)
    ball.on_tick(id, 0.5)
    local t = entity.get(id, "Transform")
    expect(t.translation[1]).to_be_near(3, 1e-6)
    expect(t.translation[2]).to_be_near(0, 1e-6)
end)

test("rebond sur le mur du haut", function()
    local id = new_ball(0, 4.3, 0, 2)
    ball.on_tick(id, 0.1)
    local d = entity.get(id, "Data")
    expect(d.vy < 0).to_be_truthy()
end)

test("un point marqué remet la balle au centre", function()
    local score = entity.create({ Data = { score_left = 0, score_right = 0 } })
    local id = new_ball(8.4, 0, 6, 0)
    ball.on_tick(id, 0.1)
    expect(entity.get(id, "Transform").translation).to_equal({ 0, 0 })
    expect(entity.get(score, "Data")).to_equal({ score_left = 1, score_right = 0 })
end)

test("une entité inconnue donne une erreur lisible", function()
    expect_error(function()
        entity.get(999, "Transform")
    end, "999")
end)
