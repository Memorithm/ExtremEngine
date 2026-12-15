# Reprendre une partie en mémoire

Lancer une scène avec F5 et mettre le jeu en pause avec P. La barre du bas affiche **Mémoriser**. Un clic conserve la partie à cet instant et affiche le numéro du pas. Appuyer sur P pour continuer, puis de nouveau sur P et **Restaurer** pour revenir au point choisi. Le jeu reste en pause. On peut avancer d'un pas, poursuivre ou refaire la même expérience plusieurs fois.

Une nouvelle mémorisation réussie remplace le point précédent. Arrêter la partie avec Échap libère le point et rend la scène initiale à l'éditeur. Quitter ferme aussi la session. Le point ne modifie aucun fichier.

## Ce qui revient au même instant

- Le pas de simulation à 120 Hz, la fraction de pas en attente et les états des générateurs de la simulation.
- Les objets, leurs identifiants, leurs vitesses, la pose du personnage, la caméra, les impacts et les empreintes.
- Le ciel, les précipitations, les vagues, le film d'eau, les gaz, les particules et les réactions des matériaux.

Le monde d'édition reste à part. Les maillages immuables peuvent être partagés. Les champs modifiables appartiennent à chaque copie. La vue est reconstruite à partir du monde restauré. L'horloge de la fenêtre, la file des événements et les ressources d'affichage restent extérieures au point. Le format OTR1 conserve son périmètre d'essai de matériaux.

## Invariants et limites

Seule la session d'origine peut rappeler le point. Une opération de reprise consomme la commande sans faire avancer la simulation. Avant de remplacer un état, le moteur vérifie l'horloge, les entités attendues et les données de mouvement. Chaque type de composant ou de ressource doit être déclaré dans la copie, même si son stockage de composants est vide. En cas de refus, la partie et le dernier point valide restent disponibles.

La copie est synchrone en pause et peut transitoirement faire coexister la partie, le point et une copie de travail. Aucun budget de latence ou de mémoire n'est garanti. La comparaison d'images porte sur la zone centrale de la scène, dans une même exécution.

## Reproduire les contrôles

```sh
cargo test --locked -p extrem_ecs
cargo test --locked -p extrem_engine --bin studio play::checkpoint
cargo run --locked -p extrem_engine --bin studio -- --headless reprise.ppm
```

Le test de simulation répète deux fois une séquence de 32 pas depuis un point entre deux pas. Le contrôle visuel mémorise le pas 240, avance d'un pas, déclenche un saut, restaure, puis rejoue les mêmes commandes. Il compare les pixels après la reprise et après le second saut. Il contrôle ensuite le retour à l'édition.
