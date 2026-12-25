//! Top-level item declarations: the program walk, component/function/use
//! scaffolding and constant bindings. Split out of the former monolithic
//! `parser.rs` (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{
    Annotation, Ast, ComponentDecl, ConstBinding, Decl, FnDecl, FnName, Param, PropDecl, TypeParam,
    UseDecl,
};
use crate::error::ParseError;
use crate::lexer::TokenKind;

use super::FnSig;
use super::Parser;
use super::util::is_operator;

impl<'s> Parser<'s> {
    pub(crate) fn parse_program(&mut self) -> Result<Ast, ParseError> {
        let start = self.peek().start;
        let mut decls = Vec::new();
        while !self.at(TokenKind::Eof) {
            self.skip_layout();
            if self.at(TokenKind::Eof) {
                break;
            }
            decls.push(self.decl()?);
        }
        let end = self.peek().end;
        Ok(Ast {
            decls,
            span: Span::new(self.file_id, start as u32, end as u32),
        })
    }

    fn decl(&mut self) -> Result<Decl, ParseError> {
        let tok = self.peek();
        match tok.kind {
            TokenKind::Compo => self.component_decl(),
            TokenKind::Use => self.use_decl(),
            TokenKind::Fn => self.fn_decl().map(Decl::Fn),
            TokenKind::Type => self.type_decl(),
            TokenKind::Record => self.record_decl(),
            TokenKind::Trait => self.trait_decl(),
            TokenKind::Capability => self.capability_decl(),
            TokenKind::At => self.component_decl(),
            TokenKind::Ident if self.is_const_binding() => self.const_binding(),
            _ => Err(self.error(
                tok,
                format!("expected a declaration, found `{}`", self.text_of(tok)),
                Some(
                    "top level accepts `compo`, `import`, `use`, `fn`, `type`, `trait`, `capability`"
                        .to_owned(),
                ),
            )),
        }
    }

    /// `Color.red = …`: a dotted Ident path followed by `=`.
    fn is_const_binding(&self) -> bool {
        if self.peek_kind() != TokenKind::Ident {
            return false;
        }
        let mut p = self.pos + 1;
        if !matches!(self.tokens.get(p).map(|t| t.kind), Some(TokenKind::Dot)) {
            return false;
        }
        p += 1;
        matches!(self.tokens.get(p).map(|t| t.kind), Some(TokenKind::Ident))
            && matches!(self.tokens.get(p + 1).map(|t| t.kind), Some(TokenKind::Eq))
    }

    fn component_decl(&mut self) -> Result<Decl, ParseError> {
        let start = self.peek().start;
        let mut annotations = Vec::new();
        while self.at(TokenKind::At) {
            annotations.push(self.annotation()?);
            self.skip_layout();
        }
        self.skip_layout();
        let _comp_kw = self.eat(TokenKind::Compo)?;
        let name = self.ident()?;
        let mut generics = Vec::new();
        if self.at(TokenKind::LBracket) {
            generics = self.generic_params()?;
        }
        let mut props = Vec::new();
        if self.at(TokenKind::LParen) {
            props = self.props_block()?;
        }
        let body = self.indented_block()?;
        let end = body.span.end as usize;
        Ok(Decl::Component(ComponentDecl {
            annotations,
            name,
            generics,
            props,
            body,
            span: Span::new(self.file_id, start as u32, end as u32),
        }))
    }

    fn annotation(&mut self) -> Result<Annotation, ParseError> {
        let start = self.eat(TokenKind::At)?;
        let name = self.ident()?;
        let mut args = Vec::new();
        if self.at(TokenKind::LParen) {
            self.eat(TokenKind::LParen)?;
            while !self.at(TokenKind::RParen) {
                args.push(self.arg()?);
                if !self.try_eat(TokenKind::Comma) {
                    break;
                }
            }
            self.eat(TokenKind::RParen)?;
        }
        let end = self.peek().start.max(name.span.end as usize);
        Ok(Annotation {
            name,
            args,
            span: Span::new(self.file_id, start.start as u32, end as u32),
        })
    }

