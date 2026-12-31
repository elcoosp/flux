---
title: Icon
description: Un symbole vectoriel thématique résolu via la table de glyphes partagée de la plateforme.
---

Contrat (depuis `stdlib/icon.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `name` | `String` | — | obligatoire ; nom de glyphe indépendant de la plateforme (`"star"`, `"settings"`, …) |
| `size` | `Option[Float]` | `None` | taille en points explicite |
| `color` | `Option[Color]` | `None` | teinte |
| `label` | `Option[String]` | `None` | description d'accessibilité — le contrat a11y |

Minimal :

```flux
compo Badges
  Column
Icon name: "star", size: 20.0, color: RGB(1.0, 0.8, 0.0), label: "Favorite"
```

`name` se résout via la table de glyphes partagée du codegen (`flux_codegen_core::primitives::icons`) vers SF Symbols sur iOS et material icons sur Android ; un nom inconnu retombe sur la valeur par défaut de la table (jamais un crash). Les icônes ne portent pas de texte visible, donc `label` est le contrat d'accessibilité (FLUX-044 dès le premier jour). Rendu natif : SwiftUI `Image(systemName:)` / Compose `Icon(imageVector:)` (FLUX-093).

Le code source de la stdlib est
[`stdlib/icon.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/icon.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-093**.
