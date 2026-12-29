//! Registry-driven primitive-call emission for [`Emitter`].
//!
//! `emit_primitive` resolves the call through [`PrimitiveSpec::by_name`]; a
//! call that is not a registered primitive is a user-defined component call and
//! is emitted as a native composite. Registered primitives are routed per
//! [`PrimitiveKind`] to one helper each, so every renderer stays within the
//! §1.2 function-length budget.

use std::collections::HashMap;

use super::Emitter;
use super::props::render_inline;
use crate::backend::Backend;
use crate::expressions::{render_expr, render_handler_body};
use crate::primitives::{IconSource, PrimitiveKind, PrimitiveSpec, resolve_icon_glyph};
use flux_parser::{Arg, Block, ExprKind};
use flux_syntax::NodeId;

/// Bundled render inputs for one primitive call node, so the per-kind helpers
/// stay within the §1.2 four-parameter limit.
struct PrimitiveCall<'a> {
    /// The registry spec resolved for the call (always `Some` at helper sites).
    spec: &'static PrimitiveSpec,
    /// The backend's native view name for the spec.
    native: &'static str,
    /// Named + trailing props collected for the call.
    props: &'a HashMap<String, String>,
    /// The call's argument list.
    args: &'a [Arg],
    /// The call's trailing block, if any.
    trailing: Option<&'a Block>,
    /// The lowered node id of the call.
    id: NodeId,
    /// The indentation level of the call site.
    indent: usize,
}

impl<'a, B: Backend> Emitter<'a, B> {
    /// Emits a primitive call as native source, driven by the registry.
    pub(crate) fn emit_primitive(&mut self, id: NodeId, indent: usize) {
        let Some(expr) = self.bridge.expr(id) else {
            return;
        };
        let ExprKind::Call {
            callee,
            args,
            trailing,
        } = &expr.kind
        else {
            return;
        };
        let name = match &callee.kind {
            ExprKind::Ident(ident) => ident.name.clone(),
            _ => return,
        };
        let Some(spec) = PrimitiveSpec::by_name(&name) else {
            self.emit_user_component_call(id, indent, &name, args);
            return;
        };
        let native = B::native_name(spec);
        let props = self.collect_props(args, trailing.as_deref());
        let call = PrimitiveCall {
            spec,
            native,
            props: &props,
            args,
            trailing: trailing.as_deref(),
            id,
            indent,
        };
        match spec.kind {
            PrimitiveKind::Container => self.emit_container_primitive(&call),
            PrimitiveKind::Leaf => self.emit_leaf_primitive(&call),
            PrimitiveKind::Button => self.emit_button_primitive(&call),
            PrimitiveKind::TextField => self.emit_text_field_primitive(&call),
            PrimitiveKind::Other => {
                // Primitives emitted as a bare call (no special shaping yet):
                // CupertinoButton, MaterialButton, TextField, Provider, When,
                // Switch. This reproduces the pre-refactor `other => "{other}()"`
                // catch-all so the committed parity snapshots stay valid; richer
                // native shaping is future work once their dev-model semantics land.
                self.line(indent, &format!("{name}()"));
            }
            PrimitiveKind::Animate => {
                // FLUX-042: the shared emitter delegates to the backend's
                // `emit_animate` hook so each language renders its native
                // animation shape (Swift `withAnimation`; Kotlin
                // `animateFloatAsState`).
                let curve = props
                    .get("curve")
                    .or_else(|| props.get("signal"))
                    .map(String::as_str)
                    .unwrap_or("");
                B::emit_animate(self, curve, trailing.as_deref(), id, indent);
            }
            PrimitiveKind::Router | PrimitiveKind::Screen => {
                // `Router`/`Screen` lower as `Primitive` nodes (not dedicated
                // `NodeKind`s), so they reach here by name. Route them to the
                // navigation renderers the same way the pre-refactor code did.
                if spec.flux_name == "Router" {
                    self.emit_router(id, indent);
                } else {
                    self.emit_screen(id, indent);
                }
            }
        }
    }

