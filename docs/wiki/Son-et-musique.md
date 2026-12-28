# Son et musique

Tu sauras jouer un son, placer une radio dans une pièce, changer la musique pendant un combat et régler les volumes.

Les sons sont des fichiers `.ogg` ou `.wav` rangés dans les assets.

## Jouer un son

```lua
audio.play("effects", "audio/bounce.ogg") -- une fois
audio.music("audio/theme.ogg")            -- en boucle
audio.stop_music()
```

Un son se tait quand on arrête la partie, et s'éteint en douceur quand le jeu passe à une autre scène (retour au menu, par exemple). Les sons du bus `ui` finissent, et la musique continue jusqu'à `audio.stop_music()` ou à une autre musique. Dans l'éditeur, « Pause » fige tous les sons, qui reprennent ensuite au même endroit.

Le premier mot est le **bus**, un canal avec son propre volume. Il y en a six : `music`, `effects`, `ui`, `voice`, `ambience` et `radio`.

Pas encore de sons ? L'IA fabrique des bruitages simples (`generate_sound` : pas, coup, pièce, porte, eau…) et des boucles d'ambiance (`generate_music`). Ils dépannent pour un prototype.

## Placer un son dans le monde

Une source sonore est une entité avec le composant `AudioEmitter` :

```json
{
  "Name": "Radio",
  "Transform3d": { "translation": [4, 1, 2] },
  "AudioEmitter": { "sound": "audio/radio.ogg", "volume": 0.8, "min_distance": 1, "max_distance": 20 }
}
```

Le volume est plein sous `min_distance` et nul au-delà de `max_distance`, en mètres. La source tourne en boucle, sauf avec `"looping": false`. L'oreille du joueur est l'entité qui porte `AudioListener`, sinon la caméra 3D.

Le son tient compte du décor :

- un mur étouffe selon sa matière, une porte ouverte laisse passer ;
- la résonance d'une pièce est calculée d'après ses murs ; `ReverbZone` impose un préréglage, une grotte par exemple ;
- au casque, on entend si le bruit vient de devant, de derrière ou d'en haut.

> Mets une radio derrière la porte et vérifie qu'on l'entend moins une fois fermée.

L'IA place la source, mesure ce qui arrive à l'oreille (`audio_probe`), dessine une carte vue de dessus (`audio_map`) ou enregistre l'écoute dans un fichier WAV (`audio_record`).

Le jeu choisit seul entre casque et haut-parleurs. Pour laisser le joueur décider : `audio.set_listening("headphones")`, `"speakers"` ou `"auto"`.

## Les sons du monde

Un objet physique qui tombe, frotte ou se casse sonne d'après sa [matière](Physique-et-matieres), sa forme et la force du choc. Les pas des personnages aussi. Tu n'as ni fichier à fournir ni script à écrire.

- « Baisse les bruits de pas » : `set_world_sounds` règle les chocs, les frottements, les pas et la casse.
- Pour un seul objet, ajoute `ContactSound` : `{ "volume": 0 }` le rend muet.
- « Fais entendre du verre qui tombe sur du granit » : `world_sound_check` essaie deux matières et compare le résultat aux lois de la physique.

- Pour un verre à moitié plein : `ContactSound` avec `{ "fill": 0.5 }`.
- Pour des bottes de cuir et un personnage de 90 kg : `ContactSound` sur le personnage, avec `{ "material": "leather", "weight": 90 }`.

### Comparer un son à la réalité

« Compare le bruit de ce verre à la référence » : l'IA (`sound_reference`) met le calcul en face d'un vrai objet frappé en laboratoire. Elle rend l'écart de chaque note, les deux spectres et deux fichiers WAV dans `captures/reference`.

Tu peux aussi juger le moteur avec tes propres enregistrements. Pose le son et sa fiche dans `assets/references/sons` :

```toml
# verre.toml, à côté de verre.wav
name = "Verre de cuisine"
sound = "verre.wav"
source = "Enregistré par moi, CC0"
distance = 1.0        # du micro au choc, en mètres
keep = 0.25           # secondes gardées : arrête avant le premier rebond
kind = "impact"
floor = "concrete"
drop = 0.5            # hauteur de chute, en mètres
[object]
material = "glass"
radius = 0.035
height = 0.1
wall = 0.002
mass = 0.2
```

