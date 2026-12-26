//! Block printing: code blocks, prop blocks, and indented declaration bodies.
//!
//! The parser special-cases two braced block shapes — the code block (child
//! views / statements) and the prop block (`Image(url) { width: size }`) — so
//! the printer mirrors that distinction exactly ([`is_code_block`]) to keep
//! `parse(print(parse(src)))` stable. [`write_indented_block`] is the third
//! shape: the brace-less indentation-delimited body of a `compo`/`fn`.

use crate::ast::{Block, BlockItem};
use crate::fmt::indent_str;

/// Whether `ty` is a code block (child views / statements) rather than a prop
/// block (`Image(url) { width: size }`). A block with no items is treated as a
/// code block to keep the empty-body shape stable.
fn is_code_block(block: &Block) -> bool {
    !block
        .items
        .iter()
        .all(|item| matches!(item, BlockItem::Prop { .. }))
}

/// Appends a single block item at zero indentation (for inline braced bodies).
fn write_block_item(out: &mut String, item: &BlockItem, indent: usize) {
    match item {
        BlockItem::State(state) => {
            out.push_str("state ");
            out.push_str(&state.name.name);
            if let Some(ty) = &state.ty {
                out.push_str(": ");
                crate::fmt::ty::write_type(out, ty);
            }
            out.push_str(" = ");
            super::write_expr(out, &state.init, indent);
        }
        BlockItem::Derived(derived) => {
            out.push_str("derived ");
            out.push_str(&derived.name.name);
            if let Some(ty) = &derived.ty {
                out.push_str(": ");
                crate::fmt::ty::write_type(out, ty);
            }
            out.push_str(" = ");
            super::write_expr(out, &derived.init, indent);
        }
        BlockItem::Prop { name, value } => {
            out.push_str(&name.name);
            out.push_str(": ");
            super::write_expr(out, value, indent);
        }
        BlockItem::Expr(expr) => super::write_expr(out, expr, indent),
    }
}

/// Appends a component/`fn` body as an indentation-delimited block: the header
/// line is at `indent`, each child at `indent + 1`, no braces. This is the
/// canonical shape the parser's `indented_block` reads for `compo`/`fn` bodies
/// (as distinct from braced code/prop blocks).
pub(crate) fn write_indented_block(out: &mut String, block: &Block, indent: usize) {
    let child = indent + 1;
    out.push('\n');
    for item in &block.items {
        out.push_str(&indent_str(child));
        write_block_item(out, item, child);
        out.push('\n');
    }
}

/// Appends `block` at `indent` levels, choosing the canonical shape:
/// * prop block — `name: value` lines, for a view-call prop block;
/// * code block — indented child lines (statements / views);
/// * `forEach` body — `binding =>` then an indented single body line.
pub(crate) fn write_block(out: &mut String, block: &Block, indent: usize, is_for_each: bool) {
    if is_for_each {
        out.push_str(" { ");
        debug_assert_eq!(block.params.len(), 1);
        if let Some(param) = block.params.first() {
            super::pattern::write_pattern(out, param);
        }
        out.push_str(" =>\n");
        let child = indent + 1;
        if let Some(BlockItem::Expr(body)) = block.items.first() {
            out.push_str(&indent_str(child));
            super::write_expr(out, body, child);
        }
        out.push('\n');
        out.push_str(&indent_str(indent));
        out.push('}');
        return;
    }

    if is_code_block(block) {
        out.push_str(" {\n");
        let child = indent + 1;
        for item in &block.items {
            out.push_str(&indent_str(child));
            write_block_item(out, item, child);
            out.push('\n');
        }
        out.push_str(&indent_str(indent));
        out.push('}');
    } else {
        out.push_str(" {\n");
        let child = indent + 1;
        for item in &block.items {
            if let BlockItem::Prop { name, value } = item {
                out.push_str(&indent_str(child));
                out.push_str(&name.name);
                out.push_str(": ");
                super::write_expr(out, value, child);
                out.push('\n');
            }
        }
        out.push_str(&indent_str(indent));
        out.push('}');
    }
}
