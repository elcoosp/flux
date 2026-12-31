---
title: Gesture
description: Attache un reconnaisseur de long-press, swipe, drag ou pinch à un sous-arbre enfant.
---

Contrat (depuis `stdlib/gesture.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `kind` | `String` | "longPress" | "longPress" | "swipe" | "drag" | "pinch" |
| `onGesture` | `Handler` | `fn() {}` | déclenché lorsque le geste est reconnu |
| `threshold` | `Float` | `0.0` | delta d'activation pour les gestes continus |

Minimal :

```flux
compo Holdable
  state count: Int = 0
  Column
Gesture kind: "longPress", onGesture: fn() { count = count + 1 }, threshold: 0.5
  Text text: "long-press me"
```

Primitif enveloppant (FLUX-041) : `kind` sélectionne le reconnaisseur, `onGesture` réutilise le contrat du handler `onClick`, et le sous-arbre enfant est reconcilié par id de nœud stable. Rendu natif : la famille `UIGestureRecognizer` / Compose `Modifier.pointerInput`.

Le code source de la stdlib est
[`stdlib/gesture.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/gesture.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-041**.
