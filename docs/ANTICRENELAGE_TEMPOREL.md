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

Elle vérifie aussi : image identique au bit près avec le mode éteint, avant
et après usage ; plan `GeometryPrepass → Opaque → TemporalResolve → Lens` ;
aucune traînée (couverture < 0,1 à plus de deux pixels hors de l'objet) et
intérieur plein, en mouvement comme après une remise à zéro ; netteté qui
raidit les bords sans toucher aux aplats ; refus des rendus directs et des
réglages invalides.

Ces mesures portent sur la justesse dans cet environnement. Ce ne sont ni des
temps de trame ni des débits.

## Hors périmètre

Mouvement des déformations (vagues, vent, peau) : la prépasse ne mesure
encore que le mouvement rigide et la caméra ; un sommet déformé n'a pas de
vecteur propre. Masques de réactivité pour les particules et les surfaces
transparentes, flou de mouvement et profondeur de champ temporelle restent à
faire.
