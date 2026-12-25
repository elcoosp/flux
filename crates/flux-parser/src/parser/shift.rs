//! Span shifting: relocates sub-parse results (string interpolation,
//! lambda bodies) onto whole-source offsets. Split out of the former
//! monolithic `parser.rs` (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{
    Arg, Block, BlockItem, DerivedDecl, Expr, ExprKind, Ident, LetPattern, MatchArm, MatchPattern,
    MatchPatternKind, Param, Pattern, StateDecl, StrPart, Type, TypeKindAst,
};
use crate::error::Location;
use crate::error::ParseError;
use crate::error::line_at;

/// Shifts every byte offset in `expr`'s spans by `delta` so that an expression
/// parsed from a sub-slice (for example a string interpolation) keeps spans
/// relative to the whole source.
pub(crate) fn shift_spans(expr: Expr, delta: u32) -> Expr {
    Expr {
        kind: shift_kind(expr.kind, delta),
        span: shift_span(expr.span, delta),
    }
}

fn shift_span(span: Span, delta: u32) -> Span {
    Span::new(span.file_id, span.start + delta, span.end + delta)
}

fn shift_ident(ident: Ident, delta: u32) -> Ident {
    Ident {
        name: ident.name,
        span: shift_span(ident.span, delta),
    }
}

fn shift_block(block: Block, delta: u32) -> Block {
    Block {
        params: block
            .params
            .into_iter()
            .map(|p| shift_pattern(p, delta))
            .collect(),
        items: block
            .items
            .into_iter()
            .map(|i| shift_block_item(i, delta))
            .collect(),
        span: shift_span(block.span, delta),
    }
}

fn shift_block_item(item: BlockItem, delta: u32) -> BlockItem {
    match item {
        BlockItem::State(decl) => BlockItem::State(StateDecl {
            name: shift_ident(decl.name, delta),
            ty: decl.ty.map(|t| shift_type(t, delta)),
            init: shift_spans(decl.init, delta),
            span: shift_span(decl.span, delta),
        }),
        BlockItem::Derived(decl) => BlockItem::Derived(DerivedDecl {
            name: shift_ident(decl.name, delta),
            ty: decl.ty.map(|t| shift_type(t, delta)),
            init: shift_spans(decl.init, delta),
            span: shift_span(decl.span, delta),
        }),
        BlockItem::Prop { name, value } => BlockItem::Prop {
            name: shift_ident(name, delta),
            value: shift_spans(value, delta),
        },
        BlockItem::Expr(expr) => BlockItem::Expr(shift_spans(expr, delta)),
    }
}

fn shift_pattern(pattern: Pattern, delta: u32) -> Pattern {
    match pattern {
        Pattern::Ident(id) => Pattern::Ident(shift_ident(id, delta)),
        Pattern::Wildcard(span) => Pattern::Wildcard(shift_span(span, delta)),
    }
}

fn shift_type(ty: Type, delta: u32) -> Type {
    let kind = match ty.kind {
        TypeKindAst::Named { name, args } => TypeKindAst::Named {
            name: shift_ident(name, delta),
            args: args.into_iter().map(|a| shift_type(a, delta)).collect(),
        },
        TypeKindAst::Record(fields) => TypeKindAst::Record(
            fields
                .into_iter()
                .map(|(n, t)| (shift_ident(n, delta), shift_type(t, delta)))
                .collect(),
        ),
        TypeKindAst::Fn { params, ret } => TypeKindAst::Fn {
            params: params.into_iter().map(|p| shift_type(p, delta)).collect(),
            ret: Box::new(shift_type(*ret, delta)),
        },
        TypeKindAst::Primitive(text) => TypeKindAst::Primitive(text),
    };
    Type {
        kind,
        span: shift_span(ty.span, delta),
    }
}

fn shift_match_arm(arm: MatchArm, delta: u32) -> MatchArm {
    MatchArm {
        pattern: shift_match_pattern(arm.pattern, delta),
        body: shift_spans(arm.body, delta),
        span: shift_span(arm.span, delta),
    }
}

fn shift_match_pattern(pattern: MatchPattern, delta: u32) -> MatchPattern {
    let kind = match pattern.kind {
        MatchPatternKind::Wildcard => MatchPatternKind::Wildcard,
        MatchPatternKind::Literal(expr) => MatchPatternKind::Literal(shift_spans(expr, delta)),
        MatchPatternKind::Variant { name, fields } => MatchPatternKind::Variant {
            name: shift_ident(name, delta),
            fields: fields
                .into_iter()
                .map(|p| shift_pattern(p, delta))
                .collect(),
        },
        MatchPatternKind::Guard { name, cond } => MatchPatternKind::Guard {
            name: shift_ident(name, delta),
            cond: shift_spans(cond, delta),
        },
    };
    MatchPattern {
        kind,
        span: shift_span(pattern.span, delta),
    }
}

fn shift_let_pattern(pattern: LetPattern, delta: u32) -> LetPattern {
    match pattern {
        LetPattern::Ident(id) => LetPattern::Ident(shift_ident(id, delta)),
        LetPattern::Tuple(parts) => LetPattern::Tuple(
            parts
                .into_iter()
                .map(|p| shift_let_pattern(p, delta))
                .collect(),
        ),
        LetPattern::Record(idents) => {
            LetPattern::Record(idents.into_iter().map(|i| shift_ident(i, delta)).collect())
        }
    }
}

