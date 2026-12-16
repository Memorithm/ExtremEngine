# Terrain par régions

Le crate `extrem_terrain` décrit un terrain en champ de hauteurs, découpé en
régions carrées allouées seulement là où le monde a du terrain. Les autres
crates le consomment sans dupliquer ses données :

| Besoin | Point d'entrée |
|--------|----------------|
| Requêtes de jeu | `Terrain::height_at`, `normal_at`, `control_at`, `raycast` |
| Rendu | `Terrain::select_patches`, `build_patch_mesh`, puis `extrem_engine::TerrainRenderer` |
| Collisions | `Terrain::region_heightfield`, puis `extrem_engine::TerrainColliders` |
| Navigation | `Terrain::extract_geometry` avec `GeometryFilter::NavigableOnly` |
| Édition | `Terrain::apply_brush`, `extrem_editor::TerrainEditor` |
| Végétation et objets | `Instancer`, puis `extrem_engine::InstanceRenderer` |
| Persistance | `Terrain::to_bytes` / `from_bytes`, `Region::to_bytes` / `from_bytes`, `TerrainDocument` |
| Cartes de hauteur | `HeightImage::from_pgm` / `from_r16` / `from_r32`, `Terrain::export_heights` |

## Données

Un texel de carte correspond à un sommet. Chaque sommet porte une hauteur
`f32`, un mot de contrôle `u32` (texture de base, texture superposée, mélange,
variation d'UV, trou, navigable, texturage automatique) et une couleur RGBA8.
Toutes les fonctions publiques prennent des coordonnées monde absolues.

Chaque quad est coupé selon la diagonale `(0, 0) → (1, 1)`. Cette
triangulation est la même pour les requêtes, la géométrie de navigation, le
maillage de rendu à pleine résolution et les grilles de collision : un agent,
un corps rigide et l'image voient la même surface.

Un trou est un drapeau de sommet qui retire le quad dont ce sommet est le coin
`(0, 0)`.

## Rendu

Chaque région commence par un patch grossier. Les patches proches de la caméra
sont divisés en quatre, avec un pas de sommets deux fois plus petit, sous un
budget de patches. Les maillages portent des normales lissées, des couleurs
issues de la palette de couches et des jupes (bandes verticales sous les bords)
qui masquent les fissures entre niveaux de détail.

`TerrainRenderer` maintient une entité `MeshInstance` par patch sélectionné :
le terrain passe donc par l'extraction de maillages et le pipeline GPU
existants (éclairage, matériaux, ombres, chaîne HDR). Un patch n'est
reconstruit que si la sélection change ou si une modification atteint les
sommets qu'il lit (y compris la marge d'un pas pour les normales).

Le terrain tient pour cela un journal borné des rectangles de sommets modifiés
(`Terrain::revision`, `Terrain::changes_since`). Les modifications successives
d'une même région fusionnent tant que le rectangle obtenu reste petit
(1 024 sommets) ou que le nouveau rectangle couvre déjà l'ancien. Le rendu
compare d'abord les révisions des régions lues, puis, si elles ont changé,
cherche une intersection entre la zone lue par le patch et les rectangles
modifiés depuis sa dernière synchronisation. Si le journal ne remonte plus
assez loin (plus de 1 024 entrées), tous les patches des régions modifiées
sont reconstruits, comme avant.

### Déplacement par carte de hauteurs sur GPU

Ce mode n'est pas implémenté. Il demanderait soit d'étendre la disposition des
instances du shader de maillage partagé, soit d'ajouter une texture de hauteurs
adressée en coordonnées monde aux uniformes de frame. Les deux changent le
contrat du pipeline vérifié par la qualification pixel. Les mesures ci-dessous
montrent que le maillage CPU coûte environ 0,1 ms par patch. Le gain attendu
porte surtout sur les éditions et les déplacements rapides de caméra ; il
justifie une PR dédiée avec sa propre qualification, pas une modification
opportuniste du shader commun.

## Formats

Blob de région `XTRG` (version 1) : en-tête de 20 octets (magie, version,
taille, coordonnée), puis hauteurs, mots de contrôle et couleurs en petit-boutiste,
12 octets par sommet, puis une somme FNV-1a 64 bits. Le blob de terrain `XTRT`
contient la configuration et les blobs de régions préfixés par leur longueur,
avec une somme sur l'ensemble. Le décodage refuse une magie, une version, une
taille, une longueur ou une somme incorrectes, ainsi que des hauteurs non
finies et des régions en double. La somme détecte la corruption, pas une
falsification.

Cartes de hauteur : PGM binaire (`P5`) 8 ou 16 bits, brut 16 bits non signé
petit-boutiste, brut `f32` petit-boutiste. Les échantillons entiers sont
normalisés puis projetés sur l'intervalle de hauteurs fourni. L'export choisit
l'intervalle des données et le renvoie, ce qui permet une réimportation à un pas
de 16 bits près.

## Mesure de performance

```bash
EXTREM_BENCH_REVISION="$(git rev-parse HEAD)" \
  cargo run --release -p extrem_engine --example terrain_bench --locked
```

Monde de 4 × 4 régions de 256 × 256 sommets, caméra au centre, réglages de
niveau de détail par défaut (patches de 32 quads, budget de 192). 3 tours de
chauffe, 21 mesures par cas ; le banc imprime chaque mesure, la médiane et le
p95 au rang le plus proche (avec 21 mesures, le p95 est la 20e valeur triée).
Ce banc mesure le CPU uniquement : il n'inclut ni l'envoi au GPU ni le rendu.

Résultats au commit `cb2815e146270059de37fe15c70b62a657a6a7a1`, `rustc 1.97.0`,
conteneur Linux à 4 cœurs virtuels (Intel Xeon 2,30 GHz), build release :

| Cas | Médiane | p95 |
|-----|---------|-----|
| `select_patches` | 0,73 ms | 0,75 ms |
| `patch_mesh_32_stride1` | 0,098 ms | 0,111 ms |
| `patch_mesh_32_stride4` | 0,108 ms | 0,133 ms |
| `renderer_sync_cold` | 22,8 ms | 25,2 ms |
| `renderer_sync_warm` | 0,76 ms | 0,79 ms |
| `brush_dab_r6` | 0,007 ms | 0,007 ms |
| `renderer_sync_after_dab` | 1,02 ms | 1,14 ms |
| `region_encode_256` (786 460 octets) | 0,97 ms | 1,11 ms |
| `region_decode_256` | 1,01 ms | 1,03 ms |
| `region_heightfield_256` | 2,85 ms | 3,02 ms |

Ces chiffres valent pour cet environnement et ce commit ; ils ne décrivent pas
un matériel de joueur. Après un coup de pinceau de rayon 6 au centre d'un
patch, le banc reconstruit 2 patches sur 160 (ligne `after_dab_rebuilt`). Au
commit `0d9f574ad8869771096fab5a9cf83c31c1460b78`, qui reconstruisait tous
les patches des régions modifiées, `renderer_sync_after_dab` valait 6,6 ms
(médiane) dans un conteneur de même type, lors d'une autre session. Les écarts
de 25 à 35 % sur `select_patches` et `renderer_sync_warm` entre les deux séries
ne sont pas expliqués : ce commit ne touche pas à la sélection et n'ajoute
qu'un appel à `changes_since` par synchronisation ; une comparaison des deux
commits dans une même session reste à faire.
