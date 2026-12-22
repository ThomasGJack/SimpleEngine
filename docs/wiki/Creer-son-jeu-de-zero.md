# Créer son jeu de zéro

Tu vas construire un jeu complet dans une scène vide : un panier qui attrape des étoiles, avec un score. Tout se fait dans l'éditeur. Compte 30 minutes.

Le résultat est livré avec le moteur : sur l'écran d'accueil, **Ouvrir un exemple → Attrape-étoiles**. Sers-t'en pour comparer si quelque chose ne marche pas.

## 1. Créer le projet

1. Sur l'écran d'accueil, choisis **Jeu de plateforme 2D**. On garde ses touches, pas son niveau.
2. Écris le nom « Attrape-étoiles », puis clique sur **Créer le projet**.
3. Menu **Fichier → Nouvelle scène…** : écris « attrape », laisse cochée la case **Scène de départ du jeu**, puis clique sur **Créer la scène**.

La vue est vide. C'est ta page blanche.

## 2. Poser le décor

1. Clique sur **Ajouter un objet** : un carré blanc apparaît.
2. Dans l'inspecteur, à droite, remplace son nom « carré » par « fond » et valide avec Entrée.
3. Dans **Transform**, mets la position à 0 et 0, et l'échelle à 20 et 11. Fais glisser un nombre, ou double-clique dessus pour l'écrire.
4. Dans **Sprite**, clique sur le carré de couleur et choisis un bleu très sombre.
5. Appuie sur **F** avec la souris sur la vue pour voir toute la scène.

Une unité vaut un mètre. Le premier nombre va de gauche à droite, le second de bas en haut, et le point 0, 0 est au centre.

## 3. Créer le panier

1. **Ajouter un objet**, nom « panier », position 0 et -4, échelle 2 et 0.5, couleur orange.
2. En bas de l'inspecteur, clique sur **Ajouter un script**. L'onglet **Code** s'ouvre avec un script de départ.
3. Sélectionne tout (**Ctrl+A**), colle ce code à la place, puis clique sur **Enregistrer le script** :

```lua
--!strict
-- Le panier suit les flèches gauche et droite.

local SPEED: number = 10 -- vitesse, en mètres par seconde
local LIMIT: number = 9 -- il s'arrête au bord du décor

function on_tick(self: number, dt: number)
    local transform = entity.get(self, "Transform")
    local direction = input.axis("move_left", "move_right")
    local x = transform.translation[1] + direction * SPEED * dt
    transform.translation[1] = math.clamp(x, -LIMIT, LIMIT)
    entity.set(self, "Transform", transform)
end
```

4. Clique sur **Jouer** et déplace le panier avec les flèches. Clique sur **Arrêter**.

Le moteur appelle `on_tick` 20 fois par seconde. À chaque fois, le script lit la position, la change un peu et l'écrit.

## 4. Créer l'étoile

1. **Ajouter un objet**, nom « étoile », position 0 et 5, échelle 0.5 et 0.5, couleur jaune.
2. **Ajouter un script**, puis remplace le code par celui-ci et enregistre-le :

```lua
--!strict
-- Une étoile tombe. Dans le panier, elle donne un point ; par terre, elle en retire un.

local SPEED: number = 4 -- vitesse de chute, en mètres par seconde
local TOP: number = 5 -- hauteur de départ
local GROUND: number = -5 -- hauteur du sol
local LIMIT: number = 9 -- elle tombe entre -9 et 9

-- Cherche l'objet qui porte ce nom dans la hiérarchie.
local function find(name: string): number?
    for _, id in world.query("Name") do
        if entity.get(id, "Name") == name then
            return id
        end
    end
    return nil
end

-- Ajoute des points et met à jour le texte. Le score est rangé dans l'objet « score ».
local function add_points(amount: number)
    local score = find("score")
    if score == nil then
        return
    end
    local data = entity.get(score, "Data") or { points = 0 }
    data.points = math.max(0, data.points + amount)
    entity.set(score, "Data", data)
    local label = entity.get(score, "UiLabel")
    label.text = "Score : " .. data.points
    entity.set(score, "UiLabel", label)
end

function on_tick(self: number, dt: number)
    local transform = entity.get(self, "Transform")
    local star = transform.translation
    star[2] -= SPEED * dt

    local caught = false
    local basket = find("panier")
    if basket ~= nil then
        local p = entity.get(basket, "Transform").translation
        caught = math.abs(star[1] - p[1]) < 1.3 and math.abs(star[2] - p[2]) < 0.6
    end

    if caught or star[2] < GROUND then
        add_points(if caught then 1 else -1)
        -- L'étoile repart d'en haut, à un endroit au hasard.
        star[1] = math.random(-LIMIT, LIMIT)
        star[2] = TOP
    end
    entity.set(self, "Transform", transform)
end
```

## 5. Afficher le score

1. À côté de **Ajouter un objet**, clique sur **Autres → Texte à l'écran**.
2. Nomme-le « score ». Le script de l'étoile cherche un objet de ce nom exact.
3. Dans **UiLabel**, remplace « Bonjour » par « Score : 0 », puis clique sur **Appliquer**.
4. **Jouer** : attrape l'étoile, le score monte.

## 6. Rendre le jeu plus difficile

- Sélectionne l'étoile et fais **Ctrl+D** : la copie a le même script. Place-la ailleurs, plus haut ou plus bas. Avec trois étoiles, le jeu devient intéressant.
- Dans le script `etoile.luau`, passe `SPEED` de 4 à 6.
- Dans `panier.luau`, baisse `SPEED` à 7.

## 7. Enregistrer et compiler

1. **Ctrl+S** enregistre la scène.
2. **Exporter → Jeu pour ordinateur** prépare le jeu. Quand la console annonce la fin, menu **Fichier → Ouvrir le dossier du jeu**.
3. Double-clique sur le programme pour jouer sans l'éditeur. Pour le partager, envoie le dossier `game` entier.

## Et ensuite

- Remplace les carrés par tes dessins : onglet **Pixel art**, ou glisse une image PNG dans le dossier `assets` du projet et écris son chemin dans `image` du composant **Sprite**.
- Ajoute un son : `audio.play("effects", "audio/piece.ogg")` quand l'étoile est attrapée. Ce fichier est déjà dans ton projet.
- Lis les autres fonctions disponibles dans [Scripts Luau](Scripts-Luau).
- Avant de vendre ton jeu, lis [Publier et vendre son jeu](Publier-et-vendre-son-jeu).