Pour un pas : `kind = "step"`, `floor`, `sole`, `weight` et `speed`. Pour un moteur : `kind = "engine"`, `preset`, `cylinders`, `rpm` et `load`.

Ouvre ensuite le panneau **Fidélité** et **Lequel est le vrai ?** : dix paires à écouter, et le résultat à la fin. Un enregistrement sert à juger ; le jeu joue toujours le son calculé.

## Klaxons, trompes et sirènes

Chaque véhicule à moteur a déjà son avertisseur : deux notes pour une voiture, un accord pour un train, une sirène grave pour un paquebot. En conduisant, appuie sur **H** ; les autres joueurs l'entendent. Aucun fichier : la bobine, la membrane et le pavillon sont simulés.

Pour en changer, ouvre l'**Atelier**, section **Avertisseur**, ou demande à l'IA (`horn_sound`) :

> Donne à ce camion un klaxon très grave, à trois notes.

- « Une corne de brume sur le quai, qui sonne » : l'avertisseur se pose aussi sur un objet, avec le composant `Horn`.
- « Batterie faible », « à 6 bars », « 220 Hz », « sans écho » : la phrase règle aussi les pièces.
- `preview` écrit un essai en WAV dans `captures`, pour l'écouter avant de le poser.

Dans un script :

```lua
vehicle.equip(camion, { horn = true })
```

`horn = false` l'arrête.

## Musique dynamique

La musique change avec l'état du jeu. Décris les états dans `assets/audio/music.toml` :

```toml
version = 1
default = "exploration"
fade_secs = 2.0

[[states]]
name = "exploration"
track = "audio/music_exploration.ogg"

[[states]]
name = "combat"
track = "audio/music_combat.ogg"
priority = 10       # le plus haut gagne
hold_secs = 6.0     # reste 6 s après le dernier déclencheur
fade_secs = 0.8
```

Puis demande un état dans un script, ou laisse les ennemis le déclencher quand ils approchent :

```lua
audio.music_state("combat", 5)       -- pendant 5 secondes
audio.release_music_state("combat")  -- tout de suite
```

```json
"MusicTrigger": { "state": "combat", "radius": 15 }
```

## Mixer

Sans rien régler, la musique et l'ambiance baissent quand quelqu'un parle, et un limiteur empêche la saturation. Un **mixage** change plusieurs volumes d'un coup :

```lua
audio.set_mix("pause", 0.3)        -- en 0,3 s ; aussi : game, menu, cinematic
audio.set_mix(nil)                 -- retour au mixage par défaut
audio.set_volume("music", 0.5)     -- les curseurs de l'écran d'options livré le font déjà
```

Tes bus et tes mixages vont dans `assets/audio/mixer.toml`. Tu peux l'écrire à la main ou dire « ajoute un volume à part pour les pas » :

```toml
version = 1

[[buses]]
name = "footsteps"
parent = "effects"   # suit aussi le volume des effets
volume = 0.6

[[mixes]]
name = "combat"
fade_secs = 0.4
volumes = { ambience = 0.3 }
```

`audio_mix_check` lance 200 sons ensemble et dit si la sortie sature.

## Faire parler un personnage

- Une réplique enregistrée se joue sur le bus `voice` : `audio.play("voice", "audio/ana.ogg")`.
- `generate_voice` produit un babillage de jeu vidéo, pas une voix humaine.
- `lipsync_say` fait bouger la bouche sur le son. Voir [Personnages et animation](Personnages-et-animation).
- `ui.subtitle("Le port est fermé.", "Ana")` affiche le sous-titre.

## Limites

- Le serveur sait distribuer la voix entre joueurs, par proximité ou par radio, mais le jeu ne capte pas encore le micro. Le chat vocal n'est donc pas utilisable en l'état.
- Le relief au casque utilise une tête moyenne : certaines personnes distinguent mal l'avant de l'arrière.
- Au-delà de `max_distance`, une source ne s'entend plus du tout : augmente cette valeur pour un bruit qui porte loin.

Suite : [Physique et matières](Physique-et-matieres) · [Interface en jeu](Interface-en-jeu) · [API Luau](API-Luau#audio)
