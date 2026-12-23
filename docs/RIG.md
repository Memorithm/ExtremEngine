# Rigs articulés (`extrem_animation::rig`)

Ce module décrit les squelettes de tous les personnages : bipèdes, quadrupèdes, créatures à pattes multiples, corps sans membres et rigs libres. Il fournit un format d'échange, ses contrôles et des articulations contraintes. Tout producteur de personnages (fichier écrit à la main, gabarit procédural, générateur de personnage à partir d'une image) livre un `RigDefinition`. Le moteur le valide avec `Rig::from_definition`.

## Format `extrem.rig`, version 1

Le format se sérialise en JSON ou en RON via serde. Voici un exemple minimal :

```json
{
  "format": "extrem.rig",
  "version": 1,
  "name": "stick",
  "archetype": "custom",
  "joints": [
    { "name": "a",
      "bind": { "translation": {"x":0,"y":0,"z":0},
                "rotation": {"x":0,"y":0,"z":0,"w":1},
                "scale": {"x":1,"y":1,"z":1} } },
    { "name": "b", "parent": "a",
      "bind": { "translation": {"x":0,"y":1,"z":0},
                "rotation": {"x":0,"y":0,"z":0,"w":1},
                "scale": {"x":1,"y":1,"z":1} },
      "limit": { "kind": "hinge", "axis": {"x":1,"y":0,"z":0}, "min": 0, "max": 2.5 },
      "role": { "part": "shin", "side": "left" },
      "mirror": null }
  ],
  "chains": [ { "name": "leg.L", "joints": ["a", "b"] } ]
}
```

| Champ | Rôle |
|---|---|
| `name` | Nom unique, 1 à 128 octets, sans espace ni caractère de contrôle. |
| `parent` | Nom du parent. Une seule articulation n'en a pas : la racine. |
| `bind` | Transformation de repos relative au parent. L'échelle doit être strictement positive. |
| `limit` | `free` (par défaut), `fixed`, `hinge` (charnière) ou `ball_socket` (rotule). |
| `role` | Rôle anatomique facultatif : `part`, `side` (`center`, `left`, `right`), `limb`, `segment`. |
| `mirror` | Articulation symétrique facultative. |
| `chains` | Suites nommées où chaque articulation est l'enfant de la précédente (bras, jambe, queue). |

Les articulations peuvent être listées dans n'importe quel ordre. Le rig validé les range parents d'abord, en gardant l'ordre de la liste entre frères. `Rig::definition()` renvoie cette forme normalisée, prête à être réécrite.

Conventions : +Y vers le haut, le personnage regarde vers +Z, son côté gauche est en +X. Les gabarits suffixent les noms par `.L` et `.R`.

### Refus

La validation refuse sans rien corriger : format ou version inconnus, rig vide, plus de 1024 articulations, nom invalide ou dupliqué, parent inconnu, deux racines, cycle, transformation non finie ou échelle nulle, limite invalide (axe nul, axes parallèles, intervalle inversé, angle hors de [-π, π]), miroir inconnu, chaîne inconnue ou discontinue. Chaque erreur nomme l'articulation ou la chaîne fautive.

## Articulations contraintes

Une limite s'exprime dans le repère de repos de l'articulation. La rotation locale `r` est comparée à la rotation de repos `b` : `delta = b⁻¹ · r`. Le delta est décomposé en torsion autour de l'axe de l'os puis en balancement perpendiculaire (`delta = balancement · torsion`).

