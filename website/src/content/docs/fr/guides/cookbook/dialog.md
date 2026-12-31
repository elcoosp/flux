---
title: Dialog
description: Un dialogue modal au-dessus d'un voile assombri, refermé via onDismiss.
---

Contrat (depuis `stdlib/dialog.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `onDismiss` | `Handler` | `fn() {}` | invoqué lorsque la présentation de l'hôte est refermée |

Minimal :

```flux
compo Confirm
  state open: Bool = false
  Column
Button text: "Confirm", onPress: fn() { open = true }
Dialog onDismiss: fn() { open = false }
  Text text: "Are you sure?"
```

Conteneur de superposition (FLUX-038) : les enfants s'affichent dans le dialogue, au-dessus d'un voile assombri. La présentation est une donnée que l'hôte consomme — iOS `Alert` / Compose `AlertDialog` — jamais une image d'animation par le wire (ADR-0047). Écrivez le handler `onDismiss` pour réinitialiser votre état `open` (c'est ce que fait la galerie showcase).

Le code source de la stdlib est
[`stdlib/dialog.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/dialog.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-038**.
