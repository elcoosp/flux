---
title: Toggle
description: Un interrupteur à deux états qui déclenche onValueChange avec le booléen contrôlé.
---

Contrat (depuis `stdlib/toggle.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `value` | `Bool` | `false` | état contrôlé |
| `onValueChange` | `Handler` | `fn() {}` | déclenché avec le nouveau booléen (verbe de FLUX-077) |
| `enabled` | `Bool` | `true` | avec `false`, ignore l'interaction |

Minimal :

```flux
compo TaskRow
  state done: Bool = false
  Row gap: 8.0
Toggle value: done, onValueChange: fn() { done = !done }
Text text: "Walk dog"
```

Interrupteur à deux états (FLUX-077) — le verbe du callback est `onValueChange`, partagé par les deux kits d'adapters et le pont codegen (contrairement à `Switch`, dont le verbe est `onChange`). Rendu natif : SwiftUI `Toggle` / Compose `Switch` ; l'hôte de dev mappe le nœud via `ToggleAdapter`.

Le code source de la stdlib est
[`stdlib/toggle.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/toggle.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-077**.