- **Charnière** (`hinge`) : un seul degré de liberté autour de `axis`, entre `min` et `max` radians. Tout mouvement hors de l'axe est retiré.
- **Rotule** (`ball_socket`) : cône elliptique de balancement et torsion bornée. `twist_axis` suit l'os. `swing_axis` donne le premier demi-axe du cône (`swing_limit_1`). Le second (`swing_limit_2`) est porté par `twist_axis × swing_axis`. La torsion peut être asymétrique (`twist_min`, `twist_max`). Hors du cône, le balancement est ramené radialement sur l'ellipse. Un demi-axe nul bloque cette direction.
- **Rotule asymétrique** (`asymmetric_socket`) : comme la rotule, mais le cône porte une portée différente de chaque côté de ses deux axes (`swing_positive_1`, `swing_negative_1`, `swing_positive_2`, `swing_negative_2`). Il est formé de quatre quarts d'ellipse qui partagent leurs demi-axes, si bien que la limite est continue. La hanche du gabarit humanoïde l'utilise : flexion 1,9 rad mais extension 0,35, abduction 0,8 mais adduction 0,4. En miroir, les portées le long du premier axe changent de côté, ce qui donne au membre opposé le mouvement symétrique.
- **Fixe** (`fixed`) : l'articulation garde sa rotation de repos.

`Rig::constrain(&mut pose)` applique toutes les limites et renvoie le nombre d'articulations déplacées. `Rig::admits(&pose, tolérance)` vérifie une pose sans la modifier. La contrainte est idempotente : une seconde application ne déplace rien.

## Gabarits paramétriques

`rig::templates` construit des rigs complets avec rôles, miroirs, chaînes et limites anatomiques :

| Gabarit | Contenu par défaut |
|---|---|
| `humanoid` | 72 articulations : bassin, 3 vertèbres, thorax, 2 cervicales, tête ; mâchoire, langue, yeux, paupières, sourcils, commissures ; clavicules, bras, avant-bras, mains, articulations de torsion ; 5 doigts à 3 phalanges par main ; cuisses, tibias, pieds, orteils. Taille, nombre de vertèbres et de cervicales, doigts, visage et torsions sont réglables. |
| `quadruped` | Colonne, cou, tête, mâchoire, oreilles, yeux ; pattes avant (omoplate, bras, avant-bras, poignet, doigts) et arrière (cuisse, tibia, métatarse, doigts) ; queue articulée. Hauteur au garrot, longueur du corps et nombre de segments réglables. |
| `multiped` | Corps segmenté avec 1 à 32 paires de pattes à 4 segments, mâchoire et 0 à 2 paires d'antennes. |
| `serpentine` | Corps sans membres de 2 à 256 segments avec tête et mâchoire (serpent, anguille, tentacule). |

`RigBuilder` permet de composer un rig sur mesure avec les mêmes outils : `joint`, `pair` (côté gauche décrit une fois, côté droit obtenu par symétrie) et `chain_pair`.

## Mélanges et machine à états

- `blend::blend_many` mélange un nombre quelconque de poses. Les poids doivent être finis et positifs, avec une somme non nulle ; ils sont normalisés. Les rotations sont additionnées dans l'hémisphère de la première pose puis normalisées, ce qui traite `q` et `-q` comme la même orientation.
- `BlendSpace1D` place des clips le long d'un paramètre (vitesse) et mélange les deux voisins. Hors de l'intervalle, le clip extrême est utilisé.
- `BlendSpace2D` répartit des clips sur deux paramètres (vitesse avant et latérale). Les poids sont obtenus par bandes de gradient : chaque échantillon perd son influence linéairement vers chacun des autres, et le minimum de ces bandes est normalisé. Sur un échantillon, son poids vaut exactement 1.
- `sample_synced` lit tous les clips d'un mélange à la même phase normalisée, pour que les pas restent alignés entre marche et course. La durée du mélange est la moyenne pondérée des durées.
- `ClipEvent` place un marqueur nommé à une phase de [0, 1]. `events_crossed` renvoie les marqueurs franchis entre deux phases, une fois par passage, y compris sur plusieurs cycles.

`state_machine::StateMachine` est une définition immuable et partageable : états (clip, espace 1D ou 2D, vitesse, boucle, événements), paramètres (réel, booléen, déclencheur) et transitions (source ou « depuis tout état », conditions, durée de fondu, phase de sortie minimale, reprise de la phase). La définition est validée à la construction : états dupliqués ou inconnus, paramètres absents ou de mauvais type, clips hors de la bibliothèque, valeurs non finies.

