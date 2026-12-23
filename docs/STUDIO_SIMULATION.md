# Extrem Studio 14 · contrat de simulation

## Cycle de vie

**Jouer** construit un monde ECS temporaire à partir des racines visibles, de leurs transformations, des matériaux et de la lumière. Les géométries immuables sont partagées. L’éditeur conserve son monde, ses identifiants, ses commandes et sa caméra. Deux départs ou deux foyers visibles bloquent la création avant l'échange des mondes. Le jeu ne lit ni n’écrit de fichier de scène. L’arrêt rend le monde original à l’éditeur.

Le personnage est un assemblage de maillages articulés. Sa boîte mesure 0,50 × 1,72 × 0,50 m. Le recul de la caméra est limité par les boîtes fixes. Un marqueur Départ ne produit pas de géométrie jouable. En son absence, le personnage démarre près du bassin du pavillon à X = −0,35 et Z = 4,18, au-dessus des obstacles fixes. Sans foyer, le mode jeu ajoute un brasero temporaire à droite du bassin ou aux coordonnées de démonstration en l’absence de bassin. Un flotteur temporaire est ajouté aux bassins de plus de 1,3 × 0,65 m sans objet flottant.

## Atelier des matériaux

Ouvrez `--atelier` et appuyez sur **F5**. Le ciel démarre à 16 h 38, horloge arrêtée et vent de 5 m/s. La pergola intercepte les gouttes et projette des ombres. Les planches présentent des joints décalés et des fixations, les blocs mobiles ont des arêtes biseautées et les métaux reflètent le ciel selon leur rugosité. Trois corps tombent sur du sol meuble, du bois et des dalles. Deux autres entrent dans le bassin. **Replacer** remet les objets mobiles de la scène à leur position et orientation initiales avec une vitesse nulle. L’eau, les traces et le climat continuent d’évoluer. Des rebonds peuvent donner plusieurs contacts pour un seul objet. **Sol** et **Eau** comptent les événements. **Grains** compte ensemble sable et poussière emportés par le vent à cet instant. **Poussière** masque ces particules et **Usure** masque les traces, sans vider leur historique. Utilisez **P** pour comparer en pause. L’arrêt du jeu efface les effets de la session.

## Prise de vue

Trois modes permettent d’examiner l’entrée du bloc d’acier.

1. **Temps réel.** Dans l’atelier de départ, appuyez sur **F5**, puis sur **E**. La caméra se place près du bassin, à 25 cm au-dessus de son niveau au repos. Les blocs sont relâchés, l’eau et le temps conservent leur état. **P** suspend puis reprend le mouvement. **E** rétablit la vue du personnage. Le cadre est fixe, il ne suit pas le bassin en cas de déplacement dans l’éditeur.
2. **Photo WGPU.** Le mode `--exposure` relance l’atelier d’origine, fige le pas 125 et déplace l’œil sur un disque. Les axes restent parallèles. Un décalage de la projection avant élimination des objets hors champ maintient le plan net. Un décalage supplémentaire inférieur ou égal à un demi-pixel par axe lisse les contours. Une seule vue correspond à l’axe central. Le calcul à plusieurs vues restitue une profondeur de champ. Il prend entre 1 et 128 vues, 32 par défaut. La moyenne applique l’inverse du gamma 2,2 aux valeurs de sortie sur 8 bits, après compression des hautes lumières. Elle ne reconstitue pas le rayonnement HDR.
3. **Photographie hors ligne.** `--negative` construit l’atelier initial sans périphérique GPU et avance de 0 à 1 200 pas de 1/120 s. L’option par défaut est 104. Choisissez 125 pour le gros plan. Le fichier texte EX14 transporte les poses des solides et des arbres, leur maillage d’olivier commun, le vent, les hauteurs d’eau, les gerbes et les gouttes d’impact. Chaque enregistrement commence par son type et utilise des nombres en base dix, en mètres, avec Y vertical. Il ne contient pas le personnage, les poussières, le feu ni les changements d’une session en cours. Les sorties de ces deux commandes requièrent des noms de fichiers libres.

Depuis la racine du dépôt, exécutez les lignes suivantes. Seule la dernière nécessite l’outil de développement hors ligne (version testée 4.3.2). Le nom de sortie doit être neuf à chaque essai.

```sh
cargo build --release --locked -p extrem_engine --bin studio
target/release/studio --exposure gros-plan.ppm 48
target/release/studio --negative bassin.ex14 125
blender -b --factory-startup --python-exit-code 1 -P tools/studio_photo.py -- bassin.ex14 bassin.png --width 1920 --samples 128 --lens spray --blend bassin.blend
```

Le script hors ligne reconstruit le bassin en Z vertical et développe le négatif sur CPU par tracé de chemins. La vue **spray** correspond à l’objectif de 38 mm ouvert à f/1,48 du calcul interactif, sur une largeur de capteur de 36 mm au format 16:10. Les vues **shore** et **pool** changent de cadrage. Les 128 échantillons par pixel du calcul hors ligne représentent des chemins lumineux. Chaque vue du mode à ouverture finie correspond à un rendu complet de la scène.

