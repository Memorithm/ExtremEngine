# Navigation des personnages

`extrem_nav` construit, pour un profil de personnage, le maillage des sols
sur lesquels il peut marcher. Le décideur des personnages
([NPC_RUNTIME.md](NPC_RUNTIME.md)) choisit une destination ; la navigation
fournit le chemin puis le déplacement. Les cinq premiers lots couvrent la
génération du maillage, ses trois partitions, le marquage des zones, le
maillage de détail qui suit le relief, les requêtes (recherche de chemin,
lancer de rayon, déplacement contraint), le pilotage de groupes, les sauts et
échelles, et les tuiles reconstruites à la volée autour des obstacles.

## Génération du maillage

```rust
use extrem_nav::{NavMeshConfig, TriangleMesh, build_nav_mesh};

let nav = build_nav_mesh(&TriangleMesh::new(&positions, &indices), &NavMeshConfig::default())?;
for polygon in nav.polygons() {
    // polygon.vertices, polygon.neighbors, polygon.area
}
```

L'espace est orienté Y vers le haut. Un triangle regarde vers le haut quand
`(b − a) × (c − a)` pointe vers +Y, comme les faces avant des maillages du
moteur. Le calcul se déroule en huit étapes :

1. **Voxelisation.** Chaque triangle est découpé colonne par colonne
   (`cell_size` à l'horizontale, `cell_height` à la verticale). Les intervalles
   pleins qui se touchent fusionnent. Le dessus d'un triangle dont la pente
   dépasse `agent_max_slope_degrees` n'est pas praticable.
2. **Filtres.** Un petit obstacle posé sur un sol praticable (bordure, nez de
   marche) le reste s'il ne dépasse pas `agent_max_climb`. Un bord dont la
   chute dépasse cette hauteur est retiré, comme un sol sous moins de
   `agent_height` de hauteur libre.
3. **Liaisons et rayon.** Deux sols voisins sont reliés si l'écart de hauteur
   reste franchissable et si l'espace commun laisse passer le personnage. Le
   sol est ensuite rétréci de `agent_radius` autour des murs et des vides
   (distance de chanfrein 2/3).
4. **Zones.** Un filtre médian 3×3 facultatif (`median_area_filter`) efface
   les petites taches d'identifiant de surface. Les volumes
   (`TriangleMesh::volumes`) réattribuent ensuite le sol qu'ils contiennent,
   dans l'ordre : prisme vertical sur un polygone du plan XZ, boîte ou
   cylindre. Un volume `NULL_AREA` interdit la zone.
5. **Régions.** Le sol est partagé selon `partition` :
   - `Watershed` (par défaut) calcule la distance de chaque cellule au bord,
     la lisse, puis fait croître des régions depuis le centre des espaces
     ouverts, niveau par niveau. Les régions sont compactes et peuvent
     entourer un obstacle.
   - `Monotone` balaie les rangées. Une suite de cellules rejoint la région de
     la rangée précédente si elle est la seule à la toucher. C'est la
     partition la plus simple, sans trou, aux polygones longs et fins.
   - `Layers` regroupe les régions du balayage tant qu'aucune colonne n'en
     superpose deux. Les régions sont peu nombreuses et larges, avec des trous.

   Pour `Watershed` et `Monotone`, les groupes de régions reliées plus petits
   que `min_region_area` cellules sont supprimés. Une région d'au plus
   `merge_region_area` cellules, ou qui ne touche aucun mur, rejoint sa plus
   petite voisine compatible : même surface, pas d'étage commun, et un seul
   tronçon de frontière partagé. Pour `Layers`, seules les couches trop
   petites disparaissent.
6. **Contours.** Le contour de chaque région suit les arêtes des cellules puis
   se simplifie. Un mur ne s'écarte pas de plus de
   `max_simplification_error` cellules des voxels. Aucun segment de mur ne
   dépasse `max_edge_length`. Les frontières entre régions restent identiques
   des deux côtés. Un contour orienté en sens inverse est un trou. Il est
   rattaché au contour extérieur de sa région par la plus courte diagonale
   qui ne coupe aucune arête, du trou le plus à gauche au plus à droite.
7. **Polygones.** Chaque contour est triangulé par découpe d'oreilles. Les
   triangles fusionnent ensuite en polygones convexes d'au plus
   `max_verts_per_polygon` sommets. Chaque arête indique le polygone voisin.
8. **Détail.** Pour chaque polygone, les hauteurs du sol de sa région sont
   relevées sur sa zone, puis étendues aux cellules voisines. Chaque arête est
   échantillonnée tous les `detail_sample_distance` et ne garde que les points
   où le sol s'écarte de plus de `detail_sample_max_error`. À l'intérieur, une
   grille d'échantillons ajoute un par un les points où l'écart est le plus
   grand, avec une triangulation de Delaunay refaite à chaque ajout, jusqu'à
   passer sous l'erreur tolérée. `NavMesh::detail` donne ces triangles et
   marque les arêtes situées sur le bord du polygone. `NavMesh::height_at`
   donne la hauteur du sol sous un point. Une distance nulle garde les seuls
   sommets du polygone.

Les identifiants de surface (`TriangleMesh::areas`) suivent le sol jusqu'aux
polygones. `NULL_AREA` rend un triangle solide sans le rendre praticable. Sans
liste, les triangles praticables reçoivent `WALKABLE_AREA`. Quand deux surfaces
se rejoignent à moins d'une hauteur de marche, l'identifiant le plus élevé
l'emporte. Il sert donc aussi de priorité.

## Requêtes

`NavMeshQuery::new(&nav, max_nodes)` indexe les polygones sur une grille et
répond aux requêtes suivantes. `max_nodes` borne le nombre de polygones visités
par une recherche.

- `find_nearest_polygon` et `query_polygons` cherchent dans une boîte autour
  d'un point. `closest_point_on_polygon` et `polygon_height` utilisent le
  maillage de détail.
- `find_path` lance un A* sur l'adjacence des polygones, avec la distance
  entre milieux d'arêtes multipliée par le coût de la surface traversée. Si le
  but est hors d'atteinte ou si le budget de nœuds est épuisé, le couloir
  s'arrête au polygone exploré le plus proche du but. `complete` et
  `out_of_nodes` le signalent. La même recherche peut s'étaler sur plusieurs
  images : `begin_path` la prépare, `continue_path` ferme au plus un nombre
  donné de polygones par appel, et `finish_path` rend le couloir, identique à
  celui de `find_path`. La recherche garde son état et une copie du filtre ;
  continuée sur un autre maillage, elle s'arrête avec ce qu'elle a.
- `find_straight_path` tend un fil à travers les arêtes partagées du couloir
  (entonnoir). Il rend les coins de départ, de virage et d'arrivée avec leur
  polygone.
- `raycast` suit un segment de polygone en polygone. Il rend la fraction
  parcourue avant le mur, la normale du mur et les polygones traversés.
- `move_along_surface` déplace un point vers une cible sans quitter le
  maillage et glisse le long des murs. `find_distance_to_wall` donne le mur le
  plus proche dans un rayon. `find_polygons_around_circle` liste les polygones
  atteignables dans un cercle, du plus proche au plus lointain.
- `find_random_point` tire un point uniformément sur la surface. L'appelant
  fournit le générateur, donc la graine.

`QueryFilter` règle un coût par identifiant de surface et peut exclure des
surfaces. Un coût est au moins 1, pour que l'heuristique de distance reste
admissible. Les égalités sont départagées par indice de polygone, et les
résultats sont reproductibles.

## Groupes

`Crowd::new(query, max_agents)` déplace des personnages sur le maillage. Chaque
agent a un rayon, une hauteur, une vitesse et une accélération maximales, et
l'un des 16 filtres de la foule. `request_move_target` calcule son couloir de
polygones. `Crowd::update(dt)` avance ensuite tous les agents d'un pas :

1. chaque agent retient au plus six voisins dans `collision_query_range` et
   les murs proches, relus quand il s'est assez déplacé ;
2. il calcule les prochains coins du couloir et coupe par un lancer de rayon
   quand le coin suivant est visible ;
3. il vise ces coins, anticipe les virages et ralentit dans les deux derniers
   rayons ;
4. il s'écarte de ses voisins (séparation, atténuée près du but pour ne pas
   l'empêcher d'arriver) ;
