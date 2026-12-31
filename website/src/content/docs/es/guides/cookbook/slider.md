---
title: Slider
description: Un selector de valor continuo sobre un rango acotado y cuantizado.
---

Contrato (desde `stdlib/slider.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `value` | `Float` | `0.0` | valor controlado |
| `onChange` | `Handler` | `fn() {}` | se dispara con el nuevo valor mientras el pulgar se arrastra |
| `min` | `Float` | `0.0` | inicio del rango |
| `max` | `Float` | `1.0` | fin del rango |
| `step` | `Float` | `0.0` | cuantización; `0.0` significa sin cuantizar |
| `enabled` | `Bool` | `true` | con `false`, ignora la interacción |

Mínimo:

```flux
compo Brightness
  state brightness: Float = 0.6
  Column
Slider value: brightness, onChange: fn(v) { brightness = v }, min: 0.0, max: 1.0, step: 0.05
```

Primitiva de formulario controlada (FLUX-040). Renderizado nativo: SwiftUI `Slider` / Compose `Slider`.

El código fuente de la stdlib es
[`stdlib/slider.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/slider.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-040**.