fn shift_kind(kind: ExprKind, delta: u32) -> ExprKind {
    match kind {
        ExprKind::Int(v) => ExprKind::Int(v),
        ExprKind::Float(v) => ExprKind::Float(v),
        ExprKind::Bool(v) => ExprKind::Bool(v),
        ExprKind::Null => ExprKind::Null,
        ExprKind::Str(parts) => ExprKind::Str(
            parts
                .into_iter()
                .map(|p| match p {
                    StrPart::Text(t) => StrPart::Text(t),
                    StrPart::Interp(e) => StrPart::Interp(shift_spans(e, delta)),
                })
                .collect(),
        ),
        ExprKind::List(items) => {
            ExprKind::List(items.into_iter().map(|e| shift_spans(e, delta)).collect())
        }
        ExprKind::Ident(id) => ExprKind::Ident(shift_ident(id, delta)),
        ExprKind::Elided => ExprKind::Elided,
        ExprKind::Record { name, fields } => ExprKind::Record {
            name: shift_ident(name, delta),
            fields: fields
                .into_iter()
                .map(|(n, e)| (shift_ident(n, delta), shift_spans(e, delta)))
                .collect(),
        },
        ExprKind::Binary { op, lhs, rhs } => ExprKind::Binary {
            op,
            lhs: Box::new(shift_spans(*lhs, delta)),
            rhs: Box::new(shift_spans(*rhs, delta)),
        },
        ExprKind::Field { base, field } => ExprKind::Field {
            base: Box::new(shift_spans(*base, delta)),
            field: shift_ident(field, delta),
        },
        ExprKind::OptField { base, field } => ExprKind::OptField {
            base: Box::new(shift_spans(*base, delta)),
            field: shift_ident(field, delta),
        },
        ExprKind::Call {
            callee,
            args,
            trailing,
        } => ExprKind::Call {
            callee: Box::new(shift_spans(*callee, delta)),
            args: args
                .into_iter()
                .map(|a| match a {
                    Arg::Positional(e) => Arg::Positional(shift_spans(e, delta)),
                    Arg::Named { name, value } => Arg::Named {
                        name: shift_ident(name, delta),
                        value: shift_spans(value, delta),
                    },
                })
                .collect(),
            trailing: trailing.map(|b| Box::new(shift_block(*b, delta))),
        },
        ExprKind::Let { pattern, value } => ExprKind::Let {
            pattern: shift_let_pattern(pattern, delta),
            value: value.map(|e| Box::new(shift_spans(*e, delta))),
        },
        ExprKind::Assign { target, value } => ExprKind::Assign {
            target: Box::new(shift_spans(*target, delta)),
            value: Box::new(shift_spans(*value, delta)),
        },
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => ExprKind::If {
            cond: Box::new(shift_spans(*cond, delta)),
            then_block: Box::new(shift_block(*then_block, delta)),
            else_branch: else_branch.map(|e| Box::new(shift_spans(*e, delta))),
        },
        ExprKind::When {
            cond,
            then_block,
            otherwise,
        } => ExprKind::When {
            cond: Box::new(shift_spans(*cond, delta)),
            then_block: Box::new(shift_block(*then_block, delta)),
            otherwise: otherwise.map(|b| Box::new(shift_block(*b, delta))),
        },
        ExprKind::Match { scrutinee, arms } => ExprKind::Match {
            scrutinee: Box::new(shift_spans(*scrutinee, delta)),
            arms: arms
                .into_iter()
                .map(|a| shift_match_arm(a, delta))
                .collect(),
        },
        ExprKind::ForEach { items, key, body } => ExprKind::ForEach {
            items: Box::new(shift_spans(*items, delta)),
            key: Box::new(shift_spans(*key, delta)),
            body: Box::new(shift_block(*body, delta)),
        },
        ExprKind::Provide { context, value } => ExprKind::Provide {
            context: shift_ident(context, delta),
            value: Box::new(shift_spans(*value, delta)),
        },
        ExprKind::UseContext(id) => ExprKind::UseContext(shift_ident(id, delta)),
        ExprKind::Lambda { params, body } => ExprKind::Lambda {
            params: params.into_iter().map(|p| shift_param(p, delta)).collect(),
            body: Box::new(shift_block(*body, delta)),
        },
        ExprKind::Lifecycle { kind, body } => ExprKind::Lifecycle {
            kind,
            body: Box::new(shift_block(*body, delta)),
        },
        ExprKind::Resource(e) => ExprKind::Resource(Box::new(shift_spans(*e, delta))),
        ExprKind::Await(e) => ExprKind::Await(Box::new(shift_spans(*e, delta))),
        ExprKind::CreateRef { args } => ExprKind::CreateRef {
            args: args.into_iter().map(|a| shift_type(a, delta)).collect(),
        },
    }
}

fn shift_param(param: Param, delta: u32) -> Param {
    Param {
        name: shift_ident(param.name, delta),
        ty: param.ty.map(|t| shift_type(t, delta)),
        default: param.default.map(|e| shift_spans(e, delta)),
        span: shift_span(param.span, delta),
    }
}

/// Shifts a sub-parse error's spans to be relative to the whole source.
pub(crate) fn shift_parse_error(mut err: ParseError, delta: u32, source: &str) -> ParseError {
    err.span = shift_span(err.span, delta);
    err.location = Location::from_offset(source, err.span.start as usize);
    err.line_text = line_at(source, err.span.start as usize);
    err
}
