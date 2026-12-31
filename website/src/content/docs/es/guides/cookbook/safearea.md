---
title: SafeArea
description: Aplica insets a los hijos dentro del área segura de la plataforma (notch, home indicator).
---

Contrato (desde `stdlib/safearea.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `edges` | `Option[String]` | `None` | qué bordes aplicar inset (p. ej. `"top"`, `"bottom"`); todos los bordes si está ausente |

Mínimo:

```flux
compo Root
  SafeArea edges: "top"
Column gap: 16.0
  Text text: "Under the status bar? Not anymore."
```

Contenedor de layout (FLUX-037): los hijos se disponen dentro del área segura de la plataforma. `edges: "top"` (como en la galería showcase) aplica inset solo al borde superior. Renderizado nativo: SwiftUI `SafeArea` / padding de contenido de Compose `Scaffold`.

El código fuente de la stdlib es
[`stdlib/safearea.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/safearea.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-037**.
