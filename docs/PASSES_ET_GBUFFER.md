# Passes de rendu et G-buffer

Une trame maillée éclairée n'est plus encodée comme une suite fixe d'appels dans `MeshRenderer`. Elle est décrite par un plan de passes, puis chaque passe est encodée dans l'ordre que le plan fournit.

## Plan de passes (`extrem_render`)

`FramePassPlan` part d'un `FramePassRequest` (passes optionnelles demandées) et d'un catalogue fixe, `FramePass` :

| Passe | Lit | Écrit |
| --- | --- | --- |
| `LightClusters` | — | listes de lumières locales par grappe (voir RENDU_LUMIERES.md) |
| `SunShadow` | — | profondeur et flux solaires |
| `LightTransport` | profondeur et flux solaires | rebond diffus |
| `IrradianceProbes` | lumières par grappes, atlas d’ombres locales, profondeur solaire | grille de sondes ([ECLAIRAGE_GLOBAL.md](ECLAIRAGE_GLOBAL.md)) |
| `PoolReflection` | grappes, soleil, rebond | reflet du bassin |
| `SubmergedSurfaces` | grappes, soleil, rebond | fond du bassin |
| `GeometryPrepass` | — | G-buffer |
| `AmbientOcclusion` | G-buffer | visibilité ambiante |
| `CloudView` | — | luminance, transmittance et distance des nuages |
| `FogVolume` | grappes, atlas d'ombres, profondeur solaire | brouillard intégré depuis l'œil |
| `Opaque` | visibilité ambiante, grappes, soleil, rebond, reflet, fond, nuages, brouillard | couleur et profondeur de scène |
| `ScreenReflections` | G-buffer, couleur et profondeur de scène | couleur de scène |
| `TemporalResolve` | couleur de scène, G-buffer | couleur de scène accumulée |
| `Lens` | couleur et profondeur de scène | image développée |
| `Annotations` | image développée | image développée |

Les dépendances se déduisent des lectures et écritures déclarées, l'ordre vient de `RenderGraph`, et seules les passes nécessaires à l'image présentée (et au G-buffer s'il est demandé) sont gardées. Le plan est indépendant du GPU et se teste sans adaptateur. `MeshRenderer::last_frame_passes` expose les passes réellement encodées par la dernière trame.

## Shader maillé en modules (`extrem_gpu`)

`mesh.wgsl` est découpé dans `crates/extrem_gpu/src/shaders/mesh/` : `frame`, `vertex`, `light`, `pattern`, `sky`, `fire`, `water`, `surface`, `forward`. `mesh_shader::FORWARD` les concatène dans cet ordre, suivis des modules du ciel, de l'éclairage basé image et des milieux participants (`volumetric/`). Le module de la prépasse (`mesh_shader::GEOMETRY`) reprend ce source tel quel et ajoute `gbuffer.wgsl`.

## Prépasse géométrie et G-buffer (opt-in)

`MeshRenderer::set_geometry_buffers(true)` active une passe dédiée, pour la caméra principale uniquement, qui écrit quatre plans :

| Plan (`GeometryPlane`) | Format | Contenu |
| --- | --- | --- |
| `Depth` | `Depth32Float` | profondeur projetée, 1 hors géométrie |
| `Normal` | `Rgba16Float` | normale monde unitaire (xyz), rugosité (w) |
| `Albedo` | `Rgba8Unorm` | couleur de base linéaire (rgb), métal (a) |
| `Motion` | `Rg16Float` | déplacement UV écran depuis la trame précédente (x à droite, y vers le bas) |

La rugosité vient du matériau quand il existe ; pour l'ancien éclairage elle est déduite de la brillance par `sqrt(2 / (brillance + 2))`. Le mouvement couvre la caméra et les modèles rigides : `render_with_motion` reçoit la matrice de modèle précédente de chaque tirage (vide = scène statique), la caméra précédente est retenue automatiquement et oubliée par `reset_motion_history`, au redimensionnement et à la désactivation. Les déformations produisent leur mouvement : vent du feuillage réévalué à l'instant précédent, hauteurs d'eau de la trame précédente, et pour les maillages déformés sur le processeur le maillage précédent passé à `render_with_history` (`MotionHistory`). Le mouvement est mesuré entre caméras sans gigue sous-pixel ; avec l'anti-crénelage temporel ([ANTICRENELAGE_TEMPOREL.md](ANTICRENELAGE_TEMPOREL.md)) les plans suivent la définition interne. `read_geometry` relit un plan.

Les passes ombrées ne lisent pas ces plans et gardent leur propre profondeur effacée : l'ordre des surfaces à profondeur égale reste celui des tirages. Activer la prépasse ne change donc ni l'image ni la profondeur relue.

## Preuves

- `cargo run -p extrem_gpu --example geometry_prepass -- <dossier>` (requis dans la qualification maillée) : quatre scènes (éclairage historique ; matériaux, ombres, rebond et feuillage ; ciel physique et perspective aérienne ; météo, reflet, fond du bassin, particules, objectif et annotations) donnent une image et une profondeur identiques bit à bit avec et sans prépasse, avec les passes attendues ; la profondeur de prépasse égale celle de la vue ombrée ; normale, rugosité, couleur de base, mouvement d'objet et de caméra, remise à zéro de l'historique sont vérifiés analytiquement ; le mouvement du vent, de l'eau et d'un maillage déformé est comparé à une évaluation CPU.
- Avant/après le découpage, sur le même adaptateur logiciel, les 36 images produites par `mesh_qualification`, `mesh_scene`, `relay` et `studio --headless` ont le même SHA-256, sauf `studio.versions.ppm` dont seule l'heure affichée des versions diffère.
