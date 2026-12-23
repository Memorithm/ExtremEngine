# Occlusion ambiante et réflexions écran

Chantier 10 de [RENDU_PHOTOREALISTE.md](RENDU_PHOTOREALISTE.md). Module
`extrem_gpu::screen_space`. Les deux effets sont optionnels et indépendants ;
sans appel, les images sont identiques octet pour octet. Ils concernent la
caméra principale et amènent eux-mêmes la prépasse géométrie
([PASSES_ET_GBUFFER.md](PASSES_ET_GBUFFER.md)).

## Occlusion ambiante

`MeshRenderer::set_ambient_occlusion(Some(AmbientOcclusion { .. }))`

| Champ | Rôle | Défaut |
| --- | --- | --- |
| `radius` | distance au-delà de laquelle la géométrie n'occulte plus, en mètres ; fondu sur la seconde moitié | 2 |
| `slices` | tranches par pixel, 1 à 8 | 3 |
| `steps` | échantillons de profondeur par côté de tranche, 1 à 32 | 8 |

Chaque tranche contient le rayon de vue. L'horizon le plus haut de chaque côté
borne l'arc ouvert, dont l'intégrale pondérée par le cosinus est analytique. La
hauteur d'un échantillon est mesurée au-dessus du plan tangent : un sol plat ne
s'occulte jamais, même à la résolution du pixel. La valeur est normalisée par
le même calcul sans obstacle. Un motif 4×4 fait tourner les tranches ; un filtre
5×5 dont les poids sont plats sur la période du motif, limité à la même surface,
le retire.

**Effet dans l'éclairage** :

- diffus ambiant et irradiance : visibilité, avec la lumière renvoyée par les
  surfaces voisines de même couleur (ajustement cubique en visibilité et albédo) ;
- spéculaire de l'environnement : visibilité du lobe selon l'angle et la rugosité ;
- soleil, lumières locales et rebond du soleil : **inchangés**.

Maillages, feuillage, terrain et surfaces importées opaques sont concernés. Les
surfaces importées transparentes ne le sont pas : la visibilité est celle du
fond. `read_ambient_visibility` relit la visibilité par pixel.

## Réflexions écran

`MeshRenderer::set_screen_reflections(Some(ScreenReflections { .. }))`, sur un
rendu développé ([RENDU_HDR.md](RENDU_HDR.md)). Elles agissent quand
l'éclairage basé image est actif ([ECLAIRAGE_IBL.md](ECLAIRAGE_IBL.md)).

| Champ | Rôle | Défaut |
| --- | --- | --- |
| `max_distance` | longueur maximale d'un rayon, en mètres | 40 |
| `thickness` | épaisseur prêtée aux surfaces visibles, en mètres | 0,3 |
| `steps` | échantillons le long du rayon, 8 à 256, avant dichotomie | 64 |
| `rays` | rayons par pixel, 1 à 8 | 2 |
| `max_roughness` | rugosité à partir de laquelle l'environnement reste seul | 0,7 |

La passe opaque écrit trois plans de plus : normale d'ombrage et rugosité, poids
spéculaire exact donné à l'environnement (motifs, pluie, usure et atténuation de
l'air compris), et radiance d'environnement à laquelle ce poids s'applique. Les rayons sont tirés parmi
les normales visibles GGX et marchent dans la profondeur de la prépasse. Pour
chaque rayon qui touche la scène, la radiance de l'environnement dans cette
direction est **remplacée** par celle de la scène ; rien n'est compté deux fois.

Un rayon garde l'environnement (ciel ou sondes) quand il sort de l'écran, passe
derrière un objet au-delà de l'épaisseur, touche une face arrière ou ne
rencontre rien. La confiance décroît au bord de l'écran, en fin de portée et
près de la rugosité limite, donc le repli est progressif.

## Avec les sondes d'irradiance

Dans la grille de sondes ([ECLAIRAGE_GLOBAL.md](ECLAIRAGE_GLOBAL.md)) :

- l'occlusion module aussi la lumière des sondes. Son rayon est borné au pas de
  la grille, car les sondes contiennent déjà ce qui est occulté plus loin : sans
  cette borne, les creux seraient assombris deux fois ;
