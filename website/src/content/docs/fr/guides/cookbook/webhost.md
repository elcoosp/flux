---
title: WebHost
description: Intègre une URL web externe via la vue web de la plateforme.
---

Contrat (depuis `stdlib/web.flux`) :

| Prop | Type | Défaut | Notes |
|---|---|---|---|
| `src` | `String` | — | obligatoire ; l'URL à charger |

Minimal :

```flux
compo Help
  Column
WebHost src: "https://example.com/help"
```

Feuille échappatoire (FLUX-048) : intègre une page web externe. Rendu natif : `WKWebView` via `UIViewRepresentable` / Compose `WebView`. Le contrat de surface actuel est `src` uniquement — le compo déclaratif `WebHost` ne porte pas encore de props de handler.

Le code source de la stdlib est
[`stdlib/web.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/web.flux) ; le contrat
adapter est l'Appendice F, et le mapping codegen de release est l'ADR-0047. Ligne :
**FLUX-048**.
