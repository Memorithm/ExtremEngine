# Éclairage basé image

Chantier 6 de [RENDU_PHOTOREALISTE.md](RENDU_PHOTOREALISTE.md). Module
`extrem_gpu::ibl`, opt-in par `MeshRenderer::set_environment_lighting`.

## Contrat

Un environnement est un cube de radiance linéaire (`EnvironmentCube`, faces
+X, −X, +Y, −Y, +Z, −Z, lignes de haut en bas). La cuisson le réduit à deux
termes lus par la réponse ambiante « somme séparée » de `brdf.rs` :

| Terme | Contenu | Stockage GPU |
|---|---|---|
| Irradiance | 9 coefficients d'harmoniques sphériques, convolués par le lobe cosinus (÷ π) | uniforme `IblUniforms.sh` |
| Spéculaire préfiltré | 6 niveaux de 128² à 4² ; niveau `m` = lobe GGX de rugosité perceptuelle `m / 5` | `texture_cube_array` Rgba16Float |
| Albédo directionnel | la table `PbrLut` déjà partagée (échelle, biais) | uniforme `IblUniforms.dfg` |

- **Préfiltrage** : 128 échantillons GGX par texel (N = V = R), lecture de la
  source filtrée selon la densité d'échantillonnage (niveau choisi par l'angle
  solide de l'échantillon). Le niveau 0 est la source.
- **Harmoniques** : projection pondérée par l'angle solide exact des texels du
  niveau 32², normalisée à 4π.
- **Sources** : `EnvironmentSource::PhysicalSky` capture le ciel physique sur
  le GPU depuis la table de vue du ciel (sans le disque solaire, qui reste la
  lumière directe ; sous l'horizon, le sol éclairé à travers l'atmosphère) et
  recommence à chaque changement des tables ; `EnvironmentSource::Cube` cuit un
  cube fourni, rééchantillonné en 128².
- **Sondes locales** (`ReflectionProbe`, au plus 4) : boîte d'influence,
  position de capture, distance de fondu. Le rayon réfléchi est intersecté avec
  la boîte et le cube est lu vers le point touché depuis la position de capture
  (correction de parallaxe). Les sondes sont prioritaires dans l'ordre donné ;
  l'environnement lointain reçoit le poids restant. Irradiance et spéculaire
  sont mélangés avec les mêmes poids.
- **Capture d'une sonde** : `MeshRenderer::capture_environment` rend les six
  faces avec un rendu développé carré et relit la radiance linéaire de la scène
  (`read_radiance`, avant développement). `ibl::cube_face_view_projection`
  donne les matrices de faces.
- **Cuisson autonome** : `EnvironmentBaker` exécute les mêmes passes sur son
  propre contexte et renvoie les résultats au CPU.

## Effet dans le rendu

Quand le mode est actif :

- surfaces à matériau (`render_materials`) : le terme ambiant devient
  `Fss·Ess·spéculaire + Fms·Ems·irradiance + diffus·kd·irradiance`
  (compensation de la multi-diffusion, comme `brdf::evaluate_ambient` sans
  couches), multiplié par `intensity` ; les reflets artistiques du ciel sur les
  métaux et surfaces lisses sont retirés, l'environnement les fournit ;
- chemin sans matériau : l'ambiant scalaire est remplacé par l'irradiance ;
- surfaces glTF importées (`set_imported_draws`, passes opaque et
  transparente) : `pbr_ambient` reçoit l'irradiance des harmoniques, le
  spéculaire préfiltré à la rugosité du matériau et celui du vernis à sa propre
  rugosité, avec le même mélange de sondes que la passe principale ; sans
  capture de la scène, la lumière vue à travers une surface transmissive vient
  du cube le long de −vue. Le remplissage hémisphérique reste utilisé hors mode.

`set_environment_lighting(None)` rend exactement l'image précédente.

## Liaisons et limites

Groupe 1, bindings 20 (uniforme 9 120 octets), 21 (cube array) et 22
(échantillonneur trilinéaire), aussi dans la disposition explicite du groupe 1
des surfaces importées (à côté de la capture 30-32).

