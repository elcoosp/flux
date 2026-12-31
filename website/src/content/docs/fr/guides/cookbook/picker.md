---
title: Picker
description: Un contrôle de sélection unique sur une liste de chaînes d'options.
---

Contrat (depuis `stdlib/picker.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `value` | `Int` | `0` | index sélectionné contrôlé |
| `onChange` | `Handler` | `fn() {}` | déclenché avec le nouvel index |
| `items` | `List[String]` | `[]` | options candidates |
| `enabled` | `Bool` | `true` | avec `false`, ignore l'interaction |

Minimal :

```flux
compo Units
  state units: Int = 0
  Column
Picker value: units, onChange: fn(v) { units = v }, items: ["Metric", "Imperial"]
```

Primitif de formulaire contrôlé (FLUX-040) : `value` est l'**index** sélectionné dans `items`, pas la chaîne. Rendu natif : SwiftUI `Picker` / Compose `DropdownMenu`.

Le code source de la stdlib est
[`stdlib/picker.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/picker.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-040**.
