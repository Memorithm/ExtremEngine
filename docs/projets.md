# Projets de scène

## Créer et retrouver une scène

1. Dans l'éditeur, cliquez sur **Projets** en haut à gauche. Tapez un nom, par exemple **Allée du lac**. La saisie est active dès l'ouverture. Utilisez Retour arrière pour corriger le nom.
2. Choisissez **Pavillon**, **Vide**, **Atelier** ou **Lagon**, puis cliquez sur **Créer le projet**. Le modèle fournit la première version. Les objets de la scène en cours restent dans leur dossier d'origine.
3. Choisissez **Enregistrer et continuer** pour conserver les modifications de la scène actuelle, **Continuer sans enregistrer** pour les abandonner après un changement réussi ou **Annuler** pour revenir au choix. Échap revient d'un écran.
4. Cliquez sur **Enregistrer** après vos modifications et avant de quitter. Au prochain lancement, cliquez sur **Projets** puis sur **Ouvrir** en face du nom. Le moteur charge la dernière version de ce projet.

Le panneau affiche six projets par page, triés par nom. **Actualiser** relit le dossier. Un projet ouvert est indiqué dans la liste et dans la vue. Pour revenir à sa dernière version, fermez le panneau et utilisez **Recharger**. Les commandes de jeu restent hors du panneau.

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

## Contrôles

```sh
cargo test --locked -p extrem_engine --bin studio projects::
cargo test --locked -p extrem_window
cargo run --locked -p extrem_engine --bin studio -- --headless controle.ppm
```

Le parcours graphique crée deux projets dans un dossier temporaire, préserve une modification lors du changement de projet et compare la vue après réouverture. La capture du panneau est enregistrée dans `controle.projects.ppm`.
