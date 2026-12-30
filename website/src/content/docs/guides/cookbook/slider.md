---
title: Slider
description: A continuous-value selector over a bounded, quantized range.
---

Contract (from `stdlib/slider.flux`):

| Prop | Type | Default | Notes |
|---|---|---|---|
| `value` | `Float` | `0.0` | controlled value |
| `onChange` | `Handler` | `fn() {}` | fired with the new value as the thumb drags |
| `min` | `Float` | `0.0` | range start |
| `max` | `Float` | `1.0` | range end |
| `step` | `Float` | `0.0` | quantization; `0.0` means unquantized |
| `enabled` | `Bool` | `true` | when `false`, ignores interaction |

Minimal:

```flux
compo Brightness
  state brightness: Float = 0.6
  Column
Slider value: brightness, onChange: fn(v) { brightness = v }, min: 0.0, max: 1.0, step: 0.05
```

Controlled form primitive (FLUX-040). Native rendering: SwiftUI `Slider` /
Compose `Slider`.



The stdlib source is
[`stdlib/slider.flux`](https://github.com/elcoosp/flux/tree/main/stdlib/slider.flux); the adapter
contract is Appendix F, and the release codegen mapping is ADR-0047. Row:
**FLUX-040**.
