---
title: Stack
description: Un conteneur de superposition en ordre z ; le dernier enfant est peint au-dessus.
---

Contrat (depuis `stdlib/stack.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `gap` | `Float` | `0.0` | espacement entre enfants empilés |
| `alignment` | `Option[Alignment]` | `None` | alignement de l'axe croisé |

Minimal :

```flux
compo Card
  Stack gap: 0.0
Image source: "https://example.com/hero.png", width: 240.0, height: 120.0
Text text: "badge"
```

Conteneur de layout (FLUX-037) : les enfants s'empilent les uns au-dessus des autres, le dernier enfant peint au-dessus — c'est ainsi que la galerie showcase construit les cartes image + badge. Rendu natif : SwiftUI `ZStack(spacing:)` / Compose `Box`.

Le code source de la stdlib est
[`stdlib/stack.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/stack.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-037**.
