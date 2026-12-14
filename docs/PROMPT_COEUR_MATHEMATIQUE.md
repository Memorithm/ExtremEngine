# Mission de développement du cœur mathématique d’ExtremEngine

Tu es responsable de l’architecture bas niveau, du calcul numérique, de Rust et de l’assembleur pour [Memorithm/ExtremEngine](https://github.com/Memorithm/ExtremEngine). Interviens dans le dépôt réel. Commence par lire `AGENTS.md`, `Cargo.toml`, `Cargo.lock` et les sources touchées. Pars de la tête vérifiée de `main`. Note le SHA, la chaîne de compilation, la cible, la configuration et les paramètres de chaque expérience. Écris ton compte rendu en français.

## Résultat prioritaire

Une frappe sur un olivier ne commande jamais directement l’allumage de l’arbre. Reproduis et compare la trace d’écorce seule, le refroidissement, la combustion lente, une éventuelle flamme locale et l’extinction. La simulation décide des transitions. La caméra, le nombre d’images et la qualité graphique ne doivent pas décider du devenir du combustible. Distingue faits publiés, hypothèses de modélisation, coefficients artistiques et mesures. N’attribue aucune fréquence d’incendie à Olea europaea sans données propres à l’espèce.

## Architecture réelle et frontières

La référence historique est `a6ea23ee2d2d5f3ac8973aebcd31cc2f67e00e6f`. Elle comprend 16 crates, Rust 2024, Rust minimal 1.87. L’incrément présenté dans [le diagnostic](COEUR_MATHEMATIQUE.md) ajoute `extrem_kernels` et des modules aux crates existantes. Vérifie leur présence avant de modifier le code. Inspire-toi des principes de séparation des responsabilités, des [coordonnées étendues](https://dev.epicgames.com/documentation/en-us/unreal-engine/large-world-coordinates-in-unreal-engine-5) et du [graphe de tâches](https://dev.epicgames.com/documentation/en-us/unreal-engine/tasks-systems-in-unreal-engine) documentés par Epic. Conserve les interfaces publiques compatibles et la propriété de chaque couche.

| Responsabilité | Emplacement dans le dépôt | Contrat à préserver |
|---|---|---|
| Socle numérique | `extrem_math`, `extrem_kernels` | Vecteurs locaux, adresses mondiales, noyaux entiers portables et spécialisés |
| Identités et données | `extrem_ecs`, `extrem_scene`, `extrem_assets` | `World`, générations, cycle de vie, hiérarchie et import borné |
| Cadence et tâches | `extrem_app`, `extrem_engine` | `Stage::FixedUpdate`, budget de rattrapage, tâches et publication ordonnée |
| Physique et lots | `extrem_physics`, `extrem_animation` | Corps, contraintes, collisions, pluie, gaz, eau, matériaux et végétation |
| Commandes de rendu | `extrem_render` | `RenderCommand`, `RenderBackend`, `RenderGraph` et compilation de passes |
| Matériel | `extrem_gpu`, `extrem_web` | WGPU, WGSL, bornes des tampons, réflexion et vue principale cohérentes |
| Application | `extrem_engine/src/bin/studio`, `extrem_editor` | Scènes, commandes reproductibles et vidéo native |

## Règles d’implémentation

- Écris les nouveaux calculs CPU et les bancs en Rust. Garde WGSL pour les passes GPU existantes. Aucun ajout de Python, de bibliothèque numérique C/C++, de binaire opaque ni de service externe de calcul. N’ajoute ni faux module, ni corps vide, ni macro de travail différé. Livrer un sous-ensemble complet, testé et intégré par PR.
- Maintiens l’interdiction du code non sûr dans les crates existantes. Dans `extrem_kernels`, seule une unité dépendante de la cible, derrière une fonction Rust sûre, peut employer `asm!`. Déclare architecture, ABI, instructions, fonctionnalités CPU, taille exacte des accès, alias, registres modifiés, pile, drapeaux et repli. Conserve une référence Rust lisible et vérifie chaque bit. Respecte [les règles de Rust pour l’assembleur](https://doc.rust-lang.org/reference/inline-assembly.html).
- Cible d’abord Linux x86-64 System V avec SSE2. Préserve Windows, macOS, AArch64 et WASM avec le repli Rust. Un noyau AArch64 AAPCS64 exige des tests sur la cible avant activation. Compare aux optimisations de Rust en mode release sur les mêmes données.
- Aligne uniquement les blocs critiques à 64 octets. Sépare les tableaux chauds par champ, borne les pools, documente le comportement à saturation et mesure les allocations. Interdis les allocations dans les noyaux par pas de temps. Ne remplace l’allocateur global qu’après avoir établi un besoin. Utilise les masques de bits pour les files et les états binaires lorsque le profil le justifie.
- Définis la précision, les unités, les arrondis, l’ordre des opérations et la gestion des débordements. Sérialise en ordre stable, avec version et boutisme explicites. `TypeId` reste local au processus. N’emploie jamais l’ordre d’une table de hachage ou l’adresse mémoire comme identité persistante.
- Documente séparément le déterminisme du noyau entier, de la simulation complète et des pixels GPU. Pour chaque portée, précise les cibles réellement contrôlées. Refuse les entrées invalides avec une erreur testable.

## Ordre de migration

1. **Reproduire le défaut.** Capturer une référence, les paramètres météo, la graine, les temps de simulation et le premier pas divergent. Identifier les chemins CPU, GPU et les règles de scène qui imposent un résultat. Mettre les tests de non-régression en place.
2. **Faire dépendre le feu de la matière.** Séparer blessure mécanique, chaleur déposée, eau libre, évaporation, combustible, dégagement de gaz, oxygène, résidus et refroidissement. Distinguer impulsion et courant prolongé. Partir de la ligne de 32 zones de `bark.rs`, puis construire des connexions explicites entre tronc, cavités, branches, racines et litière. Aucune propagation vers une zone non connectée. Ne pas confondre eau du sol et humidité du bois. Documenter les sources et l’incertitude avant tout étalonnage.
3. **Séparer monde et repère local.** Étendre `WorldPoint` et `Grove` par étapes. Soustraire l’origine globale avant la conversion en `f32`. Recaler en une transaction positions, collisions, caméra, ombres et réflexions. Tester les coordonnées négatives, les frontières, les très grandes distances, le transfert entre cellules et la réutilisation d’entités.
4. **Rendre l’ordonnancement reproductible.** Réserver la mutation de `World` au fil de simulation. Produire des entrées immuables par lot. Compiler les dépendances avant le pas, vérifier les cycles et borner les files. Réutiliser les travailleurs, autoriser le vol de tâches indépendantes, attendre la fin de chaque vague et fusionner les sorties dans l’ordre des identifiants. Tester les conflits, l’arrêt, la saturation et les pannes. Sur les cibles sans parallélisme adapté, rejouer en série.
5. **Découpler les commandes GPU.** Publier un instantané à durée de vie bornée. Préparer les commandes via `extrem_render`, garder la soumission et la gestion des ressources dans `extrem_gpu`. Rendre explicites la contre-pression et la réutilisation des tampons. Vérifier la parité entre caméra, miroir, ombres et impacts. Mesurer séparément la simulation, l’extraction, le culling, la soumission et le temps GPU.
6. **Optimiser les coûts mesurés.** Profiler d’abord transport thermique, advection et collisions. Réserver SIMD, assembleur, traitement par blocs et représentation bit-sliced aux gains constatés. Comparer les temps du noyau isolé, du lot complet et de la scène. Rejeter une optimisation qui modifie les états ou dégrade le résultat sans justification.

## Conditions d’acceptation propres à l’olivier

- Utiliser des cas reproductibles qui changent une variable à la fois, puis les deux scénarios de démonstration `olive-wet` et `olive-dry`. Tester la frappe brève, l’échauffement prolongé, la cavité, l’averse, la toiture, l’immersion, la frappe répétée et le combustible épuisé.
- Vérifier l’absence de création spontanée de combustible, la persistance des dommages et le bilan de chaleur, y compris les pertes aux frontières, les saturations et les arrondis. Séparer temps simulé, temps de capture et durée réelle observée. Ne jamais présenter les valeurs internes comme des températures en degrés.
- Rendre les films avec le binaire Studio. FFmpeg ne sert qu’à l’encodage, au montage des vues et au contrôle du décodage. Vérifier les images témoins avant compression. Fournir une séquence de détail sans éclairs.
- Mesurer latences médiane, p95 et p99 des pas individuels, débit, mémoire, défauts de cache accessibles, dispersion et gains relatifs avec protocole et commandes. Si un compteur est inaccessible, indiquer la cause et laisser la mesure indisponible. Ne pas tirer de conclusion matérielle d’un nombre d’opérations.

## Livraison exigée pour chaque incrément

Fournis le diagnostic avec fichiers et symboles, le plan de migration, la liste des modules réellement modifiés, les contrats et limites, les tests, les mesures brutes et les captures. Exécute les commandes du [diagnostic](COEUR_MATHEMATIQUE.md), puis les contrôles du dépôt. Publie une branche ciblant `main`, vérifie la révision exacte, les conflits et toutes les validations GitHub applicables. Fusionne seulement après réussite et actualise `main`. Toute exécution distante Memorithm passe par [RemoteOps](https://github.com/Memorithm/RemoteOps). Recherche les réutilisations possibles dans l’écosystème à partir d’un consommateur réel et d’un contrat mesuré.
