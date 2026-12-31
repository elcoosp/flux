---
title: DatePicker
description: Un sélecteur de dates sur des valeurs epoch-millis avec bornes min/max optionnelles.
---

Contrat (depuis `stdlib/date_picker.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `value` | `Int` | `0` | entier epoch-millis contrôlé |
| `onChange` | `Handler` | `fn() {}` | déclenché quand une date est confirmée |
| `min` | `Option[Int]` | `None` | sans borne si absent |
| `max` | `Option[Int]` | `None` | sans borne si absent |
| `enabled` | `Bool` | `true` | avec `false`, ignore l'interaction |

Minimal :

```flux
compo Booking
  state born: Int = 0
  Column
DatePicker value: born, onChange: fn(v) { born = v }, label: "Birthday"
```

`value` est un `Int` epoch-millis contrôlé. `min`/`max` sont des `Option[Int]`, si bien « sans borne » est la valeur par défaut explicite `None` (l'ancien sentinel `0` avec un cas particulier côté hôte a été supprimé par un correctif d'audit). Rendu natif : SwiftUI `DatePicker` / Compose `DatePickerDialog`.

Le code source de la stdlib est
[`stdlib/date_picker.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/date_picker.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-040**.
