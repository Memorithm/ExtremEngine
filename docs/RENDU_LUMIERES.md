# Lumières locales photométriques par grappes

`MeshRenderer::set_local_lights(Some(LocalLights))` ajoute jusqu'à
`MAX_LOCAL_LIGHTS` (1024) lumières locales au soleil directionnel. Sans
lumières (`None` ou liste vide), aucune passe n'est ajoutée et chaque pixel
reste identique octet pour octet.

## Types et unités

| Genre (`LocalLightKind`) | Forme | Grandeur stockée | Depuis le flux Φ (lm) |
| --- | --- | --- | --- |
| `Point` | isotrope | intensité I (cd) | I = Φ / 4π |
| `Spot { axis, inner, outer }` | cône, demi-angles en radians | intensité crête I (cd) | I = Φ / (2π (1 − cos θ_ext)) |
| `Sphere { radius }` | sphère émettrice uniforme | intensité I (cd) | I = Φ / 4π |
| `Rect { right, up, width, height }` | rectangle lambertien à une face, émet vers `right × up` | luminance L (cd/m²) | L = Φ / (π l h) |

La puissance est donnée en lumens (`LightPower::Lumens`) ou directement en
candelas dans la direction de crête (`LightPower::Candela`). La couleur est un
triplet sRGB linéaire (`LightColor::Linear`) ou une température de couleur de
corps noir de 1000 à 15000 K (`LightColor::Kelvin`) ; dans les deux cas elle
est normalisée à une luminance unité, la couleur ne change donc jamais la
puissance photométrique.

L'éclairement reçu est en lux ; la luminance réfléchie (cd/m²) est multipliée
par l'exposition photographique `1 / (1,2 · 2^EV100)`. Avec le ciel physique
actif, l'exposition du ciel est utilisée : soleil, ciel et lampes partagent
la même échelle. Sinon `LocalLights::ev100` la fixe.

Chaque lumière a une portée finie `range` ; l'éclairement est multiplié par la
fenêtre `(1 − (d / range)⁴)²`, qui vaut 1 à courte distance et s'annule à la
portée.

## Ombrage

- Ponctuelle, spot, sphère : loi en inverse du carré et cosinus de Lambert,
  atténuation du spot `t²` entre les cônes intérieur et extérieur. Une sphère
  est exacte en diffus tant qu'elle est entièrement au-dessus de l'horizon du
  récepteur ; le spéculaire utilise le point de la sphère le plus proche du
  rayon réfléchi et élargit le lobe de `r / 2d` en conservant son énergie.
