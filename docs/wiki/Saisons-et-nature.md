# Saisons et nature

Tu vas apprendre à faire passer les saisons, à cultiver un champ et à faire vivre des troupeaux. Le moteur calcule tout à partir de la date et du climat.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/quatre-saisons.jpg" alt="Le même paysage au printemps, en été, en automne et en hiver" width="760"></p>

## En une phrase

Dis à l'IA :

- « Fais vivre les saisons, avec une année en deux heures. »
- « Plante une forêt de chênes et de bouleaux de 300 m. »
- « Ajoute un champ de maïs arrosé et un troupeau de cerfs. »

Dans l'éditeur, sélectionne l'environnement. La section **Saisons** de l'inspecteur a un bouton **Faire vivre les saisons**, puis choisit la date, la durée d'une année et le climat.

## Le temps qui passe

```lua
-- Une année entière passe en deux heures de jeu.
season.set({ climate = "temperate", month = 4, year_minutes = 120 })
```

L'outil MCP s'appelle `season_set`. Sans réglage, il part du 15 avril, en climat tempéré, avec des jours de 24 minutes.

| Réglage | Effet |
|---|---|
| `climate` | `temperate`, `oceanic`, `continental`, `mediterranean`, `mountain`, `boreal`, `tropical` |
| `month`, `day` | La date |
| `year_minutes` | Durée réelle d'une année ; 0 fige la date |
| `latitude` | De -66 à 66 ; négative au sud, où les saisons sont inversées |
| `active_radius` | Distance aux joueurs où les plantes sont calculées chaque jour (300 m) |

La part de jour et de nuit, la hauteur du soleil, la neige et la météo suivent la date et la latitude.

| Outil | Ce qu'il fait |
|---|---|
| `season_skip` | Avance de plusieurs jours d'un coup, jusqu'à dix ans |
| `season_forecast` | Donne les prévisions des prochains jours |
| `season_state` | Dit la date, la température, la neige et la glace |
| `season_stop` | Arrête les saisons |

## Les plantes

`plants_create` plante une forêt, un champ, un verger, une prairie ou un potager. Tout tient dans une seule entité, même avec des milliers de plantes.

```lua
season.set({ month = 5 })
local champ = plants.create({ kind = "field", species = { "corn" }, width = 40 })
season.skip({ days = 120 })
log.info("récolte :", plants.harvest({ entity = champ.entity }).total_kg, "kg")
```

| Outil | Ce qu'il fait |
|---|---|
| `plants_state` | Nombre, taille, étape, eau du sol, récolte possible |
| `plants_water` | Arrose une fois |
| `plants_set` | Change les réglages, dont l'arrosage de chaque jour (`irrigation`) |
| `plants_harvest` | Récolte ce qui est mûr, en kilos |
| `plants_cut`, `plants_burn` | Coupe ou brûle, en entier ou autour d'un point |
| `plants_ignite`, `plants_extinguish` | Allume un vrai incendie qui avance seul, ou l'éteint |
| `plants_sow` | Ressème un champ |
| `plants_species` | Liste les espèces : chêne, pin, pommier, blé, tomate… |

Une plante a besoin d'eau, de lumière et de chaleur. Sans eau, un champ sèche puis meurt. Une forêt coupée ou brûlée repousse aux printemps suivants.

## Les animaux

```lua
local cerfs = animals.add({ species = "deer", count = 12 })
```

`animals_add` crée un groupe : cerfs, moutons, vaches, chevaux, lapins, loups ou oies. Les herbivores broutent, ont des petits au printemps, partent quand l'herbe manque ou que le froid arrive, et meurent de faim ou de vieillesse.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/cerfs.jpg" alt="Une harde de cerfs dans une prairie" width="760"></p>

`animals_state` compte les bêtes et dit comment elles vont et ce qu'elles font : `grazes` (broutent), `listens` (écoutent), `flees` (s'enfuient), `hunts` (chassent). `animals_hunt` en retire et donne la viande.

### D'une phrase

« Mets un troupeau de cerfs à l'orée du bois » : `animals_scene` place les animaux et plante un bois derrière eux s'il n'y en a pas à moins de 300 m. Tu n'as rien d'autre à régler.

```lua
animals.scene({ phrase = "un troupeau de cerfs craintifs à l'orée du bois" })
animals.scene({ phrase = "une nuée de 2000 étourneaux", hunted = true })
```

La phrase peut donner :

- **l'espèce et le nombre** : « une meute de six loups chasse vingt moutons » ;
- **l'humeur** : craintifs, ils partent de deux fois plus loin ; apprivoisés, ils te laissent presque les toucher ;
- **le lieu** : à l'orée du bois, au bord de l'eau ;
- **un animal inventé** : « des gloutons rouges de 2 m et 300 kg à six pattes ». La taille, la masse, le nombre de pattes et la couleur changent son corps, et ses allures suivent.

### Ce qui les fait fuir

