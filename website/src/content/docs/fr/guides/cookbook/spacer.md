---
title: Spacer
description: Un espace élastique qui s'étend le long de l'axe principal du parent.
---

Contrat (depuis `stdlib/spacer.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `flex` | `Float` | `1.0` | poids relatif de croissance |

Minimal :

```flux
compo Toolbar
  Row gap: 8.0
Text text: "Title"
Spacer flex: 1.0
Button text: "Done", onPress: fn() {}
```

Primitif feuille (FLUX-037) : ne porte pas d'enfants ; il s'étend pour remplir l'espace disponible le long de l'axe principal du parent, écartant les frères. Rendu natif : SwiftUI `Spacer()` / Compose `Spacer`.

Le code source de la stdlib est
[`stdlib/spacer.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/spacer.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-037**.
