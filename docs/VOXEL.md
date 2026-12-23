# Terrain voxel (`extrem_voxel`)

Le crate `extrem_voxel` fournit un terrain volumique modifiable pendant le jeu : mondes en cubes ou surfaces lisses, génération procédurale, chargement autour du joueur, édition, lancer de rayons et sauvegarde des blocs modifiés. Il ne dépend que de `extrem_math` et ne contient aucun code `unsafe`.

## Modèle de données

- Un voxel porte deux canaux : un **type** (`u16`, `0` = air) et une **distance signée** (`f32`, négative dans la matière, en unités de voxel).
- `VoxelBuffer` stocke une boîte de voxels. Un canal dont toutes les valeurs sont égales est gardé sous forme d'une valeur unique.
- `VoxelMap` découpe l'espace en blocs de 4 à 64 voxels de côté. Chaque écriture marque sale le bloc concerné et les voisins dont la bordure dépend du voxel modifié.

## Génération

Tout générateur implémente `VoxelGenerator` et doit être pur : mêmes entrées, mêmes voxels, quel que soit l'ordre de demande des blocs. Le bruit est déterministe pour une graine donnée, sur toutes les plateformes.

| Générateur | Usage |
|---|---|
| `FlatGenerator` | sol plat |
| `NoiseHeightmapGenerator` | collines par bruit fractal 2D, couches de matériaux (`Strata`) |
| `Noise3dGenerator` | relief volumique : surplombs, arches, grottes |
| `SphereGenerator` | boule pleine, planètes et scènes de test |
| `FnGenerator` | toute fonction distance `p -> (distance, type)` |

Les distances sont bornées à ±4 voxels. Les blocs entièrement au-dessus ou au-dessous d'un relief en hauteur sont remplis sans échantillonnage.

## Maillage

- **Cubes** (`MesherKind::Blocky`) : chaque type renvoie à un `BlockyModel` de la `BlockyLibrary` (air, cube, ou triangles libres pour dalles et plantes). Les faces entre deux cubes de même classe de transparence sont supprimées. L'occlusion ambiante des coins est inscrite dans la couleur des sommets et le quadrilatère est coupé selon la diagonale la plus claire. Un type inconnu de la bibliothèque est traité comme de l'air.
- **Lisse** (`MesherKind::Smooth`) : un sommet par cellule traversée par la surface, placé à la moyenne des passages par zéro, normale tirée du gradient. Chaque bloc émet seulement les arêtes qui partent de ses propres voxels et calcule les sommets de bordure comme ses voisins : les blocs se raccordent sans fissure. Chaque sommet garde le type de voxel qui l'a produit, pour mélanger les textures dans le shader.

Les maillages sont produits dans le repère local du bloc ; `VoxelTerrain::block_world_origin` donne la translation. Les triangles sont dans le sens trigonométrique vus de l'extérieur.

## Terrain en flux

`VoxelTerrain::update(position_du_joueur)` :

1. décharge les blocs au-delà du rayon de vue plus un bloc de marge, après sauvegarde des blocs modifiés (un bloc dont la sauvegarde échoue reste chargé) ;
2. charge les blocs manquants les plus proches, depuis le flux de sauvegarde puis depuis le générateur ;
3. remaille les blocs sales dont les 26 voisins sont chargés.

Les étapes 2 et 3 sont plafonnées par `max_loads_per_update` et `max_meshes_per_update` ; `TerrainUpdate` liste ce qui a changé et ce qui reste en attente.

## Travail en parallèle

`worker_threads` (`0` = un fil par cœur, `1` = fil appelant) répartit la génération et le maillage d'une mise à jour sur plusieurs fils. Les lectures du flux et l'insertion dans la carte restent sur le fil appelant. L'ordre des résultats ne dépend pas du nombre de fils : un test compare 1 et 4 fils.

## Édition et requêtes

