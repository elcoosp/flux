---
title: Modal
description: Un modal centrado sobre un velo oscurecido, que se cierra mediante onDismiss.
---

Contrato (desde `stdlib/modal.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | se invoca cuando se descarta la presentación del host |

Mínimo:

```flux
compo Editor
  state modalOpen: Bool = false
  Column
Button text: "Edit", onPress: fn() { modalOpen = true }
Modal onDismiss: fn() { modalOpen = false }
  Text text: "Editing…"
```

Contenedor de superposición (FLUX-038): presentación centrada, se cierra al tocar fuera. El host mapea la transición nombrada al equivalente nativo — iOS `.fullScreenCover` / Compose `Dialog` — nunca un fotograma de animación por el wire (ADR-0047). La galería showcase conecta `Modal` a estado real de esta manera.

El código fuente de la stdlib es
[`stdlib/modal.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/modal.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-038**.
