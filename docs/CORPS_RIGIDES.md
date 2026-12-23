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

## Étape 2 : terrains et formes statiques (livrée)

- **Triangle, maillage indexé :** les sommets identiques sont soudés, une
  hiérarchie de boîtes (feuilles de quatre triangles, coupe médiane sur l'axe le
  plus long) sert aux requêtes de contact et aux rayons. Les triangles sont
  à sens unique : contacts et rayons seulement côté face avant (sens
  trigonométrique vu de l'extérieur).
- **Champ de hauteurs :** grille régulière `columns x rows`, échantillon
  `(x, z)` en `(x * spacing, h, z * spacing)`, index `z * columns + x`,
  diagonale de `(x, z)` à `(x + 1, z + 1)`, un drapeau de trou par quad. Une
  région rectangulaire se réécrit sur place (`update_height_field`) et réveille
  les corps posés dessus. Les rayons parcourent la grille cellule par cellule.
- **Arêtes actives :** une arête entre deux faces presque coplanaires (moins
  de 5°) ou formant un creux est inactive. Un contact situé à l'intérieur d'une
  face ou seulement sur des arêtes inactives prend la normale de la face, ce
  qui évite les accrocs en glissant d'un triangle à l'autre.
- **Formes composées :** enfants convexes placés dans l'espace du corps,
  masse et inertie combinées (théorème de transport).
- **Échange de forme :** `set_shape` remplace la forme d'un corps statique ou
  cinématique en gardant sa poignée, pour reconstruire un bloc de terrain.
- Chaque contact porte une clé de sous-forme stable (enfant de composé, index
  de triangle) qui sert au démarrage à chaud.

Raccord avec les terrains, sans dépendance de `extrem_physics` vers eux : une
tuile de terrain heightmap se convertit en `HeightField` posé à l'origine de la
tuile ; un bloc de terrain voxel devient un corps statique `Shape::mesh`
(positions et indices du bloc) remplacé par `set_shape` quand le bloc change.

Limites connues : maillages et champs de hauteurs réservés aux corps statiques
ou cinématiques, pas de détection continue, phase large quadratique dans le
pire cas, enveloppes convexes limitées à 64 points, pas de mise à l'échelle des
formes.

## Étape 3 : contraintes (livrée)

- **Types :** fixe, point (rotule), distance (corde ou tige, bornes min/max),
  charnière, glissière, cône, swing-twist (cône de balancement et limites de
  torsion). Points et axes se donnent en coordonnées monde à la création ; un
  corps peut être attaché au monde (`body_b = None`).
- **Limites, moteurs, ressorts :** limites d'angle (charnière, torsion) ou de
  course (glissière) ; moteurs en vitesse ou en position avec force ou couple
  maximal ; ressort (fréquence, amortissement) sur la distance et sur les
  moteurs en position.
- **Solveur :** lignes de contrainte résolues dans la même boucle que les
  contacts, avec démarrage à chaud. Le point d'ancrage et le verrou de rotation
  sont résolus en bloc 3x3, ce qui garde une chaîne ou un pendule rigide même
  avec un bras de levier long. Correction de position non linéaire bornée.
  Les limites sont spéculatives : la vitesse d'approche est autorisée jusqu'à
  la butée.
- **Rupture :** un seuil d'impulsion par pas casse la contrainte.
- **Interaction :** deux corps reliés ne collisionnent plus entre eux (sauf
  `collide_connected`) ; les contraintes relient les îlots de sommeil et
  réveillent un corps endormi relié à un corps en mouvement. Retirer un corps
  retire ses contraintes.
- **Conventions :** valeurs mesurées et cibles des moteurs décrivent le
  mouvement du second corps par rapport au premier, ou du corps par rapport au
  monde quand il est attaché au monde.

## Étape 4 : requêtes, continu, capteurs et événements (livrée)

- **Requêtes :** `cast_shape` (balayage d'une forme convexe ou composée,
  premier impact par avancée prudente, normale et point de contact),
  `overlap_shape`, `bodies_at_point` (volumes solides seulement), `cast_ray`
  et `cast_ray_all` (tous les impacts triés). Filtre par masque de couches et
  corps ignoré.
- **Détection continue :** `MotionQuality::LinearCast` balaie le déplacement
  du pas quand il dépasse la moitié du rayon intérieur de la forme ; le corps
  s'arrête au premier impact (moins une petite marge) et perd sa vitesse
  d'approche, puis les contacts prennent le relais au pas suivant. Les corps
  `Discrete` gardent le coût minimal.
- **Capteurs :** un corps `is_sensor` détecte les chevauchements, apparaît
  dans les contacts et les événements, mais n'est jamais résolu.
- **Événements de contact :** `contact_events` donne, une fois par paire de
  corps et par pas, `Added`, `Persisted` ou `Removed`. Une paire dont un corps
  s'endort reste silencieuse jusqu'à son réveil.

## Étape 5 : personnage (livrée)

- **Contrôleur virtuel `Character` :** une forme convexe (en général une
  capsule) déplacée par balayages, hors du monde des corps. À chaque
  `update(monde, dt)`, avant `RigidWorld::step` : gravité du monde hors sol,
  sortie des interpénétrations (`collide_shape`), glissement le long des
  surfaces avec une peau de 0,02 m et gestion des dièdres, montée des marches
  jusqu'à `step_height` (monter, avancer, redescendre sur un sol praticable),
  pentes au-delà de `max_slope` traitées comme des murs à la montée et
  glissantes à la descente, accrochage au sol en descendant marches et pentes.
- **Sol :** `GroundState::{OnGround, OnSteepGround, InAir}`, normale, point,
  corps et vitesse du sol. Sur une arête, la normale retenue est celle de la
  face portante, pas celle du contact arrondi.
- **Plateformes mobiles :** la vitesse du sol (cinématique ou dynamique) au
  point d'appui s'ajoute au déplacement ; la vitesse du personnage reste
  relative au sol.
- **Poussée :** les corps dynamiques heurtés reçoivent une impulsion bornée
  par `max_push_force` et la masse du personnage.
- **Filtrage :** les capteurs sont ignorés, les couches filtrées par
  `layer_mask`.
- **Contrôleur rigide :** `BodySettings::with_rotation_locked` garde un corps
  dynamique debout (inertie inverse nulle), pour un personnage piloté par
  forces.
- **Requêtes ajoutées :** `collide_shape` (pénétrations d'une forme, normale
  vers la forme) et `cast_shape_filtered` (filtre libre sur les corps). Un
  balayage qui touche une surface en s'en éloignant n'est plus un impact.
- **Robustesse :** la distance entre convexes ne conclut plus à un
  chevauchement sur un tétraèdre presque plat (faux contacts avec de grandes
  boîtes tournées).

## Étape 6 : véhicules et ragdolls (livrée)

- **Véhicule à roues `Vehicle` :** pilote un châssis dynamique existant. Chaque
  roue lance un rayon le long de sa suspension (le châssis et les capteurs sont
  ignorés), applique ressort et amortisseur, et adhère au sol par une impulsion
  de frottement longitudinale et latérale bornée par la charge (ellipse de
  frottement). Vitesse de rotation des roues intégrée avec leur inertie, couple
  moteur réparti sur les roues motrices, boîte automatique (montée et
  descente de rapport sur seuils de régime, marche arrière à basse vitesse),
  freins, frein à main sur les roues choisies, direction. Les corps dynamiques
  sous les roues reçoivent la réaction. `VehicleSettings::four_wheels` donne
  une voiture à propulsion.
- **Ragdolls `Ragdoll` :** une liste de parties (forme, pose, masse, parent,
  articulation swing-twist, charnière ou fixe) crée corps et contraintes en
  une fois (rien n'est créé en cas d'erreur). `RagdollSettings::humanoid`
  donne un humanoïde de 11 parties nommées, genoux et coudes pliant dans le
  sens naturel. `set_pose` téléporte, `drive_to_pose` suit une pose animée par
  les vitesses en restant sensible aux chocs.

## Étape 7 : corps mous (livrée)

- **`SoftBody` :** un maillage triangulé dont les sommets sont des particules.
  Les arêtes résistent à l'étirement, les paires de sommets opposés autour
  d'une arête partagée résistent à la flexion, et un maillage fermé peut
  garder son volume sous un facteur de pression. Les contraintes sont
  projetées en position avec souplesse (compliance), sur plusieurs sous-pas
  et passes par image, de façon déterministe.
- **Collisions :** chaque particule est une petite sphère qui sort des corps
  du monde (formes convexes, maillages, heightfields), avec frottement relatif
  à la surface, et qui pousse les corps dynamiques en retour.
- **Outils :** `SoftBody::cloth` (tissu rectangulaire), `SoftBody::sphere`
  (sphère subdivisée), `from_mesh`, particules épinglées et déplaçables,
  volume, centre et corps touchés par particule.

## Étape 8a : état et parallélisme (livrée)

- **Sauvegarde d'état :** `save_state` écrit en octets tout ce qu'un pas
  modifie (poses, vitesses, forces en attente, sommeil, impulsions de départ,
  paires en contact, impulsions et moteurs des contraintes), avec les réglages
  et les couches. `restore_state` relit cet état dans un monde construit par
  les mêmes appels ; la suite est identique au bit près. Formes, masses,
  matériaux et géométrie des contraintes n'y sont que par leurs empreintes. Un
  état abîmé ou venant d'un autre monde, ou d'un terrain modifié depuis, est
  refusé par `InvalidState` sans rien modifier. Deux rejeux se comparent par
  leurs octets.
- **Plusieurs fils d'exécution :** `set_threads(n)` (0 : un par cœur ; un seul
  par défaut, toujours un seul en wasm). La phase étroite est répartie par
  paires, la résolution par îlots de corps liés. Les îlots ne partagent que des
  corps que le solveur ne déplace pas : le résultat est identique au bit près
  quel que soit le nombre de fils. Sous un seuil de travail, tout reste sur le
  fil appelant. Un seul grand tas forme un seul îlot, résolu par un seul fil.
