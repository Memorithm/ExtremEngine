# Éclairage global par sondes

Chantier 11 de [RENDU_PHOTOREALISTE.md](RENDU_PHOTOREALISTE.md). Module
`extrem_gpu::gi`, opt-in par `MeshRenderer::set_irradiance_probes`.

## Contrat

Une grille régulière de sondes (`IrradianceProbes` : origine, pas, nombre par
axe, au plus 8 192) stocke la lumière qui arrive en chaque point :

| Donnée par sonde | Contenu |
|---|---|
| Lumière | 9 coefficients d'harmoniques sphériques convolués par le lobe cosinus (÷ π), même convention que l'éclairage basé image |
| Visibilité | carte octaédrique 16² : distance moyenne et carré moyen de la distance aux surfaces |
| État | en attente, éclairée ou enterrée dans un solide, et déplacement par rapport au point de grille |

`IrradianceProbes::covering(min, max, pas)` construit la grille d'une boîte.
Une sonde occupe 1 168 octets.

- **Capture** : six faces de 16² par sonde, rasterisées depuis les maillages de
  la scène, y compris ceux que la caméra ne voit pas. Chaque surface touchée
  renvoie sa part diffuse du soleil (avec ombre), des lumières locales (avec
  ombres) et de la grille elle-même : chaque passage ajoute donc un rebond. Les
  directions sans surface lisent l'environnement : le cube d'éclairage basé
  image, sinon le ciel physique, sinon l'ambiant uniforme.
- **Interpolation** : les huit sondes voisines, pondérées par la distance, par
  le côté de la surface où elles se trouvent et par la probabilité qu'elles
  voient la surface (test statistique sur les deux moments de distance). Une
  sonde derrière un mur est écartée, ce qui empêche la lumière de traverser.
- **Sondes gênées** : une sonde qui voit plus de 25 % de faces arrière est
  dans un solide ; elle sort par le côté le plus proche (au plus 0,45 pas) ou
  reste ignorée. Une sonde collée à une surface s'en écarte.
- **Mise à jour progressive** : `probes_per_frame` sondes par image (64 au
  plus), réparties dans toute la grille. Tout changement de lumière,
  d'objet, de matériau, de texture ou d'environnement relance le cycle. Le GPU
  mesure le plus grand changement relatif de chaque tour complet ; sous 0,2 %,
  la grille est stable et la passe disparaît du plan d'image. L'arrêt dépend
  donc de la scène : une pièce très claire demande plus de tours. Les rendus
  hors écran attendent cette mesure (nombre d'images reproductible), les
  rendus affichés ne bloquent jamais dessus. `hysteresis` adoucit les
  transitions.

Non suivis automatiquement : vagues, vent, feu et marques d'usure. Appeler
`refresh_irradiance_probes` pour en tenir compte.

## Effet dans le rendu

À l'intérieur de la grille, le terme ambiant des surfaces devient la lumière
reçue des sondes, avec un fondu sur un pas au-delà des bords :

- le diffus utilise l'irradiance interpolée ;
- le spéculaire garde le détail de l'environnement préfiltré, mis à l'échelle
  par le rapport entre lumière locale et lumière de l'environnement dans la
  direction réfléchie ; sans environnement, ou pour les surfaces rugueuses, il
  lit directement la grille ;
- le rebond unique de la carte du soleil (`set_landscape`) est remplacé.

`set_irradiance_probes(None)` rend exactement l'image précédente.

## Liaisons

Aucune texture ni échantillonneur dans la passe principale : tout tient dans un
tampon de stockage en lecture, groupe 1 binding 23 (cinquième tampon de
stockage de l'étage fragment, sur 8 garantis). La passe
`FramePass::IrradianceProbes` se place après les ombres et avant les vues
ombrées.

## Limites

- Une surface glTF importée opaque est capturée avec la couleur moyenne de sa
  texture ; masquée, fondue ou transmissive, elle n'est pas capturée. Son
  émission propre n'éclaire pas la grille.
- Le terrain heightmap est capturé au niveau de détail choisi pour la caméra.
  Changer ce niveau seul ne relance pas la grille ; changer ses échantillons,
  son étendue ou son matériau la relance.
- La grille est fixe dans le monde ; elle ne suit pas la caméra.
- L'éclairage indirect a la résolution du pas. Les contacts fins relèvent de
  l'occlusion écran, et les reflets nets des sondes de réflexion ou des
  réflexions écran.
- Un mur plus mince qu'environ un tiers du pas peut demander une grille plus
  fine.
- Les métaux renvoient leur couleur comme une surface diffuse dans les
  captures.
- Coût non mesuré sur un GPU matériel.

## Preuves

`cargo run --release -p extrem_gpu --example irradiance_probes -- <dossier>`
(flux « Mesh Qualification », Vulkan logiciel) :

1. ciel ouvert : chaque sonde rapporte le ciel uniforme ;
2. sphère intégrante : lumière au centre d'une sphère diffuse fermée, dont la
   somme de tous les rebonds a une solution exacte `E₀·a/(1 − a)` ; à albédo
   0,9, 93 sondes à 1,8 % près au moment où la grille se déclare stable ;
3. mode coupé : radiance identique au bit ;
4. deux pièces fermées séparées par une cloison de 15 cm, une seule éclairée :
   radiance nulle dans l'autre (seuil du contrôle : 1 %) ;
5. cloison retirée : la grille suit en 528 images (528 sondes, 16 par image),
   puis la passe disparaît ;
6. terrain heightmap : mêmes sondes (écart relatif 1e-6) que devant le même sol
   donné comme maillage, et aucun passage après un changement de niveau de
   détail seul.

Images inchangées hors mode : 59 images de `mesh_qualification`, `mesh_scene`,
`relay`, `studio --headless`, `geometry_prepass`, `pbr_qualification`,
`shadow_cascades`, `clustered_lights` et `ibl_qualification` rendues avant et
après sur llvmpipe, mêmes SHA-256 (hors `studio.versions.ppm`, horodaté).

### Image de référence

`reference_compare --environment --probes` (320×180, 512 spp, llvmpipe, pas de
0,5 m) :

| Scène | Variante | SSIM | ΔE moyen | ΔE p95 |
|---|---|---|---|---|
| alcove | environnement seul | 0,948 | 4,27 | 11,73 |
| alcove | environnement et sondes | 0,964 | 1,47 | 4,66 |
| terrasse | environnement seul | 0,975 | 1,60 | 7,59 |
| terrasse | environnement et sondes | 0,979 | 0,89 | 3,27 |

L'écart restant se concentre sur les reflets des métaux. Le flux « Reference
Image » exécute cette variante avec son propre plancher (SSIM ≥ 0,94, ΔE moyen
≤ 3).
