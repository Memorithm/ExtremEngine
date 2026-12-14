# Extrem Studio 8 · contrat de simulation

## Cycle de vie

**Jouer** construit un monde ECS temporaire à partir des racines visibles, de leurs transformations, des matériaux et de la lumière. Les géométries immuables sont partagées. L’éditeur conserve son monde, ses identifiants, ses commandes et sa caméra. Deux départs ou deux foyers visibles bloquent la création avant l'échange des mondes. Le jeu ne lit ni n’écrit de fichier de scène. L’arrêt rend le monde original à l’éditeur.

Le personnage est un assemblage de maillages articulés. Sa boîte mesure 0,50 × 1,72 × 0,50 m. Le recul de la caméra est limité par les boîtes fixes. Un marqueur Départ ne produit pas de géométrie jouable. En son absence, le personnage démarre près du bassin du pavillon à X = −0,35 et Z = 4,18, au-dessus des obstacles fixes. Sans foyer, le mode jeu ajoute un brasero temporaire à droite du bassin ou aux coordonnées de démonstration en l’absence de bassin. Un flotteur temporaire est ajouté aux bassins de plus de 1,3 × 0,65 m sans objet flottant.

## Paysage et nage

Les oliviers partagent un maillage déterministe de 8 232 triangles. Avec le motif Uni, la couronne suit les rafales tandis que le pied reste fixe. Un olivier fixe et vertical utilise un obstacle étroit au niveau du tronc. La pluie utilise cette même boîte de collision, sans interception feuille par feuille. Les autres rotations et les corps mobiles gardent la boîte complète.

La commande `--lagon` ouvre une variante éditable du pavillon. Les bords et la surface sont rehaussés de 2,4 m. Le sol reste à 0,02 m. Toute scène avec un bassin assez profond permet de nager. **Immersion** affiche la profondeur du centre du personnage. Le passage à la nage se produit au-delà de 19 cm sous la surface locale. Le personnage cherche une immersion de 44 cm au repos. Ctrl commande la plongée. Au-delà de 84 cm, la caméra passe à la première personne et le personnage est masqué. En remontant, elle revient en vue extérieure à 67 cm. Espace accélère la remontée en profondeur et lance un saut près de la surface. Le déplacement reste verticalement stabilisé, avec la même boîte de collision et une animation de nage sur place. Il ne modélise ni respiration ni propulsion hydrodynamique des membres.

Sous l’eau, le rendu combine absorption par canal, diffusion colorée et motifs lumineux mobiles. La surface vue par en dessous montre une ouverture sur le ciel ou une zone sombre à incidence rasante. Cette transition utilise le plan moyen et la projection horizontale du bassin. Le modèle ne simule ni cavités sèches ni réflexion interne complète.

## Calculs et approximations

