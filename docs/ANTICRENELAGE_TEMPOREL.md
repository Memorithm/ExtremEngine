# Anti-crénelage temporel et reconstruction

Chantier 9 de [RENDU_PHOTOREALISTE.md](RENDU_PHOTOREALISTE.md). Le mode est
optionnel et réservé aux rendus développés (`MeshRenderer::headless_developed`,
`for_surface_developed`) : sans appel à `MeshRenderer::set_temporal`, aucune
image ne change, et `set_temporal(None)` rend de nouveau, au bit près, l'image
sans résolution temporelle.

## Contrat

```rust
renderer.set_temporal(Some(TemporalSettings {
    feedback: 0.1,      // poids de la trame courante, ]0, 1]
    clip_extent: 1.25,  // demi-largeur de la boîte de voisinage, en écarts-types, [0,5 ; 4]
    sharpness: 0.25,    // netteté adaptative, [0, 1] ; 0 laisse l'image résolue intacte
    render_scale: 1.0,  // résolution interne par axe, [0,5 ; 1]
    phases: 8,          // longueur de la suite de gigue, [1, 64] ; 1 la désactive
}))?;
```

Des réglages invalides ou un rendu sans développement renvoient
`MeshError::InvalidColor`. `temporal()` relit les réglages, `render_extent()`
donne la définition réellement ombrée, `last_jitter()` le décalage de la
dernière trame, `reset_temporal_history()` (aussi appelé par
`reset_motion_history`) oublie l'image accumulée après une coupe.

## Étapes d'une trame

1. **Gigue de projection.** La caméra principale est décalée, après la
   division perspective, d'un sous-pixel pris dans la suite à faible
   discrépance de bases 2 et 3 (`temporal_jitter`, indice zéro sauté, cycle de
   `phases` trames). Le pixel interne `k` échantillonne l'image au point
   `k + 0,5 + gigue`. Le décalage s'ajoute au décalage de capteur ; culling,
   reflet et prépasse utilisent la même caméra décalée.
2. **Vecteurs de mouvement sans gigue.** La prépasse rastérise avec la caméra
   décalée (sa profondeur reste celle de la vue ombrée) mais mesure le
   mouvement entre la caméra précédente et la caméra courante **sans**
   gigue : le plan `Motion` décrit la scène, pas le motif d'échantillonnage.
   Sans mode temporel les deux matrices sont identiques et le plan est
   inchangé.
