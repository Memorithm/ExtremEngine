# Ciel et atmosphère physiques

Mode facultatif du rendu maillage (`extrem_gpu::sky`). Le ciel artistique reste
le chemin par défaut ; `MeshRenderer::set_physical_sky(Some(..))` le remplace,
`None` le rétablit à l'identique (contrôle pixel exécuté par
`tests/physical_sky.rs`).

## Modèle

Un milieu sphérique autour d'un sol de rayon 6 360 km, épais de 100 km :

| Composant | Densité | Coefficients (par km, R G B) |
|---|---|---|
| Molécules | exp(-h / 8 km) | diffusion 5,802e-3 · 13,558e-3 · 33,1e-3 |
| Aérosols | exp(-h / 1,2 km) | diffusion 3,996e-3, absorption 0,444e-3, anisotropie 0,8 |
| Ozone | triangle centré à 25 km, demi-largeur 15 km | absorption 0,650e-3 · 1,881e-3 · 0,085e-3 |

Albédo du sol 0,3. `AtmosphereModel::with_turbidity` multiplie la charge en
aérosols ; Studio la relie au réglage **Brume**. Toutes les entrées sont
validées et refusées hors bornes (le rendu précédent reste intact).

## Tables

Quatre tables `rgba16float`, remplies par des passes de calcul dans
`extrem_gpu` :

1. **Transmittance** 256×64, indexée par altitude et cosinus zénithal.
2. **Diffusion multiple** 32×32 : transfert isotrope du second ordre sur 64
   directions, sommé en série géométrique pour tous les ordres.
3. **Vue du ciel** 192×108 : luminance pré-exposée, azimut relatif au soleil
   (le ciel est symétrique), élévation resserrée autour de l'horizon
   géométrique ; le sol éclairé apparaît sous l'horizon.
4. **Perspective aérienne** 32×32×32 : lumière diffusée et transmittance
   moyenne par direction et distance (tranches quadratiques jusqu'à 32 km).

Les deux premières ne sont recalculées que si le milieu change ; les deux
autres quand le soleil, l'exposition ou l'altitude de l'œil changent.
`sky::reference` intègre les mêmes équations sur le CPU : le test
`gpu_tables_match_the_cpu_reference` compare chaque texel de transmittance et
de diffusion multiple, et un échantillon des deux autres tables, à 3 % près.

## Soleil et exposition

- Éclairement solaire hors atmosphère en lux (120 000 par défaut), disque de
  rayon angulaire 0,004675 rad avec assombrissement centre-bord.
- La luminance (cd/m²) est multipliée par l'exposition
  `1 / (1,2 · 2^EV100)` avant d'atteindre le shader : ciel, disque, lumière
  directe et ambiance partagent la même échelle.
- `Exposure::Manual { ev100 }` ou `Exposure::Auto { compensation }` ; le mode
  automatique mesure la lumière incidente sur une carte grise à 18 % face au
  soleil sous tout le ciel (≈ EV100 15,5 en plein jour, conforme à la règle
  du plein soleil).
- Tant que le mode est actif, la lumière du cadre prend la direction du
  soleil, sa couleur et son intensité transmises, et une ambiance égale à la
  luminance moyenne du ciel ; l'intensité spéculaire de l'appelant est
  conservée. `MeshRenderer::physical_sky_state` expose EV100 et les
  éclairements (lux) pour la chaîne HDR.

## Branchement

Le shader maillage reçoit la vue du ciel, la perspective aérienne et le bloc
uniforme en groupe 1 (liaisons 8 à 11). Le ciel (`sky_color`) sert aussi aux
reflets ; la perspective aérienne s'applique aux surfaces matérielles et au
bassin. Les nuages 2D du ciel artistique ne s'y affichent pas ; les nuages
volumétriques sont décrits dans [NUAGES_ET_BROUILLARD.md](NUAGES_ET_BROUILLARD.md).
La nuit, `PhysicalSky::moonlit` éclaire la scène par la lune et ajoute des
étoiles (`star_luminance`).

## Studio

Panneau **Climat**, bouton **Physique** : le soleil suit l'horloge du
calendrier puis, après le crépuscule civil, la lune ; la brume règle la
turbidité.

## Preuves

`cargo test -p extrem_gpu` : propriétés physiques (épaisseur optique
verticale, normalisation des fonctions de phase, bleu du zénith, rougeur du
couchant, éclairements de plein jour), refus des entrées invalides, conformité
GPU/CPU et rendus réels. Les tests GPU s'exécutent sur tout adaptateur, y
compris un rastériseur logiciel, et s'ignorent sans adaptateur ; aucune mesure
de performance n'est revendiquée.