- La boucle avance par pas de 1/120 s, avec au plus 12 pas par image. Au-delà de 100 ms le retard est abandonné et l’indicateur de trames limitées augmente. Le rythme de simulation ne mesure pas le nombre d’images rendues par seconde.
- Le solveur de référence de `extrem_physics` traite la gravité, un sol à Y = 0 et les boîtes alignées sur les axes du monde. Les rotations agrandissent l’enveloppe. Les contacts discrets permettent encore des traversées à grande vitesse. Pas de rotation dynamique, de déformation, de friction réaliste ni de résolution exacte des empilements.
- La surface du premier bassin est discrétisée sur une grille 128 × 64. L’équation des ondes amortie utilise des bords réfléchissants, une profondeur de référence de 0,22 m et une limite de stabilité sur le carré de la célérité. Les gouttes, l’entrée des objets dans l’eau à plus de 0,14 m/s vers le bas et le déplacement du personnage donnent des impulsions locales. Un objet déjà immergé ne répète pas son impulsion à chaque pas. Les pentes calculées perturbent les directions réfléchies et réfractées. La caméra réfléchie dessine les maillages opaques et le ciel dans une cible à demi-résolution sur chaque axe. Le shader écarte les fragments sous le plan moyen et la surface du bassin. Les particules transparentes ne figurent pas dans cette passe. Les ondulations déforment la lecture de cette image. Lorsque la caméra passe sous le plan, si le bassin est hors champ ou si Reflets est désactivé, cette passe est omise. Le bassin ne creuse pas les autres volumes et ne remplit pas une cavité.
- En mode jeu, **Réfraction** calcule la couleur du fond et sa profondeur par une vue verticale des solides immergés. Les rayons sont déviés selon la normale locale. La lumière transmise décroît exponentiellement avec le trajet dans l’eau. La turbidité est un paramètre artistique de 0 à 100 % par pas de 10. Les motifs lumineux sont procéduraux. Le calcul conserve une seule surface par colonne et borne le trajet à 6 m. Les surplombs et les flancs verticaux peuvent présenter des discontinuités. Sans réfraction ou sous le plan moyen, la teinte remplace la transmission.
- L’écume est une couverture locale entre 0 et 1. Les impacts et la vitesse verticale l’alimentent, puis le coefficient 0,979 par pas la dissipe. Le bouton **Écume** modifie uniquement le rendu. Cette couche ne change ni les vagues ni la poussée et ne transporte pas de bulles dans l’eau.
- Dans le nouveau pavillon, la surface moyenne est à 0,285 m et la margelle à 0,32 m. Le fond à 0,02 m et les trois marches à 0,09, 0,15 et 0,21 m sont des volumes éditables qui participent aux collisions. La profondeur optique varie de 26,5 à 7,5 cm au repos. Le solveur d’ondes conserve sa profondeur de référence uniforme. Les sauvegardes existantes gardent leur géométrie. Pour sortir du bassin, sautez par-dessus la margelle.
- Pour chaque corps mobile dont le centre tombe dans l’emprise du bassin, la poussée verticale par unité de masse est égale à la gravité multipliée par la fraction de hauteur immergée divisée par la densité relative. Une traînée verticale est ajoutée. Les densités choisies sont 0,36 et 2,4. En eau peu profonde, le personnage garde ses appuis sur les solides.
- Les gouttes accélèrent sous la gravité jusqu’à 12 m/s. La pluie considère les sommets des boîtes fixes comme des abris. Le panache est formé de particules chaudes qui refroidissent, s’élèvent et dérivent. Les flammes, la lumière locale et leur atténuation par la pluie suivent un modèle visuel. Le gaz ne résout ni pression, ni confinement, ni chimie, ni toxicité. Les volumes ne prennent pas feu.
- Le mode Volume reconstruit la densité et la chaleur des particules du panache dans 48 × 40 × 32 cellules de 12,5 cm centrées horizontalement sur le foyer. La grille mesure 6 × 5 × 4 m. Les bords sont ouverts. Le rendu intègre l’extinction et l’éclairage jusqu’à la première surface visible, avec un maximum de 56 échantillons par rayon. En désactivant Volume, les mêmes particules redeviennent des quadrilatères orientés vers la caméra. Le modèle ne simule pas le confinement des gaz.
- L’humidité est un coefficient global de 0 à 1. La pluie le fait croître, le vent accélère sa décroissance par temps sec. Les normales et un motif spatial modulent son effet sur la rugosité et les reflets. L’abri des surfaces et l’écoulement ne sont pas modélisés pour ce coefficient.
- Les particules sont triées par distance et rendues avec test de profondeur dans le pipeline WGPU. La limite est de 4 096 particules par image, dont 1 800 gouttes au plus. Les réglages de météo sont réinitialisés à chaque session.

## Reproduire les contrôles

```sh
cargo test --locked -p extrem_physics
cargo test --locked -p extrem_engine --bin studio
cargo run --release --locked -p extrem_engine --bin studio -- --headless studio.ppm
```

La dernière commande requiert un adaptateur WGPU. Elle produit les trois captures à partir du programme. Elle compare les pixels pendant la pause, contrôle le compteur après un pas, teste la reprise et le saut puis vérifie la restitution de la scène et de l’image après l’arrêt. Le test Lagon vérifie la plongée, l’effet de la turbidité et le retour en surface. Les comparaisons couvrent aussi le vent des oliviers, le rebond de lumière et la carte de relief à albédo constant. La qualification compare les pixels de chaque mode avant et après sa désactivation en pause. Elle recolore uniquement la dalle immergée et vérifie que plus de 5 000 pixels changent avec transmission et que moins de 1 % de ce nombre changent en mode opaque. Elle contrôle aussi le retour à l’image d’origine après un redimensionnement à 1 213 × 753. Les tests CPU couvrent notamment l’amortissement, l’équilibre, la gravité, le transport du gaz, les collisions et la cadence. Ces essais ne qualifient pas les performances d’un GPU physique.

## Vidéo de vérification

Lors d'une exécution manuelle ou d'une demande de fusion dont le titre mentionne Studio, la qualification enregistre huit secondes de rendu à partir d'entrées prédéfinies et contrôle les 192 images décodées. Le flux RGBA est calculé hors écran à temps simulé. La cadence d'encodage ne constitue pas un relevé de performances.

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --reel-rgba | ffmpeg -f rawvideo -pix_fmt rgba -s 1440x900 -r 24 -i - -c:v libx264 -crf 16 -pix_fmt yuv420p studio.mp4
```
