---
title: Icon
description: Un símbolo vectorial temático resuelto mediante la tabla de glifos compartida de la plataforma.
---

Contrato (desde `stdlib/icon.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `name` | `String` | — | requerida; nombre de glifo independiente de la plataforma (`"star"`, `"settings"`, …) |
| `size` | `Option[Float]` | `None` | tamaño en puntos explícito |
| `color` | `Option[Color]` | `None` | tinte |
| `label` | `Option[String]` | `None` | descripción de accesibilidad — el contrato a11y |

Mínimo:

```flux
compo Badges
  Column
Icon name: "star", size: 20.0, color: RGB(1.0, 0.8, 0.0), label: "Favorite"
```

`name` se resuelve mediante la tabla de glifos compartida del codegen (`flux_codegen_core::primitives::icons`) a SF Symbols en iOS y material icons en Android; un nombre desconocido degrada al valor por defecto de la tabla (nunca un crash). Los iconos no llevan texto visible, así que `label` es el contrato de accesibilidad (FLUX-044 desde el primer día). Renderizado nativo: SwiftUI `Image(systemName:)` / Compose `Icon(imageVector:)` (FLUX-093).

El código fuente de la stdlib es
[`stdlib/icon.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/icon.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-093**.
