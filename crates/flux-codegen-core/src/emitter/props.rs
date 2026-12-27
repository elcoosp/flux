//! Call-argument rendering for [`Emitter`]: prop collection, user-call
//! argument lists, button labels, and canonical handler extraction.

use std::collections::HashMap;

use super::Emitter;
use crate::backend::Backend;
use crate::expressions::{render_expr, render_handler_body};
use flux_parser::{Arg, Block};

impl<'a, B: Backend> Emitter<'a, B> {
    /// Collects named + trailing prop values into a name→rendered-expr map.
    pub fn collect_props(&self, args: &[Arg], trailing: Option<&Block>) -> HashMap<String, String> {
        let mut props = HashMap::new();
        for arg in args {
            if let Arg::Named { name, value } = arg {
                props.insert(name.name.clone(), render_expr::<B>(value));
            }
        }
        if let Some(block) = trailing {
            for item in &block.items {
                if let flux_parser::BlockItem::Prop { name, value } = item {
                    props.insert(name.name.clone(), render_expr::<B>(value));
                }
            }
        }
        props
    }

    /// Renders a call's argument list (`name: value, value, …`) for a user
    /// component invocation. Built-in primitives shape their arguments through
    /// the `Backend` trait instead.
    pub(crate) fn render_args(args: &[Arg]) -> String {
        let rendered: Vec<String> = args
            .iter()
            // Audit fix: the previous wildcard emitted `String::new()` — an
            // empty fragment — which joins as `Name(, value)` (invalid in
            // both target languages). `Arg` is `#[non_exhaustive]`; when a
            // new variant lands, skipping it (via `filter_map`) is a graceful
            // degrade: the arg is missing but the call still parses, and a
            // follow-up adds the real rendering. `debug_assert!` makes the
            // gap visible in tests.
            .filter_map(|arg| match arg {
                Arg::Named { name, value } => {
                    Some(B::named_arg(&name.name, &render_expr::<B>(value)))
                }
                Arg::Positional(value) => Some(render_expr::<B>(value)),
                _ => {
                    debug_assert!(false, "render_args: unhandled Arg variant");
                    None
                }
            })
            .collect();
        rendered.join(", ")
    }

    /// Renders the button label (named `text:` arg or a `Text(…)` child).
    pub(crate) fn render_button_label(args: &[Arg], trailing: Option<&Block>) -> String {
        for arg in args {
            if let Arg::Named { name, value } = arg {
                if name.name == "text" {
                    return render_inline(render_expr::<B>(value));
                }
            }
        }
        let Some(block) = trailing else {
            return "\"\"".to_owned();
        };
        for item in &block.items {
            let flux_parser::BlockItem::Expr(expr) = item else {
                continue;
            };
            let flux_parser::ExprKind::Call { callee, args, .. } = &expr.kind else {
                continue;
            };
            let flux_parser::ExprKind::Ident(ident) = &callee.kind else {
                continue;
            };
            if ident.name != "Text" {
                continue;
            }
            if let Some(positional) = args.iter().find_map(|a| match a {
                Arg::Positional(value) => Some(render_inline(render_expr::<B>(value))),
                _ => None,
            }) {
                return positional;
            }
            for arg in args {
                if let Arg::Named { name, value } = arg {
                    if name.name == "text" {
                        return render_inline(render_expr::<B>(value));
                    }
                }
            }
        }
        "\"\"".to_owned()
    }

    /// Finds the canonical Button handler prop. Per F1 (appendix-f-parity),
    /// `onPress` is canonical; `onTap` and `onClick` are accepted aliases.
    ///
    /// Audit fix: scan canonical names in **priority order** (`onPress`,
    /// then `onTap`, then `onClick`). The previous version returned whichever
    /// alias appeared first in source order, so `Button(onTap: A, onPress: B)`
    /// emitted A's body even though `onPress` is documented canonical.
    pub(crate) fn collect_handler(args: &[Arg]) -> String {
        for canonical in ["onPress", "onTap", "onClick"] {
            for arg in args {
                let Arg::Named { name, value } = arg else {
                    continue;
                };
                if name.name != canonical {
                    continue;
                }
                if let Some(body) = render_handler_body::<B>(value) {
                    return body;
                }
            }
        }
        String::new()
    }
}

/// Renders a prop value for inline use (Text, Image, button labels). Bare
/// literals and interpolations pass through unchanged; this exists so call
/// sites read declaratively.
pub(crate) fn render_inline(value: String) -> String {
    value
}
