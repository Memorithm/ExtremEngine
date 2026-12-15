# Navigation des personnages

`extrem_nav` construit, pour un profil de personnage, le maillage des sols
sur lesquels il peut marcher. Le décideur des personnages
([NPC_RUNTIME.md](NPC_RUNTIME.md)) choisit une destination ; la navigation
fournira le chemin puis le déplacement. Ce premier lot couvre la génération du
maillage. La recherche de chemin et le pilotage de groupes viendront ensuite.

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
moteur. Le calcul se déroule en six étapes :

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
4. **Régions.** Un balayage partage le sol en régions d'un seul tenant et sans
   trou. Les groupes de régions reliées plus petits que `min_region_area`
   cellules sont supprimés.
5. **Contours.** Le contour de chaque région suit les arêtes des cellules puis
   se simplifie. Un mur ne s'écarte pas de plus de
   `max_simplification_error` cellules des voxels. Aucun segment de mur ne
   dépasse `max_edge_length`. Les frontières entre régions restent identiques
   des deux côtés.
6. **Polygones.** Chaque contour est triangulé par découpe d'oreilles. Les
   triangles fusionnent ensuite en polygones convexes d'au plus
   `max_verts_per_polygon` sommets. Chaque arête indique le polygone voisin.

Les identifiants de surface (`TriangleMesh::areas`) suivent le sol jusqu'aux
polygones. `NULL_AREA` rend un triangle solide sans le rendre praticable. Sans
liste, les triangles praticables reçoivent `WALKABLE_AREA`.

## Contrats

- **Entrées refusées avant allocation :** configuration non finie ou hors
  bornes, indices incomplets ou hors limites, sommet non fini, nombre
  d'identifiants de surface différent du nombre de triangles. La grille est
  bornée par `MAX_GRID_COLUMNS` et par l'amplitude verticale représentable.
- **Reproductibilité :** le calcul est séquentiel et n'utilise que des
  conteneurs ordonnés. Une même entrée et une même configuration donnent le
  même maillage dans un même environnement.
- **Rapport :** `NavMesh::report` donne la taille de la grille, le nombre
  d'intervalles pleins et praticables, de régions, de contours et de polygones.
  Il compte aussi les contours écartés et les triangulations incomplètes. Les
  tests exigent zéro pour ces deux compteurs.
- **Précision :** la hauteur des sommets est celle du sol voxelisé, à
  `cell_height` près. Le tracé peut couper un angle arrondi par le rayon d'au
  plus `max_simplification_error` cellules.
- **Volumes fermés :** la géométrie est traitée comme des surfaces. Le plancher
  intérieur d'une boîte fermée assez haute est donc praticable. Un
  `min_region_area` adapté l'écarte s'il est petit. Sinon, il faut marquer ses
  triangles `NULL_AREA`.

## Vérification

```sh
cargo test --locked -p extrem_nav
cargo run --locked -p extrem_nav --example navmesh_courtyard
```

Les tests construisent des scènes à partir de quads et de boîtes. Ils vérifient
la surface d'un sol plat, le dégagement autour d'un pilier, le refus d'une
rampe trop raide et le blocage d'un sol sous une dalle trop basse. Ils
contrôlent aussi les deux étages sous une dalle haute, le seuil de marche,
l'escalier menant à une terrasse et les surfaces nulles ou personnalisées. Une
série de 24 scènes encombrées de boîtes aléatoires, avec graine fixe, vérifie
que chaque polygone est convexe. Elle vérifie aussi que l'adjacence est
symétrique et qu'aucun contour n'est perdu. L'exemple décrit une cour avec
escalier, passerelle, rampe infranchissable et caisses. Aucune mesure de
performance n'est revendiquée.

## Étapes suivantes

1. **Partition par bassins de distance et par couches**, au choix avec le
   balayage actuel. Les régions sont plus compactes et les contours avec trous
   sont pris en charge. Volumes convexes pour marquer des zones (eau, herbe,
   interdit).
2. **Maillage de détail** : hauteurs échantillonnées à l'intérieur des
   polygones, pour suivre le relief à `detail_sample_error` près.
3. **Requêtes** : polygone le plus proche, recherche de chemin A* sur les
   polygones avec coûts par surface et filtres d'inclusion ou d'exclusion,
   lissage par entonnoir, lancer de rayon sur le maillage, déplacement
   contraint le long de la surface et points aléatoires.
4. **Groupes de personnages** : couloir de chemin mis à jour en continu,
   évitement local par vitesses, séparation et arrivée, et liens hors maillage
   (sauts, échelles).
5. **Tuiles et obstacles dynamiques** : maillage découpé en tuiles
   reconstruites séparément, obstacles cylindriques ou boîtes ajoutés en cours
   de partie et sérialisation.
6. **Intégration au moteur et au Studio** : génération depuis les maillages de
   la scène, affichage de débogage, puis branchement de `npc::routine` sur les
   déplacements réels.