La passe principale tient dans la limite portable de 16 textures échantillonnées
par étage avec ombres en cascades, lumières locales et IBL réunies : le film de
pluie (128² RGBA8, lu uniquement texel par texel) est un tampon de stockage
(groupe 2, binding 3, un mot par texel, `unpack4x8unorm`), ce qui laisse
16 textures et 5 tampons de stockage à `fs_main`. `GpuContext` demande les
limites par défaut. Le test `every_entry_point_fits_the_portable_binding_limits`
compte, avec naga, les textures et tampons réellement utilisés par chaque point
d'entrée des shaders maillé, G-buffer et importé (le terrain passe par le pipeline maillé), et échoue au-delà de
16 et 8. Bilan actuel : `fs_main` 16, `fs_imported` 13, `fs_imported_transparent` 14.

Limites connues : l'occlusion ambiante et spéculaire et les réflexions écran sont
des modes séparés ([OCCLUSION_ET_REFLEXIONS.md](OCCLUSION_ET_REFLEXIONS.md)) ;
les finitions procédurales des métaux unis (brossage) restent actives ;
une recapture du ciel coûte une cuisson complète (à mesurer avant de
l'animer à chaque image).

## Preuves

`cargo run --release -p extrem_gpu --example ibl_qualification -- <dossier>`
(flux « Mesh Qualification », Vulkan logiciel) :

1. cuisson GPU contre CPU : harmoniques à 1,5·10⁻³ près ; niveaux préfiltrés,
   erreur relative moyenne ≤ 0,7 % (pire texel ≤ 3,3 %, aux arêtes de faces que
   le GPU filtre à travers et que la référence CPU borne) ; le niveau le plus
   rugueux garde la radiance moyenne à 2 % près ;
2. capture du ciel physique GPU contre CPU : 0,1 % ;
3. radiance rendue de sphères éclairées par l'environnement seul contre
   `EnvironmentReference` + `evaluate_ambient` : 0,13 % ;
4. sonde capturée dans une pièce colorée, sphère miroir : le rendu suit la
   référence avec parallaxe (≤ 6 %) et pas la lecture sans parallaxe ;
5. mode coupé : radiance identique au bit ;
6. ciel physique avec et sans le mode (`ibl-physical-sky.ppm`) : la sphère
   miroir reflète le ciel bleu ;
7. sphères glTF importées (diélectrique rugueux, métal doré 0,3) éclairées par
   l'environnement seul contre la même référence CPU : écart relatif 0,4 %
   (limite 5 %) ; mode coupé identique au bit (`ibl-imported.ppm`).

Tests unitaires (`cargo test -p extrem_gpu ibl`) : four blanc, harmoniques
d'un ciel linéaire et d'une intégrale cosinus directe, conservation de
l'énergie du préfiltrage, géométrie de la parallaxe, matrices de faces,
adressage matériel des faces, parité GPU.

Images inchangées hors mode : `mesh_qualification`, `mesh_scene`, `relay`,
`studio --headless`, `geometry_prepass`, `pbr_qualification` rendus avant et
après sur llvmpipe, mêmes SHA-256 (hors `studio.versions.ppm`, horodaté).
Le passage du film de pluie en tampon de stockage laisse 54 des 56 images
identiques au bit ; `studio.play` et `studio.skeleton` diffèrent d'un niveau
sur 255 sur un seul pixel (1 296 000 pixels), écart d'arrondi du compilateur
de shaders quand le décodage unorm devient de l'arithmétique visible.

### Image de référence

`reference_compare --environment` éclaire le rendu temps réel avec le ciel
uniforme de la scène au lieu de l'ambiant plat (320×180, 512 spp, llvmpipe) :

| Scène | SSIM sans → avec | ΔE moyen sans → avec |
|---|---|---|
| terrasse | 0,961 → 0,975 | 2,49 → 1,60 |
| alcove | 0,942 → 0,948 | 5,76 → 4,27 |

Le flux « Reference Image » exécute les deux variantes ; la variante avec
environnement a son propre plancher (SSIM ≥ 0,92, ΔE moyen ≤ 6).
