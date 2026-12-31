---
title: Sheet
description: Une feuille ancrée en bas qui glisse par-dessus la scène actuelle.
---

Contrat (depuis `stdlib/sheet.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | invoqué lorsque la présentation de l'hôte est refermée |

Minimal :

```flux
compo Filters
  state sheetOpen: Bool = false
  Column
Button text: "Filters", onPress: fn() { sheetOpen = true }
Sheet onDismiss: fn() { sheetOpen = false }
  Text text: "Filter options"
```

Conteneur de superposition (FLUX-038) : présentation ancrée en bas que l'hôte mappe vers iOS `.sheet` / Compose `ModalBottomSheet` — jamais une image d'animation par le wire (ADR-0047). La galerie showcase pilote `Sheet` depuis un vrai signal `sheetOpen`.

Le code source de la stdlib est
[`stdlib/sheet.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/sheet.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-038**.