Un joueur qui marche doucement s'approche plus qu'un joueur qui court. Le vent porte ton odeur : arrive face au vent. Un coup de feu, un feu ou des loups font partir tout le groupe du même côté. Un bruit plus faible leur fait seulement lever la tête.

### Nuées, oies et bancs

Étourneaux, mouettes, oies en V et sardines sont des nuées (`Flock`), jusqu'à 20 000 individus. Avec `hunted`, un faucon ou un thon les traverse toutes les quarante secondes : elles s'écartent puis se referment. Un banc de poissons se place dans l'eau la plus proche.

### Vérifier

`animals_check` mesure tes animaux et compare aux valeurs publiées : à quelle vitesse ils passent au trot et au galop, de combien glisse un pied posé, combien de voisins suit chaque oiseau.

### Limites

- Les oies au sol n'ont pas encore de pas calculés : elles glissent quand elles se déplacent.
- En ligne, tout le monde voit les mêmes troupeaux au même endroit. Une nuée suit le même chemin chez tous, mais la place de chaque oiseau peut différer.
- Au-delà de 60 bêtes, un groupe n'en montre que 60 ; les autres comptent dans sa vie.

## La neige et la glace

La neige se dépose quand il fait froid. En fondant, elle gonfle les rivières si ta scène a une [eau qui coule](Eau-et-liquides).

Un lac gèle quand le froid dure. À partir de 10 cm de glace, une personne peut marcher dessus. Au dégel, ce qui est resté dessus tombe à l'eau.

## Un grand monde sans ralentir

Seules les zones proches d'un joueur sont calculées chaque jour. Les autres rattrapent les jours manqués quand quelqu'un revient, avec le même résultat que si elles avaient vécu tout le temps. Pour un million de plantes et une année de 30 minutes, le serveur y passe environ 0,2 ms par tick (un tick est un pas de calcul, 20 par seconde).

## Incendies

« Mets le feu à la forêt » suffit : `plants_ignite` allume, et le feu avance ensuite tout seul pendant que le jeu tourne.

- **Ce qui le fait avancer :** l'herbe et les feuilles mortes, l'air sec, le vent, la montée. Une prairie de fin d'été part vite, une prairie verte de printemps ne prend pas.
- **Ce qui l'allume :** `plants_ignite`, un objet en flammes, la lave, la foudre d'un orage.
- **Ce qui l'arrête :** la pluie, un jet d'eau (`spray_create`), un terrain sans plantes, l'eau, la neige, ou `plants_extinguish`.
- **Les arbres :** un feu bas roussit les troncs et tue les petits. Assez fort sous des conifères, il gagne les cimes et va bien plus vite. Les espèces à écorce épaisse survivent mieux.
- **Les objets :** les flammes chauffent ce qu'elles touchent. Une toile de tente prend feu tout de suite ; une grosse planche résiste au passage d'un feu d'herbe, qui ne dure que quelques secondes.

`plants_state` donne `fire` (surface en feu, part brûlée, puissance, plantes tuées) et `fire_risk` : la vitesse et la hauteur de flamme qu'aurait un feu maintenant. Les plantes repoussent aux printemps suivants.

## Le vrai ciel d'une ville

« Mets le ciel de Lyon le 24 décembre 2026 à 22 h » : le soleil, la lune, les planètes et les étoiles se placent où ils étaient, ou où ils seront. Les dates vont de 1950 à 2100.

Dans l'éditeur, la section **Ciel réel** de l'inspecteur demande une ville, puis une date et une heure. **Astres visibles** donne la liste de ce qu'on voit à l'œil nu.

| Outil | Ce qu'il fait |
|---|---|
| `place_sky` | Choisit la ville (ou la latitude et la longitude), la date et l'heure de la scène |
| `visible_sky` | Dit ce qu'on voit, où regarder, et les heures de lever et de coucher, sans changer la scène |
| `set_heavens` | Invente un monde : une ou deux lunes, un autre soleil, plus ou moins d'étoiles |

La lune a sa vraie phase et éclaire la nuit ; sans elle, il fait noir. Près d'une grande ville, les étoiles faibles disparaissent : `city_light: 0` donne une nuit de campagne. Les éclipses et les étoiles filantes tombent aux bonnes dates.

`place_sky` avec `day_length: 86400` suit le temps réel.

## Limites

- La nature vit à l'échelle du groupe : tu ne règles pas un arbre ou un cerf en particulier.
- Si une journée de saison dure moins d'une minute, donc une année de moins de six heures, la météo visible reste claire. Les plantes reçoivent quand même leur pluie.
- Sans ville choisie, la course du soleil garde sa propre vitesse, réglée par `set_time_of_day`.
- Les arbres posés avec `vegetation_scatter` ou `ScatterField` sont un décor et ne poussent pas.

**Suite :** [Eau et liquides](Eau-et-liquides) · [Monde et génération](Monde-et-generation) · [API Luau](API-Luau)
