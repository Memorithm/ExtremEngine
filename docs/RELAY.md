# Développer un produit interactif avec ExtremEngine

Le jeu original **Relay** est dans `crates/extrem_engine/examples/relay/`. Le modèle de règles, la vue et le démarrage sont séparés. Le jeu et `mesh_scene` partagent la boucle native.

## Construire un autre produit

1. Appeler `run_mesh_game` avec une configuration de fenêtre et un constructeur. Il reçoit un `MeshRenderer` et le rapport largeur sur hauteur. Retourner un `Engine::with_mesh_renderer`.
2. Créer les entités via le monde ECS. Réutiliser la même géométrie `Arc<MeshData>` entre les instances. `MeshData::unit_cube()` sert ici aux bâtiments, au robot et aux obstacles.
3. Enregistrer les règles dans `Stage::Update`. `Input.keys.first_just_pressed` départage les actions simultanées dans l’ordre des liaisons. Une pression déplace le robot d’une case. Les lettres utilisent la position physique WASD, soit ZQSD sur un clavier AZERTY.
4. Mettre à jour la projection orthographique avec `GameWindow::aspect()`. La fenêtre publie sa taille physique et reprend le titre après chaque image. La simulation est suspendue lorsque la surface est de taille nulle.
5. Pour une simulation sans carte graphique, installer les mêmes systèmes sur `Engine::new()`, ajouter la ressource `GameWindow` et injecter des instantanés `Input`. Le test des trois niveaux utilise ce chemin.

## Vérification

```sh
cargo test --locked -p extrem_engine --example relay
cargo run --release --locked -p extrem_engine --example relay
cargo run --locked -p extrem_engine --example relay -- --headless relay.ppm
```

Le dernier appel nécessite un adaptateur wgpu, matériel ou logiciel. Il conserve l’image initiale en PPM, résout le premier quai, vérifie le changement de pixels, la victoire, le regroupement des instances initiales et la réutilisation de la géométrie. Le workflow Mesh Qualification archive le PPM et le rapport de l’adaptateur.

## Limites

Les collisions sont des règles discrètes sur grille. Le solveur physique AABB reste disponible pour les objets dynamiques continus dans le temps. Les mouvements visibles interpolent les poses. La partie et les 256 derniers déplacements annulables restent en mémoire. Les informations textuelles utilisent le titre natif. La démo ne fournit ni sauvegarde de progression, ni audio, ni éditeur graphique complet. Les artefacts de développement ne mesurent pas la performance de la version optimisée.
