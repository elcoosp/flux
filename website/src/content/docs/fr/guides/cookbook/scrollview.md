---
title: ScrollView
description: Un viewport défilant pour son sous-arbre enfant.
---

Contrat (depuis `stdlib/scrollview.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `orientation` | `Option[String]` | `None` | `"vertical"` (par défaut) ou `"horizontal"` |

Minimal :

```flux
compo Feed
  SafeArea edges: "top"
ScrollView orientation: "vertical"
  Column gap: 12.0
    Text text: "Item 1"
    Text text: "Item 2"
```

Conteneur de layout (FLUX-056, PRD-N) : un unique sous-arbre enfant défilant le long de l'axe choisi ; l'absence de `orientation` signifie vertical. Rendu natif : SwiftUI `ScrollView` / Android `ScrollView`.

Le code source de la stdlib est
[`stdlib/scrollview.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/scrollview.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-056**.
