//! Declaration, component and block lowering for the lowering module
//! (FLUX-088 split): the [`Lowerer::lower_decl`] declaration dispatch
//! (components retained for call-site inlining, record/ADT constructor-name
//! registration), [`Lowerer::lower_component`] (the global-signal-space rule
//! and the ADR-0027 component node) and [`Lowerer::lower_block`] (state/derived
//! seeding, UI-producer filtering).

use flux_parser::Decl;
use flux_syntax::{Child, ComponentId, NodeKind, Props};

use super::LoweringError;
use super::ids::decl_node_id;
use super::is_ui_expr;
use crate::builder::Node;
use crate::lower::Lowerer;

impl Lowerer<'_> {
    pub(super) fn lower_decl(&mut self, decl: &Decl) -> Result<(), LoweringError> {
        match decl {
            // Only components produce runtime tree nodes in the MLP.
            Decl::Component(comp) => {
                // Retain the declaration so `lower_call` can inline the body
                // at the call site (binding `prop`s to argument signals).
                self.component_decls
                    .insert(comp.name.name.clone(), comp.clone());
                self.lower_component(comp)
            }
            // fn / trait / capability / import / use / const are
            // type-level only; the type checker handled them, so we skip them.
            Decl::Fn(_) | Decl::Trait(_) | Decl::Capability(_) | Decl::Use(_) | Decl::Const(_) => {
                Ok(())
            }
            // Record types register their constructor name so handler calls to
            // `Name(field: …)` lower as value construction (FLUX-072).
            Decl::Record(rec) => {
                self.record_ctors.insert(rec.name.name.clone());
                Ok(())
            }
            // ADT variant constructors (`type Shape = | Circle(Float)`) are
            // value constructors too — the static seed path already materialises
            // them via `variant_tag`, but the names were never registered here,
            // so `shape = Circle(5.0)` inside a HANDLER lowered to a bogus
            // `CALL_CAP "Circle"` that faults at runtime instead of building
            // the tagged record (round-21).
            Decl::Type(type_decl) => {
                for variant in &type_decl.variants {
                    self.record_ctors.insert(variant.name.name.clone());
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(super) fn lower_component(
        &mut self,
        comp: &flux_parser::ComponentDecl,
    ) -> Result<(), LoweringError> {
        let span = comp.span;
        let id = decl_node_id(&Decl::Component(comp.clone()));
        if !self.typed.types.contains_key(&id) {
            return Err(LoweringError::new(
                format!("no type recorded for component `{}`", comp.name.name),
                span,
            ));
        }
        let component_id = self.intern_component(&comp.name.name);

        // Signal ids are GLOBAL across the program: the VM owns a single signal
        // graph, so every state cell and component prop must get a unique id.
        // Do NOT reset `signal_counter` per component — doing so collides
        // `TodoApp.tasks` (signal 1) with `TaskRow.task` (also signal 1) in the
        // same graph, so a row's `task.label` reads the list and throws
        // `nullDereference` (the "tasks not rendered" bug, FLUX-072 / ADR-0050).
        self.signal_scope.clear();

        // Component props are backed by signals the host writes on each
        // reconcile (props ARE the observable surface per §3.5). Allocating a
        // signal id per prop lets handler bodies read/write `task`/`tasks`
        // directly; an unseeded prop reads as `Null` in the reference oracle
        // and is populated by the host at runtime (FLUX-072 #6 / #9).
        for prop in &comp.props {
            let sig = self.next_signal();
            self.signal_scope.push((prop.name.name.clone(), sig));
        }

        let children = self.lower_block(&comp.body, component_id)?;
        let node = Node {
            id,
            kind: NodeKind::Component,
            component_id,
            props: Props::default(),
            children,
            handlers: vec![],
            span,
        };
        self.builder.pack(node);
        // Components carry no props or control expressions, so their
        // `signal_deps` is empty and they have no prop thunk (ADR-0027 §T13).
        self.emit_signal_metadata(id, &[], &[])?;
        Ok(())
    }

    /// Lowers a block, returning the node-ids of the UI children it produces.
    ///
    /// `owner` is the [`ComponentId`] of the enclosing call site (used so
    /// state-signal IDs inside a child handler resolve against the owner
    /// component's scope). State declarations allocate signal slots; prop
    /// entries are ignored at component-body level (they belong to trailing
    /// call blocks, handled in [`Self::lower_call`]).
    pub(super) fn lower_block(
        &mut self,
        block: &flux_parser::Block,
        owner: ComponentId,
    ) -> Result<Vec<Child>, LoweringError> {
        let mut children = Vec::with_capacity(block.items.len());
        for item in &block.items {
            match item {
                flux_parser::BlockItem::State(decl) => {
                    let sig = self.next_signal();
                    let mut init_handlers: Vec<flux_syntax::HandlerId> = Vec::new();
                    let init_value = self.lower_value(&decl.init, owner, &mut init_handlers)?;
                    self.state_seed.push((sig, init_value));
                    self.signal_decls.push((decl.name.name.clone(), sig));
                    self.signal_scope.push((decl.name.name.clone(), sig));
                }
                flux_parser::BlockItem::Derived(decl) => {
                    // A derived signal is a computed, read-only signal. For the
                    // reference oracle we seed it with the lowered initial value
                    // of its body so it is usable in prop positions; the host
                    // runtime re-derives it from its sources on each change
                    // (FLUX-072 #12).
                    let sig = self.next_signal();
                    let mut init_handlers: Vec<flux_syntax::HandlerId> = Vec::new();
                    let init_value = self.lower_value(&decl.init, owner, &mut init_handlers)?;
                    self.state_seed.push((sig, init_value));
                    self.signal_decls.push((decl.name.name.clone(), sig));
                    self.signal_scope.push((decl.name.name.clone(), sig));
                }
                flux_parser::BlockItem::Prop { .. } => {
                    // Prop entries at this level are not part of the MLP
                    // component body; they only appear inside trailing call
                    // blocks, which lower_call handles directly.
                }
                flux_parser::BlockItem::Expr(expr) if is_ui_expr(&expr.kind) => {
                    // Only UI-producing expressions become children of the
                    // reactive tree. Non-UI producers (`let`, `onMount`,
                    // `onCleanup`, `effect`, `provide`, `useContext`,
                    // `resource`, `createRef`) bind refs, declare lifecycle
                    // hooks, or surface capabilities and contribute no child
                    // node; codegen reads them from the AST directly.
                    let child = self.lower_expr(expr, owner)?;
                    children.push(child);
                }
                flux_parser::BlockItem::Expr(_) => {
                    // Non-UI expression: no child node (see note above).
                }
                _ => {}
            }
        }
        Ok(children)
    }
}
