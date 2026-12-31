---
title: Sheet
description: Una hoja anclada abajo que se desliza sobre la escena actual.
---

Contrato (desde `stdlib/sheet.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | se invoca cuando se descarta la presentación del host |

Mínimo:

```flux
compo Filters
  state sheetOpen: Bool = false
  Column
Button text: "Filters", onPress: fn() { sheetOpen = true }
Sheet onDismiss: fn() { sheetOpen = false }
  Text text: "Filter options"
```

Contenedor de superposición (FLUX-038): presentación anclada abajo que el host mapea a iOS `.sheet` / Compose `ModalBottomSheet` — nunca un fotograma de animación por el wire (ADR-0047). La galería showcase maneja `Sheet` desde una señal `sheetOpen` real.

El código fuente de la stdlib es
[`stdlib/sheet.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/sheet.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-038**.
