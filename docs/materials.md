# Transfert entre bois et solides

Les indices décrivent un banc numérique à 30 Hz. Ils ne sont pas calibrés
en unités physiques. Les noms de matière identifient les profils du moteur.
Ces résultats ne prédisent ni l'inflammation ni le comportement d'un arbre réel.

## Deux séries comparables

Le cas de départ est celui de la branche est isolée de l'étude de l'olivier.
La jonction directe reste absente. Deux inserts de masse 1 démarrent à zéro,
aux positions locales (-10, 1200, 0) et (10, 1200, 0). Le trajet déclaré va du
site 12 du tronc à l'insert 1, à l'insert 2 puis au site 0 de la branche est.
Les trois poids valent 64. Chaque témoin conserve les deux inserts et retire
uniquement le dernier lien. La pluie reste nulle et le vent vaut 20.
Le dépôt après impulsion et le profil d'humidité restent ceux de
[l'étude précédente](olive-contacts.md).

| Matière | Capacité par unité de masse | Conduction |
| --- | ---: | ---: |
| Bois vivant | 1 | 64 |
| Acier | 1 | 64 |
| Verre | 2 | 16 |
| Maçonnerie | 3 | 24 |
| Sol | 4 | 8 |

Chaque insert est un réservoir passif. Seul le bois porte de l'eau, un
combustible, une réaction et un endommagement. Les inserts ne sont pas des
objets visuels ou des corps mécaniques supplémentaires.

## Un pas

1. Vérifier le numéro du prochain pas. Appliquer le dépôt, l'ouverture,
   les échanges internes et la réaction sur une copie de l'arbre.
2. Calculer tous les contacts externes à partir de cette copie et du stock
   courant des solides. Appliquer les transferts simultanément. L'énergie
   reçue pendant cette phase intervient dans la réaction au pas suivant.
3. Vérifier séparément les bilans de chaleur totale, d'eau et de combustible.
   Publier ensemble l'arbre, les stocks des inserts, le bilan et le numéro du
   pas. Un échec laisse le dernier état intact.

Les identités du bois sont les couples (axe, indice). Un solide porte un
identifiant entier sur 16 bits dans un espace distinct. Les corps sont triés
par identifiant et les arêtes par paire non orientée. Les boucles, doublons,
sites absents et liens supplémentaires entre sites de bois sont refusés.
Les liaisons internes du bois restent la propriété du réseau de l'olivier.

La capacité C est le produit de la masse entière (1 à 16) par sa capacité
spécifique. Pour le bois, C vaut 1. La température affichée est la partie
entière de E/C. La différence de température utilisée pour calculer le
flux conserve la fraction jusqu'à la division finale.

```text
q = (Ea Cb - Eb Ca) × poids × min(ka, kb) × intégrité
    / (Ca Cb × 256 × 64 × 255 × longueur)
```

La longueur est le maximum des trois écarts absolus de coordonnées divisé
par 100, arrondi vers le haut et borné inférieurement à 1. L'intégrité vaut
255 moins l'ouverture du site d'attache sur le tronc, ou 255 ailleurs.
La division signée tronque vers zéro. Le donneur conserve le reste.
Chaque flux est soustrait d'un côté et ajouté de l'autre. Le poids d'un
lien est compris entre 1 et 64, et le cumul incident est au plus 128.
La variation ne dépasse donc jamais la moitié de l'écart maximal de
température par pas de contact. Le calcul du flux utilise 64 bits signés.
La configuration accepte 1 à 32 solides et jusqu'à 64 liaisons. Le pas
réutilise ces liaisons sans allocation supplémentaire.

Le contrôle de raffinement porte sur deux réservoirs unitaires isolés
d'écart initial 60000. Pour un poids de 64 réparti entre 1, 2, 4 ou 8
sous-pas, l'écart doit se rapprocher de 60000 × exp(-1/2), soit environ
36392. Le dernier écart absolu doit être inférieur à 650 indices.
Cette vérification concerne le transfert seul.

## Reprise

`Trial::checkpoint` enregistre les pas 0 à 360. Le format OTR1 contient
le numéro du pas, le cas, les deux comptages, la configuration canonique,
les 1888 octets de l'arbre, les stocks des solides et une somme de contrôle
sur 64 bits. Les entiers multi-octets sont en petit-boutiste. La taille
exacte est 1907 + 16 × solides + 9 × liens, au plus 2995 octets.
`Trial::restore` requiert une configuration identique. Il rejoue le
préfixe sur un candidat et compare chaque octet avant de le publier.
Une somme recalculée sur un arbre impossible ne suffit pas à le charger.
Le coût de la reprise dépend du pas visé. Ce format couvre la matière de
l'étude, hors caméra, particules, monde édité ou état de présentation.

## Commandes de reproduction

```sh
cargo test --locked -p extrem_physics --all-targets
cargo run --locked -p extrem_physics --example material_replay > direct.csv
cargo run --locked -p extrem_physics --example material_replay -- --resume > reprise.csv
cmp direct.csv reprise.csv
cargo build --locked -p extrem_engine --bin studio
target/debug/studio --studies material-steel > acier.rgba 2> acier.log
```

Le rejeu émet huit séries de 360 pas. Le mode de reprise reconstruit le pas
65 avant de poursuivre. La colonne tree exclut les deux inserts. La somme
de ces trois stocks donne la chaleur totale. La colonne east_flux inclut
les échanges signés de la branche avec les solides. La consommation peut
précéder les flammes.

Dans le film material.mp4, les panneaux correspondent à material-cut,
material-steel et material-soil. Les huit commandes de scène sont disponibles
avec `--studies`. Un témoin conserve les mêmes inserts et retire le contact
avec la branche est.

| Profil | Témoin | Jonction complète |
| --- | --- | --- |
| Acier | material-cut | material-steel |
| Verre | material-glass-cut | material-glass |
| Maçonnerie | material-masonry-cut | material-masonry |
| Sol | material-soil-cut | material-soil |

La scène est comparée à la voie de référence sur 768 pas du monde pour
chaque montage. Seuls les trois panneaux indiqués ci-dessus sont filmés.
Les températures T1 et T2
sont des indices. Chaque prise échantillonne 80 images de 384 × 512 pixels
en huit secondes et fournit 192 pas de matière après l'impulsion.
La qualification compare les traces avec le rejeu hors écran, contrôle
les 16 premières vues sans le bandeau et décode les deux films.

## Variantes de contrôle

`cargo test --locked -p extrem_physics --test contact_variants` compare
256 réseaux sur 360 pas, avec une reprise par réseau. La graine
`0x151220260083` fixe les mélanges, les positions, les masses, les poids,
les stocks et les pas de reprise. Chaque scénario comporte 32 chaînes
proches du tronc et 32 réparties sur toute la plage des coordonnées.
La voie native reçoit les solides et les liaisons en ordre inverse, avec
les extrémités permutées. Les 92 160 comparaisons portent sur les états
entiers complets et les trois bilans, sans tolérance. Ce test contrôle la
cohérence numérique du calcul, sans établir de calibration physique.