Chaque personnage possède un `StateMachinePlayer`. `update` avance les phases, évalue les transitions dans l'ordre de déclaration (celles qui quittent l'état courant, puis celles depuis tout état) et déclenche au plus une transition par pas. Un déclencheur est consommé quand sa transition part. Pendant un fondu, aucune nouvelle transition n'est évaluée et seul l'état de destination émet ses événements. Le fondu suit une courbe à pente nulle aux deux extrémités. `sample` ne modifie rien ; deux exécutions avec les mêmes entrées donnent des poses identiques au bit près.

## Cinématique inverse généralisée

`ik::solver` travaille dans le repère du personnage et modifie les rotations locales d'une pose.

- `solve_chain` et `solve_goals` tournent chaque articulation d'une chaîne, de l'extrémité vers la racine, pour rapprocher l'effecteur de sa cible. Chaque articulation est ramenée dans sa limite à chaque passage. Le pas par articulation est borné (`max_step`) pour éviter les retournements. `solve_goals` traite plusieurs chaînes à la fois, qui peuvent partager des articulations. Le rapport donne le nombre de passages, l'erreur restante et l'atteinte de la cible.
- `fabrik` résout une chaîne de positions sans limites en conservant la longueur des segments. La racine reste fixe ; une cible hors de portée tend la chaîne vers elle.
- `look_at` oriente une suite d'articulations (colonne, cou, tête, ou un œil seul) vers un point. Chaque articulation prend une part de la correction restante et reste dans sa limite. La fonction renvoie l'angle qui reste quand la cible est hors d'atteinte.
- `place_feet` adapte les jambes au sol. La pose de repos définit la hauteur des chevilles au-dessus d'un sol plat en `y = 0`. Le sol est interrogé sous chaque cheville ; le bassin descend pour que le pied le plus bas puisse l'atteindre, chaque jambe est résolue analytiquement dans son plan de flexion, puis le pied s'incline vers la normale du sol dans sa limite. Une jambe sans sol garde sa pose.

## Déplacement racine et reciblage

- `root_motion::extract_root_motion` retire d'un clip la translation horizontale (X, Z) et le lacet d'une articulation, relativement à ses premières clés. Le mouvement vertical, le tangage et le roulis restent dans le clip. Le déplacement extrait (`RootMotion`) donne `delta(de, à, boucle)` dans le repère du personnage à l'instant de départ, y compris sur plusieurs cycles. `apply` l'applique à la transformation monde du personnage. Intégrer de petits pas donne le même résultat qu'un seul grand pas.
- `retarget::RetargetMap` associe les articulations de deux rigs par rôle anatomique, puis par nom. Une articulation associée reproduit le changement de rotation en repère modèle de sa source par rapport à la pose de repos ; une articulation sans source garde sa rotation de repos. La translation du bassin est mise à l'échelle par le rapport des hauteurs de bassin au repos. `RetargetMap::clip` rééchantillonne un clip à une fréquence donnée et peut appliquer les limites du rig cible.
- `retarget::mirror_pose` échange les côtés gauche et droit d'une pose à l'aide des paires de symétrie. Appliqué deux fois, il rend la pose d'origine.

Dans les rôles, `segment` numérote les articulations successives d'une même partie (vertèbres, phalanges, queue) et `limb` les membres répétés (paires de pattes). Deux parties différentes d'une jambe ont chacune `segment = 0`, ce qui permet d'associer les pattes d'un quadrupède aux membres d'un humanoïde.

## Skinning sur la carte graphique

