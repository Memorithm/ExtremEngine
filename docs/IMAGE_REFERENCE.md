# Image de référence par tracé de chemins

Le crate `extrem_reference` rend une image « vérité terrain » des scènes de test
avec un traceur de chemins CPU déterministe, puis mesure la distance perceptuelle
entre cette référence et le rendu temps réel de `extrem_gpu`. Il sert d'étalon
pour tous les chantiers du rendu photoréaliste : un chantier qui rapproche le
temps réel de la référence fait monter la SSIM et baisser le ΔE.

Le crate ne dépend d'aucun GPU ni d'aucune bibliothèque externe (seulement
`extrem_math`), et respecte `unsafe_code = forbid`.

## Contrats

### Déterminisme

Pour une scène, des `RenderSettings` et une compilation données, l'image est
identique au bit près quel que soit le nombre de fils d'exécution. Chaque nombre
aléatoire dérive du pixel, de l'indice d'échantillon et de la graine, jamais de
l'ordonnancement. La hiérarchie de volumes englobants est construite
séquentiellement. Les fonctions transcendantes venant de la bibliothèque
mathématique du système, l'égalité au bit près n'est garantie que sur une même
plateforme.

### Matériaux

Modèle métal-rugosité du cœur de la spécification glTF 2.0 : diffus de Lambert,
distribution GGX (`α = rugosité²`), visibilité de Smith corrélée en hauteur,
Fresnel de Schlick avec F0 = 0,04 pour les diélectriques, mélange linéaire par
`metallic`. Rugosité minimale 0,05. Les scènes de test n'utilisent pas de
texture, pour que l'ombrage physique temps réel soit comparable directement.

### Éclairage

Partagé avec le chemin physique temps réel :

- soleil directionnel ponctuel d'`intensity` I et de couleur C : éclairement
  `I·C` sur une surface qui lui fait face, donc une surface de Lambert blanche
  renvoie la luminance `I·C/π` ;
- ciel uniforme de luminance S : une surface de Lambert blanche non occultée
  renvoie S. Le terme `ambient` du temps réel est l'approximation non occultée
  de ce ciel.

### Intégrateur

Tracé de chemins unidirectionnel, estimation directe du soleil par rayon
d'ombre, échantillonnage des normales visibles GGX et du cosinus pour le diffus
(densité combinée exacte), roulette russe à partir du troisième rebond,
8 rebonds par défaut. Une régularisation de chemin élargit les lobes après un
sommet rugueux (moitié de la rugosité la plus forte rencontrée) : les reflets
du soleil vus à travers un rebond diffus sont flous au lieu de produire des
étincelles non convergées. Les surfaces vues directement et les chaînes de
miroirs ne sont pas modifiées. C'est le seul biais connu.

### Convergence

`render_converged` rend deux moitiés de graines indépendantes, les moyenne, et
mesure le bruit d'affichage (écart quadratique moyen entre les moitiés encodées
sRGB, divisé par √2). La CI exige un bruit ≤ 0,015.

### Transformation d'affichage de la référence

Exposition 1, écrêtage, fonction de transfert sRGB. Volontairement neutre : les
choix de courbe tonale du temps réel apparaissent comme des différences
mesurées au lieu d'être recopiés.

## Métrique perceptuelle

- **SSIM** sur la luma (fenêtre gaussienne σ = 1,5, 11 coefficients,
  K1 = 0,01, K2 = 0,03) : sensible aux ombres de contact manquantes, à
  l'occlusion et à la forme des reflets. 1 = identique.
- **ΔE\*ab (CIE 1976)** en CIELAB sous D65, moyenne et 95ᵉ centile : sensible à
  l'exposition, au transfert de couleur entre surfaces et à la tonalité. Environ
  2,3 correspond à une différence juste perceptible.
- **PSNR** RGB, pour mémoire.

`delta_e_map` produit une carte de chaleur de l'erreur (noir = identique,
rouge ≈ 10, blanc ≥ 20).

## Scènes de test

- `terrasse` : extérieur en plein jour, sol, trois sphères (blanc rugueux, or
  métallique, plastique rouge brillant) et une colonne bleue. Mesure les ombres
  de contact, l'occlusion du ciel et les reflets de l'environnement.
- `alcove` : niche à trois murs ouverte sur le ciel, murs latéraux rouge et
  vert, bloc blanc, sphère d'acier rugueux. Mesure la lumière indirecte, le
  transfert de couleur et l'occlusion qu'un terme ambiant constant ne peut pas
  reproduire.

Les deux renderers consomment la même description (`Scene`) : mêmes triangles,
mêmes normales, même caméra (`Camera::view_projection` reproduit exactement le
plan image du traceur).

## Utilisation

```text
# Images de référence seules (PFM linéaire + PPM sRGB)
cargo run --release -p extrem_reference --example reference -- [scène] --size 640x360 --spp 1024 --out reference

# Comparaison avec le temps réel (nécessite un adaptateur GPU ou un rastériseur Vulkan logiciel)
cargo run --release -p extrem_gpu --example reference_compare -- --out comparaison --summary comparaison/resume.md
```

`reference_compare` écrit pour chaque scène `-reference.ppm`, `-realtime.ppm`,
`-delta-e.ppm` et `-reference.pfm`, et une ligne CSV par scène.

## Intégration continue

Le flux `Reference Image` (`.github/workflows/reference-image.yml`) exécute les
contrats du crate, rend les scènes en 320×180 à 512 échantillons par pixel,
rend le temps réel sur un rastériseur Vulkan logiciel, publie le tableau
des scores dans le résumé du job et les images en artefact. Il échoue si :

- le bruit de la référence dépasse 0,015 ;
- la SSIM d'une scène passe sous 0,80 ou son ΔE moyen dépasse 12 (plancher de
  régression large, qui laisse les chantiers en cours modifier la courbe tonale
  sans bloquer, mais attrape une image noire, vide ou mal cadrée).

Quand un chantier améliore durablement les scores, relever le plancher dans le
flux et mettre à jour le tableau ci-dessous dans la même PR.

## Mesures de départ

Commit de la PR d'introduction, rastériseur Vulkan logiciel du paquet
`mesa-vulkan-drivers` 25.2.8 (Ubuntu 24.04), 4 cœurs, 320×180, 512 échantillons
par pixel :

| Scène | SSIM ↑ | ΔE moyen ↓ | ΔE p95 ↓ | PSNR (dB) ↑ | Bruit référence |
|---|---|---|---|---|---|
| terrasse | 0,9613 | 2,49 | 11,73 | 28,05 | 0,0038 |
| alcove | 0,9420 | 5,76 | 12,14 | 25,65 | 0,0062 |

Écarts dominants visibles sur les cartes ΔE : les métaux ne reflètent pas
l'environnement réel (absence d'éclairage par image et de réflexions), la
lumière indirecte entre murs et le transfert de couleur manquent, l'occlusion
du ciel au pied des objets est absente. Ce sont les chantiers éclairage par
image, GI par sondes et AO de la feuille de route.