- `VoxelTool` : `sphere`, `aabb` et `set_voxel`, en mode `Add(type)`, `Remove` ou `Paint(type)`. Les voxels de blocs non chargés sont ignorés et comptés.
- `VoxelTool::recording` note chaque changement dans un `EditRecord` : valeur avant la première modification et après la dernière, voxel par voxel. `revert` et `reapply` réécrivent ces valeurs à l'identique (comparaison bit à bit), ce qui sert d'annulation.
- `extrem_editor::VoxelEditor` regroupe les touches de pinceau d'un trait (`begin_stroke`, `dab` ou `dab_ray`, `end_stroke`) en une seule entrée d'historique, bornée en nombre de traits et en mémoire. `dab_ray` ajoute devant la surface touchée et creuse ou peint derrière : sur les cubes, le voxel vide traversé ou le voxel touché ; sur le lisse, l'échantillon arrondi à trois quarts de voxel du point de surface le long de la normale, vide ou plein selon le sens. L'annulation ne réécrit que les blocs chargés et compte les autres.
- `VoxelTerrain::raycast` : parcours voxel par voxel pour les cubes, marche sur le champ de distance puis dichotomie pour le lisse.
- `VoxelTerrain::is_solid` et `VoxelTerrain::collect_triangles` exposent la solidité et des triangles en unités du monde sans notion de voxel, pour la construction du maillage de navigation ou des collisions.

## Niveaux de détail

`VoxelLodTerrain` gère plusieurs niveaux. Au niveau `l`, un bloc garde le même nombre de voxels mais chaque voxel couvre `2^l` voxels du niveau 0. Autour du joueur, un octree part du niveau le plus grossier : un nœud se divise en huit tant que le joueur est plus proche que `split_ratio` fois sa taille. Les feuilles couvrent l'espace sans trou ni chevauchement (testé) et chacune est maillée à son niveau.

- Raccords : près d'un changement de niveau, chaque cellule appartient à la feuille qui contient son centre et elle est évaluée au niveau de cette feuille. Une seule fonction distance sert à tout le monde : un point du réseau prend la valeur de la feuille la plus grossière qui le touche, interpolée dans son niveau. Une arête n'est maillée que par le niveau le plus fin qui la borde, et les sommets de bord sont calculés de façon identique des deux côtés. Les niveaux se raccordent sans fente ni recouvrement : des tests vérifient qu'aucune arête ouverte ne reste à l'intérieur du terrain, sur sol plat et sur relief. Une cellule grossière qui ne voit pas un détail plus fin qu'elle n'a pas de sommet, et le polygone qui en dépend est omis. Cela peut laisser un trou plus petit qu'un voxel grossier autour de détails plus fins que l'échantillonnage grossier.
- Transitions : quand une zone change de niveau, les anciens maillages restent visibles jusqu'à ce que toutes les feuilles qui les remplacent soient maillées.
- Édition : `edit_sphere` et `edit_box` modifient le niveau 0, puis recopient un voxel sur deux vers les niveaux grossiers chargés. Chaque niveau modifié est sauvegardé.
- Requêtes : `is_solid`, `raycast` et `collect_triangles(.., max_lod = 0)` utilisent les données du niveau 0 près du joueur, pour la navigation et les collisions.

Le mode cubes accepte plusieurs niveaux, sans traitement particulier des raccords.

## Collisions et objets posés

- `VoxelMesh::collision_triangles` donne les positions et triangles d'un bloc, filtrés par type de voxel (modèles `collidable` en mode cubes).
- `extrem_engine::voxel_physics::VoxelColliders` garde un corps statique `extrem_physics::rigid` par bloc maillé, placé à l'origine du bloc. Après chaque mise à jour, `sync` (ou `sync_lod`, niveau 0 seulement) remplace la forme des blocs remaillés en gardant leur poignée, ce qui réveille les corps posés dessus. Il supprime aussi les corps des blocs vidés ou déchargés.
- `instancer::scatter` répartit des objets (herbe, rochers, arbres) sur le maillage d'un bloc selon une `InstanceRule` : densité par unité de surface, pente minimale, types de voxels acceptés, échelle et décalage le long de la normale. Le hasard ne vient que de la position du bloc, de l'indice du triangle et de la graine. Après une édition, les objets restent les mêmes là où la surface n'a pas changé, et un objet ne flotte jamais au-dessus d'un trou creusé.

## Affichage

