# Ton premier jeu avec l'IA

SimpleEngine embarque un serveur **MCP** (Model Context Protocol) : un assistant IA comme Claude peut créer des entités, écrire des scripts, lancer le jeu, prendre des captures d'écran et vérifier son travail. Tu donnes les idées, l'IA construit, tu testes.

## 1. Démarrer le moteur avec le MCP

1. Lance **SimpleEngine** et crée un projet ([Premiers pas](Premiers-pas)).
2. En haut à droite, **MCP actif** confirme que le serveur est démarré.

Il écoute sur `127.0.0.1:7878` : ta machine uniquement, jamais le réseau. Son jeton secret est dans un fichier `mcp.toml`, à ne pas partager.

## 2. Brancher ton assistant IA

Dans l'éditeur, **Paramètres → IA (MCP)…** affiche l'adresse et le jeton à copier. Ajoute ce serveur MCP dans ton client (Claude Code, Claude Desktop ou tout client compatible MCP Streamable HTTP), avec le jeton dans l'en-tête `Authorization: Bearer <jeton>`.

Permissions par client : `read` (lire), `scenes` (modifier les scènes), `scripts` (écrire des scripts), `run` (lancer, mettre en pause). Avant une suppression ou un écrasement, le moteur demande confirmation.

## 3. Demander un jeu

Exemples de demandes qui marchent bien :

- « Fais-moi un jeu de course avec 8 voitures sur une île. » ([tutoriel](Tutoriel-jeu-de-voiture))
- « Crée un Pong à deux joueurs avec un score, puis montre-moi une capture. »
- « Ajoute une forêt autour du village et un chemin jusqu'à la rivière. »
- « Écris une quête : parler au forgeron, ramener 3 minerais, recevoir une épée. Joue-la pour vérifier qu'elle se termine. »
- « Lance 200 bots sur le serveur et dis-moi le temps par tick. »

L'IA utilise les mêmes **commandes** que toi dans l'éditeur. Donc :

- tout ce qu'elle fait s'affiche dans le panneau **Journal IA** (outil, paramètres, résultat) ;
- **Ctrl+Z** annule ses actions une par une ;
- ses scripts sont des fichiers `.luau` normaux, que tu peux lire et modifier.

## 4. Vérifier

L'IA peut prendre des captures (`screenshot`), lire les logs (`get_logs`), avancer le jeu image par image (`step`) et même **jouer** : appuyer sur les actions, lire l'interface et écrire un rapport de playtest.

La vue **Réflexion IA** (fichiers `.seflow`) explique le déroulé de chaque script en langage clair, étape par étape, sans avoir à lire le code.

## Pour aller plus loin

- La liste des groupes d'outils : [L'IA et le MCP](IA-et-MCP).
- Comprendre pourquoi tout est annulable : [Concepts du moteur](Concepts-du-moteur).