- la radiance spéculaire que la surface a vraiment reçue (environnement mis à
  l'échelle par la grille, puis occulté) est écrite par la passe opaque, et c'est
  elle qu'une réflexion trouvée à l'écran remplace.

## Passes et liaisons

`GeometryPrepass` → `AmbientOcclusion` → `Opaque` → `ScreenReflections` →
`TemporalResolve` → `Lens`, où `TemporalResolve` est optionnelle.
Les éclairs, particules et surfaces transparentes sont dessinés après les
réflexions quand celles-ci sont actives.

- La visibilité est un tampon de stockage (groupe 0, binding 20) : aucune
  texture échantillonnée de plus dans la passe opaque. Les autres caméras lient
  un tampon neutre.
- Les réflexions ont leurs propres passes, avec 7 textures au plus.
- Le pipeline opaque a maintenant une disposition de liaisons explicite
  (`mesh_shader::forward_layout`), partagée avec sa variante à quatre cibles :
  toute nouvelle liaison du shader maillé doit y être ajoutée. La variante n'est
  créée qu'à la première activation des réflexions.

## Accumulation temporelle

Quand l'anti-crénelage temporel est actif
([ANTICRENELAGE_TEMPOREL.md](ANTICRENELAGE_TEMPOREL.md)), les motifs des deux
effets se décalent à chaque trame selon une suite à faible discrépance : la
résolution temporelle moyenne alors des rayons différents. Les deux effets
suivent la définition interne. Sans accumulation, les motifs restent fixes et
l'image ne scintille pas.

Un rayon isolé qui touche un reflet du soleil est borné à seize fois la radiance
typique de son voisinage, sauf sur les miroirs, qui ne sont pas filtrés.

Les nuages et le brouillard ([NUAGES_ET_BROUILLARD.md](NUAGES_ET_BROUILLARD.md))
atténuent aussi le poids spéculaire : une réflexion ne ressort pas à travers eux.
La passe opaque lit alors 8 tampons de stockage, la limite portable.

## Limites

- Ce qui n'est pas à l'écran n'occulte pas et ne se reflète pas.
- Le vernis des surfaces importées garde l'environnement : un seul lobe par pixel
  est remplacé. Leurs parties transparentes ne reflètent pas la scène.
- L'accumulation temporelle reprojette selon le mouvement de la surface, pas
  selon celui de l'image reflétée.
- Aucune mesure de performance matérielle n'a été faite.

## Preuves

`cargo run --release -p extrem_gpu --example screen_space -- <dossier>` (flux
« Mesh Qualification », Vulkan logiciel) :

1. visibilité d'un sol devant un mur contre le facteur de forme analytique :
   écart ≤ 0,021 (seuil 0,05) ; sol dégagé et sphère seule : 1,000 ;
2. soleil seul : image identique au bit avec l'occlusion ; l'ambiante ne fait que
   s'assombrir (×0,76 au pied d'une boîte, ×1,00 à découvert) ;
3. sol miroir, en maillage ordinaire puis en surface importée : 99 points
   reflétés à 3,5 % près de la radiance du pilier où
   arrive le rayon analytique (seuil 6 %) ; 491 points sans rencontre identiques
   au bit à l'environnement ;
4. modes coupés après usage : radiance identique au bit ;
5. sol rugueux (0,4) avec accumulation : écart à une référence longue ramené de
   0,011 à 0,006 en 32 trames (seuil ×0,7) ; ordre des passes et définition
   interne 0,75 respectés.

### Image de référence

`reference_compare --environment [--probes] [--occlusion] [--reflections]`, 320×180,
512 échantillons par pixel, rendu logiciel :

| Mode | `terrasse` SSIM | ΔE moyen | ΔE p95 | PSNR | `alcove` SSIM | ΔE moyen | ΔE p95 | PSNR |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| environnement seul | 0,9745 | 1,60 | 7,59 | 31,7 dB | 0,9475 | 4,27 | 11,73 | 27,2 dB |
| + occlusion | 0,9729 | 1,72 | 8,12 | 30,8 dB | 0,9508 | 4,20 | 10,77 | 27,7 dB |
| + réflexions | 0,9810 | 1,23 | 6,15 | 33,4 dB | 0,9592 | 3,75 | 10,62 | 28,6 dB |
| + les deux | 0,9809 | 1,29 | 6,29 | 33,6 dB | 0,9601 | 3,65 | 9,60 | 29,1 dB |
| environnement et sondes | 0,9795 | 0,89 | 3,28 | 34,6 dB | 0,9645 | 1,47 | 4,67 | 33,2 dB |
| environnement, sondes et les deux | 0,9847 | 0,69 | 2,69 | 36,7 dB | 0,9693 | 1,30 | 4,06 | 35,5 dB |

Planchers de la CI : SSIM ≥ 0,94 et ΔE moyen ≤ 4,5 pour les deux effets, SSIM ≥ 0,95
et ΔE moyen ≤ 2,5 avec les sondes.

Sans sondes, l'occlusion seule dégrade légèrement `terrasse` : elle retire de la
lumière que les rebonds réels remplacent en partie. Les sondes apportent ces
rebonds, et la combinaison complète est la plus proche de la référence dans les
deux scènes.
