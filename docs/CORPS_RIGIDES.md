# Corps rigides

Le module `extrem_physics::rigid` fournit un moteur de corps rigides déterministe,
indépendant de l'ECS. Le pas ECS historique (`step_physics`, boîtes alignées et
sol) reste en place tant que le pont ECS de l'étape 8 n'est pas livré.

## Étape 1 : noyau (livrée)

- **Formes convexes :** sphère, boîte à arêtes légèrement arrondies (rayon
  convexe), capsule sur l'axe Y, enveloppe convexe calculée à partir d'au plus
  64 points. Chaque forme fournit volume, centre de masse et tenseur d'inertie.
- **Corps :** statique, cinématique ou dynamique ; masse issue de la densité ou
  imposée ; frottement, restitution, amortissements, facteur de gravité,
  vitesses maximales, donnée utilisateur. Les poignées `BodyId` portent une
  génération et ne désignent jamais un corps retiré.
- **Phase large :** balayage trié sur X des boîtes englobantes élargies par la
  marge spéculative et étirées par le déplacement du pas. 32 couches de
  collision avec une table symétrique.
- **Phase étroite :** distance entre les noyaux des formes, puis profondeur de
  pénétration par polytope en expansion quand les noyaux se recouvrent. Le
  manifold est obtenu en découpant la face d'appui d'un corps par celle de
  l'autre et réduit à quatre points. Les écarts inférieurs à la marge créent
  des contacts spéculatifs.
- **Solveur :** impulsions séquentielles avec démarrage à chaud (impulsions
  reprises d'un pas à l'autre par proximité des points), frottement en cône
  circulaire, restitution au-dessus d'un seuil de vitesse, puis correction de
  position non linéaire bornée.
- **Sommeil :** îlots de corps dynamiques reliés par des contacts. Un îlot
  s'endort quand tous ses membres sont restés lents pendant
  `time_before_sleep` ; un corps endormi est réveillé par un contact avec un
  corps en mouvement, une force, une impulsion ou une téléportation.
- **Requêtes :** lancer de rayon le plus proche, filtré par masque de couches.
- **Déterminisme :** un seul fil, ordre fixe (stockage, paires triées, cache
  ordonné). Deux mondes identiques donnent des états identiques au bit près.

Limites connues : pas encore de formes concaves ni de terrain, pas de
détection continue (un corps très rapide et fin peut traverser), phase large
quadratique dans le pire cas, enveloppes convexes limitées à 64 points.

## Étapes suivantes

2. **Terrains et formes statiques :** maillage triangulaire avec hiérarchie de
   boîtes, champ de hauteurs (triangulation et trous alignés sur le crate de
   terrain), formes composées, forme voxel par blocs, arêtes actives pour
   éviter les accrocs sur les arêtes internes. Hiérarchie de boîtes dynamique
   pour la phase large.
3. **Contraintes :** fixe, point, distance, charnière, glissière, cône,
   rotule swing-twist, six degrés de liberté, engrenage, poulie, chemin ;
   limites, ressorts et moteurs ; rupture.
4. **Requêtes et continu :** lancer de forme, chevauchement, point inclus,
   collecteurs de résultats ; qualité de mouvement « linéaire » pour la
   détection continue ; capteurs ; écouteurs de contact (ajout, persistance,
   retrait) et modification des contacts.
5. **Personnage :** contrôleur virtuel (glissement, marches, pentes maximales,
   plateformes mobiles) et contrôleur rigide, à brancher sur les PNJ et la
   navigation.
6. **Ragdolls et véhicules :** ragdolls construits depuis un squelette
   d'animation avec moteurs de pose ; véhicules à roues (rayons ou formes de
   roue, suspension, moteur, boîte, différentiels), chenillés et motos.
7. **Corps mous :** masses-ressorts avec contraintes d'arête, de volume et de
   flexion, collisions contre les corps rigides.
8. **Échelle et intégration :** résolution parallèle des îlots en gardant le
   déterminisme, sauvegarde et restauration d'état, pont ECS remplaçant le pas
   historique, intégration au Studio.

## Contrôles

```sh
cargo test --locked -p extrem_physics --lib rigid::
```
