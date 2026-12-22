# Skeletal Animation Subsystem (`extrem_animation`)

## Observer le pilote dans Studio

1. Lancez une scène avec **F5**. Ouvrez **Paramètres** si les panneaux sont masqués. Si la lune occupe le panneau de gauche, fermez **Climat**.
2. Cliquez sur **Squelette** à côté de **Pilote**. Les traits verts relient les articulations de la pose affichée. Les points ambre indiquent leurs pivots. Le dessin est superposé à la vue, y compris derrière les surfaces. Il se masque en vue photo et en plongée.
3. Déplacez le personnage avec les flèches. Maintenez **Maj** pour courir et utilisez **Espace** pour sauter. Le panneau distingue repos, marche, course, envol, descente, réception et nage.
4. Appuyez sur **P**, puis **Pas suivant**. **Mémoriser** et **Restaurer** permettent de comparer deux reprises. Relancer le jeu crée une horloge neuve.

## Contrat de mouvement

Le point d’entrée est `extrem_engine::animation::biped`. Un `BipedRig` immuable peut être partagé. Chaque personnage a son propre `Motion`. À chaque pas de 1/120 s, Studio fournit le déplacement horizontal effectif après collision, la vitesse verticale, le contact au sol et la nage. Le modèle garde le bassin, la colonne, le thorax et la tête ainsi que trois articulations par membre. Les 31 pièces rigides de la combinaison sont fixées à leurs os dans le repère de repos.

Le cycle de marche est piloté par la distance. Marche et course sont lues à la même phase. Les épaules, les coudes et les poignets utilisent des pistes de rotations. Un masque limite les transitions du haut du corps aux descendants du thorax. Le bassin descend pour conserver la portée des jambes. La vitesse de chute pilote une flexion amortie à la réception. L’animation ne déplace jamais le corps physique.

Les chevilles suivent une cible calculée sur le plan de support. Le recul du pied compense le déplacement du corps pendant l’appui en ligne droite à vitesse stabilisée. Les virages, les transitions et les sols inclinés ne bénéficient pas de ce verrouillage. Le pilote reste porté par sa boîte de collision, sans collision par membre.

### Appuis et empreintes

`Motion::feet()` retourne les deux cibles de cheville dans le repère du personnage, gauche puis droite. La cinématique inverse et les empreintes lisent les mêmes cibles au pas de simulation. Une prise d’appui pendant un déplacement ou une réception déclenche une vérification de la surface sous la semelle. La marque utilise la position et l’orientation de la chaussure. La pause, les lectures de pose et les appuis maintenus ne génèrent aucune nouvelle empreinte.

En marche stabilisée, chaque pied reste au sol pendant 0,68 / 1,28 du cycle, soit 53,125 %. Le décalage d’un demi-cycle laisse toujours au moins un appui. En course à 5,6 unités par seconde, le rapport passe à 0,54 / 2,52 et laisse une phase de suspension. Sous 1,5 unité par seconde, la distance parcourue par le pied et la longueur du cycle sont réduites dans la même proportion.

Les tests vérifient 360 pas après stabilisation pour chacune des vitesses 0,12, 0,6, 1,5, 3,1, 3,99, 4 et 5,6. Ils comparent les cibles aux chevilles après résolution, le maintien en coordonnées monde, les doubles appuis et les suspensions. Dans Studio, un autre test compare les empreintes avec un puis quatre pas physiques par image.

## Réutilisation

- `ik::two_bone` calcule une articulation intermédiaire dans le plan défini par une cible et un point de guidage. Il rapproche les cibles inaccessibles sans étirer les segments. Une cible confondue avec la racine est refusée.
- `layers::JointMask` sélectionne une branche ou des poids individuels. `LocalPose::layered` permet le remplacement ou l’ajout d’un écart local par rapport à une pose de référence.
- `skin::deform` déforme les positions et les normales sur CPU avec quatre influences au maximum. La somme des poids doit être égale à un à 0,0001 près. Les normales utilisent l’inverse transposée de la partie linéaire mélangée. Une erreur renvoie l’indice du sommet et sa cause. La combinaison rigide utilise directement les transformations des os.
- La lecture d’une pose ne change aucune horloge. Les tests comparent deux rejeux de 522 pas depuis une même sauvegarde en vol. L’égalité est vérifiée dans une même exécution.

## Reproduire les essais

```sh
cargo test --locked -p extrem_animation
cargo test --release --locked -p extrem_animation --test character
cargo test --locked -p extrem_engine --bin studio play::
cargo run --locked -p extrem_engine --bin studio -- --headless controle.ppm
```

La dernière commande écrit notamment `controle.skeleton.ppm`. Au pas 240 en pause, elle vérifie que l’affichage du squelette change la vue et que sa désactivation restaure les pixels de la scène.

## Implemented runtime contracts

- `Skeleton` / `Joint`: topologically ordered hierarchy with finite bind transforms and inverse-bind matrices.
- `Track<T>` / `Keyframe<T>`: strict time ordering; duplicate times are rejected.
- `AnimationClip`: finite non-negative duration and finite values; rotation keys must contain normalized quaternions.
- `LocalPose` / `ModelPose`: exact pose-length validation against the skeleton; mismatched poses fail instead of being truncated.
- sampling: invalid joint targets and non-finite sample times return `AnimationError` rather than being ignored.
- quaternion interpolation: `Linear` uses shortest-hemisphere normalized linear interpolation (`nlerp`); `Slerp` uses shortest-path spherical interpolation.
- pose blending: translation/scale lerp and quaternion slerp after shape validation.
- matrix palette: `model_transform * inverse_bind_matrix`, returned only when pose and skeleton sizes agree.
- `AnimationPlayer`: runtime delta/time/playback rate are checked for finite values.

