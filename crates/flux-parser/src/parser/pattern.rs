//! Pattern parsing: `match` arms/patterns and `let` destructuring.
//! Split out of the former monolithic `parser.rs` (FLUX-088); the bodies are
//! verbatim.

use flux_syntax::Span;

use crate::ast::{
    ExprKind, LetPattern, MatchArm, MatchPattern, MatchPatternKind, Pattern, StrPart,
};
use crate::error::ParseError;
use crate::lexer::TokenKind;

use super::Parser;
use super::util::lit;
use super::util::unescape;

impl<'s> Parser<'s> {
    pub(crate) fn match_arm(&mut self) -> Result<MatchArm, ParseError> {
        let start = self.peek().start;
        let pattern = self.match_pattern()?;
        self.eat(TokenKind::FatArrow)?;
        let body = self.expr()?;
        Ok(MatchArm {
            pattern,
            body: body.clone(),
            span: Span::new(self.file_id, start as u32, body.span.end),
        })
    }

    fn match_pattern(&mut self) -> Result<MatchPattern, ParseError> {
        let tok = self.peek();
        let kind = if self.at(TokenKind::Star) {
            self.pos += 1;
            MatchPatternKind::Wildcard
        } else if tok.kind == TokenKind::Int {
            self.pos += 1;
            let value = self
                .text_of(tok)
                .parse::<i64>()
                .map_err(|_| self.error(tok, "integer literal out of 64-bit range", None))?;
            MatchPatternKind::Literal(lit(ExprKind::Int(value), self.span_of(tok)))
        } else if tok.kind == TokenKind::Str {
            self.pos += 1;
            MatchPatternKind::Literal(lit(
                ExprKind::Str(vec![StrPart::Text(unescape(self.text_of(tok)))]),
                self.span_of(tok),
            ))
        } else if tok.kind == TokenKind::Ident {
            let name = self.ident()?;
            let mut fields = Vec::new();
            if self.at(TokenKind::LParen) {
                self.eat(TokenKind::LParen)?;
                while !self.at(TokenKind::RParen) {
                    fields.push(self.pattern()?);
                    if !self.try_eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.eat(TokenKind::RParen)?;
            }
            MatchPatternKind::Variant { name, fields }
        } else {
            return Err(self.error(tok, "expected a match pattern", None));
        };
        Ok(MatchPattern {
            kind,
            span: self.span_of(tok),
        })
    }

    pub(crate) fn pattern(&mut self) -> Result<Pattern, ParseError> {
        let tok = self.peek();
        if self.at(TokenKind::Star) {
            self.pos += 1;
            return Ok(Pattern::Wildcard(self.span_of(tok)));
        }
        let id = self.ident()?;
        Ok(Pattern::Ident(id))
    }

    pub(crate) fn let_pattern(&mut self) -> Result<LetPattern, ParseError> {
        if self.at(TokenKind::LParen) {
            self.inc_depth(self.peek())?;
            let result = (|| {
                self.eat(TokenKind::LParen)?;
                let mut parts = Vec::new();
                while !self.at(TokenKind::RParen) {
                    parts.push(self.let_pattern()?);
                    if !self.try_eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.eat(TokenKind::RParen)?;
                Ok(LetPattern::Tuple(parts))
            })();
            self.depth -= 1;
            return result;
        }
        if self.at(TokenKind::LBrace) {
            self.eat(TokenKind::LBrace)?;
            let mut idents = Vec::new();
            while !self.at(TokenKind::RBrace) {
                idents.push(self.ident()?);
                if !self.try_eat(TokenKind::Comma) {
                    break;
                }
            }
            self.eat(TokenKind::RBrace)?;
            return Ok(LetPattern::Record(idents));
        }
        Ok(LetPattern::Ident(self.ident()?))
    }
}
