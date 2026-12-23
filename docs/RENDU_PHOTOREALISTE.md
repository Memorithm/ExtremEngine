# Feuille de route du rendu photoréaliste

Ce document fait l'état du rendu d'ExtremEngine en décembre 2026 et ordonne les
chantiers nécessaires pour produire des images photoréalistes. Chaque chantier
garde les règles du dépôt : autorité GPU unique dans `extrem_gpu`, contrats
explicites et fail-closed, preuves exécutées (tests CPU + contrôles pixel sur
l'adaptateur réel) et aucune affirmation de performance sans mesure
reproductible.

## 1. Audit de l'existant

| Domaine | État actuel | Écart avec le photoréalisme |
|---|---|---|
| Architecture | Un rendu forward unique (`mesh_renderer.rs` + `mesh.wgsl`, ~1 700 lignes de WGSL) qui mêle les surfaces Studio, l'eau, le feu, la météo et le ciel. `extrem_render` décrit un graphe de passes mais ne pilote pas encore les passes GPU. | Pas de G-buffer, pas de vecteurs de mouvement, pas de chaîne de passes plein écran composable. |
| Cible de couleur | La passe principale écrit directement dans la surface ou une cible RGBA8. La courbe de tonalité est calculée dans le fragment de chaque objet (`encode_target`). | Pas de tampon HDR, pas d'exposition, pas de bloom, quantification 8 bits avant tout post-traitement. |
| Matériaux | `PbrMaterial` (rugosité, métal, motif procédural), GGX direct, ambiant approximatif. Cartes de détail et banque de scans (bois, écorce). Import GLB statique sans textures de matériau. | Pas de textures PBR importées (couleur, métal-rugosité, normales, occlusion, émissif), pas de tangentes, pas de conservation de l'énergie multi-diffusion, pas de couches (vernis, velours, transmission). |
| Lumières | Une lumière directionnelle + une source de feu codée en dur. | Pas de lumières ponctuelles, spots ni surfaciques ; pas d'unités photométriques. |
| Ombres | Une carte d'ombre orthographique ajustée aux bornes de la scène, filtre à recherche de bloqueurs. | Pas de cascades, résolution qui s'effondre sur les grandes scènes, aucune ombre pour les lumières locales, pas d'ombres de contact. |
| Éclairage indirect | Approximation de rebond diffus dans l'espace de la lumière (`radiosity`), deux rebonds sur 12 patches voisins. | Pas d'occlusion ambiante, pas d'éclairage basé image, pas de réflexions spéculaires hors du plan d'eau, pas de GI dynamique à l'échelle d'un monde. |
| Réflexions | Réflexion planaire pour le premier bassin horizontal. | Pas de réflexions écran, pas de sondes de réflexion. |
| Ciel et atmosphère | Ciel procédural artistique (dégradés, halo, couche de nuages 2D), lune, étoiles, brouillard simple, champ de gaz 3D local. | Pas de diffusion atmosphérique physique, pas de perspective aérienne, pas de nuages volumétriques ni de brouillard volumétrique éclairé. |
| Eau | Bassin avec réfraction, turbidité, écume, réflexion planaire. | Pas de spectre d'océan, de caustiques, de vue sous-marine générale. |
| Végétation, terrain | Canopée animée par le vent dans Studio. Terrain heightmap et voxel en cours dans d'autres chantiers (sans rendu GPU dédié). | Pas d'instanciation massive avec LOD, pas de translucidité des feuilles, pas de rendu du terrain par anneaux. |
| Post-traitement | Objectif Studio optionnel (profondeur de champ, vignettage) sur une image 8 bits. | Pas de TAA, de flou de mouvement, d'aberrations, de grain physique, pas d'étalonnage colorimétrique. |
| Textures | Décodage JPEG, mips pour la banque de scans, budgets explicites. | Pas de formats compressés GPU, pas de streaming ni de résidence virtuelle. |
| Validation | Contrôles pixel déterministes sur rastériseur logiciel, captures Studio. | Pas d'image de référence physiquement correcte pour juger le réalisme. |

## 2. Ordre des chantiers

Les numéros donnent l'ordre recommandé. Les chantiers d'une même vague peuvent
avancer en parallèle s'ils ne touchent pas les mêmes fichiers.

### Vague 1 — fondations

1. **Chaîne HDR et développement photographique** *(livré en premier, voir §3)*.
   Cible de scène en virgule flottante, exposition automatique par histogramme,
   bloom à conservation d'énergie, courbe filmique, balance des blancs, sortie
   sRGB exacte et tramage avant quantification.
2. **Passes plein écran pilotées par le graphe de rendu + G-buffer léger.**
   Sortir de la passe forward unique : prépasse profondeur/normales/vecteurs de
   mouvement, exécution des passes GPU à partir du plan `extrem_render`,
   découpage de `mesh.wgsl` en modules. Débloque TAA, SSAO, SSR, brouillard
   volumétrique.
3. **Matériaux PBR complets et textures importées.** Textures glTF
   (couleur de base, métal-rugosité, normales avec tangentes, occlusion,
   émissif), compensation d'énergie multi-diffusion, extensions vernis, velours,
   transmission et IOR, mips et budgets.
4. **Atmosphère physique.** Tables de transmittance, de multi-diffusion, de
   vue du ciel et de perspective aérienne ; soleil et lune en unités physiques ;
   remplacement progressif du ciel artistique.
5. **Image de référence.** Traceur de chemins hors ligne (CPU, déterministe)
   sur les mêmes scènes, métrique de différence perceptuelle, comparaisons
   automatiques en CI pour mesurer l'écart au réalisme.

### Vague 2 — lumière

6. **Éclairage basé image** *(livré, voir [ECLAIRAGE_IBL.md](ECLAIRAGE_IBL.md))*. Capture du ciel en cubemap, préfiltrage
   spéculaire par échantillonnage d'importance GGX, irradiance en harmoniques
   sphériques, table BRDF, sondes de réflexion locales avec correction de
   parallaxe.
7. **Ombres de production.** Cascades stables (alignement sur les texels,
   mélange entre cascades), pénombre variable, atlas d'ombres pour les lumières
   locales, ombres de contact écran. *Cascades livrées, voir [OMBRES.md](OMBRES.md).*
8. **Lumières multiples par grappes.** Lumières ponctuelles, spots et
   surfaciques, unités photométriques (lux, candela, EV100) reliées à
   l'exposition. *Livré, voir [RENDU_LUMIERES.md](RENDU_LUMIERES.md).*
9. **Anti-crénelage temporel et mise à l'échelle.** Gigue sous-pixel,
   reprojection par vecteurs de mouvement (y compris skinning), rejet par
   voisinage, netteté adaptative ; résolution dynamique pilotée par la qualité
   adaptative. *Livré (opt-in), voir [ANTICRENELAGE_TEMPOREL.md](ANTICRENELAGE_TEMPOREL.md) ;
   le mouvement des sommets déformés (skinning, vent) reste à faire.*

### Vague 3 — monde

10. **Occlusion et réflexions écran** *(livré, voir [OCCLUSION_ET_REFLEXIONS.md](OCCLUSION_ET_REFLEXIONS.md))*. Occlusion ambiante par horizon,
    réflexions écran avec repli sur les sondes, débruitage temporel.
11. **Éclairage global dynamique.** Grille de sondes d'irradiance avec
    visibilité, mise à jour progressive, intégration au terrain et aux voxels.
    *Grille livrée pour les maillages, voir
    [ECLAIRAGE_GLOBAL.md](ECLAIRAGE_GLOBAL.md) ; terrain et modèles importés à
    venir.*
12. **Nuages et brouillard volumétriques.** Nuages raymarchés éclairés par
    l'atmosphère, brouillard en froxels avec ombres et lumières locales.
    *Livré (opt-in), voir [NUAGES_ET_BROUILLARD.md](NUAGES_ET_BROUILLARD.md).*
13. **Eau et océan.** Spectre de vagues par FFT, écume, caustiques,
    réfraction écran, transition sous-marine.
14. **Végétation et terrain.** Instanciation GPU, LOD et imposteurs,
    translucidité des feuilles, vent cohérent avec la météo, rendu du terrain
    par anneaux (coordonné avec les chantiers terrain).
15. **Personnages.** Diffusion sous-surfacique de la peau, cheveux par
    mèches, yeux réfractifs.
16. **Streaming de textures.** Formats compressés GPU, résidence virtuelle
    par tuiles, budgets mémoire contrôlés.

## 3. Chantier 1 livré : chaîne HDR

Voir [RENDU_HDR.md](RENDU_HDR.md) pour le contrat détaillé. Le mode est
optionnel : sans appel à `MeshRenderer::set_post_process`, les images et les
contrôles pixel existants sont inchangés.