Les déplacements et hauteurs proviennent du moteur. Le script ajoute des micro-ondes, des filaments, des gouttelettes et des bulles autour des impacts. L’aspect de la couronne est une reconstruction procédurale. L’éclairage photographique utilise un soleil, deux sources étendues et la carte **sunrise.exr** fournie avec l’outil hors ligne, par Greg Zaal, [Poly Haven](https://polyhaven.com/), sous CC0 selon le fichier `studiolights/world/license.txt`. La carte est incorporée au fichier de scène hors ligne. La lumière transmise dans les ombres est approximée et les caustiques sont désactivées. Le compositeur applique un filtrage bilatéral et un léger halo, avec transformation colorimétrique AgX. Le calcul est distinct de la vue interactive. Il est destiné à la photographie du bassin, sans promesse de cadence en jeu.

### Matières en temps réel

Le moteur combine les contributions de lumière sur les maillages, la fumée, la brume et l’eau avant de comprimer les hautes lumières. Les particules transparentes sont composées ensuite. L’olivier partage une géométrie commune entre les arbres, dont les rotations et les dimensions varient. Le relief des montagnes, les strates de nuages et la dégradation des matériaux sont procéduraux. Le paysage lointain est un fond sans collision. Les satellites des gouttes améliorent le rendu tout en conservant un seul contact simulé par trajectoire. Les stries du bois, les pores du travertin et la patine modulent les normales ou la couleur. La géométrie de collision ne change pas.

### Contacts et usure

- La classe de contact vient du motif et du matériau. Les motifs bois et feuillage donnent du bois. Les objets de motif pierre dont le nom commence par « Terre » ou « Végétation » donnent du sol meuble. Viennent ensuite le métal (métallicité ≥ 0,55), le verre (nom commençant par « Verre ») et la maçonnerie par défaut.
- Pour les chutes sur une face supérieure fixe, la boîte englobante fournit une empreinte et une masse effective. L’énergie normale avant contact vaut ½ m v². La moyenne géométrique des deux coefficients de restitution est réduite par le film d’eau. L’énergie dissipée et les duretés règlent l’intensité de la marque. Les rebonds inférieurs à 0,65 m/s sont supprimés. Les collisions latérales et les chocs entre deux mobiles ne créent pas ces marques.
- À l’entrée dans le bassin, la vitesse, la masse, la dureté et l’empreinte règlent les projections et l’impulsion locale de la surface. La vitesse d’onde injectée est bornée à 2 m/s. La sortie réarme la détection. Les projections ne modifient pas le volume d’eau du bassin ou du film de pluie. Le modèle ne calcule pas l’angle de contact.
- Les fibres et nœuds du bois, les stries métalliques et le grain minéral sont procéduraux. Le rendu combine teinte, perturbation des normales et rugosité. Les coups répétés au même endroit renforcent la marque. Le moteur conserve jusqu’à 32 marques d’impact et 300 particules de projection. Les marques ne déforment ni le maillage ni les collisions.

### Entrée dans l’eau et dérive

Le choc déplace le champ de hauteur du bassin et lance des gouttes. Au-dessus du seuil visuel de 0,08, une gerbe en couronne s’ouvre puis retombe. Chaque nappe est formée de 128 secteurs en trois dimensions. Le moteur en affiche six au maximum. La taille et la force du choc règlent son rayon et sa hauteur. La gravité règle sa durée. Les gouttes dérivent avec le vent. Une goutte descendante qui rejoint le bassin transmet une impulsion à la grille avant de disparaître. Elle ne relance pas une nouvelle gerbe. Une goutte qui atteint la margelle peut y déposer une trace humide.

Le flotteur échantillonne la pente moyenne de l’eau selon ses deux axes. Ses vitesses horizontales s’ajustent à la pente et au vent, selon la fraction immergée. Son inclinaison visuelle est lissée. La poussée et les collisions utilisent toujours la boîte alignée sur les axes du monde. Ce modèle borné ne résout pas la pression dans une cavité d’air, les couples mécaniques ou la fragmentation d’un liquide en volume.

### Empreintes et ombres de contact

La marche dans le sable et la neige marque le sol tous les 0,84 m de déplacement horizontal, avec alternance gauche et droite. Une réception à plus de 1 m/s imprime les deux semelles lorsque les deux pieds touchent le sol. En sortant de l’eau, les semelles mouillées laissent des traces sur les sols durs secs. Chaque nouvelle empreinte humide réduit de 29 % l’humidité restante, en plus du séchage au fil du temps. Le vent accélère l’effacement sur le sable. Le dégel efface les empreintes dans la neige.

**Traces** cumule les empreintes produites depuis le début de la session. Le moteur conserve au plus 24 empreintes actives et les masque avec **Usure**. Le relief de la semelle modifie la lumière sur la surface. La collision conserve sa forme. Les ombres de contact approximatives sous le personnage et les quinze premiers objets mobiles dépendent de leur emprise et de la hauteur au-dessus du support. Elles restent actives quand les traces sont masquées.

### Sable et poussière

Les surfaces meubles fixes peuvent émettre dans un rayon de 18 m autour du personnage, hors bassin et hors abri. Le vent local et ses rafales commandent l’envol. Le seuil de jeu en m/s vaut 1,6 + 3,1 h, où h est le plus grand des indices d’humidité et de neige. Le film local réduit aussi l’émission. Toute précipitation l’interrompt. Le seuil est un réglage artistique appliqué au vent du moteur.

Les gros grains suivent des arcs sous la gravité avec au plus un rebond. Les poussières fines dérivent plus haut et retombent plus vite sous la pluie. Le budget simultané est de 520 particules. Les grains s’accumulent en 12 zones de dépôt au plus. Les dépôts s’estompent plus vite sur une surface mouillée. Le modèle ne conserve pas une masse sédimentaire et ne creuse pas le terrain.

### Foyer

Le rendu intègre un volume de flamme procédural avec au plus 32 échantillons par rayon. Le vent incline les langues de feu. La pluie atténue les flammes exposées et l’immersion éteint le foyer. La chaleur cumulée assombrit localement la surface. Le panache conserve son propre réglage **Volume**. Il n’y a ni propagation de feu entre objets ni consommation de combustible.

### Repères scientifiques et graphiques

Ces lectures motivent les distinctions entre phénomènes. Les coefficients, les textures et les shaders sont propres au moteur.

- J. F. Kok et al. (2012), [The physics of wind-blown sand and dust](https://arxiv.org/abs/1201.4353), saltation et suspension.
- F. Fécan, B. Marticorena et G. Bergametti (1999), [seuil d’érosion éolienne et humidité du sol](https://doi.org/10.1007/s00585-999-0149-7).
- J. Dorsey et P. Hanrahan (1996), [Modeling and Rendering of Metallic Patinas](https://graphics.stanford.edu/papers/patina/), évolution de l’aspect des surfaces.
- R. C. Hurd et al. (2017), [Water entry of deformable spheres](https://doi.org/10.1017/jfm.2017.365), référence visuelle pour la nappe soulevée au contact. La géométrie des blocs et les paramètres du jeu diffèrent du dispositif expérimental.
- C. Duez et al. (2007), [Making a splash with water repellency](https://www.nature.com/articles/nphys545), rôle du mouillage à l’entrée dans l’eau.
- A. R. Fuller et al. (2007), [Real-time Procedural Volumetric Fire](https://web.cs.ucdavis.edu/~hamann/FullerKrishnanMahrousHamannJoyFirePaperFor_I3D2007AsSubmitted11012006.pdf), rendu de flammes en volume.

## La baie de nuit

Le lancement avec `--lune` ouvre un ponton et un plan d’eau de 36 × 24 m. F5 démarre à 20 h au printemps, pleine lune, horloge arrêtée. Le temps physique continue. Le panneau **Climat** donne accès aux réglages lunaires dans toutes les scènes. Le bouton **Nuit** place l’horloge à 20 h. **R** masque l’interface et le personnage, sans supprimer son corps physique. En vue photo, le clic droit permet de regarder plus haut. Une seconde pression sur **R** rétablit les commandes.

**Soir** règle l’heure à 17 h. Avec **Horloge** activée, le disque solaire descend derrière les montagnes, le ciel s’assombrit, les étoiles deviennent visibles et la lune se lève. Les deux astres suivent des arcs distincts. La lumière directionnelle passe à la lune quand le soleil est sous l’horizon. L’intensité nocturne dépend de la hauteur, des précipitations et de la fraction éclairée. Les ombres utilisent la même carte de profondeur que le jour.

Le panneau **Lune** sélectionne huit phases. Pour l’indice k de 0 à 7, la fraction éclairée vaut (1 − cos(kπ/4)) / 2. La limite d’ombre résulte de l’éclairage d’une sphère, avec un relief apparent procédural. **Auto** avance d’une phase à chaque passage automatique de midi, indépendamment du cycle des saisons. Les changements manuels d’heure ne modifient pas la phase. Les trajectoires, les tailles apparentes et la durée du cycle de huit jours sont des choix artistiques. Le ciel ne reproduit pas une éphéméride ou un catalogue stellaire.

**Reflets des astres** contrôle la présence des disques dans le miroir et la traînée lumineuse sur l’eau. Les normales simulées et des rides plus fines dispersent le reflet. La traînée tient compte des ombres locales et de la ligne des crêtes. Le réglage conserve l’éclairage des matériaux, les reflets des bâtiments et le feu. **Étoiles** contrôle le champ d’étoiles et sa bande diffuse.

La qualification hors écran compare le même instant avec et sans reflets des astres. Elle compte les pixels dont la composante bleue change de plus de huit niveaux sur 255 dans le ciel (y < 350) et dans un rectangle d’eau libre (755 ≤ x < 981 et 520 ≤ y < 635) à 1 440 × 900. Le rendu doit redevenir identique après chaque changement annulé. La vérification inclut également les étoiles, le crépuscule, plusieurs phases, le chemin sans miroir et le retour de la vue photo.

## Ciel et saisons

Avec `--climat`, F5 lance la terrasse à 17 h au printemps. Les autres scènes gardent leur éclairage initial jusqu’à activation dans **Climat**. Le bouton ouvre ou referme le panneau de droite. **Climat** (allumé) coupe le modèle et restaure le vent, les précipitations et la lumière de base. Les réglages sont temporaires. Un clic sur un réglage céleste réactive le modèle.

- **Horloge** avance de six secondes fictives à chaque pas de 1/120 s. Une journée dure deux minutes de simulation. **Cycle** change de saison à chaque minuit automatique, soit huit minutes pour une année. Les boutons horaires déplacent l’heure sans changer la saison. **P** suspend simultanément météo et physique.
- **Brume** règle le brouillard par paliers de 20 %. **Rayons** module la diffusion de la lumière directe dans ce brouillard. Le rendu échantillonne la densité et les ombres sur 12 points par rayon, ou 24 en cyclone. Une seule lumière directionnelle représente alternativement soleil et lune.
- **Local** réutilise les réglages de pluie et de vent. Les modifier rétablit ce mode. **Tempête** impose les précipitations maximales et des rafales. **Cyclone** déplace le centre du tourbillon sur un trajet de 32 secondes. La vitesse tangentielle atteint 16 m/s à quatre mètres du centre puis décroît. Des bandes de brume tournent autour du cœur. Le champ agit sur les précipitations, les arbres, la fumée et le bassin. Il ne détruit pas les constructions.
- **Éclairs** active en tempête et cyclone une impulsion lumineuse de 0,6 seconde toutes les huit secondes. L’option est désactivée par défaut, y compris dans la vidéo.
- **Sécheresse** coupe les précipitations, multiplie par six le séchage du film et réduit la réserve du sol. Le feuillage change de teinte. En hiver hors sécheresse, les précipitations deviennent de la neige. La fonte réutilise la capacité de pluie liquide disponible. Le sol et les toits reçoivent une couche visuelle selon leur exposition. Les indicateurs d’humidité et de neige sont des indices globaux normalisés. Le bassin reste liquide.

Ces lois sont des approximations artistiques pour des scènes à échelle réduite. Les saisons modifient la course du soleil et la végétation. Le modèle ne calcule ni climat géographique, ni température locale, ni prévisions météorologiques.

## Pluie et ruissellement

La scène `--averse` ajoute une terrasse au niveau moyen du bassin. Une partie de la dalle est sous un auvent. Passez sous le toit avec la flèche gauche. La commande **Sol mouillé** permet de comparer les matériaux au même instant en pause. L’indication en mm sous ce bouton concerne la couche au sol, à la verticale du personnage. **Humidité ext.** est le coefficient visuel de référence pour les objets au-dessus de la grille ou en dehors de son emprise.

La grille de `extrem_physics::rain::RainFilm` comporte 128 × 128 cellules. Sa largeur est la plus grande dimension horizontale des boîtes fixes et du foyer, augmentée d’un mètre, avec un minimum de 16 m. Elle reste fixée au monde pendant la session. Le centre de chaque cellule reçoit la plus haute face des boîtes de collision statiques ou le sol implicite à 0 m. Les surfaces inférieures sont abritées.

Le calcul s’effectue tous les six pas de physique, à 20 Hz. À chaque mise à jour, les cellules voisines échangent un huitième de la différence de niveau, après limitation de cette différence à la réserve de la cellule donneuse. Les quatre échanges sont évalués sur le même état avant application. Le débit entrant vaut 0,38 mm/s multiplié par le niveau de pluie normalisé. L’évaporation retire au plus 0,022 + 0,008 × |vent| mm/s, le vent étant exprimé en m/s. La capacité est de 1 mm. Les frontières sont fermées. Le bilan renvoyé sépare pluie, évaporation et excédent évacué. Ces valeurs sont des réglages de démonstration accélérés.

Une texture RGBA8 de 64 Kio transporte la hauteur quantifiée au 1/128 m, l’épaisseur et l’intensité résiduelle des impacts. Les gouttes visibles excitent les anneaux sans doubler la quantité de pluie. Les reflets de scène réutilisent la caméra du bassin sur les dalles à moins de 4 mm du plan moyen lorsque cette caméra est active. Les autres surfaces utilisent le ciel. Aucune passe miroir supplémentaire n’est créée.

La grille représente une seule surface par colonne. Elle ne modélise ni l’infiltration sous un toit par vent latéral, ni les gouttières, ni les couches superposées. Les objets étroits et les surfaces inclinées restent approximatifs. Les objets mobiles et le feu ne modifient pas le champ. La pluie graphique et le bassin conservent leurs calculs indépendants. Les commandes de session ne sont pas enregistrées dans le document de scène.

## Paysage et nage

Les oliviers partagent un maillage déterministe avec des touffes d’herbe au pied. Avec le motif Uni, la couronne suit les rafales tandis que le pied reste fixe. Un olivier fixe et vertical utilise un obstacle étroit au niveau du tronc. La pluie utilise cette même boîte de collision, sans interception feuille par feuille. Les autres rotations et les corps mobiles gardent la boîte complète.

La commande `--lagon` ouvre une variante éditable du pavillon. Les bords et la surface sont rehaussés de 2,4 m. Le sol reste à 0,02 m. Toute scène avec un bassin assez profond permet de nager. **Immersion** affiche la profondeur du centre du personnage. Le passage à la nage se produit au-delà de 19 cm sous la surface locale. Le personnage cherche une immersion de 44 cm au repos. Ctrl commande la plongée. Au-delà de 84 cm, la caméra passe à la première personne et le personnage est masqué. En remontant, elle revient en vue extérieure à 67 cm. Espace accélère la remontée en profondeur et lance un saut près de la surface. Le déplacement reste verticalement stabilisé, avec la même boîte de collision et une animation de nage sur place. Il ne modélise ni respiration ni propulsion hydrodynamique des membres.

Sous l’eau, le rendu combine absorption par canal, diffusion colorée et motifs lumineux mobiles. La surface vue par en dessous montre une ouverture sur le ciel ou une zone sombre à incidence rasante. Cette transition utilise le plan moyen et la projection horizontale du bassin. Le modèle ne simule ni cavités sèches ni réflexion interne complète.

## Calculs et approximations

- La boucle avance par pas de 1/120 s, avec au plus 12 pas par image. Au-delà de 100 ms le retard est abandonné et l’indicateur de trames limitées augmente. Le rythme de simulation ne mesure pas le nombre d’images rendues par seconde.
- Le solveur de référence de `extrem_physics` traite la gravité, un sol à Y = 0 et les boîtes alignées sur les axes du monde. Les rotations agrandissent l’enveloppe. Les contacts discrets permettent encore des traversées à grande vitesse. Pas de rotation dynamique, de déformation, de friction réaliste ni de résolution exacte des empilements.
- La surface du premier bassin est discrétisée sur une grille 128 × 64. L’équation des ondes amortie utilise des bords réfléchissants, une profondeur de référence de 0,22 m et une limite de stabilité sur le carré de la célérité. Les gouttes, l’entrée des objets dans l’eau à plus de 0,14 m/s vers le bas et le déplacement du personnage donnent des impulsions locales. Un objet déjà immergé ne répète pas son impulsion à chaque pas. Les pentes calculées perturbent les directions réfléchies et réfractées. La caméra réfléchie dessine les maillages opaques et le ciel dans une cible à demi-résolution sur chaque axe. Le shader écarte les fragments sous le plan moyen et la surface du bassin. Les particules transparentes ne figurent pas dans cette passe. Les ondulations déforment la lecture de cette image. Lorsque la caméra passe sous le plan, si le bassin est hors champ ou si Reflets est désactivé, cette passe est omise. Le bassin ne creuse pas les autres volumes et ne remplit pas une cavité.
- En mode jeu, **Réfraction** calcule la couleur du fond et sa profondeur par une vue verticale des solides immergés. Les rayons sont déviés selon la normale locale. La lumière transmise décroît exponentiellement avec le trajet dans l’eau. La turbidité est un paramètre artistique de 0 à 100 % par pas de 10. Les motifs lumineux sont procéduraux. Le calcul conserve une seule surface par colonne et borne le trajet à 6 m. Les surplombs et les flancs verticaux peuvent présenter des discontinuités. Sans réfraction ou sous le plan moyen, la teinte remplace la transmission.
- L’écume est une couverture locale entre 0 et 1. Les impacts et la vitesse verticale l’alimentent, puis le coefficient 0,979 par pas la dissipe. Le bouton **Écume** modifie uniquement le rendu. Cette couche ne change ni les vagues ni la poussée et ne transporte pas de bulles dans l’eau.
- Dans le nouveau pavillon, la surface moyenne est à 0,285 m et la margelle à 0,32 m. Le fond à 0,02 m et les trois marches à 0,09, 0,15 et 0,21 m sont des volumes éditables qui participent aux collisions. La profondeur optique varie de 26,5 à 7,5 cm au repos. Le solveur d’ondes conserve sa profondeur de référence uniforme. Les sauvegardes existantes gardent leur géométrie. Pour sortir du bassin, sautez par-dessus la margelle.
- Pour chaque corps mobile dont le centre tombe dans l’emprise du bassin, la poussée verticale par unité de masse est égale à la gravité multipliée par la fraction de hauteur immergée divisée par la densité relative. Une traînée verticale est ajoutée. Les flotteurs ont une densité relative de 0,36. Les autres objets emploient 1,15 pour le bois lesté, 1,6 pour le sol, 2,4 pour la maçonnerie, 2,5 pour le verre et 7,8 pour l’acier. Ces valeurs effectives caractérisent les objets du jeu. En eau peu profonde, le personnage garde ses appuis sur les solides.
- Les gouttes accélèrent sous la gravité jusqu’à 12 m/s. La pluie considère les sommets des boîtes fixes comme des abris. Le panache est formé de particules chaudes qui refroidissent, s’élèvent et dérivent. Les flammes, la lumière locale et leur atténuation par la pluie suivent un modèle visuel. Le gaz ne résout ni pression, ni confinement, ni chimie, ni toxicité. Les volumes ne prennent pas feu.
- Le mode Volume reconstruit la densité et la chaleur des particules du panache dans 96 × 80 × 64 cellules de 6,25 cm centrées horizontalement sur le foyer. La grille mesure 6 × 5 × 4 m. Les bords sont ouverts. Le rendu intègre l’extinction et l’éclairage jusqu’à la première surface visible, avec un maximum de 104 échantillons par rayon. En désactivant Volume, les mêmes particules redeviennent des quadrilatères orientés vers la caméra. Le modèle ne simule pas le confinement des gaz.
- Les particules sont triées par distance et rendues avec test de profondeur dans le pipeline WGPU. La limite est de 4 096 particules par image, dont 1 800 gouttes au plus. Les réglages de météo sont réinitialisés à chaque session.

## Reproduire les contrôles

```sh
cargo test --locked -p extrem_physics
cargo test --locked -p extrem_engine --bin studio
cargo run --release --locked -p extrem_engine --bin studio -- --headless studio.ppm
```

La dernière commande requiert un adaptateur WGPU. Elle produit 29 captures. Dans l’atelier, elle contrôle les entrées dans le bassin, les impacts sur le sol et les particules en vol. Elle compare à temps constant le rendu avec et sans particules, puis avec et sans traces. Deux autres paires de vues isolent la couronne des impacts et les empreintes de marche. Les rendus réactivés doivent retrouver exactement leurs pixels initiaux. Dans la baie, elle compare le foyer allumé et éteint. Sur la terrasse, elle compare deux zones de 25 × 25 pixels sur la même dalle. Plus de 550 pixels doivent changer à découvert et aucun sous le toit. Elle vérifie aussi la restitution de l’image et le passage du personnage à l’abri. Elle compare les pixels pendant la pause, contrôle le compteur après un pas, teste la reprise et le saut puis vérifie la restitution de la scène et de l’image après l’arrêt. Le test Lagon vérifie la plongée, l’effet de la turbidité et le retour en surface. Les comparaisons couvrent aussi le vent des oliviers, le rebond de lumière et la carte de relief à albédo constant. La qualification compare les pixels de chaque mode avant et après sa désactivation en pause. Elle recolore uniquement la dalle immergée et vérifie que plus de 5 000 pixels changent avec transmission et que moins de 1 % de ce nombre changent en mode opaque. Elle contrôle aussi le retour à l’image d’origine après un redimensionnement à 1 213 × 753. Les tests CPU couvrent notamment l’amortissement, l’équilibre, la gravité, le transport du gaz, les collisions et la cadence. Ces essais ne qualifient pas les performances d’un GPU physique.

## Vidéo de vérification

Lors d'une exécution manuelle ou d'une demande de fusion dont le titre mentionne Studio, la qualification enregistre huit secondes comprenant les chutes dans l’atelier avec des ralentis, la marche dans le sable et le foyer de la baie à partir d’entrées prédéfinies et contrôle les 192 images décodées. Le flux RGBA est calculé hors écran à temps simulé. La cadence d’encodage ne constitue pas un relevé de performances. Remplacez `--reel-rgba` par `--reel-lune-rgba` pour retrouver le coucher du soleil et les phases lunaires, par `--reel-climat-rgba` pour retrouver les saisons, par `--reel-averse-rgba` pour retrouver Averse ou par `--reel-lagon-rgba` pour enregistrer la plongée.

```sh
cargo run --release --locked -p extrem_engine --bin studio -- --reel-rgba | ffmpeg -f rawvideo -pix_fmt rgba -s 1440x900 -r 24 -i - -c:v libx264 -crf 16 -pix_fmt yuv420p studio.mp4
```

## Quatre études en caméra fixe

Le mode `--studies` écrit sur la sortie standard quatre séquences RGBA de 100 images, sans en-tête, à 960 × 540. Le pas de simulation reste de 1/120 s et la capture prend une image tous les six pas. Cet exemple nécessite un encodeur vidéo et un adaptateur graphique compatible.

```bash
set -o pipefail
cargo run --release --locked -p extrem_engine --bin studio -- --studies | ffmpeg -f rawvideo -pix_fmt rgba -s 960x540 -r 20 -i - -c:v libx264 -crf 15 -pix_fmt yuv420p etudes.mp4
```

Ajouter un numéro après `--studies` pour isoler une séquence, ou `check` pour ne sortir que les images 0, 32, 41, 74 et 99 de chaque plan. Les titres sont ajoutés au montage. La prise de vue retire les corps mobiles du bassin et coupe la pluie.

- **0 · Vent.** La consigne locale passe du calme à 6 m/s. Le champ de vitesse de l’eau reçoit des impulsions opposées sur des cellules voisines. Cette action est aussi active dans le jeu. Les petites rides du shader complètent les vagues résolues sur la grille.
- **1 · Gel.** Un front irrégulier progresse des parois vers le milieu en accéléré. L’indice de glace pilote la surface visible. Il ne modifie ni la portance ni la masse de l’eau. La durée ne représente aucun temps de congélation mesuré.
- **2 · Ébullition.** La montée en intensité commande les bulles procédurales, les impulsions dans le bassin et les particules de vapeur. Aucun bilan thermique ou changement de masse n’est calculé.
- **3 · Impact.** Le point de contact provient d’une intersection avec les triangles de l’olivier. Le choc intervient à 1,6 s. L’approche puis le rebond sont ralentis. La vitesse de restitution, les 49 éclats et la marque de bois mis à nu sont scénarisés. Il n’y a pas de calcul de rupture du tronc.

### Gel en gros plan

`--studies ice` utilise le même bassin et le même shader de surface que le plan 1. La caméra reste à 27,4 cm au-dessus du niveau de repos. Le moteur cadre une bande du bassin et parcourt uniquement la partie de la transition qui traverse ce champ. Il produit 200 images RGBA de 1280 × 720, à lire à 20 images/s. Le mode `ice-check` extrait les images 0, 55, 96, 132 et 199.

```bash
set -o pipefail
cargo run --locked -p extrem_engine --bin studio -- --studies ice | ffmpeg -f rawvideo -pix_fmt rgba -s 1280x720 -r 20 -i - -c:v libx264 -preset fast -crf 13 -pix_fmt yuv420p -movflags +faststart gel.mp4
```

Le shader WGSL détermine en coordonnées du monde un ordre de solidification autour de germes fixes. Les branches, les interfaces entre grains et les inclusions d’air modulent les normales, la transmission et la lumière réfléchie. La transition atténue les rides selon la couverture de glace. Le temps est un paramètre artistique sans correspondance en secondes de refroidissement réel. La glace est un effet de surface sans épaisseur mécanique. FFmpeg ne fait que convertir le format de pixels et encoder les images.

### Feu, rafales et averse

Le mode `--studies fire` produit 440 images RGBA de 960 × 540 à lire à 20 images/s. Le moteur rend les deux plans sans incrustation. Reproduire la capture depuis la racine du dépôt avec un encodeur vidéo et un adaptateur graphique compatible.

```bash
set -o pipefail
cargo run --locked -p extrem_engine --bin studio -- --studies fire | ffmpeg -f rawvideo -pix_fmt rgba -s 960x540 -r 20 -i - -c:v libx264 -preset fast -crf 13 -pix_fmt yuv420p -movflags +faststart feu.mp4
```

- **De 0 à 10 s**, le vent local monte de 0 à 6 m/s. La pluie commence à 4,75 s et atteint le niveau maximal à 5,95 s. L’exposition à l’averse augmente l’humidité du foyer. Le séchage est plus lent que le mouillage. Les gouttelettes fines près du foyer complètent le champ de pluie sans ajouter de masse ni refroidir le foyer une deuxième fois.
- **De 10 à 22 s**, le foyer se trouve au pied de l’olivier de l’atelier. L’énergie visuelle du feu accumulée au fil des pas de simulation pilote la progression du front, l’épuisement du combustible et la perte des feuilles. La caméra s’approche du tronc après le passage des flammes. Le contrôle `fire-check` remplace `fire` pour produire les images 12, 53, 95, 129 et 195 du premier plan, puis 12, 53, 95, 129 et 239 du second.

En mode jeu, le foyer sélectionne au démarrage l’olivier fixe vertical le plus proche dont la racine se situe à moins de 65 cm du point de chauffe et dont la hauteur est comprise entre 0,5 et 12 m. La première marque de surface est alors réservée à cet arbre. Les feuilles consumées sont masquées dans les passes de couleur et d’ombre. Les dégâts persistent jusqu’à l’arrêt du jeu. Le retour à l’éditeur restaure la scène initiale.

Ce modèle visuel accéléré ne prédit ni une durée réelle de combustion, ni la résistance mécanique du tronc. La propagation entre arbres et la chute des branches ne sont pas simulées.

#### Flammes, fumée et braises · deuxième version

Les deux plans conservent leurs cadrages, leurs durées et leurs commandes météo pour la comparaison avec la révision `c8a10d6`. La capture `fire` active la fumée volumétrique. Sur les 440 images, les indices de comparaison avec `fire-check` sont 12, 53, 95, 129, 195, 212, 253, 295, 329 et 439. Comparer les pixels RGBA avant compression vidéo, sur le même moteur de rendu.

À 120 Hz, une colonne de 16 niveaux transporte la dérive horizontale, une chaleur relative et une oscillation. Chaque niveau lit l’état précédent de son voisin inférieur. Le vent exerce aussi un cisaillement instantané sur le volume. Une immersion efface la colonne. L’humidité accélère la perte de luminosité résiduelle du bois.

Le shader intègre l’émission et l’absorption le long de chaque rayon jusqu’à la surface opaque. Les zones de forte émission sont concentrées sur des fronts irréguliers. Le cœur laisse entrevoir les bûches et les branches. La grille de fumée conserve ses 96 × 80 × 64 cellules. Sa hauteur passe de 5 à 9 m pour l’arbre. La densité et la chaleur des particules sont interpolées dans cette grille. Les fissures lumineuses sont ancrées au bois.

Les paramètres de couleur, de mouvement et d’extinction sont artistiques. Cette approximation ne résout pas la chimie de la flamme, le rayonnement spectral ou les équations complètes de la dynamique des fluides. Les références suivantes motivent la séparation des zones lumineuses, du mouvement et des fumées.

- Duc Nguyen, Ronald Fedkiw et Henrik Wann Jensen, [Physically Based Modeling and Animation of Fire](https://graphics.stanford.edu/papers/fire-sg02/), SIGGRAPH 2002.
- Kunhyuk Sung et coll., [The Global and Local Structure of Medium-Scale Pool Fires](https://doi.org/10.6028/NIST.TN.2162r1), NIST, 24 octobre 2024. Les essais portent sur des combustibles liquides et gazeux. Ils ne constituent pas une validation du comportement du bois.

## Orage, combustion et potentiel de surface

Exécuter depuis la racine du dépôt avec un adaptateur graphique compatible et un encodeur H.264.

```bash
set -o pipefail
cargo run --locked -p extrem_engine --bin studio -- --studies storm | \
  ffmpeg -f rawvideo -pix_fmt rgba -s 960x540 -r 20 -i - \
  -c:v libx264 -preset fast -crf 13 -pix_fmt yuv420p -movflags +faststart orage.mp4
```

Le flux contient 580 images RGBA non compressées. Pour le contrôle visuel, remplacer `storm` par `storm-check` afin de conserver uniquement les images 70, 98, 118, 141, 174, 232, 234, 237, 265, 323, 480, 482, 485, 494 et 520 (indices à partir de zéro). Deux séries de flashs lumineux commencent à 11,6 s et 24 s.

- **0 à 10 s** — Brasero, vent puis averse. De 1,60 s à 2,90 s, la coupe en fausses couleurs montre la chaleur relative du violet au blanc. Le mode volumétrique transporte chaleur, vapeur combustible et oxygène dans une grille de 36 × 52 × 36 cellules avec bord à l'ambiante. À 30 Hz avec deux sous-pas, le transport suit le vent et la poussée thermique, avec diffusion entre six voisins et réaction locale. Le bois échange de la chaleur avec le gaz avec un rapport de capacités de 4 pour 1. Le rendu échantillonne la texture 3D quantifiée sur 8 bits par canal.
- **10 à 22 s** — Impact programmé sur un olivier. Le cas par défaut laisse une blessure localisée. Les [quatre études de l’olivier](COEUR_MATHEMATIQUE.md) isolent la blessure d’écorce, la rupture longitudinale et la combustion dans du bois sec. Utiliser `--studies olive-split-detail` pour voir l’ouverture en gros plan sans éclair. Le modèle ne résout ni la pression ni la chimie détaillée.
- **22 à 29 s** — Impact programmé sur le dallage sous la pluie. La carte représente un potentiel relatif, avec contours et intensité accrue près de la source. Les trois impulsions alimentent un réseau de 32 × 32 cellules espacées de 16 cm. Les échanges entre quatre voisins dépendent du film d'eau. Trois zones drainées sont imposées dans cette étude pour rendre les discontinuités visibles.

La coloration du sol est une aide de lecture. La diffusion avec pertes représente uniquement le film de surface. Aucun courant souterrain, tension réelle, rayon de sécurité ou risque corporel ne peut en être déduit.

### Lecture des phénomènes

Le premier arc se ramifie, les deux retours empruntent le canal principal. Le canal et les branches sont des polylignes en trois dimensions. Le tampon de profondeur détermine quelles parties sont occultées par la scène. Les trois expositions sont espacées pour rester visibles à 20 images/s. Le rythme et la géométrie sont des choix de démonstration. La réaction du bois dépend des paramètres de la scène. La simulation ne calcule pas les champs de rupture de l’air.

La pluie commence à 3 s, augmente à 4,4 s et atteint son maximum à 4,9 s. Le film de surface fournit de l’eau à l’évaporation et à l’absorption par le bois. Les gouttelettes de condensation et les suies partagent la grille du panache. Le canal vert combine leurs contributions optiques par pondération de densité. Le brouillard clair peut persister après extinction. Le refroidissement et les délais sont illustratifs.

Références de conception

- National Weather Service, sans date, [Return Stroke](https://www.weather.gov/safety/lightning-science-return-stroke) et [Subsequent Dart Leaders and Return Strokes](https://www.weather.gov/safety/lightning-science-dart-leaders).
- D. Madrzykowski et D. W. Stroup, NIST, 1998, [Class A Fire Suppression Experiments](https://doi.org/10.6028/NIST.IR.6191). Les essais sur foyers de bois motivent le refroidissement du combustible. Ils ne calibrent pas cette averse.

## Prise de vues cinéma

La commande suivante enregistre les trois scènes sans carte électrique ni coupe thermique. Deux séries de flashs commencent à 11,6 s et à 24 s.

```bash
set -o pipefail
cargo run --locked -p extrem_engine --bin studio -- --studies cinema | \
  ffmpeg -f rawvideo -pix_fmt rgba -s 1280x720 -r 20 -i - \
  -c:v libx264 -preset fast -crf 13 -pix_fmt yuv420p -movflags +faststart cinema.mp4
```

- **Brasero, 0 à 10 s.** Le travelling suit le foyer pendant la rafale et le refroidissement. Le motif d'oxydation de la bordure, la lumière des braises et la densité de la flamme sont évalués dans les shaders du moteur.
- **Olivier, 10 à 22 s.** Le canal principal compte 512 segments. Lors de la première impulsion, 16 ramifications de 64 segments portent chacune une bifurcation de 32 segments. Le tracé par subdivision est déterministe pour un même point d'impact. Les rubans lumineux sont projetés avec la caméra de la vue principale et, si elle est active, celle du miroir d'eau. Le feuillage et les matériaux opaques peuvent masquer des portions du canal. Le trajet est procédural et ne résout pas la rupture diélectrique de l'air.
- **Terrasse, 22 à 29 s.** La géométrie des arcs est visible en contre-plongée. Sur les surfaces mouillées, la traînée lumineuse est approchée par une réponse spéculaire orientée vers la caméra. Le film d'eau conditionne les projections. La carte de potentiel reste calculée et le mode `storm` permet de la voir.

La passe GPU optionnelle de capture utilise une profondeur perspective (plans à 0,045 et 900), une ouverture simulée par un disque de 20 échantillons, de la diffusion, un vignettage et un grain discret. Le traitement utilise la couleur RGBA8 déjà rendue. La profondeur provient des surfaces opaques. La netteté des volumes lumineux et des gouttes est donc approximative. La cadence de sortie ne constitue pas une mesure de rendu en temps réel.

Pour contrôler le rendu, `--studies cinema-check` restitue les images 23, 68, 98, 115, 146, 232, 234, 265, 323, 425, 464, 480, 482, 485 et 517 (indices à partir de zéro). Utiliser le même adaptateur et les mêmes versions pour une comparaison octet par octet.

## Matériaux, lumière indirecte et volumes

La commande ci-dessous enregistre six secondes de gros plans en plein jour, suivies du film cinéma de 29 secondes. Les flashs commencent à 17,6 s et 30 s dans ce montage. Le calcul est effectué par le moteur graphique natif. L’outil vidéo assure uniquement l’encodage.

```bash
set -eo pipefail
cargo build --locked -p extrem_engine --bin studio
( target/debug/studio --studies scans && target/debug/studio --studies cinema ) | \
  ffmpeg -f rawvideo -pix_fmt rgba -s 1280x720 -r 20 -i - \
  -c:v libx264 -preset fast -crf 13 -pix_fmt yuv420p -movflags +faststart lumiere.mp4
```

Le plan des lames puis celui du tronc utilisent [Wood 092 et Bark 016](../crates/extrem_gpu/scans/README.md). Pour isoler la contribution indirecte, comparer `--studies scans-direct` et `--studies scans`. La caméra, le soleil, l'éclairage ambiant et les matériaux sont identiques. Les modes `scans-check` et `scans-direct-check` émettent cinq vues par plan (0, 15, 30, 45, 59).

L'illumination globale diffuse est approchée dans la projection de la lumière directionnelle. Un premier échange entre surfaces est stocké à 384 × 384. La caméra et son reflet réutilisent cette carte pour un second rebond. Le calcul exige les ombres et la commande de rebond activées. Il est limité aux surfaces visibles depuis cette projection et à des voisinages locaux. Un test de profondeur au milieu de chaque trajet réduit les fuites de lumière.

La combustion transporte les gaz sur 67 392 cellules. Deux sous-pas et une dérive tangentielle le long des gradients thermiques accompagnent le changement de maille. Le champ de fumée et de condensat contient 491 520 cellules. Le rendu utilise jusqu'à 144 échantillons pour la flamme, 104 pour les fumées et cinq sondes supplémentaires vers la lumière pour leur auto-ombrage. Ces limites de calcul ne constituent pas une mesure de cadence ou de précision physique.

### Prévisualiser une routine de PNJ

Déposez deux objets avec la souris, sur un sol fixe. Dans l’inspecteur, faites
défiler le rôle du premier jusqu’à **PNJ**, et celui du second jusqu’à **But PNJ**.
Placez le pied des deux objets à hauteur du sol, puis lancez **Jouer** (F5).
Le PNJ rejoint le but, effectue sa routine et ne déplace pas les objets du
projet. Enregistrez le projet pour conserver les positions et les rôles.

Cette prévisualisation accepte un but visible et jusqu’à 32 PNJ. Elle construit
la navigation avec les colliders fixes du mode Jouer ; les objets mobiles et
l’eau ne deviennent pas des surfaces de navigation. Un but ou un départ sans
chemin empêche de lancer la prévisualisation au lieu de téléporter le PNJ.

## Véhicules, mannequins articulés et caisses

Dans **Monde → Ajouter un véhicule**, choisissez un point au sol à la souris.
Dans **Personnages → Ajouter un mannequin articulé**, placez de la même façon
un mannequin physique. Sauvegardez la scène pour conserver leurs positions.
Dans **Monde → Ajouter une caisse physique**, placez une caisse ; vous pouvez
ensuite changer sa taille et son matériau. Le bouton de rôle transforme aussi
tout objet simple en caisse. Pour ces deux premiers objets, les volumes
d’édition servent de repères ; les roues et le mannequin assemblé
se matérialisent en jeu.

Dans **F5**, approchez-vous du véhicule et appuyez sur **Q** pour monter et
descendre. Les flèches pilotent et **Espace** freine. Le mannequin tombe en
utilisant les articulations physiques natives. **Échap** revient à l’éditeur
sans enregistrer le déplacement des corps.

Les caisses basculent, s’empilent et cèdent aux véhicules. En marchant contre
une caisse, vous la poussez si elle n’est pas trop lourde ; vous pouvez aussi
monter dessus. Son poids vient de sa taille et de son matériau, comme une boîte
creuse. **Replacer** remet les caisses à leur place.

Cette version accepte huit véhicules ou mannequins, 64 caisses, et copie
jusqu’à 512 obstacles fixes dans la simulation rigide. Le marcheur bouscule
aussi les mannequins, mais il traverse encore les véhicules. L’eau et les objets
lourds ou flottants n’agissent pas sur ces corps. Face au marcheur,
une caisse inclinée compte comme la boîte droite qui l’entoure. Le mannequin ne remplace pas le squelette animé
d’un PNJ.

### PNJ parmi les objets

Dès que la scène contient une caisse, un véhicule ou un mannequin, les PNJ ont
eux aussi un corps. Ils poussent les caisses légères et contournent ce qui ne
bouge pas. Un choc violent, par une caisse ou un véhicule, les fait tomber en
poupée articulée ; un personnage exporté garde son propre maillage. Ils se
relèvent après quelques secondes, dès qu’il y a de la place, et reprennent leur
trajet. Le relevage dure un peu plus de deux secondes et dépend de
la chute : à quatre pattes puis sur un genou depuis le ventre, assis puis
accroupi depuis le dos. Un personnage exporté se tient au repos les bras le
long du corps, quelle que soit sa pose sur l’image, balance les bras en marchant
et finit son relevage dans cette posture. Un PNJ encerclé d’objets lourds reste bloqué : son
chemin n’est calculé que sur le décor fixe.

## Capture de l’éditeur

Dans un projet nommé, **Capture → Enregistrer la vue en PNG** copie l’image
courante de l’éditeur, interface visible comprise, vers le dossier
`Captures` du projet. Les captures n’écrasent pas les images précédentes et
ne créent pas de révision de scène. Les dimensions sont limitées à 4096
pixels par axe. Une surface graphique incompatible refuse l’opération sans
publier d’image.

**Capture → Filmer 5 s / arrêter (AVI)** enregistre la vue active à raison
de 25 images, à 5 images par seconde dans le fichier, sans son et sans
compression. La largeur et la hauteur sont bornées à 640 × 360 sans
déformer le cadrage. Le fichier est créé après les 25 images ; **Échap**,
un changement de projet ou de taille de fenêtre annule la capture. Si la
fenêtre est trop lente pour livrer les images dans les 12 secondes, aucun
fichier vidéo n’est créé. La capture n’avance pas la simulation à elle seule.