- `dual_quat` fournit la référence CPU du skinning par quaternions duaux : `DualQuat::from_matrix` convertit une matrice de skinning rigide et refuse l'échelle, le cisaillement et la réflexion (`SkinError::NonRigid`). `dual_quaternion_palette` construit la palette d'une pose. `SkinVertex::deform_dual_quaternion` aligne les influences sur l'hémisphère de la première, mélange puis normalise par la partie réelle. Contrairement au mélange linéaire, une torsion d'un demi-tour conserve le rayon d'un membre.
- `extrem_gpu::skinning::GpuSkin` exécute le skinning dans une passe de calcul. Les sommets de repos (position, normale, quatre articulations et poids) sont validés puis téléversés une fois. À chaque image, `upload` reçoit soit des matrices (`modèle × inverse de liaison`, colonnes d'abord) soit des quaternions duaux (`[réel.xyzw, dual.xyzw]`), et `encode` enregistre la passe. La sortie contient deux `vec4` par sommet (position, normale) et sert aussi de tampon de sommets. Une palette refusée laisse la précédente en place. Jusqu'à 1 024 articulations et 1 048 576 sommets.
- `skin_cpu` effectue exactement les mêmes calculs sur le processeur, avec les mêmes contrôles, pour les comparaisons et les hôtes sans carte graphique. Les tests comparent la passe GPU, `skin_cpu` et les références d'`extrem_animation`.

## Import des personnages glTF

`gltf::import_skinned_glb` lit un fichier glTF binaire contenant un maillage articulé et rend un `SkinnedAsset` : squelette, sommets de repos avec quatre influences (poids normalisés), coordonnées de texture, triangles, cibles de déformation, poids par défaut, clips d'articulations, clips de poids des cibles et, s'il est présent, le rig `extrem.rig` intégré par l'export des personnages créés depuis une image.

- Un seul nœud porte à la fois un maillage et une peau ; ses primitives (triangles) sont fusionnées. Les normales absentes sont calculées.
- Les articulations gardent l'ordre du fichier quand chaque parent précède ses enfants, sinon elles sont réordonnées en profondeur et les influences sont renumérotées. Les nœuds fixes situés entre deux articulations, ou au-dessus des racines, sont intégrés à la transformation de liaison de l'articulation et à ses clés d'animation ; la palette de liaison reste l'identité.
- Les échantillonneurs `STEP` et `LINEAR` sont pris en charge (rotations interpolées sphériquement). Les matrices de nœud sont décomposées ; le cisaillement est refusé.
- Le lecteur refuse ce qu'il ne sait pas lire exactement : fichiers externes, extensions requises, splines cubiques, plus de quatre influences, plusieurs maillages articulés, nœud intermédiaire animé, accesseur hors de sa vue, rig intégré dont les articulations ne correspondent pas. Tailles bornées : 256 Mio, 1 024 articulations, 1 048 576 sommets.

`extrem_engine::skinned_character::SkinnedCharacter` joue un `SkinnedAsset` sur la carte graphique : il téléverse une fois les sommets de repos et les cibles de déformation dans `GpuSkin`, puis à chaque image seulement les poids des cibles (`set_morph_weights`) et la palette ; il transforme une pose ou un clip en palette linéaire ou par quaternions duaux (`set_pose`, `play`). Dans la passe GPU, chaque sommet lit la liste de ses décalages (cible, position, normale), ajoute ceux dont le poids n'est pas nul dans l'ordre des cibles, renormalise la normale déplacée (ou garde celle de repos si la somme s'annule), puis est articulé. `morph_cpu` refait ce calcul sur le processeur. Jusqu'à 256 cibles et 4 194 304 décalages ; `update_rest` reste disponible pour remplacer toute la forme de repos. `GpuSkin::previous_output` conserve la sortie de la passe précédente, de même disposition, pour les vecteurs de mouvement ; à la première passe elle est égale à la sortie. Pour dessiner le personnage, `MeshRenderer::set_skinned_mesh(&maillage, Some(skin))` remplace chaque trame les sommets du maillage par la sortie du skin dans toutes les passes et alimente le plan de mouvement (voir docs/ANTICRENELAGE_TEMPOREL.md).

### Dans le moteur

Un personnage importé s'affiche et s'anime par le rendu de maillages du moteur :

- `CharacterModel::from_glb` (ou `new` à partir d'un `SkinnedAsset`) construit le maillage dessiné : couleurs de sommet tirées de la texture de couleur de base (PNG, échantillonnée aux coordonnées de texture, convertie en linéaire) multipliée par le facteur de couleur, normales du fichier, et bornes élargies à la portée du squelette (`character_envelope` : sphère autour de l'articulation racine dont le rayon est le plus long chemin racine → articulations → sommet, augmenté du plus grand déplacement racine des clips), pour que le découpage par la caméra et les ombres ne coupent jamais un membre.
- `spawn_character` place le personnage : transformation, `MeshInstance` et `CharacterInstance` (pose locale, poids des cibles, méthode d'articulation). Chaque personnage placé a sa propre copie du maillage, car le rendu associe une peau par maillage.
- `CharacterAnimator` joue un clip d'articulations et un clip de poids de l'asset ; `animate_characters` (ou `character_animation_system` dans l'étape `Update`) avance le temps et écrit la pose et les poids. Un clip absent laisse la pose en place et renvoie `UnknownClip`.
- `WgpuMeshRenderer` crée pour chaque `CharacterInstance` un `SkinnedCharacter` sur le contexte du rendu, l'associe au maillage (`set_skinned_mesh`), téléverse à chaque image la pose et les poids du visage puis encode toutes les passes d'articulation dans une seule soumission avant le rendu. La sortie de la passe précédente alimente le plan de mouvement. Un personnage qui ne peut pas être mis à jour garde sa pose précédente (`last_character_error`) sans bloquer l'image ; la peau d'un personnage retiré est libérée.

## Cibles de déformation du visage

`morph::MorphSet` regroupe les cibles d'un maillage : chaque `MorphTarget` liste ses sommets (strictement croissants) avec un décalage de position et de normale pour un poids de 1. `apply` ajoute la somme pondérée des décalages au maillage de liaison, avant le skinning, et renormalise les normales touchées. La construction refuse les noms dupliqués, les sommets hors maillage ou désordonnés et les valeurs non finies.

Les poids viennent de trois sources compatibles avec l'animation des articulations :

- `MorphClip` : pistes de poids par cible nommée, avec la même interpolation et le même temps (boucle ou arrêt) que les clips d'articulations ; `bind` résout les noms une fois, `sample` donne les poids. `MorphClip::pulse` passe du neutre à une expression puis revient.
- `face::Expression` : expression nommée (émotion, clignement, visème) ; `MorphSet::expression_weights` traduit ses poids de cibles, ses décalages d'articulations relèvent de `FacePose`.
- `MorphDriver` : une articulation du visage pilote une cible selon sa rotation autour d'un axe, relative à la pose de liaison (0 au premier angle, 1 au second, borné). Une piste qui ouvre la mâchoire joue donc aussi la bouche ouverte. Plusieurs pilotes sur une même cible gardent la valeur la plus forte.

`blend_morph_weights` mélange des listes de poids comme un mélange de poses (poids normalisés) et `add_morph_weights` ajoute une couche additive bornée à [0, 1].

`Expression::morphs_only` construit une expression faite de poids de cibles seuls.

## Visage

Le visage s'appuie sur les cibles de `morph` ci-dessus : il n'existe qu'un seul jeu de cibles par maillage.

- `face::Expression` est le type d'expression unique. Il combine des poids de cibles et des décalages d'articulations du visage (rotation appliquée après la rotation locale, translation ajoutée). `mix_expressions` additionne les poids des cibles d'un `MorphSet` (bornés à [-1, 1], les poids négatifs servent aux formes correctives) et compose les décalages pondérés. `FacePose::apply_joints` les applique à une pose et, avec un rig, ramène les articulations du visage dans leurs limites.
- `standard_expressions` fournit, pour tout rig doté des rôles du visage (mâchoire, paupières, sourcils, commissures), clignement, sourire, froncement, surprise, colère et une expression par visème (`viseme:open_a`…). Les articulations absentes sont ignorées.
- `Viseme` décrit 15 formes de bouche (silence, bilabiale, labiodentale, dentale, alvéolaire, vélaire, postalvéolaire, sifflante, nasale, roulée, a, e, i, o, u). `VisemeTrack::weights` mélange chaque forme avec la suivante sur une durée de co-articulation ; les poids sont positifs et de somme 1.

## Corps physique

`extrem_engine::ragdoll_rig` relie les rigs au moteur de corps rigides.

- `RigRagdoll::build` dérive une poupée de n'importe quel rig validé. Les articulations dont le rôle porte le poids (bassin, colonne, thorax, cou, tête, membres, pattes, queue, ailes, tentacules) reçoivent une capsule, de même que les os assez longs sans rôle. La capsule va de l'articulation à son enfant principal (le premier enfant retenu du même côté, sinon le premier enfant retenu) ; un os terminal s'étend jusqu'à son descendant le plus éloigné. La masse totale est répartie selon le volume des os. Chaque limite devient son équivalent physique : charnière, rotule (cône circulaire égal à la plus grande portée du cône, elliptique ou asymétrique, torsion identique) ou attache fixe. Une articulation libre devient une rotule sans butée utile.
- `body_targets` calcule la pose monde des corps pour une pose d'animation, à passer à `Ragdoll::set_pose` ou `drive_to_pose`. `pose_from_bodies` fait l'inverse : les articulations portant un corps prennent son orientation, le premier corps donne aussi la position du bassin, les autres articulations gardent la pose de base. L'aller-retour est exact.
- `blend_with_physics` mélange l'animation et la pose physique pour les chutes et les relevés.
- Les parties d'une poupée sont placées sur une couche de collision (1 par défaut) ; le monde doit désactiver les collisions de cette couche avec elle-même, les articulations maintenant les parties séparées.

## Mouvement procédural

- `procedural::Gait` fait marcher un nombre quelconque de pattes. Chaque patte a une chaîne, un point de repos au sol dans le repère du corps et un groupe. Un pied reste planté dans le monde jusqu'à ce qu'il soit trop loin de sa cible, puis décrit un arc jusqu'à un point en avance sur elle. Les groupes jouent à tour de rôle et un groupe ne décolle que lorsque tous les autres pieds sont posés : le corps garde toujours un appui (trépied alterné pour six pattes, diagonales pour quatre). Les pieds se posent sur le sol interrogé. `apply` résout chaque patte vers sa cible en respectant les limites.
- `ChainDynamics` donne une inertie aux queues, tentacules, antennes et oreilles : les points de la chaîne suivent leur position animée par des ressorts amortis, gardent la longueur des os, subissent une gravité réglable et sont réécrits en rotations dans les limites. Au repos rien ne bouge ; un mouvement brusque fait traîner la pointe, qui revient ensuite.
- `travelling_wave` fait onduler une chaîne (serpent, anguille, tentacule) : chaque articulation tourne autour d'un axe selon une sinusoïde dont la phase recule le long du corps. Les limites bornent les grandes amplitudes.

## Feuille de route

1. **Format de rig, rotules contraintes et gabarits** — livré, y compris les rotules asymétriques.
2. **Mélange avancé** : mélange à N entrées, espaces de mélange 1D et 2D, machine à états avec transitions synchronisées, événements de clip — livré.
3. **Cinématique inverse généralisée** : chaînes longues par approche itérative respectant les limites, pieds au sol sur terrain, regard tête et yeux, mains sur cible, plusieurs effecteurs — livré.
4. **Déplacement racine et reciblage** : extraction du déplacement de la racine, transfert d'animations entre rigs différents à l'aide des rôles anatomiques — livré.
5. **Skinning GPU** : linéaire et par quaternions duaux dans la couche GPU — livré, avec l'import glTF des peaux, cibles et animations (`gltf`, `SkinnedCharacter`). Les cibles de déformation sont appliquées sur la carte graphique dans la même passe que l'articulation.
6. **Visage** : cibles de déformation, expressions et visèmes pilotés par les articulations du visage — livré (module `morph` pour les cibles, clips de poids et pilotes, `face` pour les expressions mêlant cibles et articulations et pour les visèmes) ; les personnages créés depuis une image ont 19 cibles.
7. **Corps physique** : poupée articulée couplée au moteur de corps rigides, avec transition entre animation et physique — livré.
8. **Locomotion procédurale** : démarche des créatures à pattes multiples, queues et tentacules dynamiques — livré.
