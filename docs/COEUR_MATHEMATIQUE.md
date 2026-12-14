# Cœur mathématique et réaction locale de l’olivier

Ce diagnostic accompagne le [prompt de développement](PROMPT_COEUR_MATHEMATIQUE.md). Référence avant modification [a6ea23e](https://github.com/Memorithm/ExtremEngine/tree/a6ea23ee2d2d5f3ac8973aebcd31cc2f67e00e6f).

## Fente longitudinale et échanges entre matériaux

L’incrément du 14 décembre 2026 part de [9a4f9e2](https://github.com/Memorithm/ExtremEngine/commit/9a4f9e21ebc670df8ad9a6de8b96905cdf65416f). Dans cette référence, `Bark::strike` ne mémorisait qu’un contact et une dose thermique. Le maillage restait entier. Dans `mesh.wgsl`, le sillon changeait la couleur de la surface. Deux impulsions à dose égale ne pouvaient donc jamais ouvrir le tronc différemment.

L’[Université du Maryland, 1er mars 2023](https://www.extension.umd.edu/resource/lightning-damage) décrit des ruptures avec ou sans noircissement visible et la possibilité de brûlures internes. [B. Zoletto et coll., 15 juin 2023](https://doi.org/10.1002/ece3.10210) décrivent des plaies longitudinales, parfois ramifiées, chez des arbres tropicaux et présentent la vapeur comme une explication possible. Ces observations motivent la séparation des effets. Elles ne fixent aucun seuil pour l’olivier.

### Calcul et hypothèses

- `crates/extrem_physics/src/bark/olive.rs` ajoute `Olive`. Au contact, pour les sites 1 à 12, la charge est la partie entière de l’impulsion confinée multipliée par l’eau locale divisée en premier par 257, le tout divisé par 255. La résistance vaut 53 plus le combustible entier divisé par 2 048 et tronqué, plus dix fois la distance au site 6. L’ouverture cible vaut quatre fois l’excès positif, bornée à 255 et conservée au maximum historique. L’ouverture courante progresse de 100 au plus par pas à 30 Hz. Tous ces paramètres sont des choix visuels. Cette loi ne calcule ni la pression réelle ni l’énergie de fracture.
- Le contact thermique reste identique pour deux impulsions mécaniques de confinement différent. Avec 156 d’humidité, sans cavité, un combustible intact et une impulsion de 80 ou 255, les charges au site 6 sont respectivement 48 et 156. La résistance vaut 84. On obtient les cibles 0 et 255. Le premier écart de cible est au contact, celui d’ouverture au premier pas. Au troisième pas, soit 0,1 s simulée, le second cas atteint sa pleine ouverture. Les indices ne représentent ni des millimètres ni des degrés.
- Chaque axe a 32 sites. `Olive::position` les place dans un repère entier de hauteur 3 100. Deux branches partent des sites 12 et 10 du tronc, une racine du site 0. La litière touche le site 5 de la racine. Le bois interne facultatif se raccorde au site de cavité. Cela représente 160 ou 192 sites actifs pour six emplacements fixes. Les coordonnées schématiques donnent la position des sources. Seuls les contacts explicites conduisent la chaleur. La proximité géométrique ne crée aucun lien.
- Les quatre premières jonctions, disjointes, échangent la différence signée des indices de chaleur, divisée par 64 ou par 32 pour la litière et tronquée vers zéro. Le contact facultatif de la cavité utilise ensuite le diviseur 256. Son ordre importe si le site est partagé. Les résidus restent à la source. `bark.rs` avance ensuite chaque ligne, avec une disponibilité d’oxygène imposée par axe. La racine ne reçoit pas directement la pluie. Les réserves de bois et d’eau sont distinctes du sol.
- `Balance` compte par opération les entrées, la réaction, le refroidissement effectivement prélevé, les pertes aux extrémités, la convection sortante et les excès écrêtés. La chaleur finale plus les trois postes de perte doit égaler la chaleur initiale plus la dose et la réaction. Les deux côtés sont vérifiés en u64. Il s’agit d’un bilan des indices thermiques, sans bilan énergétique de la fracture ou de la chimie réelle.
- Aucun tas dans les pas du réseau. Les tableaux ont une taille fixe. L’instantané `OLV1` de 1 888 octets contient l’en-tête, la cavité (255 si absente), l’axe dominant, six indices d’oxygène, les 32 ouvertures et les 32 cibles, puis six lignes `BRK1` en petit-boutiste dans l’ordre tronc, est, ouest, racine, litière, poche. La comparaison entre Rust et SSE2 porte sur l’état entier, pas sur les pixels d’autres pilotes.

### Application et limites

Dans `crates/extrem_engine/src/bin/studio/`, `play/climate.rs` conserve le modèle d’un seul arbre et relaie le maximum local de flamme, puis de fumée et de vapeur en cas d’égalité. L’immersion est mémorisée jusqu’au prochain pas matière. `play.rs` conserve l’identité ECS et compare le profil publié. `main.rs` déclenche l’extraction hors du calcul à pas fixe. `olive.rs` repart du maillage intact pour dédoubler une lèvre sur les onze anneaux et creuser deux parois avec 44 sommets et 40 triangles supplémentaires. Ces allocations interviennent au changement de profil. Le contrôle initial sur l’arbre de l’atelier a décelé une ouverture sur la face arrière malgré une différence de pixels. La couture est maintenant choisie sur la face du contact (+Z monde) en projetant cette direction dans le repère du tronc, indépendamment de la caméra. Le test de rotation reprend notamment l’angle de cet arbre. Vue, ombre et reflet utilisent la même géométrie. Les autres instances gardent leur maillage partagé.

La largeur, la profondeur des faces et la position de la couture sont artistiques. La couronne reste attachée. La collision simplifiée du tronc et les trajectoires des gouttes ne sont pas recalculées sur les lèvres. Le profil de charbon affiché suit le tronc. Un seul foyer volumétrique représente le réseau, avec une projection approchée des sources latérales. Ni la chute complète de l’arbre ni l’éjection d’éclats ne sont simulées. Les étapes suivantes concernent la collision locale, l’étalonnage sur éprouvettes et la représentation de sources multiples. L’ordre de migration du [cahier des charges](PROMPT_COEUR_MATHEMATIQUE.md) reste applicable pour les coordonnées, le graphe de tâches et le rendu.

### Rejouer les témoins

`play/studies.rs` fixe la géométrie (graine 84361), l’heure initiale (15 h 38), le vent local (commande 2), l’humidité (156) et le courant (0 sauf pour la cavité sèche, 250). Le temps simulé avance de six pas de 1/120 s par image. Les films ont 160 images à 20 i/s. La frappe précède les mises à jour de l’image 32 à 1,6 s. L’averse du cas sec commence à l’image 106. Les 111 premiers pas matière après la frappe ont donc lieu avant cette averse. Le temps de calcul mural se mesure séparément.

| Étude | Variable | Images du contrôle `-check` |
|---|---|---|
| `olive-wet` | Impulsion 80, pluie 1 | 20, 32, 55, 89, 149 |
| `olive-split` | Même situation, impulsion 255 | 30, 32, 33, 55, 149 |
| `olive-split-detail` | Même simulation, caméra rapprochée et éclair masqué | 30, 32, 33, 55, 149 |
| `olive-dry` | Impulsion 80, cavité 8, courant prolongé et pluie 0 puis 3 | 20, 32, 55, 89, 149 |

```bash
set -euo pipefail
git rev-parse HEAD
rustc -vV
cargo test --locked -p extrem_physics --all-targets
cargo test --locked -p extrem_engine --bin studio
cargo run --locked --release -p extrem_physics --example olive_replay > olive.csv
cargo build --locked -p extrem_engine --bin studio
for mode in olive-split-detail olive-split olive-wet olive-dry
do
  target/debug/studio --studies "$mode-check" > "$mode-check.rgba"
  test "$(wc -c < "$mode-check.rgba")" -eq 18432000
  target/debug/studio --studies "$mode" > "$mode.rgba"
  test "$(wc -c < "$mode.rgba")" -eq 589824000
  frames="20 32 55 89 149"
  if [[ "$mode" == olive-split* ]]; then frames="30 32 33 55 149"; fi
  for i in $frames; do
    dd if="$mode.rgba" bs=3686400 skip="$i" count=1 status=none
  done | cmp - "$mode-check.rgba"
  ffmpeg -nostdin -v error -f rawvideo -pix_fmt rgba -s 1280x720 -r 20 -i "$mode.rgba" \
    -c:v libx264 -crf 12 -pix_fmt yuv420p -movflags +faststart "$mode.mp4"
  ffmpeg -nostdin -xerror -v error -i "$mode.mp4" -f null -
  test "$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 "$mode.mp4")" = 160
done
```

Pour comparer exactement la même vue sans éclair, les modes `olive-wet-clip` à gauche et `olive-split-clip` à droite gardent les 960 pas et extraient uniquement les images 20 à 67 incluses à 480 × 540. Les témoins `-check` correspondent aux images originales 30, 32, 33, 45 et 65, soit 10, 12, 13, 25 et 45 dans la coupe. Le montage dure 2,4 s, dont 0,6 s avant la frappe.

```bash
for m in olive-wet-clip olive-split-clip
do
  target/debug/studio --studies "$m" > "$m.rgba"
done
ffmpeg -nostdin -v error -f rawvideo -pix_fmt rgba -s 480x540 -r 20 -i olive-wet-clip.rgba \
  -f rawvideo -pix_fmt rgba -s 480x540 -r 20 -i olive-split-clip.rgba \
  -filter_complex hstack -c:v libx264 -crf 12 -pix_fmt yuv420p -movflags +faststart comparaison.mp4
```

Le programme Rust `examples/olive_replay.rs` de la crate physique écrit 360 pas par variante, y compris les témoins sans courant, sans averse ou sans cavité. Il utilise un vent d’indice 20 et suppose la pluie à découvert. La colonne `used` cumule le combustible consommé. Les autres termes du bilan s’appliquent à un pas. `examples/bark_bench.rs` ajoute le réseau aux deux comparateurs historiques et donne l’écart interquartile. Le débit concerne des arbres entiers pour la série `olive`. Les compteurs matériels et le nombre d’allocations requièrent une instrumentation distincte. La taille de la structure ne mesure pas le pic mémoire du processus.

## Pourquoi l’arbre s’embrasait

Dans `crates/extrem_engine/src/bin/studio/play/climate.rs`, `Climate::strike` commandait directement le feu, une chaleur initiale de 0,36, une dégradation de 0,08 et 52 particules incandescentes. Ensuite `Fuel::advance` augmentait un unique coefficient. Les fonctions `consumed` et `flame_volume` de `crates/extrem_gpu/src/mesh.wgsl` transformaient ce coefficient en front animé et en perte de feuillage. Le tronc lui-même figurait parmi les abris testés par le foyer.

L’incrément sépare la frappe et les effets qu’elle peut produire. Le tronc cesse de faire écran à sa propre pluie. Un toit extérieur reste pris en compte. Le brasero et l’allumage manuel de l’ancienne étude `fire` conservent leur logique. Le changement vise les arbres frappés dans les scènes où le foyer de la simulation est placé au pied de l’arbre.

## Ce qui est mesuré dans la nature

- UC IPM, University of California, [Lightning](https://ipm.ucanr.edu/home-and-landscape/lightning/), date de publication non indiquée, consultation le 14 décembre 2026. La blessure peut inclure une bande d’écorce détachée, une fente ou des dégâts internes peu visibles.
- F. J. Pérez-Invernón et coll., 2023, [On the Role of Continuing Currents in Lightning-Induced Fire Ignition](https://doi.org/10.1029/2023JD038891). L’étude associe certains courants prolongés à une probabilité d’allumage plus forte. La durée du flash visible ne suffit pas pour décider du résultat.
- N. Pineda et coll., 15 septembre 2022, [Characterising the holdover phase of lightning-ignited wildfires in Catalonia](https://doi.org/10.1016/j.agrformet.2022.109111). L’humidité intervient dans le passage à la flamme. Leur dénominateur est l’ensemble des éclairs nuage-sol étudiés dans une région, toutes cibles confondues.
- J. V. Moris et coll., 2023, [A global database on holdover time of lightning-ignited wildfires](https://doi.org/10.5194/essd-15-1151-2023). Un feu couvant dans les couches organiques peut précéder la détection. Les sources ci-dessus ne fournissent aucune calibration spécifique à une cavité d’olivier.

## Modules, contrats et limites

Tous les chemins du tableau sont relatifs à `crates/`.

| Code | État vérifiable |
|---|---|
| `extrem_kernels/src/lib.rs`, `src/sse2.rs` | `Line` de 32 entiers u16 sur 64 octets. Référence Rust et routine SSE2 Linux x86-64, convention System V dans la fonction Rust appelante. Aucune frontière FFI. |
| `extrem_physics/src/bark.rs` | `Bark::strike` dépose une dose, `Bark::tick` calcule le bilan local à 30 Hz. `snapshot` produit 302 octets BRK1 en ordre little-endian sans padding. |
| `extrem_engine/src/bin/studio/play/climate.rs` | Une zone active suivie par arbre de démonstration. La frappe alimente le modèle. Le maximum local pilote la source de fumée et de flamme. |
| `extrem_gpu/src/mesh_renderer.rs`, `mesh.wgsl` | Profil complémentaire de 48 octets dont 32 indices de carbonisation. Blessure et bois consumé distincts. Aucune suppression générale du feuillage sur le chemin foudre. |
| `extrem_math/src/coordinates.rs` | `WorldPoint` en mm i64, cellules de 256 m et soustraction contrôlée avant conversion en mètres f32. Rayon admissible de 4 096 m par axe. |
| `extrem_physics/src/grove.rs` | `Grove<CAP>` est une arène bornée par cellule avec entrées alignées et identité ECS générationnelle. Stockage fourni par l’appelant. Choisir la capacité en fonction du budget mémoire. |
| `extrem_app/src/task_graph.rs` | DAG de 64 tâches au maximum, vérification des cycles, vagues déterministes et files à masques atomiques sur cible compatible. La fin de la vague exige une barrière ou une jonction explicite. |
| `extrem_physics/tests/grove_schedule.rs` | Deux vagues sur huit cellules, comparaison des sorties publiées en série et avec quatre travailleurs à portée lexicale. Les fils sont créés par le test. |
| `extrem_physics/examples/bark_bench.rs` | Comparaison par paires de la ligne seule puis du pas complet de 256 profils. |

### Calcul

Pour chaque cellule, le flux par face vaut la partie entière de la chaleur divisée par 64. Partant de l’état précédent, retrancher deux flux sortants et ajouter les deux flux voisins. Le voisin extérieur est froid. Sans apport ni perte, la somme diminue exactement des flux aux deux extrémités. La contribution locale est ensuite ajoutée avec saturation, puis le refroidissement retranché avec saturation. Aucun débordement circulaire intermédiaire n’est requis. Les pas de consommation ne régénèrent pas de combustible. L’évaporation et l’eau absorbée modulent les pertes. Le dégagement de gaz doit franchir un seuil avant de rendre une flamme visible.

L’assembleur lit quatre blocs alignés de 16 octets. Les lectures voisines non alignées démarrent aux octets 2, 14, 18, 30, 34 et 46. Des décalages de registres ferment les extrémités. Les sources sont empruntées en lecture, la destination est distincte. XMM0 à XMM2 sont déclarés modifiés. Le bloc ne touche ni à la pile ni aux drapeaux et ne fait aucun appel. Les autres configurations, dont AArch64, Windows, WASM et Miri, utilisent le chemin Rust. La règle globale d’interdiction du code non sûr reste en vigueur dans les crates initiales.

### Périmètre

La ligne historique de 32 sites reste accessible via `Bark`. Studio utilise désormais le réseau décrit en tête de ce document. Le modèle ne permet pas de prévoir le risque réel d’incendie.

Les coordonnées, le pool et les files sont des primitives utilisables et testées séparément. La scène Studio reste en coordonnées locales. Le fil de simulation conserve le `World` et le rendu conserve son `RenderGraph`. Restent à migrer le déplacement entre cellules, les travailleurs persistants et le passage des commandes au fil de rendu. Le calcul entier a sa propre garantie de parité. Les opérations flottantes et les images de pilotes distincts exigent des contrôles séparés.

## Reproduction

Depuis la racine du dépôt, sur un poste disposant de la chaîne de compilation, d’un encodeur vidéo et d’un adaptateur graphique compatible.

```bash
set -euo pipefail
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo build --release --locked -p extrem_physics --example bark_bench
BARK_RAW=1 target/release/examples/bark_bench 2>ticks.csv
cargo build --locked -p extrem_engine --bin studio
for mode in olive-wet olive-dry
do
  target/debug/studio --studies "$mode" | ffmpeg -y -v error -f rawvideo -pix_fmt rgba -s 1280x720 -r 20 -i - -c:v libx264 -crf 12 -pix_fmt yuv420p -movflags +faststart "$mode.mp4"
  ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames "$mode.mp4"
done
```

Le banc alterne l’ordre Rust et natif, ignore une paire de chauffe et mesure 21 paires de 180 pas. Les échantillons sont en nanosecondes par lot. Les colonnes de `ticks.csv` donnent le test, le chemin, la répétition, le pas et sa durée. Les percentiles utilisent le rang supérieur. Le débit divise le nombre de profils par le temps cumulé. Le ratio affiché est la médiane des 21 rapports des durées cumulées Rust sur natif. Le test vérifie l’égalité des états finaux après chaque paire. Ces temps ne représentent pas la latence complète d’une image. Sur Linux avec compteurs matériels disponibles, utiliser `perf stat -e cache-references:u,cache-misses:u -- target/release/examples/bark_bench`. Le résultat global de cet appel mélange les deux chemins. Écarter les compteurs logiciels de remplacement.

Les études génèrent chacune 160 images en 8 secondes. L’impact arrive à l’image 32 et le gros plan à l’image 46. Dans le premier cas, le profil est humide et l’échauffement supplémentaire est nul. Dans le second, le site 8 et ses voisins ont moins d’eau, l’échauffement est prolongé et une averse commence à l’image 106. Les deux films illustrent des combinaisons différentes. Les tests unitaires isolent les facteurs. Les commandes `olive-wet-check` et `olive-dry-check` sélectionnent les indices 20, 32, 55, 89 et 149 pour les contrôles sur le même moteur.
