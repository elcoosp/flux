---
title: Modal
description: Un modal centré au-dessus d'un voile assombri, refermé via onDismiss.
---

Contrat (depuis `stdlib/modal.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | invoqué lorsque la présentation de l'hôte est refermée |

Minimal :

```flux
compo Editor
  state modalOpen: Bool = false
  Column
Button text: "Edit", onPress: fn() { modalOpen = true }
Modal onDismiss: fn() { modalOpen = false }
  Text text: "Editing…"
```

Conteneur de superposition (FLUX-038) : présentation centrée, se ferme au tap extérieur. L'hôte mappe la transition nommée vers l'équivalent natif — iOS `.fullScreenCover` / Compose `Dialog` — jamais une image d'animation par le wire (ADR-0047). C'est ainsi que la galerie showcase connecte `Modal` à un état réel.

Le code source de la stdlib est
[`stdlib/modal.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/modal.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-038**.
