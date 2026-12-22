# Ton premier jeu avec l'IA

Un assistant IA peut construire un jeu dans l'éditeur pendant que tu regardes : il crée les objets, écrit les scripts, lance le jeu et prend des captures pour vérifier. À la fin de cette page, tu auras connecté un assistant et obtenu un premier jeu jouable.

L'IA n'est pas fournie avec le moteur. Il te faut un assistant compatible MCP, le protocole qui permet à une IA d'utiliser un logiciel. L'exemple ci-dessous prend Claude Code, qui demande un compte payant ou des crédits. L'éditeur prépare aussi la configuration de Codex et de LM Studio, qui fait tourner des modèles sur ton ordinateur.

## 1. Ouvrir un projet

Lance l'éditeur, choisis le modèle **Jeu de plateforme 2D** et clique sur **Créer le projet**. En haut à droite, la pastille **MCP actif** indique que l'éditeur accepte les connexions. Il n'écoute que sur ton ordinateur, jamais sur le réseau.

## 2. Connecter l'assistant

1. Dans l'éditeur, ouvre le menu **Paramètres**, puis **IA (MCP)…**.
2. Sous « Copier la config », clique sur **Claude Code**. Une commande est copiée.
3. Ouvre un terminal dans le dossier de ton projet, colle la commande et valide.
4. Dans ce même terminal, lance `claude`.
5. Demande : « Utilise SimpleEngine et dis-moi quels objets il y a dans la scène. »

Si l'assistant cite le héros et les pièces, la connexion marche. Regarde l'onglet **Journal IA**, en bas de l'éditeur : chaque action de l'assistant y apparaît.

> [!WARNING]
> La commande copiée contient un jeton, une clé secrète qui autorise l'accès à ton éditeur. Ne la montre pas dans une capture ou une vidéo.

Pour un autre assistant, ou si la connexion échoue, suis [Connecter une IA](Connecter-une-IA).

## 3. Demander un premier changement

Commence petit, pour voir comment l'IA travaille :

- « Ajoute deux plateformes et trois pièces, puis montre-moi une capture. »
- « Le héros saute trop haut, corrige ça et explique ce que tu as changé. »
- « Ajoute un ennemi qui fait des allers-retours. Le toucher renvoie au départ. »

Lance ensuite le jeu avec **Jouer** et juge toi-même le résultat.

## 4. Demander un jeu entier

Pour une course de voitures, une phrase suffit, car le moteur a des outils faits pour cela :

> Fais-moi un jeu de course avec 8 voitures sur une île.

L'IA remplace la scène ouverte par le jeu : fais-le dans un nouveau projet. Le tutoriel [Jeu de voiture](Tutoriel-jeu-de-voiture) montre comment le modifier ensuite.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-depart.jpg" alt="Départ d'une course : une voiture rouge devant la ligne, le classement et le compteur" width="760"></p>
<p align="center"><em>Une course créée à partir d'une phrase.</em></p>

Pour un autre genre, avance par étapes et teste entre chacune :

1. « Dans une nouvelle scène, crée un Pong à deux joueurs avec un score. »
2. « Lance le jeu, joue quelques secondes et vérifie que le score augmente. »
3. « Ajoute un écran de victoire à 5 points. »

Une demande précise donne un meilleur résultat : dis ce que fait le joueur, comment il gagne et ce qui le fait perdre.

## 5. Garder la main

- **Ctrl+Z** annule les modifications de l'IA une par une, comme les tiennes.
- Les scripts qu'elle écrit sont des fichiers normaux, à lire et à changer dans l'onglet **Code**.
- Dans **IA (MCP)…**, tu choisis ses permissions : `read` (lire), `scenes` (modifier les scènes), `scripts` (écrire des scripts) et `run` (lancer le jeu). Décoche-en, puis clique sur **Enregistrer et appliquer**.
- Avant une suppression ou un écrasement, l'outil demande une confirmation. C'est l'assistant qui la donne : dis-lui de te poser la question d'abord si tu y tiens.

L'IA se trompe parfois et peut annoncer qu'un jeu marche alors qu'il reste un défaut. Demande-lui une capture ou un essai, et enregistre ton projet quand une étape te plaît.

**Suite** : [L'IA et le MCP](IA-et-MCP) pour tout ce qu'elle sait faire, [Créer son jeu de zéro](Creer-son-jeu-de-zero) pour comprendre ce qu'elle écrit.