    /// Emits a user-defined component call (not a built-in primitive) as a
    /// native composite `Name(args) { children }`, exactly like the
    /// pre-refactor code did (which emitted `Name()`). The arguments are
    /// rendered so the generated source stays faithful; the parity reducer
    /// treats non-container user calls as childless, which matches the dev
    /// path (a component call's own subtree lives in its definition).
    ///
    /// For a *specialised* call (`Counter[Int]`) the node already carries
    /// the specialised `ComponentId` (`Counter_Int`) in `component_names`,
    /// so we resolve the emitted name through that table rather than the
    /// bare generic callee (`Counter`). That is what makes the call site
    /// `Counter_Int()` match the specialised struct the declaration emitted
    /// (roadmap Phase 1).
    fn emit_user_component_call(&mut self, id: NodeId, indent: usize, name: &str, args: &[Arg]) {
        let resolved = self
            .lowered
            .component_names
            .iter()
            .find(|(cid, _)| {
                *cid == self
                    .lowered
                    .arena
                    .get(id)
                    .expect("component node")
                    .component_id()
            })
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| name.to_owned());
        let args = Self::render_args(args);
        self.line(indent, &format!("{resolved}({args})"));
    }

    /// Emits a layout container (`Column`, `Row`, `Stack`, …) with its spacing
    /// axis and children block.
    fn emit_container_primitive(&mut self, call: &PrimitiveCall<'_>) {
        let gap = call.props.get("gap").map(String::as_str).unwrap_or("");
        let axis = if call.spec.flux_name == "Row" || call.spec.flux_name == "GridRow" {
            "horizontal"
        } else {
            "vertical"
        };
        let spacing = if gap.is_empty() {
            String::new()
        } else {
            B::container_spacing_axis(gap, axis)
        };
        self.line(call.indent, &format!("{}{spacing} {{", call.native));
        self.emit_trailing_or_children(call.trailing, call.id, call.indent + B::CHILD_STEP);
        self.line(call.indent, "}");
    }

    /// Emits a leaf view (`Text`, `Image`, `Icon`, `Spacer`, form leaves).
    /// Image, Icon and Spacer have dedicated shapes; form-family leaves (with a
    /// handler prop) route through the backend's `form_control` hook;
    /// everything else emits the bare `{native}({value})` call.
    fn emit_leaf_primitive(&mut self, call: &PrimitiveCall<'_>) {
        let primary = primary_value::<B>(call.spec, call.props, call.args);
        if call.spec.flux_name == "Image" {
            let value = primary
                .map(render_inline)
                .unwrap_or_else(|| "\"\"".to_owned());
            self.line(call.indent, &B::image_expr(&value));
        } else if call.spec.flux_name == "Icon" {
            // FLUX-093: resolve the glyph through the shared table so both
            // backends see one mapping; the platform-specific spelling is the
            // backend hook's job. `primary` is already the backend-rendered
            // expression of the `name` prop (collect_props renders it).
            let raw_name = primary.unwrap_or_else(|| "\"\"".to_owned());
            let label = call.props.get("label").map(String::as_str);
            let source = match resolve_icon_glyph(&raw_name) {
                (Some(glyph), true) => IconSource::Literal(glyph),
                // Dynamic name expression: hand the backend the rendered
                // expression for its runtime-resolution path.
                _ => IconSource::Dynamic(&raw_name),
            };
            self.line(call.indent, &B::icon_expr(source, label));
        } else if call.spec.flux_name == "Spacer" {
            // Note: `Toggle` used to have its own dedicated branch
            // here that emitted `B::toggle_open(value)` + children +
            // `B::toggle_close()`. On Kotlin that produced
            // `Switch(checked=…, onCheckedChange={ x = it }) { children }`,
            // but Compose's `Switch` has NO trailing content lambda —
            // a compile error on every emitted `Toggle`. It also
            // emitted the raw `value` expression on the LHS of the
            // setter, so `Toggle(value: count + 1)` became
            // `count + 1 = it`, invalid syntax. Now `Toggle` routes
            // through `Backend::form_control` (it already carries a
            // `handler_prop`, so the branch below catches it),
            // matching `Switch`/`Checkbox`/`Slider` and removing the
            // special case.
            self.line(call.indent, B::spacer());
        } else if call.spec.handler_prop.is_some() {
            self.emit_form_control_primitive(call, primary);
        } else {
            let value = primary
                .map(render_inline)
                .unwrap_or_else(|| "\"\"".to_owned());
            self.line(call.indent, &format!("{}({value})", call.native));
        }
    }

    /// Emits a form-family primitive (Switch, Checkbox, Slider,
    /// Picker, DatePicker, TextArea, Toggle). The bare `{native}({value})`
    /// shape is a compile error in every real target language
    /// (Compose requires named `checked=` / `onCheckedChange=`
    /// args; SwiftUI requires a `Binding`). Route through the
    /// backend's `form_control` hook so each platform emits its
    /// real control shape, and pass the rendered handler body
    /// (extracted from the arg named by `spec.handler_prop`)
    /// so user-supplied callbacks are not silently dropped.
    fn emit_form_control_primitive(&mut self, call: &PrimitiveCall<'_>, primary: Option<String>) {
        let value = primary
            .map(render_inline)
            .unwrap_or_else(|| "\"\"".to_owned());
        let on_change = call
            .spec
            .handler_prop
            .and_then(|prop| {
                call.args.iter().find_map(|a| match a {
                    Arg::Named { name, value } if name.name == prop => {
                        render_handler_body::<B>(value)
                    }
                    _ => None,
                })
            })
            .unwrap_or_default();
        match B::form_control(call.spec, &value, &on_change) {
            Some(shaped) => self.line(call.indent, &shaped),
            None => self.line(call.indent, &format!("{}({value})", call.native)),
        }
    }

    /// Emits a `Button` (or its style aliases) with its rendered label child
    /// and backend style suffix.
    fn emit_button_primitive(&mut self, call: &PrimitiveCall<'_>) {
        let label = Self::render_button_label(call.args, call.trailing);
        let handler = Self::collect_handler(call.args);
        self.line(call.indent, &B::button_open(call.spec.flux_name, &handler));
        self.line(call.indent + B::CHILD_STEP, &format!("Text({label})"));
        let style = B::button_style(call.spec.flux_name);
        if style.is_empty() {
            self.line(call.indent, "}");
        } else {
            self.line(call.indent, &format!("}}{style}"));
        }
    }

    /// Emits a `TextField`-family leaf bound to `text`/`onValueChange`
    /// (Kotlin) or `text:`/`onChangeText:` (Swift) plus an optional
    /// `placeholder`.
    fn emit_text_field_primitive(&mut self, call: &PrimitiveCall<'_>) {
        let value = call
            .props
            .get("text")
            .or_else(|| call.props.get("value"))
            .map(String::as_str)
            .unwrap_or("");
        let on_change = call
            .props
            .get("onValueChange")
            .or_else(|| call.props.get("onChangeText"))
            .map(String::as_str)
            .unwrap_or("");
        let placeholder = call
            .props
            .get("placeholder")
            .map(String::as_str)
            .unwrap_or("");
        self.line(call.indent, &B::text_field(value, on_change, placeholder));
    }
}

/// Returns the "primary" value for a leaf primitive: its `primary_prop`, else a
/// positional argument (e.g. `Text("…")`, `Image(url)`).
fn primary_value<B: Backend>(
    spec: &PrimitiveSpec,
    props: &HashMap<String, String>,
    args: &[Arg],
) -> Option<String> {
    if let Some(p) = spec.primary_prop {
        if let Some(v) = props.get(p) {
            return Some(v.clone());
        }
    }
    args.iter().find_map(|a| match a {
        Arg::Positional(value) => Some(render_expr::<B>(value)),
        _ => None,
    })
}
