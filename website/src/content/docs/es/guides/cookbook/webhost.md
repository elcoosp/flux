---
title: WebHost
description: Incrusta una URL web externa mediante la vista web de la plataforma.
---

Contrato (desde `stdlib/web.flux`):

| Prop | Tipo | Por defecto | Notas |
|---|---|---|---|
| `src` | `String` | — | requerida; la URL a cargar |

Mínimo:

```flux
compo Help
  Column
WebHost src: "https://example.com/help"
```

Hoja de escape (FLUX-048): incrusta una página web externa. Renderizado nativo: `WKWebView` vía `UIViewRepresentable` / Compose `WebView`. El contrato de superficie actual es solo `src` — el compo declarativo `WebHost` todavía no lleva props de handler.

El código fuente de la stdlib es
[`stdlib/web.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/web.flux); el contrato del
adaptador es el Apéndice F, y el mapeo de codegen de release es el ADR-0047. Fila:
**FLUX-048**.
