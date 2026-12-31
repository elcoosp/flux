---
title: Stack
description: Un contenedor de superposición por orden z; el último hijo se pinta encima.
---

Contrato (desde `stdlib/stack.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `gap` | `Float` | `0.0` | espaciado entre hijos apilados |
| `alignment` | `Option[Alignment]` | `None` | alineación del eje cruzado |

Mínimo:

```flux
compo Card
  Stack gap: 0.0
Image source: "https://example.com/hero.png", width: 240.0, height: 120.0
Text text: "badge"
```

Contenedor de layout (FLUX-037): los hijos se apilan unos sobre otros, con el último hijo pintado encima — la galería showcase construye así las tarjetas de imagen + badge. Renderizado nativo: SwiftUI `ZStack(spacing:)` / Compose `Box`.

El código fuente de la stdlib es
[`stdlib/stack.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/stack.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-037**.
