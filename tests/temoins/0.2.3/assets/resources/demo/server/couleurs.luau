--!strict
-- Script global serveur : colore les satellites au (re)démarrage de la ressource.
-- Changez COLOR puis tapez « restart demo » dans la console (ou outil MCP
-- restart_resource) : la couleur change, les satellites gardent leur position.

local COLOR: { number } = { 0.94, 0.54, 0.24, 1.0 }

function on_start()
    for _, id in world.query("Name", "Sprite") do
        local name: string = entity.get(id, "Name")
        if string.sub(name, 1, 9) == "satellite" then
            local sprite = entity.get(id, "Sprite")
            sprite.color = COLOR
            entity.set(id, "Sprite", sprite)
        end
    end
end
