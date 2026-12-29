---
title: Showcase apps
description: The real Flux example apps that double as integration tests — counter, todo, router, and the Phase-2 gallery.
---

Flux ships a set of **showcase apps** under `examples/`. They are more than
demos: each is a vertical slice that exercises the real reactive VM, the wire
protocol, and the dev/release tiers, and they double as integration tests in CI
(FLUX-036 — showcase apps "beyond `counter`/`router`" that exercise the Phase-2
stdlib end-to-end).

## counter

`examples/counter/` — the canonical vertical slice.

```flux
compo Counter
  state count: Int = 0
  Column gap: 8.0
    Text text: "tapped {count} times"
    Button text: "Increment", onPress: || { count = count + 1 }
```

Used by the headless full-pipeline e2e test
(`crates/flux-devserver/tests/full_pipeline.rs`) and the recommended integration
path (ADR-0036). Walk it end to end in the
[Counter example](/guides/counter-example/).

## todo

`examples/todo/` — a real data-driven app: records, `ForEach`, list mutations,
capabilities, and navigation.

- Components: `Text`, `Button`, `TextInput`, `Column`, `Row`, `Router`,
  `Screen`, and a real `ForEach(tasks, key: fn(t) { t.label })` over a
  `List[Task]` signal.
- List operations are real: `tasks.append(...)`, `tasks.remove(task)`,
  `tasks.clear()` compile to the FLUX-072 list opcodes and run on the dev VM.
- `TextInput` is **controlled**: `onChangeText: fn(v) { newTask = v }` writes
  the typed value into the `newTask` signal, so "Add" can read it.
- `RouterNav.navigate("about")` drives the visible screen;
  `Storage.removeItem` (cap 2 / method 3) is a real `CALL_CAP` on Reset.

## router

`examples/router/` — demonstrates `Router` + `Screen` navigation and the
`route` prop the reconcilers switch on (FNV-1a `"route"`).

## gallery (Phase-2 stdlib)

`examples/gallery/` — the FLUX-036 showcase: **one real app exercising every
Phase-2 stdlib family end-to-end**, so the surface is proven by a compiling,
testable app rather than per-primitive fixtures.

- Layout (FLUX-037): `SafeArea`, `ScrollView`, `Stack`, `Grid`, `Spacer`.
- Overlays (FLUX-038): `Modal`, `Sheet`, `Dialog`, each with a real
  `onDismiss` handler wired to state.
- Media (FLUX-039): `Image` with source + resize mode.
- Forms (FLUX-040): `Switch`, `Checkbox`, `Slider`, `Picker`, `DatePicker`,
  `TextArea` — controlled signals plus canonical event handlers.
- Gestures (FLUX-041): a `Gesture kind: "longPress"` wrapper counting real
  dispatches.
- Motion (FLUX-042): an `Animate` wrapper driving a card from a signal.
- Design tokens (FLUX-043): `RGB(...)` colors and `Font(...)` presets on Text.
- A11y (FLUX-044): `label` / `role` / `focusOrder` props threaded through the
  form controls (both adapter kits read them by FNV prop index).

It doubles as a living integration test: `tests/gallery.test.json` taps the
Switch / Checkbox / Gesture / Button / Modal handlers — the REAL lowered
handler bytecode dispatched on the reference VM — and asserts the resulting
signal cells and the full Phase-2 shadow tree. Run it with:

```bash
cargo run -p flux-cli -- test --root examples/gallery
```

## Using the showcases as tests

Each example builds under `flux build` (release codegen → Swift/Kotlin) and
runs a smoke path in CI (`codegen-compile.yml` compiles the generated sources
for every showcase). They are the living proof that the stdlib surface in the
[Cookbook](/guides/cookbook/) maps to real, compiling apps. When you add a
primitive, add a showcase usage so the coverage check keeps the docs honest.
