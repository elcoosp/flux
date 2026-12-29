//! The built-in environment: primitives, the three stdlib traits, and the
//! constructors / functions the Appendix B.3 examples reference.
//!
//! The Flux prelude (spec §18.3) imports `flux::prelude` implicitly. The type
//! checker does not parse the stdlib source, so it reconstitutes here the
//! minimal set of prelude bindings the B.3 grammar examples need to type-check:
//! the `Numeric`/`Eq`/`Show` traits and the adapter/value constructors used by
//! the examples.

use crate::env::{Binding, CtorKind, Env, TraitInfo};
use crate::kind::TcType;
use crate::scheme::{Scheme, Supply};
use std::collections::HashSet;

/// Names recognised as primitive scalar types.
#[must_use]
pub(crate) fn primitives() -> HashSet<String> {
    ["Int", "Float", "Bool", "String", "Unit"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

/// Builds a fresh environment seeded with the prelude.
#[must_use]
pub(crate) fn prelude(supply: &mut Supply) -> Env {
    let mut env = Env::new();
    env.push_scope();

    // --- Traits (Haskell-style type classes) ---
    register_trait(&mut env, "Numeric", vec!["zero() -> T", "one() -> T"]);
    register_trait(&mut env, "Eq", vec![]);
    register_trait(&mut env, "Show", vec![]);

    // --- Primitive scalar constructors (value-level ids) ---
    bind_poly(&mut env, supply, "Int", TcType::Int);
    bind_poly(&mut env, supply, "Float", TcType::Float);
    bind_poly(&mut env, supply, "Bool", TcType::Bool);
    bind_poly(&mut env, supply, "String", TcType::String);

    // --- Stdlib types / constructors referenced by B.3 ---
    // List, Option, Map are built-in type constructors; also have value-level
    // constructors so `[]` lists and `Some`/`None` resolve.
    env.insert(
        "List".to_owned(),
        Binding::Ctor(CtorKind::Component {
            params: vec!["T".into()],
            props: Vec::new(),
        }),
    );
    env.insert(
        "Option".to_owned(),
        Binding::Ctor(CtorKind::Component {
            params: vec!["T".into()],
            props: Vec::new(),
        }),
    );
    // `None` / `Some(..)` are the `Option` value constructors (stdlib
    // prelude, §18.3). Bind them so `Option`-valued state can be initialised
    // and pattern-matched in source.
    {
        let none_var = supply.fresh();
        let none_ty = TcType::Option(Box::new(TcType::Var(none_var)));
        env.insert(
            "None".to_owned(),
            Binding::Poly(Scheme {
                vars: vec![none_var],
                ty: none_ty,
            }),
        );
        let some_var = supply.fresh();
        let some_ty = TcType::Fn(
            vec![TcType::Var(some_var)],
            Box::new(TcType::Option(Box::new(TcType::Var(some_var)))),
        );
        env.insert(
            "Some".to_owned(),
            Binding::Poly(Scheme {
                vars: vec![some_var],
                ty: some_ty,
            }),
        );
    }
    // `Result[T, E]` — in-language fallible-result type (FLUX-055 / ADR-0055).
    // Models a capability/computation that may fail with a typed error instead
    // of crashing. Reuses the existing `Variant`/`MATCH_TAG` machinery; the
    // variant fields reference the ADT's generic params as `Var(PARAM_BASE + i)`
    // so construction (e.g. `Ok(x)`) infers `T = typeof(x)` and `Err(e)` infers
    // `E = typeof(e)`.
    {
        use crate::env::{AdtDef, VariantDef};
        let result_adt = AdtDef {
            params: vec!["T".to_owned(), "E".to_owned()],
            variants: vec![
                VariantDef {
                    name: "Ok".to_owned(),
                    fields: vec![TcType::Var(crate::env::PARAM_BASE)],
                },
                VariantDef {
                    name: "Err".to_owned(),
                    fields: vec![TcType::Var(crate::env::PARAM_BASE + 1)],
                },
            ],
        };
        env.register_adt("Result", result_adt);
    }
    env.insert(
        "Map".to_owned(),
        Binding::Ctor(CtorKind::Component {
            params: vec!["K".into(), "V".into()],
            props: Vec::new(),
        }),
    );

    // --- Design-token value types (stdlib `color.flux` / `font.flux`) ---
    // `stdlib/prelude.flux` promises the stdlib's auxiliary value types are in
    // scope without an explicit import; these ADTs are the design-token half of
    // that promise (Color/Font + their Weight/Style payload enums). Variant
    // constructors register as callable ctors, so `RGB(…)` / `Font(…, Bold,
    // Normal)` resolve in any app module the same way the adapter components
    // above do. Arity mirrors the stdlib declarations exactly — these are the
    // contracts the kits decode (Appendix F: Color/Font decode positionally).
    {
        use crate::env::{AdtDef, VariantDef};
        env.register_adt(
            "Color",
            AdtDef {
                params: Vec::new(),
                variants: vec![VariantDef {
                    name: "RGB".to_owned(),
                    fields: vec![TcType::Float, TcType::Float, TcType::Float],
                }],
            },
        );
        let weight = |names: &[&str]| AdtDef {
            params: Vec::new(),
            variants: names
                .iter()
                .map(|n| VariantDef {
                    name: (*n).to_owned(),
                    fields: Vec::new(),
                })
                .collect(),
        };
        env.register_adt(
            "Weight",
            weight(&["Thin", "Light", "Regular", "Medium", "Bold", "Heavy"]),
        );
        env.register_adt("Style", weight(&["Normal", "Italic"]));
        env.register_adt(
            "Font",
            AdtDef {
                params: Vec::new(),
                variants: vec![VariantDef {
                    name: "Font".to_owned(),
                    fields: vec![
                        TcType::String,
                        TcType::Float,
                        TcType::Named("Weight".into(), Vec::new()),
                        TcType::Named("Style".into(), Vec::new()),
                    ],
                }],
            },
        );
    }

    // `WebSocket`, `TextInput`, `RouterContext` are adapter/platform types
    // whose internal shape is opaque to the checker; treat them as opaque
    // nominal types so `createRef[WebSocket]()` etc. resolve.
    bind_poly(
        &mut env,
        supply,
        "WebSocket",
        TcType::Named("WebSocket".into(), Vec::new()),
    );
    bind_poly(
        &mut env,
        supply,
        "TextInput",
        TcType::Named("TextInput".into(), Vec::new()),
    );
    bind_poly(
        &mut env,
        supply,
        "RouterContext",
        TcType::Named("RouterContext".into(), Vec::new()),
    );
    bind_poly(
        &mut env,
        supply,
        "Data",
        TcType::Named("Data".into(), Vec::new()),
    );

    // --- Adapter components (B.3) ---
    for comp in [
        "Column",
        "Row",
        "Text",
        "Button",
        "Image",
        "Router",
        // `RouterNav` is the navigation capability alias (cap 3, §3.4); it is a
        // capability name, not a component, but the type checker must resolve it
        // as an identifier so `RouterNav.navigate(...)` type-checks before the
        // lowerer lowers it to `CALL_CAP(3, 1)` (ADR-0027).
        "RouterNav",
        "Screen",
        "ForEach",
        "CupertinoButton",
        "MaterialButton",
        "TextInput",
        "Provider",
        "When",
        "Switch",
        // FLUX-037 layout primitives (PRD-N family).
        "Stack",
        "Grid",
        "Spacer",
        "SafeArea",
        // PRD-N `ScrollView` (FLUX-056).
        "ScrollView",
        // FLUX-040 form primitives (PRD-N family).
        "Switch",
        "Toggle",
        "Checkbox",
        "Slider",
        "Picker",
        "DatePicker",
        "TextArea",
        // FLUX-041 gestures (PRD-N family).
        "Gesture",
        // Roadmap §4 media & input: the vector icon primitive (FLUX-093).
        "Icon",
        // FLUX-038 overlay container primitives (PRD-N family). Host adapter
        // wiring is deferred (ADR-0048); the type-checker seeds them so source
        // can name them and codegen can emit their native surface.
        "Modal",
        "Sheet",
        "Dialog",
        // FLUX-042 signal-graph animation primitive (PRD-N family).
        "Animate",
        // FLUX-043 design-token theme primitive (PRD-N family).
        "Theme",
    ] {
        env.insert(
            comp.to_owned(),
            Binding::Ctor(CtorKind::Component {
                params: Vec::new(),
                props: Vec::new(),
            }),
        );
    }

    // --- Capability / value constructors used by B.3.9 / B.3.6 ---
    bind_poly(
        &mut env,
        supply,
        "Camera",
        TcType::Named("Camera".into(), Vec::new()),
    );
    bind_poly(
        &mut env,
        supply,
        "Storage",
        TcType::Named("Storage".into(), Vec::new()),
    );
    bind_poly(
        &mut env,
        supply,
        "Api",
        TcType::Named("Api".into(), Vec::new()),
    );
    bind_poly(
        &mut env,
        supply,
        "Auth",
        TcType::Named("Auth".into(), Vec::new()),
    );

    // `Numeric.zero()`, `Numeric.one()`: trait method calls. The methods take
    // no explicit receiver; resolve to the declared `T` under the trait's own
    // bound. We bind a polymorphic function so any concrete `T` unifies.
    bind_poly(
        &mut env,
        supply,
        "Numeric",
        TcType::Named("Numeric".into(), Vec::new()),
    );

    // `resource(fn { ... })` yields a `(value, { refetch })` pair: the loaded
    // value plus a record exposing a `refetch` callback. The value's concrete
    // type is left polymorphic so `when value.is_loading { ... }` and
    // `value.field` surface access on the opaque resource resolve freely.
    {
        let value_var = supply.fresh();
        let value_ty = TcType::Var(value_var);
        let refetch = TcType::Fn(Vec::new(), Box::new(TcType::Unit));
        // Returns a 2-tuple `(value, { refetch })`; tuples are modelled as
        // records keyed by their index so `let (users, { refetch }) = ...`
        // destructures correctly.
        let resource_ret = TcType::Record(vec![
            ("0".to_owned(), Box::new(value_ty.clone())),
            (
                "1".to_owned(),
                Box::new(TcType::Record(vec![(
                    "refetch".to_owned(),
                    Box::new(refetch),
                )])),
            ),
        ]);
        let resource_ty = TcType::Fn(vec![TcType::Var(supply.fresh())], Box::new(resource_ret));
        env.insert("resource".to_owned(), Binding::Mono(resource_ty));
    }

    // `platform()` reports the host OS as a `String` (Appendix B.3.8).
    bind_poly(
        &mut env,
        supply,
        "platform",
        TcType::Fn(Vec::new(), Box::new(TcType::String)),
    );

    env
}

fn register_trait(env: &mut Env, name: &str, _methods: Vec<&str>) {
    env.insert(
        name.to_owned(),
        Binding::Trait(TraitInfo {
            params: vec!["T".into()],
            methods: vec!["zero".into(), "one".into()],
        }),
    );
}

/// Binds `name` to a polymorphic scheme over no variables (a monomorphic,
/// reusable value) — used for opaque nominal types and trait names.
fn bind_poly(env: &mut Env, supply: &mut Supply, name: &str, ty: TcType) {
    let scheme = Scheme {
        vars: ty.free_vars().into_iter().collect(),
        ty: {
            let _ = supply;
            ty
        },
    };
    env.insert(name.to_owned(), Binding::Poly(scheme));
}
