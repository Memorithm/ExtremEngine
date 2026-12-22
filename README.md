# ExtremEngine

**Branche commune [main](https://github.com/Memorithm/ExtremEngine/tree/main)**

Jeux 3D, simulation scientifique, édition de scènes et visualisation partagent le même moteur Rust. Les produits choisissent leurs modules et leur backend. Les tests sans fenêtre, le rendu hors écran et la présentation native suivent le même cycle de simulation. Le [module WebAssembly](docs/WEB_RUNTIME.md) prépare un canvas WebGPU et utilise le présentateur de validation. Le rendu du jeu dans un navigateur reste à intégrer.

## Installer Extrem Studio sur Windows

Dans [la CI de la branche principale](https://github.com/Memorithm/ExtremEngine/actions/workflows/ci.yml?query=branch%3Amain), ouvrez la dernière exécution réussie et téléchargez l’artefact `studio-windows-x64-installer-…`. Il faut être connecté à GitHub. Décompressez l’archive, puis exécutez `ExtremStudio-Setup-x64.exe`. Le programme s’installe pour votre compte, sans droit administrateur, et crée un raccourci **Extrem Studio** dans le menu Démarrer. Il se désinstalle depuis **Paramètres → Applications** sans supprimer vos fichiers de projet.

L’archive contient l’empreinte SHA-256 de l’exécutable. Cet installateur de CI n’est pas signé. Pour utiliser Studio sans installation, choisissez plutôt l’artefact `studio-windows-x64-release-…` et lancez `studio.exe`.

## Extrem Studio 14 · optique et matières

```sh
cargo run --release --locked -p extrem_engine --bin studio
```

Le bouton **Projets** ouvre le [gestionnaire de projets](docs/projets.md). Nommez une scène de départ, créez son dossier ou reprenez un projet existant. Les versions et les ressources de chaque projet restent séparées. Pour démarrer avec un parcours jouable ou créer un monde depuis un assistant local, voir [Créer des mondes et des jeux](docs/STUDIO_MONDES.md).

Dans **Atelier**, appuyez sur **F5** puis **E** pour rejouer la chute vue au ras de l’eau. Appuyez de nouveau sur **E** pour revenir. Pour la [photographie à ouverture finie et le développement hors ligne](docs/STUDIO_SIMULATION.md#prise-de-vue), Studio peut aussi figer le pas 125 et produire un négatif numérique de la scène.

### Examiner le mouvement du pilote

Lancez une partie avec **F5**. Dans le panneau **Pilote**, cliquez sur **Squelette** pour superposer les 16 articulations à la combinaison. Avancez avec les flèches, maintenez **Maj** pour courir et sautez avec **Espace**. **P** puis **Pas suivant** permettent de décomposer la réception. Dans **Lagon**, rejoignez le bassin pour observer la nage. [Animation, appuis et limites](docs/ANIMATION.md).

### Essayer les matériaux dans l’atelier

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --atelier
```

1. Lancez le jeu avec **F5**. Observez les cinq chutes, puis cliquez sur **Relâcher** pour les répéter en conservant les marques. Dans le bassin, le bloc de bois flotte et le bloc d’acier coule.
2. Appuyez sur **P** pour comparer la même image avec et sans **Usure**, puis avec et sans **Poussière**. **R** masque le personnage et les commandes.
3. Reprenez avec **P**. Dans **Paramètres**, inversez le vent, puis augmentez la pluie. Les grains de sable rebondissent près du sol, les particules fines restent en suspension et les précipitations interrompent les nouveaux soulèvements.

4. Depuis le départ de l’atelier, maintenez **←** un peu plus d’une seconde pour contourner le brasero par la gauche, puis **↑** vers le sable. Orientez la caméra vers les pieds avec le bouton droit. Sautez avec **Espace** puis observez la paire d’empreintes à la réception. Le compteur **Traces** indique le total depuis le début de la session.
5. Pour comparer le sol sec et le sol mouillé, traversez le bassin en sautant par-dessus la bordure et ressortez sur les dalles ou le ponton. Les semelles sèchent au fil des pas. Les traces restent temporaires.

### Observer le ciel depuis la baie

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --lune
```

Appuyez sur **F5**, puis sur **R** pour masquer le personnage et les commandes. Une deuxième pression rétablit la vue de jeu. La baie démarre à 20 h sous la pleine lune, horloge arrêtée. Choisissez **Soir** puis **Horloge** pour regarder le soleil passer derrière les sommets et la lune se lever. Les touches **−** et **+** du panneau Lune changent sa phase. Vous pouvez isoler les étoiles et les reflets des astres sans arrêter les vagues.

### Explorer le climat

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --climat
```

Appuyez sur **F5**. Dans **Climat**, désactivez **Horloge** pour conserver l’heure et **Cycle** pour conserver la saison. Sélectionnez **Tempête**, **Cyclone** ou **Sécheresse**. En **Hiver**, augmentez les précipitations pour observer la neige, puis passez au printemps sans pluie pour la voir fondre. Les éclairs sont facultatifs et désactivés au démarrage. Consultez le [contrat de simulation](docs/STUDIO_SIMULATION.md) pour les limites et la reproduction des essais.

### Marcher sous la pluie

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --averse
```

1. Lancez **Jouer** avec F5 et attendez trois secondes. La terrasse reflète le personnage, les arbres et le pavillon. La couche d’eau affichée sous **Sol mouillé** est une estimation de la simulation.
2. Marchez vers la gauche pendant une seconde. Le toit abrite la même dalle. Revenez vers la droite puis appuyez sur **P**. Comparez les dalles en activant et désactivant **Sol mouillé**. La commande conserve l’eau accumulée.
3. Reprenez avec **P** puis sélectionnez **Ciel dégagé**. Le vent accélère le séchage. La commande **Reflets** agit aussi sur les dalles à hauteur du bassin. Échap rend la terrasse à l’éditeur. Le toit, le banc et les jardinières sont modifiables.

### Explorer le bassin profond

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --lagon
```

Le pavillon standard conserve sa profondeur de 26,5 cm. La variante **Lagon** porte la profondeur à 2,665 m. Lancez le jeu avec **F5**, avancez vers le centre du bassin puis maintenez **Ctrl** pour plonger. Le clic droit oriente le regard. Relâchez Ctrl pour remonter, puis pressez **Espace** à la surface pour bondir vers la margelle en avançant. Ce mode utilise le même éditeur et le même format de scène.

### Jouer dans la scène

1. Appuyez sur **F5** ou cliquez sur **Jouer**. Le pavillon de démonstration comprend un bassin, un flotteur et un brasero. Les objets masqués sont exclus. L'édition et son historique restent en mémoire pendant la session.
2. Marchez avec les flèches ou ZQSD (WASD sur clavier américain). Maintenez Maj pour courir et appuyez sur Espace au sol pour sauter. Le clic droit oriente la caméra et la molette règle son recul.
3. Dans **Paramètres**, réglez la gravité, la pluie et le vent. Observez les impacts sur l’eau puis le déplacement du panache. Une forte pluie réduit progressivement la flamme exposée. Feu et Gaz contrôlent séparément le foyer et la source du panache. Les surfaces humides sèchent progressivement quand le ciel se dégage. Le vent accélère ce séchage.
4. Appuyez sur **P** pour suspendre ou reprendre. **Pas suivant** avance de 1/120 s en pause. **Échap** revient à l’éditeur. Les déplacements et réglages de session sont temporaires.
5. Sur une image en pause, comparez **Reflets** (scène reflétée ou ciel seul) et **Volume** (fumée intégrée dans l’espace ou particules). À gauche, **Réfraction** montre le vrai fond et les trois marches sous la surface. Augmentez la **Turbidité** pour obscurcir les zones profondes ou désactivez **Écume** pour isoler les vaguelettes. Les commandes de rendu préservent l’état de la simulation. **Brise** agit sur les oliviers sans couper le vent des autres effets. **Rebond** active la lumière diffuse indirecte lorsque les ombres sont actives.
6. Pour changer le rôle d’un objet, ouvrez **Objet** et cliquez sur **Fixe** à côté de **Masquer**. Les rôles suivants sont **Lourd**, **Flottant**, **Foyer** et **Départ**. Les rôles participent à l’historique et à la sauvegarde. Un départ indique la position des pieds du personnage. Un foyer place la source au sommet de sa boîte. Gardez au plus un départ et un foyer visibles.

Le premier volume fixe visible, non tourné, portant le motif **Eau** et mesurant au moins 0,25 m sur X et Z devient le bassin. Les autres surfaces d’eau gardent leur apparence statique. La simulation utilise des boîtes de collision et une surface d’eau à hauteur variable. Consultez les [modèles, limites et tests](docs/STUDIO_SIMULATION.md).

### Éclairer la scène et modifier un matériau

1. Sélectionnez un objet et ouvrez **Aspect** dans le panneau de droite. Réglez la teinte RVB, la rugosité, la proportion de métal et la répétition du motif. Le verre et l’eau sont opaques dans la vue d’édition.
2. **Motif** propose une surface unie, du bois, des dalles, de la pierre et de l’eau. Pour utiliser **BMP**, placez une image dans `Assets/Albedo.bmp` dans le projet actif ou, hors projet, auprès de l’exécutable avant de sélectionner ce motif. Utilisez un BMP RVB 24 bits non compressé, DIB de 40 octets, lignes du bas vers le haut, au plus 1024 × 1024 et 4 Mio. Les objets BMP partagent cette image et conservent leur teinte. Pour ajouter un relief, placez aussi `Assets/Relief.bmp` aux mêmes dimensions avant la première sélection. Le rouge et le vert représentent les normales locales X et Y centrées sur 128. Le bleu multiplie la rugosité. Un pixel RVB (128, 128, 255) est neutre. Relancez Studio pour changer de fichier. Les textures intégrées aux modèles restent hors périmètre.
3. Dans **Soleil**, changez l’azimut, la hauteur, l’intensité, la lumière ambiante et les ombres de toute la scène. Les modifications passent par l’historique. **Objet** revient aux transformations.
4. Studio 14 vérifie les empreintes des cartes utilisées à la sauvegarde et au chargement. Conservez les fichiers originaux de chaque projet. Les scènes des versions 1 à 3 reçoivent des matériaux par défaut à l’ouverture. Les scènes de Studio 4 à 7 conservent leurs matériaux et ignorent le nouveau fichier de relief. Studio 14 conserve le format de sauvegarde de Studio 8.

### Importer un modèle

1. Cliquez sur **Ressources** si le panneau est fermé. Les trois exemples intégrés utilisent le même décodeur glTF que les fichiers du projet. Cliquez sur une miniature puis dans la vue pour placer son centre horizontal sur le plan du sol Y = 0. Échap annule le placement. Le magnétisme règle le pas X/Z à 0,25. Utilisez ensuite la poignée Y pour poser le modèle sur un support.
2. **Actualiser Assets** crée le dossier `Assets` à côté de l'exécutable si nécessaire. Déposez-y un fichier `.glb` ou un `.gltf` à données intégrées ou accompagné de son fichier `.bin` voisin. Cliquez de nouveau sur **Actualiser Assets**. Les flèches du panneau changent de page. La console indique les motifs des refus.
3. Enregistrez puis conservez ensemble les dossiers `Scenes` et `Assets`. Les scènes contenant des modèles utilisent le nom de scène Studio 3 et des références par nom de fichier et empreinte de contenu. Un fichier manquant ou modifié bloque le rechargement sans remplacer la scène ouverte. Un modèle à restaurer doit garder ses octets et son nom d'origine. Les scènes des deux premières versions restent lisibles.

La palette accepte les 12 premiers noms de modèles triés parmi les 1 024 premières entrées du dossier, sans sous-dossier ni lien symbolique. Utilisez des lettres ASCII, chiffres, espaces, points, tirets ou soulignés, sur 56 caractères maximum. Les fichiers et les données de géométrie par modèle sont limités à 2 Mio chacun. Le [sous-ensemble statique glTF](docs/GLTF_STATIC.md) regroupe les primitives en un objet centré, de taille maximale initiale 2,5 unités. Les couleurs opaques et normales sont conservées. Les textures, animations et transformations de nœuds ne sont pas restituées.

### Éditer une scène

Le pavillon de départ contient 42 volumes. **Béton 39** est le fond du bassin. Les volumes **Béton 40** à **Béton 42** forment les marches. Essayez de changer leur couleur dans **Aspect** avant de jouer. Sélectionnez un objet dans la vue ou la liste.
Glissez un carré X, Y ou Z pour déplacer le volume sur un axe du monde. Les boutons de droite modifient sa position, ses dimensions locales et sa rotation par pas de 15° autour des axes X, Y ou Z du monde. Les angles affichés sont une décomposition d’Euler Y-X-Z de l’orientation. À la verticale, plusieurs triplets sont équivalents et le roulis affiché vaut zéro. Le pas de 0,25 s'applique au déplacement relatif. Désactivez-le pour glisser librement et ajuster par pas de 0,1. Le clic droit fait tourner la vue, le bouton milieu la déplace et la molette règle le zoom ou défile dans la liste.

**Perspective** bascule vers la vue orthographique et inversement. **Vol libre** active la perspective et permet de regarder autour de soi avec le bouton droit. Utilisez les flèches ou ZQSD (WASD sur clavier américain), Espace pour monter, Ctrl pour descendre et Maj pour accélérer. La molette avance ou recule. La caméra traverse les volumes. Cliquez à nouveau sur **Vol libre** pour revenir en orbite, sur **Cadrer** pour prendre la sélection comme pivot ou sur **Vue initiale** pour retrouver le pavillon. La caméra reste indépendante des sauvegardes RON.

Les sept premiers boutons de couleur créent des cubes au centre de la vue. Le huitième ajoute un **Olivier** à la verticale du centre de la vue, sur le plan Y = 0. Le motif Uni lui permet de suivre le vent en jeu. La teinte dépend du préfixe du nom. Annuler et Rétablir couvrent les transformations et la visibilité. Créer, dupliquer, supprimer ou recharger réinitialise cet historique. Confirmez la suppression ou le rechargement par un deuxième clic.

**Enregistrer** écrit une nouvelle version RON dans le dossier `Scenes` du projet actif ou, hors projet, à côté de l'exécutable. **Recharger** remplace la scène active par la dernière version de ce dossier. Le lancement ordinaire repart du pavillon. Utilisez **Projets** pour retrouver une scène enregistrée dans son projet. Enregistrez avant de quitter. Cet éditeur accepte les scènes Studio plates de 256 volumes au maximum. La caméra et la grille sont propres à la vue.

Pour reproduire la capture et le contrôle de déplacement et d'annulation sur un adaptateur graphique disponible, ajoutez `-- --headless studio.ppm` à la commande. Les captures sont `studio.ppm`, `studio.play.ppm`, `studio.rain.ppm` et `studio.dive.ppm`. Les glyphes intégrés utilisent la [licence DejaVu](crates/extrem_engine/src/bin/studio/FONT-LICENSE.txt).

```sh
git clone --branch main https://github.com/Memorithm/ExtremEngine.git
cd ExtremEngine
cargo run --release --locked -p extrem_engine --example relay
```

La fusion réunit les historiques de `main` et de `agent/initial-engine`. Citer le SHA et le matériel pour toute mesure. Les politiques CPU de niveau de détail et de résolution dynamique exposent des décisions. Leur application aux contenus et aux dimensions de rendu reste explicite. Les interfaces de codecs ne livrent aucun décodeur Draco ou Meshopt.

ExtremEngine est un moteur de jeu Rust modulaire **en construction**. Le dépôt privilégie des contrats explicites de sûreté, de validation numérique et d'ordre d'exécution là où le résultat dépend de l'ordre. Il ne revendique pas encore une sûreté universelle, un déterminisme inter-plateforme complet ni un niveau de production AAA.

## Jouer à Relay

Déplace le robot blanc avec les **flèches** pour pousser les deux batteries orange sur les bornes marquées **+**. Une batterie correctement placée devient verte. **Retour arrière** annule un déplacement, **R** réinitialise le quai, **Espace** ouvre le quai suivant après la victoire. La barre de titre affiche le score et les consignes. Trois quais sont inclus.

Pour Windows x64, télécharger l’archive `relay-windows-x64-debug` dans les artefacts du workflow CI, la décompresser puis lancer `relay.exe`. C’est un binaire de développement. Une surface graphique compatible wgpu est nécessaire. Le jeu ne télécharge aucun contenu.

[Guide de développement et de vérification](docs/RELAY.md)

## Modules du workspace

- `extrem_ecs` : entités générationnelles, composants, ressources et monde. Les slots sont retirés avant wrap de génération.
- `extrem_math` : `Vec3`, `Quat`, `Mat4` et `Transform`; produit de Hamilton, composition TRS et projection WebGPU `z ∈ [0,1]` sont testés.
- `extrem_scene` : hiérarchie parent/enfant, validation bidirectionnelle sans reparcours quadratiques, propagation des transformations sans copie des listes d'enfants et espaces de travail réutilisables, caméras et documents RON validés.
- `extrem_editor` : historique borné, undo/redo exact et conservé sur erreur, validation des translations et suppression de sous-arbres validés (irréversible, avec remise à zéro de l'historique). Voir `docs/EDITOR.md`.
- `extrem_assets` : clés de chemins virtuels validées en mode fail-closed, détection de collisions et handles typés.
- `extrem_app` : stages, fixed timestep borné, signalement de dette de simulation abandonnée et assainissement du temps non fini.
- `extrem_input` : clavier, souris et transitions de boutons.
- `extrem_window` : boucle `winit`; les événements natifs sont effectivement injectés dans l'état `Input` avant chaque callback de frame.
- `extrem_gpu` : contexte et surface `wgpu`, rendu natif de maillages indexés opaques avec profondeur, normales, éclairage directionnel Lambert, Blinn-Phong ou PBR avec ombres optionnelles, géométrie partagée et lecture hors écran. Le presenter de triangle reste un outil de validation distinct.
- `extrem_render` : contrat de backend, renderer nul/CPU, render graph itératif avec plans immuables partagés, réemploi des noms de passes et suppression de dépendances pour réparation.
- `extrem_web` : détection des capacités, acquisition asynchrone du canvas WebGPU et gestion du cycle de vie dans le navigateur.
- `extrem_animation` : squelette, clips, couches par articulation, cinématique inverse, locomotion bipède, déformation pondérée sur CPU et contrats transactionnels EEFP/VPAE expérimentaux.
- `extrem_physics` : pas ECS de référence minimal (gravité, sol, contacts AABB) et module `rigid` de corps rigides déterministe : formes convexes, phases large et étroite, solveur de contacts avec frottement et restitution, sommeil par îlots, lancer de rayon (voir `docs/CORPS_RIGIDES.md`).
- `extrem_nav` : maillage de navigation des personnages à partir des triangles du niveau (voxelisation, filtres de pente, marche et hauteur libre, rayon, régions, contours et polygones convexes adjacents). Voir [la navigation](docs/NAVIGATION.md).
- `extrem_science` : Euler/RK4 avec validation numérique et workspace RK4 réutilisable.
- `extrem_audio` : contrat de commandes/backend audio et backend nul; sortie audio de production encore à implémenter.
- `extrem_engine` : façade haut niveau, propagation et extraction réutilisables, sélection de caméra avant calcul, préparation partagée du render graph et frame fallible avant tout effet de simulation/rendu en cas de graphe invalide. Le backend `WgpuMeshRenderer` rend les composants `MeshInstance` et sélectionne un `DirectionalLight` actif ; le backend historique `WgpuRenderer` reste limité au triangle de validation.

## Programme de performance

`EE-PERF-01` porte sur le validateur hiérarchique. `EE-PERF-02` porte sur la propagation des transformations : suppression des copies des listes d'enfants et réemploi des buffers dans le moteur. `EE-PERF-03` porte sur l'extraction de rendu : suppression de l'ensemble temporaire d'entités, buffer compact réutilisable, tri en place et sélection de caméra avant calcul de matrice. Ces trois séries conservent leur oracle historique et leur microbenchmark CPU avant/après avec contrôle des sorties.

`EE-PERF-04` élimine les copies du plan compilé et des noms de passes sur les frames où le graphe reste inchangé. L'invalidation repose sur l'identité d'un plan partagé vivant, pas sur la seule version du graphe. Le banc compile le même scénario sur l'ancienne et la nouvelle version réelles du moteur et mesure des ticks CPU complets avec `NullRenderer`, y compris un scénario de remplacement du graphe à chaque tick. Méthode, nouvelles API et limites : `docs/RENDER_PLAN_CACHE.md`.

Les workflows `Scene Performance`, `Render Extraction Performance` et `Render Graph Performance` conservent les échantillons bruts, les SHA exécutés et l'environnement dans leurs artefacts. `docs/PERFORMANCE.md` décrit EE-PERF-01/02 ; `docs/RENDER_EXTRACTION.md` décrit EE-PERF-03. La libération explicite du buffer d'extraction est disponible via `Engine::release_render_scratch()`.

Ces mesures CPU sur runners partagés ne constituent ni une qualification GPU ni une promesse de FPS. Les gains, les régressions et leurs limites doivent être évalués à partir des sorties effectivement produites. Le pipeline de maillages est désormais un chemin GPU réel avec normales et un éclairage directionnel avec ombres optionnelles. Transparence, skinning, scènes glTF complètes et qualification matérielle restent des travaux distincts. Textures/UV, instancing consécutif, culling frustum AABB conservateur, spéculaire Blinn-Phong optionnel (Lambert par défaut) et import GLB statique (sous-ensemble TRIANGLES) sont déjà présents.

## Rendu natif de maillages

`MeshData::new` valide les sommets/indices et dérive des normales lissées pondérées par l'aire des triangles. `MeshData::new_with_normals` accepte des normales explicites pour les arêtes dures. `MeshInstance` associe la géométrie immuable à une entité et une teinte opaque. `DirectionalLight` fournit une direction monde, une couleur, une intensité et une composante ambiante ; le plus petit identifiant d'entité actif est sélectionné de façon déterministe. Sans lumière, le fallback ambiant reproduit le rendu non éclairé antérieur.

`Engine::with_mesh_renderer` utilise les transformations du monde, la caméra sélectionnée et `Visibility`. Le même pipeline indexé avec profondeur sert une fenêtre ou une cible hors écran. Les normales sont transformées par la co-matrice du modèle afin de supporter les échelles non uniformes et les modèles miroirs ; les bases singulières sont rejetées avant soumission.

```bash
cargo run -p extrem_engine --example mesh_scene --locked
cargo run -p extrem_engine --example mesh_scene --locked -- --headless mesh-cubes.ppm
```

La qualification `Mesh Qualification` exécute des contrôles de pixels avec WGPU, compare l'éclairage à une référence CPU et échoue si aucun adaptateur n'est disponible. Un résultat sur Vulkan logiciel n'est pas une mesure de performance GPU matérielle. Consulter `docs/MESH_RENDERING.md` pour les plafonds, erreurs et limites. Transparence, skinning et import glTF+URI complets ne sont pas encore implémentés. Textures/UV, instancing consécutif, culling frustum AABB, spéculaire Blinn-Phong optionnel et import GLB statique (sous-ensemble) le sont.

## Erreurs de frame et migration d'API

`Engine::tick(delta)` retourne `Result<UpdateReport, RenderGraphError>` et `Engine::run_for(n)` retourne `Result<Vec<UpdateReport>, RenderGraphError>`. Les appels doivent traiter le résultat, par exemple avec `?`. Un graphe invalide est rejeté avant la simulation et avant tout appel au backend : les entrées et les observations de la dernière frame réussie sont conservées. `RenderGraph::remove_dependency` permet de réparer une dépendance puis de réessayer. La compilation ne dépend plus d'un parcours récursif de profondeur non bornée.

Cette protection concerne les erreurs retournées par le graphe, pas les panics des systèmes utilisateurs, les erreurs d'allocation ou toutes les erreurs GPU. Le contrat complet et les exemples de migration sont dans `docs/RENDER_GRAPH.md`. `compile()` reste compatible et retourne une copie indépendante ; `compile_shared()` fournit le nouveau plan partagé.

## Validation

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --all-targets --locked
cargo test -p extrem_engine -p extrem_render --doc --locked
cargo run -p extrem_engine --example sandbox --locked
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
```

La CI vérifie également le MSRV Rust 1.87 et compile le workspace sur Linux, Windows et macOS. Les jobs Windows/macOS exécutent aussi les tests de l'éditeur, du moteur et du render graph. Linux exécute les exemples de documentation et le sandbox sans fenêtre. Une compilation réussie ne constitue pas à elle seule une validation matérielle du rendu WGPU; la présentation et les performances sur GPU réel doivent être qualifiées séparément.

## Licence et provenance

Les crates first-party de ce workspace déclarent `MIT OR Apache-2.0` : un destinataire peut choisir les termes complets de `LICENSE-MIT` ou `LICENSE-APACHE`. Cette déclaration ne couvre pas automatiquement les dépendances tierces, qui conservent leurs propres licences.

La feature optionnelle `elastic-quality` consomme des crates ElasticXxx sous `PolyForm-Noncommercial-1.0.0`; l'activer ajoute donc ces obligations distinctes. `cargo deny check licenses sources` contrôle la politique déclarée et `docs/LICENSE_INVENTORY.md` fixe l'inventaire, les limites de provenance et le blocage de toute convergence future non autorisée.

## Documentation

- `docs/ARCHITECTURE.md`
- `docs/TRANSFORMS.md`
- `docs/ANIMATION.md`
- `docs/EDITOR.md`
- `docs/PERFORMANCE.md`
- `docs/RENDER_EXTRACTION.md`
- `docs/RENDER_GRAPH.md`
- `docs/RENDER_PLAN_CACHE.md`
- `docs/MESH_RENDERING.md`
- `docs/SECURITY.md`
- `docs/TERRAIN.md`

### Menus Monde et Personnages de Studio

**Monde** rassemble les projets et leurs générateurs, l’actualisation des
modèles 3D, la peinture de surfaces et l’inspecteur du soleil. **Personnages**
donne accès aux rôles de scène et à l’export 3D local depuis des PNG. Le
panneau explique les noms des vues à déposer dans les ressources du projet,
puis lance le calcul sans monopoliser l’interface. Les fichiers GLB et
`rig.json` sont conservés dans un nouveau sous-dossier
`Assets/Personnages/Export-001`, sans remplacement. Cet export n’insère
pas automatiquement un personnage animé dans le projet.