5. l'évitement échantillonne des vitesses autour de la vitesse voulue, en
   anneaux affinés, et pénalise celles qui mènent à un contact avec un voisin
   ou un mur dans l'horizon donné ;
6. la vitesse change d'au plus `max_acceleration × dt`, puis quatre passes
   séparent les agents qui se chevauchent ;
7. le déplacement glisse sur le maillage, le couloir suit la position et la
   hauteur se cale sur le maillage de détail.

`Crowd::displace_agent` replace un agent là où un élément extérieur, comme la
physique, l'a laissé : il glisse sur le maillage, garde son but et s'arrête aux
murs. `npc_physics` (extrem_engine) s'en sert, voir `CORPS_RIGIDES.md`.

Un but hors d'atteinte donne l'état `Partial` : l'agent va au bout du couloir
partiel. Avec `set_path_budget(Some(n))`, `request_move_target` met la demande
en file et répond `Waiting`. Chaque `update` consacre alors au plus `n` pas de
recherche aux demandes, de la plus ancienne à la plus récente. Pendant
l'attente, l'agent suit son couloir précédent. Si le couloir trouvé ne passe
plus par son polygone, la recherche repart de sa nouvelle position. Une
nouvelle demande, `reset_move_target` ou `remove_agent` retirent la demande
en attente. `reset_move_target` l'arrête. Les erreurs sont typées : paramètres
invalides, point hors maillage, foule pleine, agent ou filtre inconnu, pas de
temps non fini ou négatif. Le calcul est séquentiel et reproductible.

