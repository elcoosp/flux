---
title: Dialog
description: Un diálogo modal sobre un velo oscurecido, que se cierra mediante onDismiss.
---

Contrato (desde `stdlib/dialog.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | se invoca cuando se descarta la presentación del host |

Mínimo:

```flux
compo Confirm
  state open: Bool = false
  Column
Button text: "Confirm", onPress: fn() { open = true }
Dialog onDismiss: fn() { open = false }
  Text text: "Are you sure?"
```

Contenedor de superposición (FLUX-038): los hijos se renderizan dentro del diálogo, sobre un velo oscurecido. La presentación es un dato que el host consume — iOS `Alert` / Compose `AlertDialog` — nunca un fotograma de animación por el wire (ADR-0047). Escribe el handler `onDismiss` para reiniciar tu estado `open` (la galería showcase lo hace).

El código fuente de la stdlib es
[`stdlib/dialog.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/dialog.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-038**.
