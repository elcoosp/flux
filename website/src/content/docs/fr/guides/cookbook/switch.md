---
title: Switch
description: Un interrupteur à deux états qui déclenche onChange avec le booléen contrôlé.
---

Contrat (depuis `stdlib/switch.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `value` | `Bool` | `false` | état contrôlé |
| `onChange` | `Handler` | `fn() {}` | déclenché avec le nouveau booléen |
| `enabled` | `Bool` | `true` | avec `false`, ignore l'interaction |

Minimal :

```flux
compo Settings
  state dark: Bool = false
  Column
Switch value: dark, onChange: fn() { dark = !dark }, label: "Dark mode"
```

Primitif de formulaire contrôlé (FLUX-040, même contrat que `TextInput`). Note pour les tests headless : le shadow tree de dev reporte ce nœud sous son nom canonique `Toggle` (la table partagée des noms de vue normalise `Switch` → `Toggle`). Rendu natif : SwiftUI `Toggle` / Compose `Switch`.

Le code source de la stdlib est
[`stdlib/switch.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/switch.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-040**.