## Sauts et échelles

`TriangleMesh::links` décrit des liens hors maillage (`OffMeshLink`) : un saut
vers le bas, un fossé à franchir, une échelle. Chaque extrémité se fixe au
polygone le plus proche, dans `radius` à l'horizontale et dans la hauteur de
marche de l'agent à la verticale. Un lien peut servir dans les deux sens. Il
porte un identifiant de surface, pour les coûts et les exclusions du filtre,
et une valeur libre (`user_id`) pour le jeu, par exemple l'animation à jouer.
Les liens fixés sont dans `NavMesh::links`. Leur `PolyRef` suit les polygones,
et le rapport compte les liens fixés et ceux qui n'ont pas trouvé de sol.

La recherche de chemin traverse un lien comme un polygone dont le coût est sa
longueur. Le chemin lissé s'arrête à l'entrée du lien sur un coin
`CornerKind::OffMeshLink`, puis reprend à sa sortie. Dans une foule, l'agent
ralentit jusqu'à l'entrée, passe à l'état `MoveState::OffMesh`, traverse en
ligne droite à sa vitesse maximale, puis reprend son couloir à la sortie.
`Agent::link` donne le lien et la fraction parcourue. Un nouvel ordre pendant
la traversée est planifié depuis la sortie, et un ordre d'arrêt arrête l'agent
à la sortie. Les maillages en tuiles fixent les liens à chaque assemblage, et
`NavGeometry::add_link` les transmet côté moteur.

## Tuiles et obstacles

