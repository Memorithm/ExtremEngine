# Nuages et brouillard volumétriques

Chantier 12 de la [feuille de route](RENDU_PHOTOREALISTE.md). Le module
`extrem_gpu::volumetric` ajoute deux milieux participants optionnels, réglés
ensemble par `MeshRenderer::set_volumetrics(Option<Volumetrics>)` :

- `HeightFog`, un brouillard éclairé par le soleil et les lumières locales ;
- `CloudLayer`, une couche de nuages d'eau éclairée par le ciel physique, avec
  son ombre au sol.

Avec `None` (valeur par défaut), les images sont identiques octet pour octet à
celles d'un rendu sans ce module. Toutes les longueurs sont en mètres ;
`PhysicalSky::metres_per_unit` convertit les unités du monde.

## Brouillard

La densité est constante jusqu'à `base_m`, puis décroît d'un facteur e tous les
`falloff_m`. `visibility_m` est la visibilité météorologique dans la couche la
plus dense (extinction = 3,912 / visibilité). `falloff_m = 0` remplit tout
l'espace, ce qui convient aux intérieurs.

1. `fog_inject` calcule, pour chaque cellule d'une grille alignée sur la
   caméra (160 × 90 × 64 par défaut, tranches quadratiques), la lumière
   diffusée vers l'œil : soleil avec cascades ou carte ajustée, ombre des
   nuages, lumières locales par grappes avec leur atlas d'ombres, ambiance.
   Les rayons visibles et les cônes de projecteurs viennent de ces ombres.
2. `fog_integrate` accumule luminance et transmittance le long du rayon.
3. Les surfaces et le ciel lisent la grille à leur distance. Au-delà de
   `range_m`, la forme close prend le relais, sans ombre ni lumière locale.

Les reflets plans et les captures d'environnement utilisent la forme close.
`turbulence` module la densité par des bancs que le vent déplace.

## Nuages

`coverage` est la fraction du sol ombrée sous un soleil haut ; le seuil du bruit
est étalonné pour cela. `cumuliform` va des nappes plates aux cumulus.

- **Vue** : `view_clouds` parcourt la couche à une définition réduite
  (`resolution_divisor`), par pas larges dans le vide et fins dans le nuage.
  Quatre ordres de diffusion approchés, la lumière du ciel et du sol, et la
  lumière diffusée par une couche fermée donnent la luminance ; la perspective
  aérienne est appliquée à la distance moyenne du nuage.
- **Environnement** : `view_environment` écrit une carte octaédrique 256 ×
  256 que lisent les reflets et la capture de l'éclairage basé image. Elle est
  refaite quand la lumière change et toutes les `environment_period_s`.
- **Ombre** : `cast_shadow` écrit la transmittance vers le soleil sur
  `shadow_extent_m` autour de la caméra ; au-delà, l'ombre moyenne s'applique.
- **Éclairage global** : les sondes ([ECLAIRAGE_GLOBAL.md](ECLAIRAGE_GLOBAL.md))
  captent le soleil ombré par les nuages et le ciel nuageux, et se remettent à
  jour à chaque renouvellement de la carte d'environnement.
- **Exposition** : `SkyState::under_clouds` recalcule l'éclairement diffus et
  l'exposition automatique sous la couche.

Les passes ombrées lisent ces cartes et la grille de brouillard dans un seul
tampon de stockage (groupe 0, liaison 22), avec un filtrage écrit dans le
shader : aucune texture n'est ajoutée à la limite portable de 16 par étage.
Une cible trop grande pour ce tampon reçoit une vue des nuages plus grossière.

Les passes `CloudView` et `FogVolume` du plan précèdent la passe opaque
([PASSES_ET_GBUFFER.md](PASSES_ET_GBUFFER.md)).

## Nuit

`PhysicalSky::moonlit(direction, fraction)` remplace le soleil par la lune
(0,32 lux au plus) avec des étoiles et une exposition de photographie de nuit.

## Studio

Panneau **Climat** :

- **Nuages 3D** active les nuages et le ciel physique. La couverture suit la
  météo (locale et pluie, tempête, cyclone, sécheresse) en une dizaine de
  secondes ;
- **Brouillard** remplace la brume et les rayons artistiques ; le niveau de
  **Brume** règle sa visibilité, de 800 m à 35 m, et 0 % le retire ;
- la nuit, le mode **Physique** passe au clair de lune, selon la phase ; le
  bouton des étoiles reste actif.

Le mode édition n'affiche jamais ces milieux.

## Preuves

`cargo run --release -p extrem_gpu --example volumetric_qualification --
<dossier>` (dans la qualification maillée) vérifie :

1. la luminance du brouillard contre la forme close calculée sur le CPU (y
   compris derrière une vitre, où il ne compte qu'une fois), dans
   la grille et au-delà (tolérance 3 %) ;
2. l'air éclairé et l'air à l'ombre d'un toit, le cône d'un projecteur et son
   interruption par un obstacle ;
3. l'assombrissement du sol par une couche fermée et par des couvertures de
   0,25, 0,5 et 0,75 ;
4. l'effet des nuages sur le ciel, l'éclairage basé image et l'exposition ;
5. l'image identique octet pour octet après le retrait des milieux.

Les tests de `extrem_gpu` comparent aussi l'épaisseur optique à une intégration
numérique et la couverture demandée à l'ombre mesurée. `studio --headless`
active les deux boutons de jour et de nuit et vérifie le retour exact à
l'image de départ. Aucune mesure de performance n'est revendiquée.

## Limites

- La grille de brouillard et la vue des nuages demandent une caméra
  perspective ; les nuages demandent le ciel physique.
- Une seule couche de nuages. La perspective aérienne ignore leur ombre.
- Le disque lunaire est toujours plein ; la phase ne règle que la lumière.
- Le passage du soleil à la lune se fait d'un coup, à la fin du crépuscule
  civil.
- L'eau et les particules se composent sur un arrière-plan déjà embrumé.
- Le bruit des nuages est figé par image : leurs mouvements viennent du vent,
  pas d'une évolution de forme.
