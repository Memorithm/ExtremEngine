# Ombres de production

Chantier 7 de [RENDU_PHOTOREALISTE.md](RENDU_PHOTOREALISTE.md). Tout est
optionnel : sans appel à `MeshRenderer::set_shadow_cascades`, la carte d'ombre
du soleil ajustée à la scène reste la seule source d'ombre et les images sont
identiques octet pour octet à celles d'avant le chantier.

## Cascades du soleil

`MeshRenderer::set_shadow_cascades(Some(ShadowCascades { .. }))` active de une
à quatre cascades. Elles ne s'appliquent que lorsque les cartes de surface
activent les ombres (`set_surface_maps(.., true)`) et que l'image fournit des
matériaux, comme la carte ajustée.

| Champ | Rôle | Défaut |
| --- | --- | --- |
| `count` | cascades, 1 à 4 | 4 |
| `resolution` | côté d'une couche, 256 à 4096 texels, pair | 2048 |
| `distance` | profondeur de vue couverte, en mètres | 120 |
| `split_balance` | 0 découpage uniforme, 1 logarithmique | 0,75 |
| `blend` | fraction de chaque cascade fondue dans la suivante | 0,12 |
| `light_radius` | rayon angulaire de la lumière, en radians | 0,00465 (soleil) |
| `penumbra_reach` | distance maximale d'un bloqueur pour la pénombre, en mètres | 6 |
| `contact` | ombres de contact écran, optionnelles | activées |

Stabilité :

- chaque tranche du frustum est englobée dans une sphère dont le rayon ne
  dépend que de la forme de la tranche (quantifié au 1/64 m) : tourner la
  caméra ne change jamais la taille d'une cascade ;
- le centre de la sphère est aligné sur la grille des texels dans le repère
  de la lumière : déplacer la caméra décale la cascade d'un nombre entier de
  texels, donc chaque texel couvre toujours la même surface du monde ;
- la plage de profondeur couvre tous les projeteurs de la scène, y compris
  hors champ, et ne dépend pas de la caméra.

Le fragment choisit sa cascade par profondeur de vue et fond la fin de chaque
cascade dans la suivante ; au-delà de la dernière, la carte ajustée prend le
relais. La carte ajustée est toujours rendue : elle alimente aussi le rebond
diffus et les rayons de lumière.

## Pénombre variable

Une recherche de bloqueurs (16 échantillons, disque tourné par pixel) donne
la profondeur moyenne des bloqueurs. La largeur de pénombre vaut
`2 · tan(light_radius) · distance au bloqueur`, puis un filtre à comparaison
matérielle de 16 échantillons de ce rayon (1 à 24 texels) adoucit le bord.
Le biais suit la taille du texel et la pente de la surface.

## Ombres de contact écran

Avec `contact: Some(ContactShadows { length, thickness, steps })` et le
G-buffer actif (`set_geometry_buffers(true)`), la profondeur de la prépasse est
copiée dans un tampon, puis chaque fragment de la caméra principale avance un
court rayon vers le soleil. Une surface rencontrée devant le rayon, à moins de
`thickness` mètres, l'occulte. Sans prépasse, le réglage est conservé mais
sans effet. Les caméras de réflexion et sous l'eau ne les utilisent pas.

## Atlas des lumières locales

`ShadowAtlas` planifie une texture d'ombre carrée partagée par les spots
(une tuile) et les lumières ponctuelles (six tuiles, une par face de cube).
La taille de tuile suit l'importance écran de la lumière (puissance de deux
entre `min_tile` et `max_tile`) ; une lumière garde ses tuiles tant que sa
taille demandée ne change pas ; quand l'atlas est plein, les lumières les
moins importantes reçoivent des tuiles plus petites, puis aucune. Chaque vue
fournit sa matrice monde vers tuile (profondeur dans `[0, 1]`) et un
rectangle UV rentré d'un texel. L'atlas occupe une couche supplémentaire du
tableau de profondeur des cascades ; son rendu et son échantillonnage sont
décrits dans RENDU_LUMIERES.md (section Ombres).

## Surfaces importées

Les modèles glTF importés reçoivent les ombres du soleil (carte ajustée,
cascades, contact) et des lumières locales. Une surface opaque projette aussi
son ombre : les passes d'ombre dessinent sa géométrie comme un maillage
ordinaire. Une surface masquée, fondue ou transmissive ne projette rien.
Contrôle : `cargo run --release -p extrem_gpu --example imported_lighting`
(sol identique au bit que la caisse soit importée ou non).

## Contrat GPU

- Groupe 1, bindings 12 à 15 du shader maillé : uniformes des cascades,
  tableau de profondeur, échantillonneur de comparaison, profondeur de contact
  (tampon de stockage, afin de rester dans la limite de 16 textures
  échantillonnées par étage).
- Groupe 0, binding 15 : matrice du projeteur pour la passe de cascades et
  pour chaque vue de l'atlas des lumières locales.
- Groupe 1, binding 16 : vues de l'atlas des lumières locales.
- Cascades désactivées : couche de 1 texel et uniformes nuls ; le shader
  reprend exactement le chemin de la carte ajustée.

## Preuves

- `cargo test -p extrem_gpu --lib cascades shadow_atlas` : découpage,
  englobement des tranches, taille invariante en rotation, décalage par
  texels entiers, refus des réglages invalides, atlas sans chevauchement,
  stable, dégradation quand il est plein, matrices spot et cube.
- `cargo run -p extrem_gpu --example shadow_cascades [dossier]` :
  désactivation identique octet pour octet, poteau fin résolu sur un sol de
  400 m, pénombre qui s'élargit avec la distance au bloqueur, ombres de
  contact autour d'un petit objet sans effet sur le sol dégagé.
- Les 35 captures `mesh_qualification`, `mesh_scene`, `relay` et
  `studio --headless` restent identiques (hors `studio.versions`, qui affiche
  l'heure).
