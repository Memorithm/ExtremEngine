# Cœur mathématique et réaction locale de l’olivier

Ce diagnostic accompagne le [prompt de développement](PROMPT_COEUR_MATHEMATIQUE.md). Référence avant modification [a6ea23e](https://github.com/Memorithm/ExtremEngine/tree/a6ea23ee2d2d5f3ac8973aebcd31cc2f67e00e6f).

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

Les 32 sites décrivent une blessure verticale simplifiée. Le champ de gaz 3D préexistant reçoit la source dominante. La flamme combine gaz et détails procéduraux. Le modèle ne simule ni la rupture mécanique du tronc ni un réseau de branches et de racines. Humidité, courant prolongé et seuils sont des indices de scénario sans unités physiques. Pour le jeu interactif, l’état hydrique du sol et le mouillage servent d’approximation initiale si aucun profil n’est fourni. Le modèle ne permet pas de prévoir le risque réel d’incendie.

Les coordonnées, le pool et les files sont des primitives utilisables et testées séparément. La scène Studio reste en coordonnées locales. Le fil de simulation conserve le `World` et le rendu conserve son `RenderGraph`. Restent à migrer le déplacement entre cellules, les travailleurs persistants et le passage des commandes au fil de rendu. Le calcul entier a sa propre garantie de parité. Les opérations flottantes et les images de pilotes distincts exigent des contrôles séparés.

## Reproduction

Depuis la racine du dépôt, sur un poste doté de Rust, de FFmpeg et d’un adaptateur WGPU compatible.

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
