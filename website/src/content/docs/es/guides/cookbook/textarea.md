---
title: TextArea
description: Un campo de texto editable multilínea con placeholder y tope de altura.
---

Contrato (desde `stdlib/text_area.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `value` | `String` | `""` | cadena controlada |
| `onChange` | `Handler` | `fn() {}` | se dispara con la nueva cadena en cada edición |
| `placeholder` | `Option[String]` | `None` | pista mostrada cuando está vacío |
| `maxLines` | `Option[Int]` | `None` | limita la altura visible |
| `enabled` | `Bool` | `true` | con `false`, ignora la edición |

Mínimo:

```flux
compo Notes
  state notes: String = ""
  Column
TextArea value: notes, onChange: fn(t) { notes = t }, placeholder: "Notes", maxLines: 4
```

Primitiva de formulario controlada (FLUX-040, mismo contrato `value`/`onChange` que `TextInput`). Renderizado nativo: SwiftUI `TextEditor` / Compose `TextField` multilínea.

El código fuente de la stdlib es
[`stdlib/text_area.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/text_area.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-040**.
