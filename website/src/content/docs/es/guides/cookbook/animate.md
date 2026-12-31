---
title: Animate
description: Envuelve un subárbol y lo anima desde una señal mediante un muelle o una curva temporal.
---

Contrato (desde `stdlib/animate.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `signal` | `Signal` | — | requerida; la señal que la curva anima (prop primaria) |
| `curve` | `String` | "easeInOut" | "spring" / "easeIn" / "easeOut" / "easeInOut" / "linear" |
| `duration` | `Float` | `0.3` | segundos, para curvas temporales |

Mínimo:

```flux
compo Card
  state open: Bool = false
  Column
Animate signal: open, curve: "spring", duration: 0.3
  Text text: "spring-driven card"
```

La animación es **datos, no fotogramas**: el host mapea `curve` a su API de animación nativa (SwiftUI `withAnimation(spec)` / Compose `withAnimation`) y envuelve el subárbol hijo — por el wire no viaja nada con forma de animación (FLUX-042, ADR-0047). El hijo viaja dentro del envoltorio (un contenedor).

El código fuente de la stdlib es
[`stdlib/animate.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/animate.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-042**.