`extrem_engine::voxel_render::voxel_mesh_data` convertit le maillage d'un bloc en `MeshData` validé : la couleur de chaque sommet est l'occlusion ambiante multipliée par une palette par type de voxel, et les normales du mailleur sont conservées. `VoxelRenderSync` garde une entité par bloc visible (`Transform` à l'origine du bloc et `MeshInstance`). Il suit `TerrainUpdate` ou `LodUpdate`, si bien que le terrain passe par le même rendu éclairé que les autres maillages du moteur.

### Matériaux PBR

`extrem_engine::voxel_material` affiche le terrain avec les matériaux PBR (`GltfMaterial`) du rendu importé. `VoxelMaterials` choisit le matériau de chaque triangle : d'abord celui de la surface du maillage (matériaux par face des modèles blocky), puis celui du type de voxel du triangle (le type porté par au moins deux de ses sommets), sinon le matériau par défaut. Pour un terrain lisse, seuls les types comptent : la surface 0 du mailleur lisse ne doit pas recevoir de matériau de surface.

`voxel_material_draws` découpe le maillage d'un bloc en une géométrie texturée par matériau. Les coordonnées de texture sont projetées depuis la position monde selon l'axe le plus proche de la normale du triangle, divisées par `tile_size`. La texture se répète donc sans couture d'un bloc à l'autre, et les sommets partagés par des triangles projetés sur des axes différents sont dupliqués. Seule la position de l'origine du bloc dans une période de texture est conservée, ce qui garde des coordonnées petites loin de l'origine du monde. Les tangentes sont calculées pour les cartes de normales. `VoxelMaterialSync` garde les tracés de chaque bloc visible à jour (`TerrainUpdate` ou `LodUpdate`) et `draws()` renvoie la liste complète, dans un ordre de blocs stable, pour `MeshRenderer::set_imported_draws`.

Fondu : quand les sommets d'un triangle portent des types dont les matériaux diffèrent (terrain lisse), le triangle garde son matériau et chaque autre matériau est posé par-dessus en copie mélangée (`AlphaMode::Blend`), avec une couleur de sommet dont l'alpha vaut 1 aux sommets de ce matériau et 0 ailleurs. Le shader interpole ce poids, si bien que les matériaux se fondent l'un dans l'autre au lieu de se toucher par une arête franche. `FadeLayers` garde une seule copie mélangée par matériau pour tous les blocs (`VoxelMaterialSync` s'en charge). `blend: false` rend la frontière franche. Les couleurs de sommet transmettent aussi l'occlusion ambiante calculée par le mailleur blocky.

Limites : les couches de fondu passent dans la passe transparente, donc ni dans le G-buffer ni dans les ombres ; le fondu s'étend sur un triangle, soit environ un voxel ; une couche issue d'un matériau opaque ignore l'alpha de son facteur mais pas celui de sa texture de couleur, qui doit donc être opaque ; là où trois matériaux se rencontrent dans un même triangle, les deux couches se superposent dans l'ordre de tri des tracés et le mélange n'est pas exactement pondéré, ce qui peut laisser une légère marque à ces jonctions ; le rendu importé accepte au plus `MAX_IMPORTED_DRAWS` tracés.

## Persistance

`VoxelStream` abstrait le stockage, bloc par bloc et niveau par niveau. `MemoryStream` garde les blocs encodés en mémoire. `FileStream` écrit un fichier par bloc, `<racine>/lod<l>/<x>_<y>_<z>.exvb`. Il écrit d'abord un fichier temporaire puis le renomme, pour qu'un arrêt brutal ne laisse jamais un bloc à moitié écrit. Il refuse les fichiers de plus de 16 Mio. Le format binaire (`EXVB`, version 1) code chaque canal en valeur unique ou en plages. Le décodage refuse toute troncature, octet en trop, taille hors limites, plage incohérente ou distance non finie.

## Étapes suivantes

1. Studio : pinceau lisse et glisser pour poser plusieurs cubes en un geste ; l'outil en cubes de l'atelier annule déjà chaque clic dans l'historique de la scène.
2. Projection sur trois axes pondérée pour les pentes du terrain lisse, et fondu plus large qu'un voxel.

## Vérification

```sh
cargo test --locked -p extrem_voxel
cargo test --locked -p extrem_engine --lib voxel_
cargo test --locked -p extrem_editor --lib voxel
```
