# Noyau de décision des personnages

Ce premier lot fournit un noyau de décision et une répétition sans interface
graphique. Le moteur de jeu produit des observations ; le noyau choisit une
intention ; le jeu reste responsable de sa validation et de son exécution.

- **Faits :** deux masques de 64 bits, l'un pour les faits connus, l'autre
  pour les faits vrais. Une condition négative ne passe pas sur un fait inconnu.
- **Règles :** au plus 64 règles par politique. Le noyau indexe les dépendances
  et ne relit que les règles qui utilisent un fait modifié. Les règles admissibles
  sont comparées par priorité, score facultatif puis identifiant stable.
- **Ordonnancement :** file bornée d'échéances logiques. Deux notifications
  d'un même acteur conservent l'échéance la plus proche ; une file pleine est
  signalée. Le système consommateur fixe le nombre de réveils par pas.
- **Coordination :** les demandes pour une ressource exclusive sont départagées
  dans un ordre reproductible. Les identifiants de règle et les faits manquants
  ou contradictoires sont accessibles pour l'inspection.

Le calcul des observations, la navigation et la physique ne sont pas délégués
au décideur. Un score externe facultatif ne peut privilégier qu'une règle déjà
admissible, dans sa classe de priorité. Le moteur fonctionne sans score et
n'embarque ni poids ni inférence de modèle à ce stade.

## Répétition et contrôles

```sh
cargo test --locked -p extrem_engine --lib npc::
cargo test --locked -p extrem_engine --example npc_rehearsal
cargo run --locked -p extrem_engine --example npc_rehearsal
```

La répétition utilise une boucle fixe et l'ECS réels, compare un passage
inconnu, fermé ou libre, puis attribue une réservation unique. Les tests isolés
comparent 729 états et 8 748 transitions à un oracle scalaire et vérifient
l'ordre d'une file de 10 000 réveils avec quota par pas. Ce dernier contrôle
vérifie l'ordre et l'absence de perte sur son corpus, pas le débit en jeu.

Lots suivants : plans sur plusieurs étapes, mémoire datée et rôles, puis
inspection et restauration depuis le studio. Les charges de scène et le
classement par modèle seront qualifiés séparément sur des usages déclarés.

## Autonomous character routines

`npc::routine` adds a reusable character component on top of the decision
kernel. A `Book` authors activities once. Each character has its own four need
levels, growth rates, temperament weights and memory of the last completed
activity. The four drives are named by the game. Per step, the score measures
how much current need would be relieved, weighted by temperament, less a
repetition cost. Author priority and known availability still come first.

A character commits to an activity, requests travel, waits for an observed
arrival, then performs it for a bounded duration. A more urgent eligible goal,
loss of an observation, loss of arrival or a travel timeout can interrupt it.
Interruption never earns relief. Ordinary utility changes do not discard an
active plan. The scene must supply fresh observations, validate the preceding
order and own movement, resources, contention and world changes. Tick each
character once per logical step and restore the routine, position, pending
order and scene clock together. There is no inference service or new crate
dependency.

Run `cargo run -p extrem_engine --example npc_village` for two residents
starting at the same place with the same needs. Their temperaments take them
in different directions before an incident, and the cafe's opening schedule
constrains both independently of player input. The scene uses discrete
one-dimensional movement for a verifiable reference, not production
navigation. Its ECS checkpoint test replays the same decisions exactly twice
and diverges when an incident is removed. Run
`cargo test -p extrem_engine --example npc_village` for that check. This
example does not integrate a visual scene or character authoring in Studio.

For real movement, `extrem_engine::navigation::NpcMovers` registers one place
per activity on a navigation mesh. `follow` turns `Order::Approach` into a
planned path. The path is refreshed when the registered place moves, even
if the activity ID does not change. Any other order stops the character.
`arrived` checks horizontal distance and height before feeding the activity’s
arrival observation back to the routine. See
[NAVIGATION.md](NAVIGATION.md).
