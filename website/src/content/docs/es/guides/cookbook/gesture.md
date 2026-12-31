---
title: Gesture
description: Adjunta un reconocedor de long-press, swipe, drag o pinch a un subárbol hijo.
---

Contrato (desde `stdlib/gesture.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `kind` | `String` | "longPress" | "longPress" | "swipe" | "drag" | "pinch" |
| `onGesture` | `Handler` | `fn() {}` | se dispara cuando se reconoce el gesto |
| `threshold` | `Float` | `0.0` | delta de activación para gestos continuos |

Mínimo:

```flux
compo Holdable
  state count: Int = 0
  Column
Gesture kind: "longPress", onGesture: fn() { count = count + 1 }, threshold: 0.5
  Text text: "long-press me"
```

Primitiva envolvente (FLUX-041): `kind` selecciona el reconocedor, `onGesture` reutiliza el contrato del handler `onClick` y el subárbol hijo se reconcilia por id de nodo estable. Renderizado nativo: la familia `UIGestureRecognizer` / Compose `Modifier.pointerInput`.

El código fuente de la stdlib es
[`stdlib/gesture.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/gesture.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-041**.
