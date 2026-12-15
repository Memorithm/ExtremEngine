# Projets de scène

## Créer et retrouver une scène

1. Dans l'éditeur, cliquez sur **Projets** en haut à gauche. Tapez un nom, par exemple **Allée du lac**. La saisie est active dès l'ouverture. Utilisez Retour arrière pour corriger le nom.
2. Choisissez **Pavillon**, **Vide**, **Atelier** ou **Lagon**, puis cliquez sur **Créer le projet**. Le modèle fournit la première version. Les objets de la scène en cours restent dans leur dossier d'origine.
3. Choisissez **Enregistrer et continuer** pour conserver les modifications de la scène actuelle, **Continuer sans enregistrer** pour les abandonner après un changement réussi ou **Annuler** pour revenir au choix. Échap revient d'un écran.
4. Cliquez sur **Enregistrer** après vos modifications et avant de quitter. Au prochain lancement, cliquez sur **Projets** puis sur **Ouvrir** en face du nom. Le moteur charge la dernière version de ce projet.

Le panneau affiche six projets par page, triés par nom. **Actualiser** relit le dossier. Un projet ouvert est indiqué dans la liste et dans la vue. Pour revenir à sa dernière version, fermez le panneau et utilisez **Recharger**. Les commandes de jeu restent hors du panneau.

## Récupérer une version précédente

1. Cliquez sur **Projets**, puis sur **Versions** à côté du nom choisi. Cette commande reste disponible pour le projet actif et pour un projet dont la dernière version ne s'ouvre plus.
2. Repérez la version par sa date en temps universel et son numéro dans la liste. La plus récente figure en tête. **Actualiser** relit le dossier et revient à la première page.
3. Cliquez sur **Restaurer une copie**. Si la scène est illisible ou si ses ressources sont incompatibles, choisissez une autre version. Le moteur ne remplace jamais silencieusement une version défectueuse par une ancienne.
4. Confirmez le choix. **Enregistrer et continuer** conserve d'abord la scène en cours. **Continuer sans enregistrer** abandonne ses modifications après une restauration réussie. Dans les deux cas, la version choisie est enregistrée dans un nouveau fichier du projet cible. **Annuler** revient à l'historique.

La restauration relit le fichier sélectionné et compare son contenu à celui lu avant la confirmation. Si le fichier change, il faut actualiser la liste et recommencer. Une nouvelle sauvegarde extérieure ne décale pas la sélection vers un autre fichier. Les anciens fichiers restent en place, y compris les versions illisibles.

Les numéros V1, V2 et suivants indiquent le rang dans le dossier, du plus ancien au plus récent. La date affichée correspond à l'identifiant temporel du fichier. Si l'horloge recule, le prochain identifiant est augmenté pour que la copie reste en tête. Le panneau accepte jusqu'à 16 384 versions par projet. Les ressources externes ne sont pas dupliquées et doivent rester disponibles dans leur état d'origine.

## Organisation

Chaque projet utilise un dossier dans `ExtremStudio/Projets` sous le dossier personnel. Par exemple, `ExtremStudio/Projets/Allée du lac` contient ces éléments.

| Élément | Rôle |
| --- | --- |
| `project.extrem` | Version du format et modèle d'origine |
| `Scenes` | Versions successives de la scène éditée |
| `Assets` | Modèles et cartes de surface du projet |

Pour déplacer le projet, fermez l'éditeur et copiez le dossier complet. Conservez les fichiers d'origine des ressources. Hors projet, les dossiers historiques restent à côté de l'exécutable. Le gestionnaire ne déplace aucun fichier existant.

## Garanties et limites

- Le nom compte de 1 à 24 caractères. Les lettres latines simples, certains accents français, les chiffres, les espaces intérieurs, le tiret et le trait de soulignement sont acceptés. Les noms réservés et les chemins sont refusés.
- Créer exige un dossier neuf. La fiche du projet est écrite après la première version de la scène. Seules les fiches reconnues sont listées. La lecture du catalogue est limitée à 4 096 entrées.
- La destination est chargée dans un monde distinct avant le changement. Une erreur laisse l'édition actuelle et son historique disponibles. Une version déjà enregistrée avant une erreur reste sur disque.
- Le panneau traite des scènes d'édition. Le [point de reprise de la partie](play-checkpoint.md) reste en mémoire. La fermeture de la fenêtre ne déclenche pas d'enregistrement automatique.

## Enregistrement des versions

Studio refuse les scènes de plus de 1 Mio, limite du lecteur. Il écrit et synchronise la scène dans un fichier temporaire avant de publier la version par lien physique. Si deux sauvegardes visent le même nom, la première publiée est conservée. Relancez l’enregistrement pour créer la version suivante.

Le volume doit accepter les liens physiques. En cas de refus, la nouvelle version n’est pas publiée. Après une interruption, un fichier résiduel en `.partial` est ignoré lors du rechargement et dans le panneau des versions. Cette protection ne garantit pas la persistance de la dernière entrée du dossier après une coupure électrique.

## Contrôles

```sh
cargo test --locked -p extrem_engine --bin studio projects::
cargo test --locked -p extrem_engine --bin studio model::versions::
cargo test --locked -p extrem_window
cargo run --locked -p extrem_engine --bin studio -- --headless controle.ppm
```

Le parcours graphique crée deux projets dans un dossier temporaire, préserve une modification lors du changement de projet et compare la vue après réouverture. Il simule ensuite une dernière version illisible et vérifie que la première version réapparaît à l'identique après restauration et rechargement. Les captures des deux panneaux sont enregistrées dans `controle.projects.ppm` et `controle.versions.ppm`.
