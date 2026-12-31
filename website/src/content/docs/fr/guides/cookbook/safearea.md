---
title: SafeArea
description: Applique des insets aux enfants dans la zone sûre de la plateforme (notch, home indicator).
---

Contrat (depuis `stdlib/safearea.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `edges` | `Option[String]` | `None` | quels bords appliquer en inset (p. ex. `"top"`, `"bottom"`) ; tous les bords si absent |

Minimal :

```flux
compo Root
  SafeArea edges: "top"
Column gap: 16.0
  Text text: "Under the status bar? Not anymore."
```

Conteneur de layout (FLUX-037) : les enfants se disposent dans la zone sûre de la plateforme. `edges: "top"` (comme dans la galerie showcase) applique un inset uniquement au bord supérieur. Rendu natif : SwiftUI `SafeArea` / padding de contenu de Compose `Scaffold`.

Le code source de la stdlib est
[`stdlib/safearea.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/safearea.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-037**.