The current matrix palette is a CPU data product ready to feed a future LBS shader. This does **not** mean GPU skinning is implemented yet.

## Adaptive execution research contracts

The `adaptive` module contains experimental extension contracts for EEFP/VPAE. These names are working research labels and are not novelty claims.

`AdaptiveDomain` now models a transaction boundary:

```text
CHECKPOINT
→ OBSERVE
→ PROPOSE
→ VALIDATE
→ APPLY
→ VERIFY
→ COMMIT
          └─ failure → ROLLBACK
```

`ProgressiveEvaluator` provides a separate VPAE-style decision surface:

```text
hard invariants false → Recover
hard invariants true  → observe → Continue | Accept | Recover
```

No learned policy is bundled. Hard correctness invariants are deliberately separate from frame-budget objectives.

## Rigs articulés

Le format d'échange des squelettes, les rotules contraintes et les gabarits de personnages sont décrits dans [RIG.md](RIG.md), avec la feuille de route de l'animation avancée.

## Deferred work

- generic glTF/GLB skin and animation import;
- animation events/notifies;
- general N-way blends;
- root motion;
- authored animation graphs;
- terrain queries per foot, multi-chain constraints and retargeting;
- morph targets;
- actual GPU LBS/DQS shaders;
- motion matching and Recovery-Aware Motion Matching experiments.

## Prévisualiser le squelette exporté

Après avoir exporté un personnage depuis des PNG dans un projet nommé,
ouvrez **Personnages → Prévisualiser le dernier squelette**. Studio lit
le fichier natif `Personnage.rig.json` du dernier lot et joue un exercice
de marche sur les articulations du rig ajusté. **Pause** arrête le temps ;
**Échap** revient à l’éditeur sans modifier le projet. Si le lot contient
aussi le `Personnage.glb` natif, Studio vérifie qu’il correspond au rig et
déforme son maillage avec le même exercice. Le filaire affiche au maximum
512 triangles répartis dans le maillage ; le panneau indique la couverture
exacte. Un GLB présent mais incohérent est refusé. Sans GLB, seul le squelette
est affiché. Cet aperçu ne charge ni les textures, ni les animations externes
et ne crée pas de PNJ.

### Jouer un clip natif dans l’aperçu

Dans le même écran, **Marche** et **Salut** jouent des clips intégrés sur
le squelette ajusté et, s'il existe, son maillage GLB. Les boutons de **0**
à **100** placent la tête de lecture par pas de 10 % et mettent en pause ;
**Lecture** reprend en boucle. Aucune modification du projet.

Pour jouer un clip personnalisé, ajoutez `Personnage.clip.json` à côté de
`Personnage.rig.json` dans le dernier `Assets/Personnages/Export-NNN`, puis
ouvrez de nouveau l’aperçu et cliquez sur **Clip du projet** :

```json
{
  "version": 1,
  "name": "Lever le bras",
  "duration_seconds": 2,
  "rotations": [
    {
      "joint": "upper_arm.R",
      "keys": [
        {"at": 0, "delta_xyzw": [0, 0, 0, 1]},
        {"at": 1, "delta_xyzw": [0, 0, -0.38268343, 0.92387953]},
        {"at": 2, "delta_xyzw": [0, 0, 0, 1]}
      ]
    }
  ]
}
```

Les rotations sont des quaternions unitaires locaux, relatifs à la pose de
liaison. Le lecteur applique les limites articulaires du rig. Les cibles
sont des noms exacts de joints ; les clés sont strictement croissantes en
secondes et incluses dans la durée. La version 1 accepte jusqu’à 64 pistes
de 64 clés, 128 Kio et des durées de 0,1 à 60 s. Une piste par joint.
Un fichier invalide est signalé sans remplacer les clips intégrés. Pas
encore de pistes de translation/échelle, de timeline d’édition ni d’import
de clips glTF. Le clip personnalisé de l’aperçu ne pilote pas le PNJ en jeu.

### Faire jouer le personnage exporté comme PNJ

1. Dans un projet nommé, exportez le personnage et placez un objet repère
   à la hauteur voulue sur un sol accessible. Transformez-le en PNJ dans
   **Personnages**, puis définissez un but et, si nécessaire, un retour
   de patrouille.
2. Sélectionnez le PNJ et choisissez **Personnages → Lier le dernier export
   au PNJ sélectionné**. **Annuler**, **Rétablir** et **Délier** gèrent le lien.
3. Enregistrez puis lancez **F5**. Le jeu remplace le repère par toutes les
   faces du maillage du GLB natif. Le PNJ s’oriente dans le sens du trajet
   et alterne pose de repos et huit poses de marche pré-calculées. Le
   repère d’auteur ne change pas. Le projet retient le numéro d’export
   exact, même si un export plus récent existe ensuite.

Si le GLB lié est absent, invalide ou incompatible avec le squelette,
le lancement refuse ce PNJ et indique le lot à réparer ou à délier, sans
le substituer silencieusement. Limites : quatre exports distincts par
session, 24 576 sommets et 147 456 indices par export. Les PNJ partageant
un export réutilisent les mêmes maillages. Le rendu utilise le matériau
standard, pas les textures GLB ; le clip personnalisé est réservé à
l’aperçu. Il s’agit d’une marche à poses discrètes, pas d’un mélange de
clips ni d’une simulation de peau GPU.
