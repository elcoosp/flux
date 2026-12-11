//! Full-pipeline integration tests for `flux-codegen-swift` (FLUX-020).
//!
//! Each test runs the documented pipeline — `parse` → `type_check` → `lower`
//! → `codegen` — over one of the Appendix B.3 grammar examples (completed
//! where the spec elides bodies with `{ … }` or omits sibling declarations),
//! then asserts the generated SwiftUI via an [`insta`] snapshot. A determinism
//! check and a `swiftc -parse` parse-check (when a Swift toolchain is present)
//! round out the suite.

use flux_codegen_swift::codegen;
use flux_ir::lower;
use flux_parser::parse;
use flux_types::type_check;
use insta::assert_snapshot;

/// Runs parse → type-check → lower → codegen, panicking with context on the
/// first stage that fails (the pipeline is the contract under test).
fn codegen_example(name: &str, src: &str) -> String {
    let ast = parse(src, 0, &format!("{name}.flux"))
        .unwrap_or_else(|e| panic!("parse failed for {name}: {e:?}"));
    let typed = type_check(&ast).unwrap_or_else(|e| panic!("type_check failed for {name}: {e:?}"));
    let lowered = lower(&ast, &typed).unwrap_or_else(|e| panic!("lower failed for {name}: {e:?}"));
    codegen(&lowered, &ast)
}

/// The 10 Appendix B.3 grammar examples, written in the project's actual
/// grammar (props in a parenthesized block before the body, `[T]` for generic
/// parameters/arguments, `when/otherwise` for conditionals). Where the spec
/// elides a sibling declaration it is supplied here so the pipeline is whole.
fn examples() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "b3_1_counter",
            "compo Counter\n  state count: Int = 0\n  Column {\n    Text(\"Count: {count}\")\n    Button(onPress: { count = count + 1 }) { Text(\"Increment\") }\n  }\n\n",
        ),
        (
            "b3_2_button",
            "compo Tapped\n  state taps: Int = 0\n  Button(onPress: { taps = taps + 1 }) { Text(\"Tapped {taps} times\") }\n\n",
        ),
        (
            "b3_3_match",
            "type Shape = Circle(Int) | Rect(Int, Int)\ncompo AreaView(shape: Shape)\n  Column {\n    match shape {\n      Circle(r) => Text(\"circle\")\n      Rect(w, h) => Text(\"rect\")\n    }\n  }\n\n",
        ),
        (
            "b3_4_router",
            "compo App\n  state route: String = \"home\"\n  Router {\n    Screen(\"home\") { Text(\"Home\") }\n    Screen(\"settings\") { Text(\"Settings\") }\n  }\n\n",
        ),
        (
            "b3_5_conditional",
            "compo App\n  state show: Bool = false\n  Column {\n    when show {\n      Text(\"visible\")\n    } otherwise {\n      Text(\"hidden\")\n    }\n  }\n\n",
        ),
        (
            "b3_6_fetch",
            // Round-15: `List[String]` elements are Hashable, so the ForEach
            // needs no explicit key function. The previous fixture passed
            // `key: fn(s) { s.id }` — semantically invalid (`String` has no
            // `.id`), which made the generated `ForEach(items, id: \.id)`
            // fail Swift's type-check. Dropped the key; the backend's
            // `\.self` / `{ it }` fallback is correct for Hashable elements.
            "compo Feed\n  state items: List[String] = [\"a\", \"b\"]\n  Column {\n    ForEach(items, key: fn(s, i) { i }) { item =>\n      Text(item)\n    }\n  }\n\n",
        ),
        (
            "b3_7_optional",
            // Round-15: the previous fixture referenced an undeclared `Model`
            // type (there is no named-record declaration in Flux — `type` only
            // declares sum types), so the generated `struct Detail { let model:
            // Model }` failed Swift's type-check. Rewrite as a primitive-typed
            // prop, which exercises the same emitter path without an undeclared
            // type.
            "compo Detail(title: String)\n  Column {\n    Text(title)\n  }\n\n",
        ),
        (
            "b3_8_form",
            "compo Login\n  state value: String = \"\"\n  Column {\n    Text(\"Login\")\n    Button(onPress: { value = \"\" }) { Text(\"Reset\") }\n  }\n\n",
        ),
        (
            "b3_9_state",
            "compo Toggle\n  state on: Bool = false\n  Button(onPress: { on = true }) { Text(\"on = {on}\") }\n\n",
        ),
        (
            "b3_10_generics",
            // Round-15: the previous fixture keyed by `t.id` on a bare generic
            // `T` (no bound), which failed Swift's type-check. It also rendered
            // a bare `Text(item)` where `item: T` — SwiftUI's `Text` requires
            // `StringProtocol`, which Flux has no way to require on `T`. The
            // test's purpose is the generic *struct* emission path
            // (`struct List<T>: View`), not `Text` on an unbounded generic, so
            // render a literal instead.
            "compo List[T: Hashable](items: List[T])\n  Column {\n    ForEach(items, key: fn(t, i) { i }) { _ =>\n      Text(\"item\")\n    }\n  }\n\n",
        ),
    ]
}

