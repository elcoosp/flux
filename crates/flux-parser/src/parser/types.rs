//! Type syntax: generic argument lists, function types, primitive
//! scalars, the `ty` inference walk and identifier tokens. Split out of the
//! former monolithic `parser.rs` (FLUX-088); the bodies are verbatim.

use flux_syntax::Span;

use crate::ast::{Ident, Type, TypeKindAst};
use crate::error::ParseError;
use crate::lexer::Token;
use crate::lexer::TokenKind;

use super::Parser;

impl<'s> Parser<'s> {
    pub(crate) fn generic_args(&mut self) -> Result<Vec<Type>, ParseError> {
        self.eat(TokenKind::LBracket)?;
        let mut args = Vec::new();
        while !self.at(TokenKind::RBracket) {
            args.push(self.ty()?);
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
        }
        self.eat(TokenKind::RBracket)?;
        Ok(args)
    }

    // ----- types ------------------------------------------------------------

    fn fn_type(&mut self, start: Span) -> Result<Type, ParseError> {
        self.eat(TokenKind::LParen)?;
        let mut params = Vec::new();
        while !self.at(TokenKind::RParen) {
            params.push(self.ty()?);
            if !self.try_eat(TokenKind::Comma) {
                break;
            }
        }
        self.eat(TokenKind::RParen)?;
        self.eat(TokenKind::Arrow)?;
        let ret = self.ty()?;
        Ok(Type {
            kind: TypeKindAst::Fn {
                params,
                ret: Box::new(ret),
            },
            span: Span::new(self.file_id, start.start, self.last_end()),
        })
    }

    /// Whether `name` is a built-in scalar primitive (`Int`, `Float`, `Bool`,
    /// `String`, `Unit`) rather than a user-defined named type.
    fn is_primitive_scalar(name: &str) -> bool {
        matches!(name, "Int" | "Float" | "Bool" | "String" | "Unit")
    }

    pub(crate) fn ty(&mut self) -> Result<Type, ParseError> {
        self.inc_depth(self.peek())?;
        let result = (|| {
            let tok = self.peek();
            match tok.kind {
                TokenKind::Fn => {
                    self.pos += 1;
                    self.eat(TokenKind::LParen)?;
                    let mut params = Vec::new();
                    while !self.at(TokenKind::RParen) {
                        params.push(self.ty()?);
                        if !self.try_eat(TokenKind::Comma) {
                            break;
                        }
                    }
                    self.eat(TokenKind::RParen)?;
                    self.eat(TokenKind::Arrow)?;
                    let ret = self.ty()?;
                    Ok(Type {
                        kind: TypeKindAst::Fn {
                            params,
                            ret: Box::new(ret),
                        },
                        span: self.span_of(tok),
                    })
                }
                TokenKind::LBrace => {
                    self.eat(TokenKind::LBrace)?;
                    let mut fields = Vec::new();
                    while !self.at(TokenKind::RBrace) {
                        let name = self.ident()?;
                        self.eat(TokenKind::Colon)?;
                        let ty = self.ty()?;
                        fields.push((name, ty));
                        if !self.try_eat(TokenKind::Comma) {
                            break;
                        }
                    }
                    let end = self.eat(TokenKind::RBrace)?;
                    Ok(Type {
                        kind: TypeKindAst::Record(fields),
                        span: Span::new(self.file_id, tok.start as u32, end.end as u32),
                    })
                }
                TokenKind::Ident => {
                    let name = self.ident_at(tok);
                    self.pos += 1;
                    // `Fn(A, B) -> C` is the function-type spelling (uppercase `Fn`).
                    if name.name == "Fn" && self.at(TokenKind::LParen) {
                        return self.fn_type(name.span);
                    }
                    let mut args = Vec::new();
                    if self.at(TokenKind::LBracket) {
                        args = self.generic_args()?;
                    } else if self.at(TokenKind::LParen) {
                        self.eat(TokenKind::LParen)?;
                        while !self.at(TokenKind::RParen) {
                            args.push(self.ty()?);
                            if !self.try_eat(TokenKind::Comma) {
                                break;
                            }
                        }
                        self.eat(TokenKind::RParen)?;
                    }
                    let kind = if Self::is_primitive_scalar(&name.name) {
                        TypeKindAst::Primitive(name.name.clone())
                    } else {
                        TypeKindAst::Named {
                            name: name.clone(),
                            args,
                        }
                    };
                    Ok(Type {
                        kind,
                        span: name.span,
                    })
                }
                _ => Err(self.error(tok, "expected a type", None)),
            }
        })();
        self.depth -= 1;
        result
    }

    // ----- identifiers ------------------------------------------------------

    pub(crate) fn ident(&mut self) -> Result<Ident, ParseError> {
        let tok = self.ident_tok()?;
        Ok(self.ident_at(tok))
    }

    pub(crate) fn ident_tok(&mut self) -> Result<Token, ParseError> {
        let tok = self.peek();
        if tok.kind == TokenKind::Ident {
            self.pos += 1;
            Ok(tok)
        } else {
            Err(self.error(
                tok,
                format!("expected an identifier, found `{}`", self.text_of(tok)),
                None,
            ))
        }
    }
}