3. **Résolution temporelle** (`FramePass::TemporalResolve`, entre `Opaque`
   et `Lens`, lit `SceneColor` et le G-buffer). Pour chaque pixel de sortie :
   - l'échantillon interne le plus proche du centre devient l'estimation
     courante ; sa confiance est `exp(-2,29 d²)`, `d` étant sa distance au
     centre en pixels de sortie ;
   - parmi les 3 × 3 échantillons voisins, celui de profondeur la plus proche
     fournit le mouvement (dilatation des bords d'objets) ;
   - l'historique est relu au point reprojeté par un filtre bicubique à cinq
     prises ; hors de l'écran, ou sans historique, l'estimation courante est
     prise seule ;
   - l'historique est ramené vers la moyenne dans la boîte
     `moyenne ± clip_extent · σ` des 3 × 3 voisins, en espace luminance /
     chrominance (rejet par voisinage : pas de traînée ni d'image fantôme) ;
   - le mélange vaut `feedback · max(confiance, 0,25) · (1 + min(vitesse, 2))`,
     la vitesse étant comptée en pixels de sortie par trame, car chaque
     reprojection adoucit l'historique.

   Tous les calculs se font sur la radiance compressée `c / (1 + max(c))`,
   réversible, pour qu'un échantillon isolé très lumineux ne domine pas la
   moyenne. L'historique (deux textures `Rgba16Float` alternées) garde la
   radiance linéaire à la définition de sortie.
4. **Netteté adaptative.** Une croix de cinq texels donne l'amplitude locale ;
   le poids négatif des voisins diminue quand la plage locale est déjà large,
   ce qui évite les halos et laisse les aplats intacts. Le résultat alimente
   le développement (exposition, halo, courbe) mais jamais l'historique.

## Résolution dynamique

`render_scale` fixe la définition interne : `floor(sortie · échelle)`, au
moins un pixel, la même règle que `extrem_app::scaled_extent` du contrôleur de
qualité adaptative (`QualityLoop::scale`, pas de 0,05 entre 0,5 et 1). Il suffit
de transmettre l'échelle courante à chaque trame :

```rust
renderer.set_temporal(Some(TemporalSettings {
    render_scale: engine.resolution_scale(),
    ..settings
}))?;
```

Changer d'échelle conserve l'historique : il vit à la définition de sortie et
il est reprojeté, non rééchantillonné. La caméra précédente de la prépasse est
elle aussi conservée (seul un redimensionnement de la sortie l'oublie), ce qui
garde la reprojection juste quand l'échelle change pendant un mouvement. En dessous de l'échelle 1, la vue
principale, sa profondeur, le reflet du bassin et le G-buffer passent à la
définition interne ; `read_depth` renvoie alors `ReadbackUnavailable`,
`read_geometry` relit les plans à la définition interne et les annotations
sont dessinées sans occultation. L'objectif de capture lisant la profondeur
de sortie, l'échelle est ramenée à 1 tant qu'il est actif.

## Preuves

```bash
cargo test -p extrem_render frame_passes
cargo test -p extrem_gpu --lib temporal
cargo run -p extrem_gpu --example temporal_qualification --locked
```

La qualification (requise dans `Mesh Qualification`) dessine un carré blanc
incliné sur fond noir, en espace de découpage, avec une exposition fixe : la
couverture exacte de chaque pixel est connue (16 × 16 points par pixel) et la
valeur affichée est reconvertie en couverture par la référence CPU du
développement. Résultats sur le rastériseur logiciel Vulkan (llvmpipe),
48 trames, 16 phases, réglages par défaut sans netteté :

| Cas | Erreur moyenne de couverture sur les pixels de bord |
| --- | --- |
| Image crénelée (sans mode temporel) | 0,207 |
| Scène fixe | 0,073 |
| Objet en mouvement (1,3 px puis 0,4 px par trame) | 0,122 |
| Même mouvement, vecteurs de mouvement retenus | 0,360 |
| Caméra en mouvement (0,9 px et 0,6 px par trame) | 0,149 |
| Définition interne 96 × 72 (0,75) | 0,087 (agrandissement simple : 0,317) |
| Définition interne 64 × 48 (0,5) | 0,142 (agrandissement simple : 0,403) |
| Huit changements d'échelle successifs (pire trame) | 0,078 |
| Les mêmes pendant un panoramique (pire trame) | 0,168 |

Particule de neige en mouvement (56 pixels) : 86 % de l'intensité de l'image
sans mode temporel conservée avec le masque de réactivité (72 % sans), aucune
traînée. La qualification de la prépasse (`geometry_prepass`) compare le
mouvement mesuré à l'évaluation CPU : vent du feuillage 0,00110 (CPU 0,00111),
montée de l'eau −0,00960 (−0,00955), maillage déformé 0,01154 (0,01155) et 0
sans le maillage précédent.

Elle vérifie aussi : image identique au bit près avec le mode éteint, avant
et après usage ; plan `GeometryPrepass → Opaque → TemporalResolve → Lens` ;
aucune traînée (couverture < 0,1 à plus de deux pixels hors de l'objet) et
intérieur plein, en mouvement comme après une remise à zéro ; netteté qui
raidit les bords sans toucher aux aplats ; refus des rendus directs et des
réglages invalides.

Ces mesures portent sur la justesse dans cet environnement. Ce ne sont ni des
temps de trame ni des débits.

## Déformations et réactivité

La prépasse mesure aussi le mouvement des sommets déformés :

- feuillage : le vent est réévalué à l'instant et à la force de vent de la
  trame précédente (`wind_sample`, partagé avec la passe ombrée) ;
- bassin : une copie des hauteurs d'eau de la trame précédente est gardée et
  relue pour la position d'avant ;
- maillages déformés sur le processeur (personnages skinnés reconstruits à
  chaque trame, tissus) : `MeshRenderer::render_with_history` reçoit, dans
  `MotionHistory::meshes`, le maillage de la trame précédente de chaque
  tirage. Il doit avoir le même nombre de sommets, dans le même ordre, sinon
  la trame est refusée (`InvalidVertex`). Ce maillage ne sert qu'au plan
  `Motion` et reste résident pendant la trame (il compte dans le budget de
  géométrie). Sans lui, le maillage reconstruit paraît immobile.

Ce qui n'a pas de profondeur fiable ni de mouvement propre (particules, arcs
électriques, surfaces transparentes importées) écrit sa couverture dans un
masque de réactivité (`Rgba8Unorm`, canal alpha, mélange par maximum) à la
définition interne. La résolution prend le maximum du masque sur 3 × 3 et
rapproche d'autant le poids de la trame courante de 1 : l'historique ne
laisse plus de traînée derrière une particule.

Maillages skinnés sur la carte graphique : `MeshRenderer::set_skinned_mesh`
rattache un `GpuSkin` à un maillage (même nombre de sommets, même ordre,
palette déjà téléversée). Chaque trame, une passe de calcul recopie les
positions et normales posées dans le tampon de sommets du maillage, en
gardant ses couleurs, et la sortie précédente du skin dans le tampon de
positions précédentes que lit la prépasse. Toutes les passes (couleur,
ombres, reflets, sondes, prépasse) dessinent donc la pose sans variante de
pipeline. L'élagage et le cadrage des ombres utilisent les bornes du
maillage : `MeshData::with_envelope` y ajoute la portée de l'animation. La
passe du skin est encodée et soumise par l'appelant avant le rendu, sur le
périphérique de `MeshRenderer::context`. La qualification vérifie qu'un mur
skinné par une articulation donne une image et une profondeur identiques
au bit près à la même pose construite sur le processeur, un mouvement de
0,01154 (calcul CPU 0,01155), aucun mouvement à la première trame, et le
retour aux sommets de repos une fois détaché.

## Hors périmètre

Flou de mouvement et profondeur de champ temporelle restent à faire.
