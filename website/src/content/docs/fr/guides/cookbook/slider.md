---
title: Slider
description: Un sélecteur de valeur continue sur une plage bornée et quantifiée.
---

Contrat (depuis `stdlib/slider.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `value` | `Float` | `0.0` | valeur contrôlée |
| `onChange` | `Handler` | `fn() {}` | déclenché avec la nouvelle valeur pendant le déplacement du curseur |
| `min` | `Float` | `0.0` | début de la plage |
| `max` | `Float` | `1.0` | fin de la plage |
| `step` | `Float` | `0.0` | quantification ; `0.0` signifie sans quantification |
| `enabled` | `Bool` | `true` | avec `false`, ignore l'interaction |

Minimal :

```flux
compo Brightness
  state brightness: Float = 0.6
  Column
Slider value: brightness, onChange: fn(v) { brightness = v }, min: 0.0, max: 1.0, step: 0.05
```

Primitif de formulaire contrôlé (FLUX-040). Rendu natif : SwiftUI `Slider` / Compose `Slider`.

Le code source de la stdlib est
[`stdlib/slider.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/slider.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-040**.
