//! Data-carrying declarations: `record` / `type` / `trait` /
//! `capability` and their method/variant members. Split out of the former
//! monolithic `parser.rs` (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{
    CapabilityDecl, Decl, MethodSig, RecordDecl, RecordField, TraitDecl, TypeDecl, Variant,
};
use crate::error::ParseError;
use crate::lexer::TokenKind;

use super::Parser;

impl<'s> Parser<'s> {
    pub(crate) fn record_decl(&mut self) -> Result<Decl, ParseError> {
        let start = self.eat(TokenKind::Record)?;
        let name = self.ident()?;
        self.eat(TokenKind::LBrace)?;
        let mut fields = Vec::new();
        self.skip_layout();
        while !self.at(TokenKind::RBrace) {
            let field_name = self.ident()?;
            self.eat(TokenKind::Colon)?;
            let ty = self.ty()?;
            let field_span = Span::new(self.file_id, field_name.span.start, ty.span.end);
            fields.push(RecordField {
                name: field_name,
                ty,
                span: field_span,
            });
            self.skip_layout();
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
            self.skip_layout();
        }
        self.eat(TokenKind::RBrace)?;
        Ok(Decl::Record(RecordDecl {
            name,
            fields,
            span: Span::new(self.file_id, start.start as u32, self.last_end()),
        }))
    }

    pub(crate) fn type_decl(&mut self) -> Result<Decl, ParseError> {
        let start = self.eat(TokenKind::Type)?;
        let name = self.ident()?;
        let mut generics = Vec::new();
        if self.at(TokenKind::LBracket) {
            generics = self.generic_params()?;
        }
        self.eat(TokenKind::Eq)?;
        let mut variants = Vec::new();
        let mut is_first = true;
        loop {
            self.skip_layout();
            if is_first {
                self.try_eat(TokenKind::Pipe); // optional leading `|`
                is_first = false;
            } else {
                self.eat(TokenKind::Pipe)?;
            }
            self.skip_layout();
            variants.push(self.variant()?);
            self.skip_layout();
            if !self.at(TokenKind::Pipe) {
                break;
            }
        }
        Ok(Decl::Type(TypeDecl {
            name: name.clone(),
            generics,
            variants,
            span: Span::new(self.file_id, start.start as u32, name.span.end),
        }))
    }

    fn variant(&mut self) -> Result<Variant, ParseError> {
        let name_tok = self.ident_tok()?;
        let name = self.ident_at(name_tok);
        let mut fields = Vec::new();
        if self.at(TokenKind::LParen) {
            self.eat(TokenKind::LParen)?;
            while !self.at(TokenKind::RParen) {
                fields.push(self.ty()?);
                if !self.try_eat(TokenKind::Comma) {
                    break;
                }
            }
            self.eat(TokenKind::RParen)?;
        }
        Ok(Variant {
            name,
            fields,
            span: self.span_of(name_tok),
        })
    }

    pub(crate) fn trait_decl(&mut self) -> Result<Decl, ParseError> {
        let start = self.eat(TokenKind::Trait)?;
        let name = self.ident()?;
        let mut generics = Vec::new();
        if self.at(TokenKind::LBracket) {
            generics = self.generic_params()?;
        }
        let (methods, end) = self.method_block()?;
        Ok(Decl::Trait(TraitDecl {
            name,
            generics,
            methods,
            span: Span::new(self.file_id, start.start as u32, end),
        }))
    }

    pub(crate) fn capability_decl(&mut self) -> Result<Decl, ParseError> {
        let start = self.eat(TokenKind::Capability)?;
        let name = self.ident()?;
        let (methods, end) = self.method_block()?;
        Ok(Decl::Capability(CapabilityDecl {
            name,
            methods,
            span: Span::new(self.file_id, start.start as u32, end),
        }))
    }

    /// Parses a `{ fn name(args) -> Ty … }` method-signature list. Trait and
    /// capability bodies hold only method signatures, so we read them directly
    /// as [`FnDecl`]s and lift each into a [`MethodSig`] (the AST has no
    /// `ExprKind::Fn` form — method signatures are not expressions).
    fn method_block(&mut self) -> Result<(Vec<MethodSig>, u32), ParseError> {
        let _open = self.eat(TokenKind::LBrace)?;
        let mut methods = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            self.skip_layout();
            if self.at(TokenKind::RBrace) || self.at(TokenKind::Eof) {
                break;
            }
            methods.push(self.method_sig()?);
            self.try_eat(TokenKind::Newline);
        }
        let close = self.eat(TokenKind::RBrace)?;
        Ok((methods, close.end as u32))
    }

    fn method_sig(&mut self) -> Result<MethodSig, ParseError> {
        // FLUX-070: an optional `async` marker precedes `fn` inside trait and
        // capability blocks. The flag rides on [`MethodSig`] so the stdlib
        // declarations and user modules carry the same sync/async vocabulary
        // the capability IDL declares (ADR-0045 §3).
        let async_start = if self.at(TokenKind::Async) {
            Some(self.eat(TokenKind::Async)?)
        } else {
            None
        };
        let (name, generics, params, ret, start) = self.fn_sig()?;
        let start = async_start.map_or(start, |tok| tok.start as u32);
        let is_async = async_start.is_some();
        Ok(MethodSig {
            name,
            generics,
            params,
            ret,
            is_async,
            span: Span::new(self.file_id, start, self.last_end()),
        })
    }
}
