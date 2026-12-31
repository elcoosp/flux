---
title: Animate
description: Enveloppe un sous-arbre et l'anime depuis un signal via un ressort ou une courbe temporelle.
---

Contrat (depuis `stdlib/animate.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `signal` | `Signal` | — | obligatoire ; le signal que la courbe anime (prop primaire) |
| `curve` | `String` | "easeInOut" | "spring" / "easeIn" / "easeOut" / "easeInOut" / "linear" |
| `duration` | `Float` | `0.3` | secondes, pour les courbes temporelles |

Minimal :

```flux
compo Card
  state open: Bool = false
  Column
Animate signal: open, curve: "spring", duration: 0.3
  Text text: "spring-driven card"
```

L'animation est une **donnée, pas des images** : l'hôte mappe `curve` sur son API d'animation native (SwiftUI `withAnimation(spec)` / Compose `withAnimation`) et enveloppe le sous-arbre enfant — rien ayant la forme d'une animation ne transite par le wire (FLUX-042, ADR-0047). L'enfant voyage à l'intérieur de l'enveloppe (un conteneur).

Le code source de la stdlib est
[`stdlib/animate.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/animate.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-042**.
