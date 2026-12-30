---
title: WebHost
description: Embed an external web URL through the platform web view.
---

Contract (from `stdlib/web.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `src` | `String` | — | required; the URL to load |

Minimal:

```flux
compo Help
  Column
WebHost src: "https://example.com/help"
```

Escape-hatch leaf (FLUX-048): embeds an external web page. Native rendering:
`WKWebView` via `UIViewRepresentable` / Compose `WebView`. The current surface
contract is `src` only — the declarative `WebHost` compo carries no handler
props yet.



The stdlib source is
[`stdlib/web.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/web.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-048**.
