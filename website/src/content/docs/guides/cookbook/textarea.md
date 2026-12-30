---
title: TextArea
description: A multi-line editable text field with placeholder and height cap.
---

Contract (from `stdlib/text_area.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `value` | `String` | `""` | controlled string |
| `onChange` | `Handler` | `fn() {}` | fired with the new string on every edit |
| `placeholder` | `Option[String]` | `None` | hint shown when empty |
| `maxLines` | `Option[Int]` | `None` | caps the visible height |
| `enabled` | `Bool` | `true` | when `false`, ignores editing |

Minimal:

```flux
compo Notes
  state notes: String = ""
  Column
TextArea value: notes, onChange: fn(t) { notes = t }, placeholder: "Notes", maxLines: 4
```

Controlled form primitive (FLUX-040, same `value`/`onChange` contract as
`TextInput`). Native rendering: SwiftUI `TextEditor` / Compose multi-line
`TextField`.



The stdlib source is
[`stdlib/text_area.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/text_area.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-040**.
