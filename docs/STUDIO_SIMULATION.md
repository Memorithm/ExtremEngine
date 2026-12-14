# Extrem Studio 5 · contrat de simulation

## Cycle de vie

**Jouer** construit un monde ECS temporaire à partir des racines visibles, de leurs transformations, des matériaux et de la lumière. Les géométries immuables sont partagées. L’éditeur conserve son monde, ses identifiants, ses commandes et sa caméra. Deux départs ou deux foyers visibles bloquent la création avant l'échange des mondes. Le jeu ne lit ni n’écrit de fichier de scène. L’arrêt rend le monde original à l’éditeur.

Le personnage est un assemblage de maillages articulés. Sa boîte mesure 0,50 × 1,72 × 0,50 m. Le recul de la caméra est limité par les boîtes fixes. Un marqueur Départ ne produit pas de géométrie jouable. En son absence, le personnage démarre près du bassin du pavillon à X = −0,35 et Z = 4,18, au-dessus des obstacles fixes. Sans foyer, le mode jeu ajoute un brasero temporaire à droite du bassin ou aux coordonnées de démonstration en l’absence de bassin. Un flotteur temporaire est ajouté aux bassins de plus de 1,3 × 0,65 m sans objet flottant.

## Calculs et approximations

- La boucle avance par pas de 1/120 s, avec au plus 12 pas par image. Au-delà de 100 ms le retard est abandonné et l’indicateur de trames limitées augmente. Le rythme de simulation ne mesure pas le nombre d’images rendues par seconde.
- Le solveur de référence de `extrem_physics` traite la gravité, un sol à Y = 0 et les boîtes alignées sur les axes du monde. Les rotations agrandissent l’enveloppe. Les contacts discrets permettent encore des traversées à grande vitesse. Pas de rotation dynamique, de déformation, de friction réaliste ni de résolution exacte des empilements.
- La surface du premier bassin est discrétisée sur une grille 128 × 64. L’équation des ondes amortie utilise des bords réfléchissants, une profondeur de référence de 0,22 m et une limite de stabilité sur le carré de la célérité. Les gouttes, les objets en immersion et le déplacement du personnage donnent des impulsions locales. Les pentes calculées perturbent la réflexion et le motif du fond. Les reflets utilisent les boîtes des 48 premiers objets admissibles. Le fond est synthétique. Le bassin ne creuse pas les autres volumes et ne remplit pas une cavité.
- Pour chaque corps mobile dont le centre tombe dans l’emprise du bassin, la poussée verticale par unité de masse est égale à la gravité multipliée par la fraction de hauteur immergée divisée par la densité relative. Une traînée verticale est ajoutée. Les densités choisies sont 0,36 et 2,4. Le personnage marche sur les solides, il ne nage pas.
- Les gouttes accélèrent sous la gravité jusqu’à 12 m/s. La pluie considère les sommets des boîtes fixes comme des abris. Le panache est formé de particules chaudes qui refroidissent, s’élèvent et dérivent. Les flammes, la lumière locale et leur atténuation par la pluie suivent un modèle visuel. Le gaz ne résout ni pression, ni confinement, ni chimie, ni toxicité. Les volumes ne prennent pas feu.
- Les particules sont triées par distance et rendues avec test de profondeur dans le pipeline WGPU. La limite est de 4 096 particules par image, dont 1 800 gouttes au plus. Les réglages de météo sont réinitialisés à chaque session.

## Reproduire les contrôles

```sh
cargo test --locked -p extrem_physics
cargo test --locked -p extrem_engine --bin studio
cargo run --release --locked -p extrem_engine --bin studio -- --headless studio.ppm
```

La dernière commande requiert un adaptateur WGPU. Elle produit les deux captures à partir du programme. Elle compare les pixels pendant la pause, contrôle le compteur après un pas, teste la reprise et le saut puis vérifie la restitution de la scène et de l’image après l’arrêt. Les tests CPU couvrent notamment l’amortissement, l’équilibre, la gravité, le transport du gaz, les collisions et la cadence. Ces essais ne qualifient pas les performances d’un GPU physique.

## Vidéo de vérification

Lors d'une exécution manuelle ou d'une demande de fusion dont le titre mentionne Studio, la qualification enregistre huit secondes de rendu à partir d'entrées prédéfinies et contrôle les 192 images décodées. Le flux RGBA est calculé hors écran à temps simulé. La cadence d'encodage ne constitue pas un relevé de performances.

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --reel-rgba | ffmpeg -f rawvideo -pix_fmt rgba -s 1440x900 -r 24 -i - -c:v libx264 -crf 16 -pix_fmt yuv420p studio.mp4
```