    pub(crate) fn generic_params(&mut self) -> Result<Vec<TypeParam>, ParseError> {
        self.eat(TokenKind::LBracket)?;
        let mut params = Vec::new();
        while !self.at(TokenKind::RBracket) {
            let name_tok = self.ident_tok()?;
            let name = self.ident_at(name_tok);
            let bound = if self.try_eat(TokenKind::Colon) {
                Some(self.ident()?)
            } else {
                None
            };
            params.push(TypeParam {
                name,
                bound,
                span: self.span_of(name_tok),
            });
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
        }
        self.eat(TokenKind::RBracket)?;
        Ok(params)
    }

    fn props_block(&mut self) -> Result<Vec<PropDecl>, ParseError> {
        self.eat(TokenKind::LParen)?;
        let mut props = Vec::new();
        while !self.at(TokenKind::RParen) {
            let name = self.ident()?;
            self.eat(TokenKind::Colon)?;
            let ty = self.ty()?;
            let default = if self.try_eat(TokenKind::Eq) {
                Some(self.expr()?)
            } else {
                None
            };
            props.push(PropDecl {
                name: name.clone(),
                ty,
                default,
                span: name.span,
            });
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
        }
        self.eat(TokenKind::RParen)?;
        Ok(props)
    }

    fn use_decl(&mut self) -> Result<Decl, ParseError> {
        let start = self.eat(TokenKind::Use)?;
        let mut segments = Vec::new();
        segments.push(self.ident()?);
        let mut glob = false;
        while self.try_eat(TokenKind::Colon) {
            self.eat(TokenKind::Colon)?;
            if self.try_eat(TokenKind::Star) {
                glob = true;
                break;
            }
            segments.push(self.ident()?);
        }
        let end = segments.last().map_or(start.end, |i| i.span.end as usize);
        Ok(Decl::Use(UseDecl {
            segments,
            glob,
            span: Span::new(self.file_id, start.start as u32, end as u32),
        }))
    }

    pub(crate) fn fn_sig(&mut self) -> Result<FnSig, ParseError> {
        let start = self.eat(TokenKind::Fn)?;
        let name_tok = self.peek();
        self.pos += 1;
        let name = FnName {
            text: self.text_of(name_tok).to_owned(),
            is_operator: is_operator(self.text_of(name_tok)),
            span: self.span_of(name_tok),
        };
        let mut generics = Vec::new();
        if self.at(TokenKind::LBracket) {
            generics = self.generic_params()?;
        }
        self.eat(TokenKind::LParen)?;
        let mut params = Vec::new();
        while !self.at(TokenKind::RParen) {
            params.push(self.param()?);
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
        }
        self.eat(TokenKind::RParen)?;
        let mut ret = None;
        if self.try_eat(TokenKind::Arrow) {
            ret = Some(self.ty()?);
        }
        Ok((name, generics, params, ret, start.start as u32))
    }

    fn fn_decl(&mut self) -> Result<FnDecl, ParseError> {
        let (name, generics, params, ret, start) = self.fn_sig()?;
        let body = self.braced_block()?;
        Ok(FnDecl {
            name,
            generics,
            params,
            ret,
            body: body.clone(),
            span: Span::new(self.file_id, start, body.span.end),
        })
    }

    pub(crate) fn param(&mut self) -> Result<Param, ParseError> {
        let name = self.ident()?;
        let mut ty = None;
        if self.try_eat(TokenKind::Colon) {
            ty = Some(self.ty()?);
        }
        let default = if self.try_eat(TokenKind::Eq) {
            Some(self.expr()?)
        } else {
            None
        };
        Ok(Param {
            name: name.clone(),
            ty,
            default,
            span: name.span,
        })
    }

    fn const_binding(&mut self) -> Result<Decl, ParseError> {
        let mut path = vec![self.ident()?];
        while self.try_eat(TokenKind::Dot) {
            path.push(self.ident()?);
        }
        self.eat(TokenKind::Eq)?;
        let value = self.expr()?;
        let end = value.span.end as usize;
        Ok(Decl::Const(ConstBinding {
            path: path.clone(),
            value,
            span: Span::new(self.file_id, path[0].span.start as u32, end as u32),
        }))
    }

    // ----- blocks -----------------------------------------------------------
}
