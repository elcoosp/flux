---
title: Checkbox
description: Une case à cocher booléenne avec un label optionnel, qui déclenche onChange lors du basculement.
---

Contrat (depuis `stdlib/checkbox.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `value` | `Bool` | `false` | état contrôlé |
| `onChange` | `Handler` | `fn() {}` | déclenché lors du basculement |
| `label` | `Option[String]` | `None` | affiché à côté de la case |
| `enabled` | `Bool` | `true` | avec `false`, ignore l'interaction |

Minimal :

```flux
compo Settings
  state subscribed: Bool = false
  Column
Checkbox value: subscribed, onChange: fn() { subscribed = !subscribed }, label: "Subscribe"
```

Primitif de formulaire contrôlé (FLUX-040) : le signal `value` est la source de vérité et `onChange` se déclenche lors du basculement. `label` sert aussi de label d'accessibilité (FLUX-044). Rendu natif : SwiftUI `Toggle` / Compose `Checkbox` en release ; `CheckboxAdapter` en dev.

Le code source de la stdlib est
[`stdlib/checkbox.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/checkbox.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-040**.