`TiledNavMesh::build(input, config, settings)` découpe le niveau en tuiles
carrées de `tile_cells` cellules. Chaque tuile voxelise son carré et une
bordure assez large pour l'érosion et les filtres. Elle donne donc le même sol
qu'une construction d'un seul tenant. La bordure est exclue de la partition et
reçoit une région par côté. Les contours s'arrêtent ainsi exactement sur les
côtés de la tuile, avec un sommet à chaque coin. Une région coupée par un côté
n'est jamais retirée comme trop petite. À l'assemblage, chaque côté est
découpé aux sommets de la tuile voisine : les deux tuiles partagent alors
leurs arêtes et deviennent voisines. Le maillage de détail est recalculé pour
les seules tuiles dont un côté a changé.

Chaque tuile garde son sol érodé. `add_obstacle` et `remove_obstacle` posent
ou retirent un cylindre ou une boîte, élargis du rayon de l'agent. Seules les
tuiles dont l'obstacle recouvre le carré refont leur partition et leurs
polygones. `replace_geometry` remplace la géométrie et ne revoxelise que les
tuiles dont la bordure touche la zone modifiée. `update` applique les
changements en attente et assemble un nouveau `NavMesh`. `bounds` réserve à
l'avance la place d'une géométrie ajoutée plus tard.

Une foule survit à la reconstruction : `Crowd::detach` libère le maillage en
gardant agents et filtres, et `DetachedCrowd::attach` replace chaque agent sur
le nouveau maillage puis replanifie son but. Un agent dont le sol a disparu
dans un rayon de quelques rayons est retiré et rendu à l'appelant.

### Sauvegarde

`NavMesh::to_bytes` et `NavMesh::from_bytes` écrivent et relisent un maillage
complet : sommets, polygones, voisins, détail, liens et rapport. Le format est
versionné, en petit-boutiste. La lecture vérifie chaque nombre d'éléments
contre les octets restants, chaque indice et chaque flottant, et refuse tout
octet en trop. Elle renvoie `NavDataError` sans jamais paniquer.

`TiledNavMesh::save` enregistre en plus la grille, les obstacles, les
changements en attente, et pour chaque tuile ses polygones et son détail.
`TiledNavMesh::load(octets, géométrie)` reprend ces tuiles sans voxeliser,
après avoir vérifié que la géométrie fournie a la même empreinte que celle de
la sauvegarde. Une tuile n'est revoxelisée que lorsqu'un obstacle ou une
nouvelle géométrie la touche.

### Chargement par zones

Pour ne garder que les zones proches du joueur, `unload_tile(tx, tz)` retire
une tuile du maillage et libère son sol, ses polygones et son détail. Elle
rend ces données en octets. `load_tile(octets)` les remet en place sans
voxeliser, et `update` assemble le maillage. `tiles_overlapping` liste les
tuiles d'un rectangle, `is_tile_loaded` et `is_up_to_date` donnent l'état.
Une tuile rechargée est reconstruite si la géométrie ou les obstacles posés
sur elle ont changé pendant son absence. C'est aussi le cas si elle avait des
changements en attente au moment du retrait. Une donnée d'une autre grille
est refusée.

Chaque tuile garde le détail de ses polygones non recousus. Une tuile sans
sol, rechargée ou relue, dont un voisin change, insère les nouveaux sommets de
côté dans ce détail, sans revoxeliser.

## Intégration au moteur

`extrem_engine::navigation` relie la navigation aux mondes du moteur :

- `NavGeometry` rassemble les triangles praticables. `add_terrain` prend une
  zone du terrain par carte de hauteur. Les triangles non marqués praticables
  y reçoivent `NULL_AREA` : ils gardent leur volume et bloquent les
  personnages. Les trous ne produisent rien. `add_voxel_terrain` prend les
  blocs maillés d'un terrain voxel, placés à leur origine. Avec le maillage
  par cubes, seuls les modèles solides comptent, comme pour les collisions.
  `add_voxel_mesh` et `add_triangles` acceptent toute autre source.
  `add_scene_meshes` prend chaque `MeshInstance` d'un monde, dans l'ordre des
  entités, placée par sa transformation globale. Les maillages cachés
  comptent : un mur invisible bloque toujours. `NavExclude` écarte un décor,
  et `NavArea` donne une autre surface, par exemple `NULL_AREA` pour un
  maillage qui bloque sans porter. Comme pour tout rebord, une dalle moins
  haute qu'une marche prend la surface du sol en dessous. `add_mesh` place un
  seul maillage et garde ses faces vers le haut sous une symétrie. `build`
  construit le maillage, avec des volumes de zones si besoin.
