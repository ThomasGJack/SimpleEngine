--!strict
-- Porte automatique : s'ouvre quand quelqu'un entre dans sa zone, se referme 2 s après.
-- Data = { open = { x, y, z }, closed = { x, y, z } } ; Zone au centre fixe (`center`).

function on_enter(self: number)
    entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").open })
end
function on_exit(self: number)
    timer.after(2, "close")
end
function close(self: number)
    if zone.count(self) == 0 then entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").closed }) end
end
