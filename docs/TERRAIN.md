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

### Déplacement par carte de hauteurs sur GPU (opt-in)

`extrem_engine::TerrainHeightmap` produit une `extrem_gpu::HeightmapLayer` à
passer à `MeshRenderer::set_heightmap`. Chaque région devient une tuile GPU :
texture de hauteurs `R32Float` avec une marge (apron) égale au plus grand pas
des patches, couleurs déjà ombrées par la palette (`Rgba8UnormSrgb`) et masque
de trous (`R8Uint`). Les patches ne sont plus maillés sur le CPU : quand la
couche change, une passe de calcul écrit leurs sommets et indices (quads,
diagonale du coin minimal au coin maximal, jupes dans l'ordre du maillage CPU)
dans un tampon au format des maillages ordinaires. Les normales sont des
différences centrales au pas du patch et la couleur est celle de l'échantillon,
comme dans le maillage CPU. Comme lui, tout quad dessiné qui contient un trou
ou à qui il manque un coin, au pas du patch, devient un triangle dégénéré : le
masque de trous porte une chaîne de mips où chaque niveau marque les blocs
alignés de 2^k quads contenant un quad ouvert. Une tuile est reconstruite si la
marge requise change (patches plus petits, donc pas plus grossiers).

Le mode est strictement opt-in : aucun pipeline ni ressource n'est créé tant
qu'une couche avec des patches n'a pas été fournie, et les passes existantes ne
changent pas. Le tampon étendu est dessiné comme une instance de plus, avec
le pipeline déjà lié, dans toutes les passes de maillage : vue principale,
reflet, vue immergée, prépasse géométrique, cartes d'ombre du soleil (cascades
comprises) et des projecteurs. Avec un matériau (`HeightmapLayer::material`,
`TerrainHeightmap::material`), le terrain est éclairé exactement comme une
instance portant ce matériau : ombres du soleil portées et reçues, éclairage
par image et lumières locales en grappes. Sans matériau, il suit le modèle des
maillages sans matériau (couleurs de sommet, pas d'ombre du soleil). Le
cadrage des ombres inclut la boîte englobante du terrain. On dessine un terrain
par `TerrainRenderer` ou par la carte des hauteurs, pas les deux.

Qualification (`cargo run -p extrem_gpu --example heightmap_qualification`,
lancée par le workflow de qualification pixel) :

- images, profondeur et plans de la prépasse identiques bit à bit entre un
  rendu qui n'a jamais utilisé le mode et un rendu où une couche a été fournie
  puis retirée ;
- profondeur identique à celle du même terrain maillé indépendamment sur le
  CPU et dessiné par le chemin de maillage (pas mixtes, jupes et trous) ;
- couleur de base, normales et mouvement nul à caméra fixe dans la prépasse ;
- éclairage complet (matériau, ombres en cascades, lumière ponctuelle en
  grappes) : image à 1/255 près du maillage CPU portant le même matériau,
  ombre d'un bloc reçue sur le même nombre de pixels (263 contre 263) et
  terrain éclairé par la lumière locale.

Côté CPU, une tuile n'est touchée que si une modification atteint ses
échantillons (région, bord lointain et marge), grâce au journal des
rectangles. Elle est alors mise à jour sur place : seuls les échantillons
modifiés, plus une marge d'un échantillon lue par les normales et les coins,
sont recalculés, et la tuile est marquée sale sur ce rectangle par rapport à
sa version précédente (`HeightmapTile::with_identity`, `with_dirty`). Le GPU
envoie alors ce rectangle de hauteurs et de couleurs et le masque de trous en
entier ; s'il ne détient plus la version de base, il renvoie la tuile entière.
La qualification compare image par image une mise à jour partielle et un envoi
complet.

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

Résultats au commit `15dbf571e48c0a38a1679b1a5f5a60484992a101`, `rustc 1.97.0`,
conteneur Linux à 4 cœurs virtuels (Intel Xeon 2,30 GHz), build release :

| Cas | Médiane | p95 |
|-----|---------|-----|
| `select_patches` | 0,73 ms | 0,77 ms |
| `patch_mesh_32_stride1` | 0,088 ms | 0,098 ms |
| `patch_mesh_32_stride4` | 0,100 ms | 0,112 ms |
| `renderer_sync_cold` | 26,1 ms | 27,2 ms |
| `renderer_sync_warm` | 0,85 ms | 0,89 ms |
| `brush_dab_r6` | 0,008 ms | 0,009 ms |
| `renderer_sync_after_dab` | 1,15 ms | 1,21 ms |
| `heightmap_layer_cold` (16 tuiles) | 65,1 ms | 66,2 ms |
| `heightmap_layer_warm` | 0,73 ms | 0,97 ms |
| `heightmap_layer_after_dab` (4 tuiles mises à jour) | 1,24 ms | 1,32 ms |
| `region_encode_256` (786 460 octets) | 1,12 ms | 1,15 ms |
| `region_decode_256` | 1,22 ms | 1,26 ms |
| `region_heightfield_256` | 3,26 ms | 3,31 ms |

Ces chiffres valent pour cet environnement et ce commit ; ils ne décrivent pas
un matériel de joueur. Les cas `heightmap_layer_*` mesurent seulement la
construction des tuiles et des listes de patches sur le CPU, pas l'envoi des
textures, l'expansion des patches par la passe de calcul ni le dessin ; ces
coûts GPU ne sont pas mesurés ici (pas de GPU dans cet environnement, le
rendu logiciel n'est pas représentatif). Au commit `a59141ee1e74b5580934737e6687010fb854b5af`,
qui reconstruisait les tuiles entières, `heightmap_layer_after_dab` valait
18,0 ms (médiane, autre session). Après un coup de pinceau de rayon 6 au centre d'un
patch, le banc reconstruit 2 patches sur 160 (ligne `after_dab_rebuilt`). Au
commit `0d9f574ad8869771096fab5a9cf83c31c1460b78`, qui reconstruisait tous
les patches des régions modifiées, `renderer_sync_after_dab` valait 6,6 ms
(médiane) dans un conteneur de même type, lors d'une autre session. Les
chemins inchangés (`select_patches`, encodage) varient de 10 à 40 % d'une
session à l'autre dans ce conteneur partagé ; seules des séries mesurées dans
une même session se comparent.
