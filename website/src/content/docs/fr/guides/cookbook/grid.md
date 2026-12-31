---
title: Grid
description: Une grille bidimensionnelle responsive d'enfants.
---

Contrat (depuis `stdlib/grid.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `columns` | `Int` | `2` | nombre de colonnes cible |
| `gap` | `Float` | `0.0` | espacement entre cellules |

Minimal :

```flux
compo Cards
  Column
Grid columns: 2, gap: 8.0
  Text text: "Card A"
  Text text: "Card B"
  Text text: "Card C"
```

Conteneur de layout (FLUX-037) : les enfants s'écoulent dans `columns` colonnes avec l'espacement `gap`. Rendu natif : SwiftUI `Grid` / Compose `LazyVerticalGrid` en release ; les adapters de dev mappent vers le conteneur de grille équivalent (Appendice F).

Le code source de la stdlib est
[`stdlib/grid.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/grid.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-037**.
