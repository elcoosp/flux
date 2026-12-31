---
title: TextArea
description: Un champ de texte éditable multiligne avec placeholder et plafond de hauteur.
---

Contrat (depuis `stdlib/text_area.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `value` | `String` | `""` | chaîne contrôlée |
| `onChange` | `Handler` | `fn() {}` | déclenché avec la nouvelle chaîne à chaque édition |
| `placeholder` | `Option[String]` | `None` | indice affiché quand il est vide |
| `maxLines` | `Option[Int]` | `None` | plafonne la hauteur visible |
| `enabled` | `Bool` | `true` | avec `false`, ignore l'édition |

Minimal :

```flux
compo Notes
  state notes: String = ""
  Column
TextArea value: notes, onChange: fn(t) { notes = t }, placeholder: "Notes", maxLines: 4
```

Primitif de formulaire contrôlé (FLUX-040, même contrat `value`/`onChange` que `TextInput`). Rendu natif : SwiftUI `TextEditor` / Compose `TextField` multiligne.

Le code source de la stdlib est
[`stdlib/text_area.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/text_area.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-040**.