- **Mesure :** `cargo run --release -p extrem_physics --example rigid_threads`
  compare les durées et vérifie l'identité des états.

## Étape 8c : corps rigides et entités (livrée)

- **`RigidScenePlugin` :** à ajouter à l'application ; il range un `RigidScene`
  dans les ressources et l'avance pendant `Stage::FixedUpdate`. Il n'est pas
  actif par défaut et ne remplace pas `step_physics` : une entité utilise l'un
  ou l'autre.
- **`RigidActor` :** ce composant décrit le corps d'une entité. La pose vient de
  `Transform`, la vitesse de `Velocity` si elle existe, la gravité de la
  ressource `Gravity`. Le résultat du pas est réécrit dans ces composants.
- **Déplacements par le jeu :** modifier `Transform` téléporte un corps
  dynamique et fait glisser un corps cinématique avec la bonne vitesse.
- **Contacts :** `RigidScene::contacts` donne des paires d'entités. Contraintes,
  véhicules et requêtes passent par `world_mut` et `body_of`.
- **Refus :** une entité avec parent, une pose invalide ou des réglages invalides
  ne sont pas simulés et comptent dans `stats().rejected`. Remplacer l'acteur
  reconstruit le corps et perd ses contraintes. L'échelle ne change pas la forme.

## Étape 8d : caisses dans le Studio (livrée)