- `NpcMovers` fait marcher les personnages pilotés par
  `npc::routine::Routine`. Chaque activité a un lieu. `follow` transforme
  `Order::Approach` en chemin et replanifie si l’activité ou les coordonnées
  du lieu enregistré changent. Tout autre ordre arrête le personnage.
  `arrived` exige une distance horizontale et un écart de hauteur à l’intérieur
  de leurs seuils respectifs (0,5 m chacun par défaut), afin de ne pas confondre
  deux étages superposés. La scène renvoie cette observation à la routine.
- `mesh_debug_lines` et `crowd_debug_lines` produisent les segments de
  débogage : arêtes partagées, bords, arcs des liens hors maillage, chemin
  restant et vitesse de chaque personnage. `NavDebugKind::color` donne leur
  couleur.

## Contrats

- **Entrées refusées avant allocation :** configuration non finie ou hors
  bornes, indices incomplets ou hors limites, sommet non fini, nombre
  d'identifiants de surface différent du nombre de triangles. La grille est
  bornée par `MAX_GRID_COLUMNS` et par l'amplitude verticale représentable.
- **Reproductibilité :** le calcul est séquentiel et n'utilise que des
  conteneurs ordonnés. Une même entrée et une même configuration donnent le
  même maillage dans un même environnement.
- **Rapport :** `NavMesh::report` donne la taille de la grille, le nombre
  d'intervalles pleins et praticables, de régions, de contours, de trous
  rattachés et de polygones. Il compte aussi les trous non rattachés et les
  triangulations incomplètes. Les tests exigent zéro pour ces deux compteurs.
- **Précision :** la hauteur des sommets est celle du sol voxelisé, à
  `cell_height` près. Entre les échantillons, le relief peut s'écarter un peu
  plus que `detail_sample_max_error` des triangles de détail. Un sous-maillage
  compte au plus 127 sommets et 255 triangles. Le tracé peut couper un angle arrondi par le rayon d'au
  plus `max_simplification_error` cellules.
- **Volumes fermés :** la géométrie est traitée comme des surfaces. Le plancher
  intérieur d'une boîte fermée assez haute est donc praticable. Un
  `min_region_area` adapté l'écarte s'il est petit. Sinon, il faut marquer ses
  triangles `NULL_AREA`.

## Vérification

```sh
cargo test --locked -p extrem_nav
cargo run --locked -p extrem_nav --example navmesh_courtyard
cargo run --locked -p extrem_nav --example crowd_crossing
```

Les scénarios s'exécutent une fois par partition. Ils construisent des scènes
à partir de quads et de boîtes. Ils vérifient
la surface d'un sol plat, le dégagement autour d'un pilier, le refus d'une
rampe trop raide et le blocage d'un sol sous une dalle trop basse. Ils
contrôlent aussi les deux étages sous une dalle haute, le seuil de marche,
l'escalier menant à une terrasse et les surfaces nulles ou personnalisées. Une
série de 24 scènes encombrées de boîtes aléatoires, avec graine fixe, vérifie
que chaque polygone est convexe. Elle vérifie aussi que l'adjacence est
symétrique et qu'aucun contour n'est perdu. Des tests dédiés couvrent le
rattachement du trou autour d'un pilier, la fusion des régions, l'ordre des
volumes, le filtre médian et le refus des volumes dégénérés. Sur une colline
de 1,5 m, l'écart maximal mesuré entre `height_at` et la surface exacte passe
de 1,4 m avec les seuls polygones à 0,26 m avec le détail. Le test vérifie
aussi que les triangles de détail couvrent exactement chaque polygone.