- Rectangle : éclairement diffus exact par l'angle solide projeté du polygone
  (bornes clampées à l'horizon) ; spéculaire approché par le point du
  rectangle touché par le rayon réfléchi, lobe élargi de la même façon.
- Surfaces à matériau (`PbrMaterial`) : GGX et Fresnel identiques à la
  lumière solaire. Surfaces à couleur de sommet : réflecteur lambertien
  `albédo / π · E`.

## Ombres

`LocalLight::shadow = Some(id)` fait projeter des ombres à la lumière.
L'identifiant, unique dans la trame (sinon `set_local_lights` refuse), garde
les tuiles de la lumière d'une trame à l'autre. Les spots et rectangles
utilisent une vue (le rectangle comme un cône de 83° autour de sa normale),
les ponctuelles et sphères six faces de cube.

- **Atlas.** Une couche supplémentaire du tableau de profondeur des
  cascades, déjà lié au shader maillé (groupe 1, binding 13) : aucune
  texture échantillonnée n'est ajoutée, la limite de 16 textures par étage
  reste celle demandée par défaut. Côté de la couche : la résolution des
  cascades, ou 2048 sans cascades. `ShadowAtlas` y place les tuiles
  (128 à 1024 texels selon l'importance `0,5 · portée / distance à l'œil`).
- **Rendu.** La passe `LocalShadows` dessine les surfaces à matériau dans
  chaque tuile (une fenêtre et un ciseau par vue), en une seule passe de
  profondeur, avec la matrice de chaque vue dans un emplacement de 256 o.
- **Échantillonnage.** Uniforme du groupe 1, binding 16 : en-tête (couche,
  nombre de vues, côté) et au plus 64 vues (matrice, tuile en UV, taille du
  texel monde par mètre, rectangle rentré d'un texel). Le point est décalé
  d'environ un texel le long de la normale ; quatre lectures de comparaison
  filtrées, bornées à la tuile. Les ponctuelles choisissent la face de l'axe
  dominant, dans l'ordre `CUBE_FACES`.
- **Budget.** Au-delà de 64 vues, ou quand l'atlas est plein, les lumières
  restantes éclairent sans ombre ; aucune erreur.

Les marqueurs d'édition, le ciel et les bassins n'occultent pas la lumière,
comme pour le soleil.

## Grappes

La passe `LightClusters` (premier nœud du plan de passes) découpe le volume
de vue de la caméra principale en 16 × 9 tuiles écran × 24 tranches de
profondeur, exponentielles en profondeur de vue entre `LocalLights::depth`
(0,1 à 200 m par défaut) ; linéaires en profondeur normalisée pour une
caméra orthographique. Une invocation de calcul par grappe teste chaque
lumière (sphère de portée contre la boîte englobante de la grappe, plus un
test de cône pour les spots) et écrit jusqu'à 128 indices.

À l'ombrage, le point est rattaché à sa grappe. Les points hors du volume en
grappes (caméras du reflet et du fond du bassin, au-delà de la tranche
lointaine) et les grappes saturées (plus de 128 lumières) testent toutes les
lumières. Le résultat est donc indépendant du découpage : la qualification
compare l'image en grappes avec une image où tous les points testent toutes
les lumières, et exige l'égalité octet pour octet.

`local_light::bin_reference` est la référence CPU de la passe de calcul ;
`MeshRenderer::read_light_clusters` relit les listes GPU.

Ressources : 80 o par lumière, 128 o d'uniformes, 13,8 Ko de comptes et
1,77 Mo d'indices, alloués une fois par moteur de rendu. Ce sont des tailles
calculées, pas des mesures.

## Preuves

`cargo run -p extrem_gpu --example clustered_lights -- <dossier>` (exécuté par
le workflow mesh-qualification sur Vulkan logiciel) :

1. Pour chaque genre de lumière, un plan gris lambertien est rendu, développé
   en exposition manuelle, et chaque pixel est comparé à la référence CPU
   photométrique `local_light::illuminance` : écart maximal 1/255.
2. Une salle éclairée par 320 lumières (ponctuelles, spots, sphères,
   rectangles, températures 1800 à 8800 K) : listes GPU identiques à la
   référence CPU sur toutes les grappes.
3. Image en grappes identique octet pour octet à l'image sans grappes.
4. Retirer les lumières rend l'image initiale octet pour octet.
5. Ombres : spot (pied de l'occultant assombri, pixel témoin inchangé,
   restauration exacte), ponctuelle dont l'ombre passe par la face +X (pénombre
   d'au plus un sixième de l'éclairement libre, pixel symétrique inchangé),
   image identique d'une trame à l'autre, 20 ponctuelles ombrées au-delà du
   budget sans erreur, identifiants dupliqués refusés ; salle avec huit lampes
   ombrées derrière les piliers : ombres visibles, aucun pixel plus clair, image
   en grappes identique à l'image sans grappes.

Les tests unitaires de `local_light` vérifient la loi en inverse du carré, la
concentration du spot, l'égalité sphère/point, l'éclairement du rectangle
contre une intégration numérique (écart < 0,2 %), la luminance unité des
couleurs, les rejets d'entrées invalides et la présence de toute lumière
contributive dans la grappe de chaque point éclairé.

## Dans Studio

Le menu **Monde** propose une lumière ponctuelle, un spot et un panneau
rectangulaire. Cliquez sur la scène pour placer le repère au-dessus de la
surface. Le panneau **Aspect** règle le flux et la portée, ainsi que l’ouverture
du spot ou la largeur et la hauteur du panneau par quarts de mètre. Les
commandes de rotation de l’onglet **Objet** orientent les deux sources
directionnelles, dirigées vers le sol au placement. Le panneau émet d’une
seule face et sa demi-diagonale doit rester inférieure à la portée.

Masquer le repère éteint la source. Une scène accepte 64 lumières locales.
Les réglages se conservent dans la version de scène et le mode **F5**
réutilise les mêmes sources sans afficher leurs repères.

Dans **Fichier → Préférences…**, la qualité des ombres du soleil passe de
**Standard** (carte de scène existante) à **Cascades** (trois cartes
1 024²), puis **Cascades + contact** (pré-passe de profondeur et recherche
d’occulteurs proches). Le choix est enregistré dans les préférences locales
de Studio, s’applique en édition et avec F5 et ne réactive pas un soleil dont
les ombres sont désactivées.

Pour un spot sélectionné, **Aspect → Ombre du spot** active l’occlusion
locale en édition et avec F5. La scène conserve ce réglage à la réouverture.
Il faut désactiver l’ombre du premier spot avant de l’activer sur un autre.
Une copie du spot reprend ses réglages lumineux mais commence sans ombre.
