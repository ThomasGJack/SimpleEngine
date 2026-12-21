# Étude : NVIDIA NeDO pour le mouvement des vêtements

Demande du mainteneur (décembre 2026) : évaluer NeDO (*Neural Deformable Optimizer*, NVIDIA et
université de technologie de Dalian, décembre 2026) pour animer les vêtements des personnages
3D, en calcul `wgpu` (doit marcher sur AMD).

## Ce qu'est NeDO

- **Un solveur appris, itératif.** À chaque pas de temps, il minimise l'énergie d'Euler implicite
  (« incremental potential ») comme un solveur classique, mais c'est un petit réseau de graphe
  (≈ 113 000 paramètres) qui propose chaque mise à jour à partir du gradient de l'énergie et d'un
  court historique. Plus d'itérations = plus précis.
- **Entraînement sans données de simulation** : la perte est l'énergie physique elle-même
  (15 vêtements, 56 mouvements, 98 min sur une RTX 4090). Un seul jeu de poids sert partout.
- **Performances publiées (RTX 4090)** : tenue à deux couches, 5 itérations ≈ 65 images/s,
  20 itérations ≈ 28 images/s, 0 intersection ; 0,37 ms par itération contre 2,43 ms pour VBD.
  La détection de collisions (BVH du corps + « Divide and Truncate ») prend plus de la moitié
  du temps, pas le réseau.
- **Limites** : à 5 itérations, une danse rapide (breakdance) diverge ; 20 itérations passent.
  Pas de fluides ni de corps rigides. Matériel testé : uniquement NVIDIA.
- **Code** : <https://github.com/zhojyu/nedo>, licence **Apache 2.0** (compatible avec un moteur
  propriétaire), poids pré-entraînés fournis (`checkpoints/2026-12-05.pt`). Implémentation
  PyTorch + CUDA (Linux, CUDA 12). Une démo WebGPU existe sur la page du projet, ce qui montre
  qu'un portage hors CUDA est faisable (un développeur signale toutefois que les collisions n'y
  sont pas réellement calculées).

## Est-ce réaliste dans SimpleEngine ?

**Oui, pour l'affichage côté client, en phase dédiée après la phase 18.**

1. **Taille du réseau** : 113 000 paramètres ≈ 450 Ko en `f32`. L'inférence est quelques MLP
   par sommet et par arête : un shader de calcul WGSL suffit, sans bibliothèque d'IA. `wgpu`
   tourne sur Vulkan et DX12, donc sur AMD (règle de rendu du moteur).
2. **Ce qu'il faut écrire en WGSL** : énergie et gradient du tissu (étirement, flexion, gravité,
   inertie), le réseau (poids chargés depuis un fichier converti du `.pt`), la boucle
   d'itérations, et les collisions avec le corps. WGSL n'a pas d'addition atomique en flottant :
   on agrège par voisinage (listes d'adjacence) au lieu de disperser.
3. **Collisions** : refaire le BVH + DAT de NeDO est le gros morceau. Pour des jeux à rythme lent,
   commencer par des capsules attachées aux os du squelette (phase 18 : animations squelettiques)
   est bien plus simple et suffit pour des vêtements de personnages.
4. **Budget sur iGPU AMD** (la machine de référence) : une 4090 est environ 10 à 20 fois plus rapide.
   Prévoir 5 itérations, des maillages de vêtements de 2 000 à 5 000 triangles, le tissu simulé
   seulement pour les personnages proches (les autres gardent le vêtement « skinné » sur le
   squelette), et un repli automatique si l'image dépasse le budget.
5. **Multijoueur** : le tissu est purement visuel, calculé par chaque client, jamais par le
   serveur ni répliqué (règle du serveur autoritaire et budget de 20 Ko/s par joueur).

## Plan d'intégration proposé (phase future « Vêtements »)

1. Script Python hors moteur : convertir `checkpoints/*.pt` en `.senedo` (JSON d'en-tête + poids
   binaires), avec la version du format.
2. Crate `cloth` (calcul `wgpu`) : énergie + gradient du tissu en WGSL, test contre une version
   CPU sur un carré de tissu qui tombe.
3. Inférence NeDO en WGSL, test : même résultat que PyTorch à 1e-4 près sur un pas donné.
4. Collisions corps (capsules par os), composant `Cloth { garment, iterations }`, LOD par distance.
5. Outils MCP : `cloth_attach`, `cloth_set_params`, et `screenshot` pour que l'IA vérifie.
6. Validation : un personnage animé avec une cape et une chemise à 60 images/s sur l'iGPU AMD.

Risques : l'architecture exacte du réseau n'est décrite que dans le papier et le code (à lire
avant de chiffrer précisément) ; les poids sont entraînés pour des vêtements de taille humaine
en mètres, ce qui tombe bien avec notre convention 1 unité = 1 m.

Sources : page de code <https://github.com/zhojyu/nedo>, résumés techniques
<https://cellcog.ai/blog/nvidia-nedo-cloth-solver/> et
<https://magica.com/news/nedo-learned-cloth-solver-collision-checks>.

## Réalisé en phase 32 (décembre 2026)

- **Vrais poids** : le checkpoint officiel `checkpoints/2026-12-05.pt` (Apache 2.0) a été converti
  par `tools/nedo/convert.py` en `assets/nedo/nedo-2026-12-05.senedo` (113 574 paramètres,
  `width` 96, `depth` 1, ouverture `weights_only=True`). Ce n'est pas un repli.
- **Référence PyTorch** : `tools/nedo/reference.py` (transcription indépendante du
  `LearnedOptimizer`, chargement `strict=True`) écrit `crates/cloth/tests/data/nedo_reference.json`
  (grille 6×5, deux itérations enchaînées). L'inférence CPU de `se_cloth` égale PyTorch à
  **< 1e-4** (relatif) ; GELU exacte via `erf` (erreur < 1,2e-7).
- **WGSL** (`crates/cloth/src/cloth.wgsl`) : prédiction, énergie + gradient (inertie, étirement
  néo-hookéen, flexion, gravité, contact), rassemblement par sommet, statistiques du gradient,
  réseau (encodeur, bloc de graphe, têtes), application, fin du sous-pas, écriture des sommets
  rendus. Écart WGSL / CPU après 20 sous-pas sur un carré : ~2e-5 m (classique et NeDO, test
  < 1e-4).
- **Collisions** : capsules sur les os (projection + énergie de contact) ; un tissu lâché sur une
  capsule ne la traverse pas (CPU et GPU) ; la cape d'un personnage qui marche reste à > 3 mm des
  capsules du corps (`crates/client/tests/character_cloth.rs`).
- **Repli** : sans fichier `.senedo` (ou `solver = "classique"`), descente de gradient
  préconditionnée (Jacobi) avec les mêmes énergies.

Non fait / limites honnêtes :

- Le BVH + « Divide and Truncate » de NeDO (collisions maillage contre maillage et
  auto-collisions) n'est **pas** porté : seules les capsules du corps sont gérées ; le plafond du
  pas appris reprend la valeur de NeDO (0,5 × 0,85 × 0,02 m) mais sans la vérification DAT.
- Pas de LOD par distance ni de repli automatique selon le budget d'image (le composant a
  `enabled` et `iterations` réglables par MCP).
- Mesures de performance sur l'iGPU AMD de la machine de référence non faites (seulement lavapipe, en debug).