#[test]
fn pipeline_b3_1_counter() {
    let (name, src) = &examples()[0];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_2_button() {
    let (name, src) = &examples()[1];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_3_match() {
    let (name, src) = &examples()[2];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_4_router() {
    let (name, src) = &examples()[3];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_5_conditional() {
    let (name, src) = &examples()[4];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_6_fetch() {
    let (name, src) = &examples()[5];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_7_optional() {
    let (name, src) = &examples()[6];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_8_form() {
    let (name, src) = &examples()[7];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_9_state() {
    let (name, src) = &examples()[8];
    assert_snapshot!(codegen_example(name, src));
}

#[test]
fn pipeline_b3_10_generics() {
    let (name, src) = &examples()[9];
    assert_snapshot!(codegen_example(name, src));
}

/// The generated Swift must be stable across runs (no hash/address leakage).
#[test]
fn codegen_is_deterministic() {
    let (name, src) = &examples()[0];
    let first = codegen_example(name, src);
    let second = codegen_example(name, src);
    assert_eq!(
        first, second,
        "codegen output differs between identical runs"
    );
}

/// A few structural invariants every component emission must satisfy.
#[test]
fn emits_view_structs_and_state() {
    let (name, src) = &examples()[0];
    let out = codegen_example(name, src);
    assert!(out.contains("struct Counter: View"), "missing View struct");
    assert!(
        out.contains("@State private var count: Int = 0"),
        "missing @State"
    );
    assert!(
        out.contains("Text(\"Count: \\(count)\")"),
        "missing interpolation"
    );
    assert!(out.contains("VStack {"), "missing VStack container");
}

/// FLUX-038: `Modal`/`Sheet`/`Dialog` lower to their host-native overlay
/// surface on the Swift backend (`FullScreenCover`/`Sheet`/`Alert`), each
/// carrying its `content` children. The `onDismiss` handler is the presentation
/// contract the host maps to the native dismiss action; here we pin the
/// structural mapping + child emission.
#[test]
fn flux_038_overlay_container_codegen() {
    let src = "compo Overlays\n  state open: Bool = false\n  Sheet(onDismiss: fn() { open = false }) {\n    Text(\"sheet body\")\n  }\n  Dialog(onDismiss: fn() { open = false }) {\n    Text(\"dialog body\")\n  }\n  Modal(onDismiss: fn() { open = false }) {\n    Text(\"modal body\")\n  }\n\n";
    let out = codegen_example("overlay_containers", src);
    assert!(
        out.contains("Sheet {"),
        "Sheet missing Sheet mapping:\\n{out}"
    );
    assert!(
        out.contains("Alert {"),
        "Dialog missing Alert mapping:\\n{out}"
    );
    assert!(
        out.contains("FullScreenCover {"),
        "Modal missing FullScreenCover mapping:\\n{out}"
    );
    // Children must be carried through on every overlay surface.
    assert!(
        out.contains("Text(\"sheet body\")"),
        "Sheet child dropped:\\n{out}"
    );
    assert!(
        out.contains("Text(\"dialog body\")"),
        "Dialog child dropped:\\n{out}"
    );
    assert!(
        out.contains("Text(\"modal body\")"),
        "Modal child dropped:\\n{out}"
    );
}

/// `swiftc -typecheck` must accept the generated SwiftUI — full type
/// resolution, not just syntax. Round-15 upgrade: the previous `-parse`
/// check was syntax-only and masked three genuine failures (a `String` element
/// keyed by `\.id`, an undeclared `Model` prop type, a generic `T` keyed by
/// `\.id`). Each example is now written to its own file and type-checked
/// independently — the concatenated form produced spurious "redeclaration of
/// `FluxTheme`" errors that hid the real signal.
///
/// Skipped when `swiftc` is not on PATH (matches the previous behaviour; CI
/// provisions a Swift toolchain).
#[test]
fn generated_swift_type_checks() {
    if std::process::Command::new("swiftc")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("swiftc not on PATH; skipping swiftc -typecheck check");
        return;
    }
    // Generated code imports SwiftUI, which only exists in Apple SDKs. On
    // Linux runners swiftc exists but has no SwiftUI module, so the check
    // cannot run there (it runs on macOS, e.g. via the iOS lanes).
    if !cfg!(target_os = "macos") {
        eprintln!("not macOS (no SwiftUI module); skipping swiftc -typecheck check");
        return;
    }
    let dir = std::env::temp_dir();
    let mut failures: Vec<(String, String)> = Vec::new();
    for (name, src) in examples() {
        let generated = codegen_example(name, src);
        let path = dir.join(format!("flux_codegen_swift_{name}.swift"));
        std::fs::write(&path, &generated).expect("write temp swift file");
        let out = std::process::Command::new("swiftc")
            .arg("-typecheck")
            .arg(&path)
            .output()
            .expect("spawn swiftc");
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
            failures.push((name.to_owned(), stderr));
        }
        // Best-effort cleanup; not fatal if the file lingers.
        let _ = std::fs::remove_file(&path);
    }
    if !failures.is_empty() {
        let mut msg = String::from("swiftc -typecheck rejected generated Swift:\n");
        for (name, err) in &failures {
            msg.push_str(&format!("--- example `{name}` ---\n{err}\n"));
        }
        panic!("{msg}");
    }
}

/// Regression test for the Button codegen defect: the `onPress` handler body
/// and the `text:` label must both reach the generated output. A prior build
/// emitted an empty `Button(action: {}) { Text("") }`, dropping the tap
/// behaviour. Locks the correct behaviour for both the named-arg form
/// (`Button(text:, onPress:)`) and the trailing-block form
/// (`Button(...) { Text(...) }`). Per F1, `onClick` and `onTap` are accepted
/// aliases that resolve to `onPress`.
#[test]
fn button_emits_handler_and_label() {
    let src = "compo Tapped\n  state taps: Int = 0\n  Button(text: \"Tap me\", onPress: fn() { taps = taps + 1 })\n\n";
    let out = codegen_example("button_regression", src);
    assert!(
        out.contains("Button(action: { taps = (taps + 1) })"),
        "missing onPress handler body in:\n{out}"
    );
    assert!(
        out.contains("Text(\"Tap me\")"),
        "missing button label in:\n{out}"
    );

    // Trailing-block label form must also work.
    let src2 = "compo Tapped2\n  state taps: Int = 0\n  Button(onPress: fn() { taps = taps + 1 }) { Text(\"Block\") }\n\n";
    let out2 = codegen_example("button_regression_2", src2);
    assert!(
        out2.contains("Button(action: { taps = (taps + 1) })"),
        "missing onPress handler body in trailing form:\n{out2}"
    );
    assert!(
        out2.contains("Text(\"Block\")"),
        "missing trailing-block label in:\n{out2}"
    );
}

/// Roadmap Phase 1: a generic component emits one specialised native struct per
/// instantiation, and call sites resolve to the specialised name (so the runtime
/// keeps the type argument and the host sees distinct component kinds).
#[test]
fn generic_component_emits_specialised_structs() {
    let src = "trait Numeric[T] { fn zero() -> T }\n\ncompo Counter[T: Numeric](initial: T)\n  state count: T = initial\n\ncompo IntCase\n  Counter(initial: 0)\n\ncompo FloatCase\n  Counter(initial: 0.0)\n\n";
    let out = codegen_example("generic_mono", src);
    assert!(
        out.contains("struct Counter_Int: View"),
        "expected a specialised Int struct in:\n{out}"
    );
    assert!(
        out.contains("struct Counter_Float: View"),
        "expected a specialised Float struct in:\n{out}"
    );
    // The generic template must NOT ship as a parametric native type.
    assert!(
        !out.contains("struct Counter<T>"),
        "generic template must not emit a parametric native type in:\n{out}"
    );
    // Caller sites resolve to the specialised names via component_names.
    assert!(
        out.contains("Counter_Int(initial: 0)"),
        "Int call site must resolve to Counter_Int(initial: 0) in:\n{out}"
    );
    assert!(
        out.contains("Counter_Float(initial: 0.0)"),
        "Float call site must resolve to Counter_Float(initial: 0.0) in:\n{out}"
    );
}

/// FLUX-042: an `Animate` primitive emits the host-native `withAnimation`
/// call wrapping its child subtree, with the curve mapped onto a SwiftUI
/// `Animation`. The signal/curve is data the host consumes; no frames ship.
#[test]
fn flux_042_animate_codegen() {
    let src = "compo Animated\n  state value: Int = 0\n  Animate(curve: \"easeInOut\") {\n    Text(\"hello\")\n  }\n\n";
    let out = codegen_example("flux_042_animate", src);
    assert!(
        out.contains("withAnimation(Animation.easeInOut) {"),
        "Animate must wrap children in a withAnimation call:\n{out}"
    );
    assert!(
        out.contains("Text(\"hello\")"),
        "Animate child dropped from the wrapped subtree:\n{out}"
    );
}

/// FLUX-043: the design-token theme extension must be emitted once and must
/// contain every declared token name on the Swift backend.
#[test]
fn flux_043_theme_extension_codegen() {
    let src = "compo UsesTheme\n  Theme {\n    Text(\"themed\")\n  }\n\n";
    let out = codegen_example("flux_043_theme", src);
    assert!(
        out.contains("enum FluxTheme {"),
        "missing native theme extension on Swift backend:\n{out}"
    );
    for token in flux_codegen_core::primitives::theme_tokens() {
        assert!(
            out.contains(token.name),
            "theme token `{}` missing from generated Swift theme extension:\n{out}",
            token.name
        );
    }
}

/// T-403.1: Swift `Toggle` must use an interactive `Binding`, not a read-only
/// `.constant()`. A `.constant()` binding makes the toggle permanently
/// non-interactive — the user cannot flip it.
#[test]
fn t_403_1_toggle_uses_binding() {
    let src = "compo Toggles\n  state on: Bool = false\n  Toggle(value: on, onValueChange: fn() { on = !on })\n";
    let out = codegen_example("t_403_1_toggle", src);
    assert!(
        !out.contains(".constant("),
        "Toggle must not use .constant() — it makes the toggle read-only: {out}"
    );
    assert!(
        out.contains("Binding("),
        "Toggle must use a Binding for interactivity: {out}"
    );
    assert!(
        out.contains("Toggle(isOn:"),
        "Toggle must emit Toggle(isOn:) form: {out}"
    );
}

/// T-403.7: a `route` state in a component WITHOUT a `Router` must NOT be
/// hijacked into `NavigationPath()`. Only components that actually contain a
/// Router should get the `NavigationPath()` treatment for their `route` state.
#[test]
fn t_403_7_route_state_without_router_is_regular() {
    let src = "compo NoRouter\n  state route: String = \"home\"\n  Text(\"route is {route}\")\n";
    let out = codegen_example("t_403_7_no_router", src);
    assert!(
        !out.contains(r#"NavigationPath(["home"])"#),
        "a route state in a non-Router component must stay a regular @State var: {out}"
    );
    assert!(
        out.contains("@State private var route: String = \"home\""),
        "route state without Router must emit as a regular @State var: {out}"
    );
}

/// FLUX-079: RouterNav.navigate("settings") must become a native NavigationPath push
/// so SwiftUI NavigationStack responds with proper push/pop semantics.
#[test]
fn router_navigate_emits_state_assignment() {
    let src = r#"compo App
  state route: String = "home"
  Router {
    Screen("home") {
      Text("Home")
      Button(onPress: fn() { RouterNav.navigate("settings") }) { Text("Go to Settings") }
    }
    Screen("settings") {
      Text("Settings")
      Button(onPress: fn() { RouterNav.navigate("home") }) { Text("Go to Home") }
    }
  }

"#;
    let out = codegen_example("router_navigate", src);
    // Verify route state is declared as NavigationPath for NavigationStack(path:)
    assert!(
        out.contains(r#"@State private var route = NavigationPath(["home"])"#),
        "missing @State route NavigationPath:\n{out}"
    );
    // Verify NavigationStack is bound to route via path
    assert!(
        out.contains("NavigationStack(path: $route)"),
        "NavigationStack not bound to route:\n{out}"
    );
    // Verify navigationDestination is registered for String destinations
    assert!(
        out.contains(".navigationDestination(for: String.self)"),
        "missing navigationDestination modifier:\n{out}"
    );
    // Verify RouterNav.navigate turns into route.append (NavigationPath push)
    assert!(
        out.contains("route.append(\"settings\")"),
        "RouterNav.navigate('settings') not emitted as route.append:\n{out}"
    );
    assert!(
        out.contains("route.append(\"home\")"),
        "RouterNav.navigate('home') not emitted as route.append:\n{out}"
    );
}

/// Audit fix (HIGH): record declarations were hardcoded in the shared emitter
/// as `struct Name { let f: T }`. Swift keeps that spelling — pin it so the
/// new `Backend::emit_record_type` hook does not drift.
#[test]
fn record_decl_emits_struct() {
    let src = "record Task { label: String, done: Bool }\ncompo Todo\n  state tasks: List[Task] = []\n  Text(\"todo\")\n\n";
    let out = codegen_example("record_decl", src);
    assert!(
        out.contains("struct Task {\n    let label: String\n    let done: Bool\n}"),
        "record must emit a Swift struct with `let` fields:\n{out}"
    );
}

/// Audit fix (HIGH): `Option[T]` rendered as `Option<T>` (invalid Swift —
/// needs `T?`) and `Map[K, V]` rendered as `Map<K, V>` (invalid Swift — a
/// dictionary is `[K: V]`). Pin the native spellings.
#[test]
fn option_and_map_types_render_native_swift() {
    let src =
        "compo Hold(m: Map[String, Int])\n  state maybe: Option[Int] = Null\n  Text(\"hold\")\n\n";
    let out = codegen_example("option_map_types", src);
    assert!(
        out.contains("@State private var maybe: Int? ="),
        "Option[Int] state must render as `Int?`:\n{out}"
    );
    assert!(
        out.contains("m: [String: Int]"),
        "Map[String, Int] prop must render as `[String: Int]`:\n{out}"
    );
    assert!(
        !out.contains("Option<"),
        "invalid `Option<T>` spelling must not reach Swift output:\n{out}"
    );
    assert!(
        !out.contains("Map<"),
        "invalid `Map<K, V>` spelling must not reach Swift output:\n{out}"
    );
}