Les tests de requêtes couvrent la ligne droite en terrain libre, le
contournement d'un mur par son extrémité (longueur attendue à 2,5 m près), le
lancer de rayon arrêté au mur avec sa normale et le glissement le long d'un
mur. Ils couvrent aussi la distance au mur, le détour imposé par un coût ou
une exclusion de surface, le couloir partiel vers un but inaccessible, le
budget de nœuds, l'escalier vers une terrasse et l'uniformité des points
aléatoires. Sur 12 scènes encombrées, chaque chemin lissé est échantillonné
tous les 10 cm. Il reste sur le maillage et n'est jamais plus long que la
ligne des milieux d'arêtes. L'exemple décrit une cour avec
escalier, passerelle, rampe infranchissable et caisses, et compare les trois
partitions.

Les tests de groupes vérifient qu'un agent contourne un mur sans quitter le
maillage ni dépasser sa vitesse et son accélération. Deux agents qui se
croisent dans un couloir arrivent tous deux avec l'évitement et restent à au
moins 95 % de deux rayons l'un de l'autre. Seize agents rejoignent un même but en se chevauchant de moins de
25 cm. Deux files de six agents échangent leurs places et chacun s'arrête à
moins de 30 cm de son but. Les tests couvrent aussi la reproductibilité des
trajectoires, le but inaccessible et les erreurs. Dans l'exemple
`crowd_crossing`, deux groupes de huit traversent une place autour d'une
fontaine : les seize arrivent en 17,7 s et deux agents ne passent jamais à
moins de 0,80 m, soit deux rayons.

Côté moteur, un terrain par carte de hauteur en pente donne une traversée de
40 m mesurée à 0,5 m près, et une hauteur de maillage à moins de 0,3 m du
terrain. Une bande non praticable ouverte à une extrémité impose un détour de
plus de 80 m. Un terrain voxel plat donne un sol praticable à la bonne hauteur.
Une routine envoie un personnage vers son activité, reçoit l'arrivée et
termine l'activité.

Les tests de tuiles comparent, sur 4 cours encombrées et pour les trois
partitions, un maillage en tuiles de 8 m à une construction d'un seul tenant.
La surface diffère de moins de 1 %, les chemins existent dans les mêmes cas et
celui des tuiles n'est jamais plus long de 5 %. Un rayon traverse en diagonale
huit côtés de tuiles sans rencontrer de mur. Un pilier posé dans un couloir
ne reconstruit que sa tuile et allonge le chemin. Un mur le ferme, et le
retrait des deux obstacles rend le chemin d'origine. Un mur ajouté à la
géométrie ne revoxelise que la colonne de tuiles concernée. Un agent en marche
contourne un mur posé devant lui, et un agent recouvert par une caisse est
retiré.

Sur une terrasse de 3 m, les tests de liens vérifient qu'aucun chemin ne
monte sans lien. Avec un saut à sens unique et une échelle à double sens, la
montée passe par l'échelle. Le chemin lissé marque l'entrée et la sortie du
lien. La descente prend le saut, puis l'échelle quand le saut est exclu, et
plus rien quand les deux le sont. Un agent grimpe l'échelle et arrive sur la
terrasse. Un ordre d'arrêt pendant un saut l'arrête à la sortie. Les tests
couvrent aussi les liens sans sol, les liens invalides et les tuiles. Côté
moteur, un personnage passe d'un sol à un autre par un lien. Les segments de
débogage comptent chaque arête partagée une fois, chaque bord, huit segments
par lien, ainsi que le chemin et la vitesse d'un personnage en marche.

Les tests de sauvegarde relisent un maillage à l'identique, octet pour octet,
avec le même chemin. Ils refusent une sauvegarde tronquée, d'une autre
version, avec un octet en trop ou faite pour une autre géométrie. Toutes les
troncatures et des centaines d'octets altérés sont lus sans panique. Des
tuiles rechargées donnent le même maillage que l'original.