Le rôle `BodyRole::Crate` place dans le Studio des caisses simulées par ce
moteur en mode Jouer, à côté des véhicules et des mannequins. Le mode d'emploi
et les limites sont dans `STUDIO_SIMULATION.md`.

## Étape 5b : PNJ et foule (livrée)

- **`npc_physics::NpcBodies` (extrem_engine) :** donne un corps aux personnages
  d'une foule. À chaque pas : `NpcMovers::update`, `NpcBodies::update`, puis
  `RigidWorld::step`. Le maillage de navigation tient compte du décor fixe ; ce
  module ne traite que les corps mobiles.
- **Marche :** une capsule glisse le long des corps mobiles et les pousse avec
  une force limitée. La position obtenue est rendue à la foule par
  `Crowd::displace_agent`, qui reste sur le maillage. Un personnage bloqué
  0,4 s essaie de passer par un côté, puis par l'autre.
- **Chute :** un choc assez rapide et assez lourd remplace le personnage par un
  ragdoll et le retire de la foule. Au repos, il cherche une place libre à moins
  d'un mètre, s'y relève, puis revient dans la foule.
- **Relevage (`get_up::GetUp`) :** part de la pose exacte du ragdoll. Sur le
  ventre, un personnage à deux jambes passe à quatre pattes puis sur un genou ;
  sur le dos, il s'assied puis s'accroupit. Les autres créatures se redressent
  directement. Les os gardent leur longueur, le point le plus bas touche le sol
  et le pied d'appui ne glisse pas. Les limites d'articulation ne sont pas
  vérifiées pendant ce mouvement, et le sol est supposé plat sous le personnage.
  `NpcBodies::pose` donne la pose à afficher, pendant la chute comme pendant le
  relevage ; un nouveau choc fait retomber depuis la pose atteinte. La durée se
  règle avec `NpcPhysicsSettings::rise_time`. `GetUp::ending_in` fait finir le
  mouvement dans une autre pose debout, par exemple les bras le long du corps.
- **`RigRagdoll::scaled_settings` :** ragdoll d'un rig d'animation à l'échelle
  affichée, pour garder le maillage du personnage pendant la chute.

## Étapes suivantes


3b. **Contraintes avancées :** six degrés de liberté, engrenage, poulie,
   crémaillère, chemin ; moteurs de swing-twist pour les ragdolls.


5b. **Personnage, suite :** changement de forme (accroupi) avec test de place.
6b. **Véhicules et ragdolls, suite :** chenillés et motos, différentiels à
   glissement limité, barres antiroulis ; moteurs d'articulation vers une pose.
7b. **Corps mous, suite :** collisions des triangles et auto-collisions,
   ressorts de cisaillement anisotropes, déchirure, attaches aux corps
   rigides, couplage à l'animation (vêtements).
8. **Échelle et intégration, suite :** hiérarchie de boîtes dynamique pour la phase large
   et les requêtes, formes mises à l'échelle, modification des contacts par
   rappel (matériaux par sous-forme, plateformes à sens unique).

## Contrôles

```sh
cargo test --locked -p extrem_physics --lib rigid::
```
