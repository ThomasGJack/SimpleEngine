# Tester son jeu

SimpleEngine peut jouer à ton jeu à ta place, chercher ce qui ne va pas et te le montrer.

## En un clic

Clique sur **Exporter > Tester mon jeu**, ou ouvre le panneau **Testeur**. Tu peux continuer à travailler pendant le test. Il dure dix minutes au plus, et s'arrête avant s'il ne découvre plus rien.

Tu obtiens une liste, du plus grave au moins grave. Pour chaque défaut :

- **Me montrer** cadre l'objet en cause et affiche l'image prise au moment du défaut, avec les gestes à refaire ;
- **Corriger** applique la correction proposée, puis rejoue la même partie pour vérifier. Un Ctrl+Z l'annule. Quand la correction demande de réfléchir, le testeur prépare la demande à donner à ton IA ;
- **Ouvrir le script** va au script en cause, quand il y en a un.

Le testeur ne change jamais ton jeu sans ton accord.

## Ce qu'il cherche

| Gravité | Défauts |
|---|---|
| Bloquant | plantage, objectif impossible, piège sans sortie, joueur coincé, chute sans fin |
| Sérieux | sortie du monde, trou dans le décor, erreur de script, ralentissement, difficulté trop brutale, partie mal recommencée |
| Léger | bouton sans effet, image ou son absent, texte coupé ou incorrect |

## Qui joue

Cinq joueurs aux caractères différents : un **curieux**, un **pressé**, un **maladroit**, un **casseur** qui essaie tout ce qu'il ne faut pas faire, et un qui **suit la quête**. Ils ont les mêmes touches et les mêmes règles que tes joueurs. Tout se passe sur ton ordinateur, sans service payant.

La carte montre les zones visitées, les morts, les abandons et la place de chaque défaut.

## Avec une IA

Demande-lui : « joue à mon jeu et dis-moi ce qui ne va pas ». Elle lance `tester_play`, lit `tester_report`, et te montre un défaut avec `tester_show`. Après ton accord, elle corrige et vérifie avec `tester_fix` ou `tester_check`.

## Ce qu'il ne sait pas faire

Il ne dit pas si ton jeu est amusant : fais-le aussi essayer par de vraies personnes. Il joue seul, donc un jeu à plusieurs n'est testé que pour un joueur. Il joue sans image, donc il ne mesure pas la vitesse d'affichage ; pour cela, vois [Performances](Performances).