Côté moteur, une cour faite de cubes de la scène impose le détour attendu
autour d'un mur. Une caisse cachée bloque toujours, une dalle `NULL_AREA` ne
porte personne, une dalle de boue garde sa surface 5, et un décor `NavExclude`
ou une entité sans transformation est ignoré. Un sol symétrisé reste
praticable.

La recherche étalée, par pas de trois polygones, rend exactement le couloir de
`find_path` pour 36 trajets dans un labyrinthe. Une foule avec un budget de
huit pas par mise à jour sert six demandes sur plus de six mises à jour. Les
six agents arrivent. Un agent qui attend son nouveau chemin continue
d'avancer, puis tourne et arrive.

Pour les zones, une cour de 4 × 4 tuiles réduite aux quatre tuiles du départ
ne garde que leurs polygones et ne relie plus le départ à l'arrivée. Toutes les
tuiles rechargées redonnent les mêmes sommets, polygones et chemin, sans
reconstruction. Un pilier posé pendant l'absence d'une tuile la fait
reconstruire seule à son retour. Le résultat est celui d'une construction avec
le pilier. Après une relecture, retirer un obstacle ne reconstruit que sa
tuile. Les voisines recousent leur détail, et les hauteurs restent à 5 cm près
de celles d'une construction sans sauvegarde. Un test vérifie le recousage : chaque
sommet inséré coupe l'arête de bord qui le porte, et la surface ne change pas.

Pour la foule, les voisins sont cherchés dans une grille de cellules de la
taille du plus grand rayon de recherche. Un test compare, pour 400 agents
aléatoires, les voisins de la grille à ceux d'un parcours complet. Aucune mesure de performance n'est
revendiquée.

## Étapes suivantes

1. ~~Partition par bassins de distance et par couches, contours avec trous,
   volumes de zones et filtre médian.~~ Livré.
2. ~~Maillage de détail.~~ Livré.
3. ~~Requêtes.~~ Livré, avec la recherche étalée sur plusieurs images.
4. ~~Groupes de personnages et liens hors maillage.~~ Livré, avec la
   recherche de voisins par grille et le budget de recherche.
5. ~~Tuiles et obstacles dynamiques.~~ Livré, avec la sauvegarde des tuiles
   et le chargement par zones.
6. ~~Intégration au moteur et au Studio.~~ Livré : terrains par carte de
   hauteur et voxel, maillages de la scène, branchement de `npc::routine` et
   affichage de débogage.

### Diagnostic dans Studio

Placez un PNJ et son objectif sur du sol praticable, lancez **F5**, puis
activez **Navigation PNJ**. La vue d’ensemble est accessible avec **V**.
Le vert représente les arêtes internes du maillage réellement utilisé, l’orange
ses frontières (dont les bords autour des obstacles), le violet les sauts et
échelles, et le bleu le trajet initial puis le chemin restant de chaque PNJ.
Un trait blanc montre sa vitesse. Cette vue ne modifie ni la scène ni la
simulation.

### Faire patrouiller un PNJ

1. Placez les PNJ sur un sol accessible et attribuez-leur le rôle PNJ.
2. Placez deux repères au sol. Dans **Personnages**, attribuez au premier
   **Définir la sélection comme objectif PNJ**, et au second **Définir le
   retour de patrouille**. Les deux rôles et les positions sont enregistrés
   avec la scène ; le second repère n'est pas un obstacle.
3. Lancez **Jouer (F5)** : chaque PNJ se dirige vers l'objectif, puis alterne
   entre les deux repères. Sans retour de patrouille, le comportement
   antérieur vers l'objectif est conservé. La superposition Navigation PNJ
   affiche également les chemins initiaux entre les deux repères.

Cette première version gère une patrouille commune de deux points, avec au
minimum un mètre entre leurs projections sur le sol et un chemin possible
dans les deux sens. Pas encore de listes de points distinctes par PNJ ni de
temps d'arrêt personnalisables.
