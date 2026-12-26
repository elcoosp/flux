//! `match` lowering: per-arm tag/value tests, `MATCH_TAG` emission and jump
//! patching (audit C4: literal arms compare values, not just type tags).

use flux_parser::{Expr, ExprKind, MatchArm, MatchPattern, MatchPatternKind};
use flux_syntax::Value;
use flux_syntax::opcode::raw;

use super::emitter::Emitter;
use super::error::{HandlerCompileError, variant_tag};

/// The test a match arm's pattern applies to a scrutinee. Returned by
/// `match_test_for_pattern` and consumed by `emit_match_arm_test` /
/// `compile_match` (audit C4: literal arms compare values, not just type tags).
#[derive(Debug)]
pub(super) enum ArmTest {
    /// Type-only gate: `Variant` patterns match when the scrutinee's tag
    /// equals `tag` (the variant's declaration-order index).
    Tag(u32),
    /// Type gate + value equality: `Literal(lit)` patterns match when the
    /// scrutinee's type tag equals `tag` AND the scrutinee equals `value`.
    /// This prevents `match n { 1 => A, 2 => B }` from compiling both arms
    /// to the same `MATCH_TAG` (which would always match the first arm).
    TagAndValue { tag: u32, value: Expr },
}

impl Emitter<'_> {
    /// Emits a `match` expression over a scrutinee value.
    ///
    /// For every arm we emit a test (via `emit_match_arm_test`) that jumps to
    /// that arm's body on a match and falls through on a miss. Because the body
    /// directly follows the test, an explicit `JUMP` is emitted right after the
    /// test so a miss skips the body and lands on the next arm's test (or the
    /// shared end for the last arm):
    ///   <test arm_i>                      ; jump to body on match
    ///   JUMP L_test_{i+1}                 ; miss → next arm (or L_end if last)
    /// L_body_i:
    ///   <body_i>
    ///   JUMP L_end
    /// L_end:
    ///
    /// `Wildcard` and `Guard` patterns match unconditionally: they have no test,
    /// so the body is emitted inline (any unmatched value runs it).
    pub(super) fn compile_match(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchArm],
    ) -> Result<(), HandlerCompileError> {
        let reg = self.compile_value(scrutinee)?;
        let n = arms.len();
        let mut pending_fall: Option<(usize, usize, usize)> = None;
        let mut skip_labels = Vec::with_capacity(n);
        for (i, arm) in arms.iter().enumerate() {
            let test = self.match_test_for_pattern(&arm.pattern)?;
            let guard = self.emit_match_arm_test(reg, &test)?;
            let fall = self.jump_placeholder(raw::JUMP, 0);
            // The previous arm's fall-through lands on this test.
            if let Some(prev) = pending_fall.take() {
                self.patch_jump(prev)?;
            }
            self.patch_jump(guard)?;
            self.compile_block_or_expr(&arm.body)?;
            // After the body, skip the remaining arms.
            skip_labels.push(self.jump_placeholder(raw::JUMP, 0));
            // Last arm's fall-through resolves to the shared end; others chain to the next test.
            if i + 1 < n {
                pending_fall = Some(fall);
            } else {
                skip_labels.push(fall);
            }
        }
        // Every `JUMP L_end` (and the last arm's fall-through) resolves to here.
        for skip in skip_labels {
            self.patch_jump(skip)?;
        }
        Ok(())
    }

    /// Resolves the test a pattern applies to a scrutinee.
    ///
    /// For `Variant` patterns, the test is a single `MATCH_TAG` against the
    /// variant's declaration-order tag.
    ///
    /// For `Literal` patterns (audit C4), the test is `MATCH_TAG` against the
    /// type tag followed by an equality check against the literal *value* —
    /// otherwise `match n { 1 => A, 2 => B }` would compile both arms to the
    /// same `MATCH_TAG` and always match the first.
    ///
    /// `Wildcard` and `Guard` patterns match unconditionally (no test).
    pub(super) fn match_test_for_pattern(
        &self,
        pattern: &MatchPattern,
    ) -> Result<ArmTest, HandlerCompileError> {
        match &pattern.kind {
            MatchPatternKind::Variant { name, .. } => {
                let tag = variant_tag(name.name.as_str());
                Ok(ArmTest::Tag(tag))
            }
            MatchPatternKind::Literal(lit) => {
                let tag = match &lit.kind {
                    ExprKind::Int(_) => u32::from(Value::Int(0).tag()),
                    ExprKind::Bool(_) => u32::from(Value::Bool(false).tag()),
                    ExprKind::Float(_) => u32::from(Value::Float(0.0).tag()),
                    ExprKind::Str(_) => {
                        u32::from(Value::Str(flux_syntax::StringId::from(0u32)).tag())
                    }
                    other => {
                        return Err(HandlerCompileError::new(
                            format!("unsupported literal match pattern in handler: {other:?}"),
                            lit.span,
                        ));
                    }
                };
                Ok(ArmTest::TagAndValue {
                    tag,
                    value: lit.clone(),
                })
            }
            other => Err(HandlerCompileError::new(
                format!("unsupported match pattern in handler: {other:?}"),
                pattern.span,
            )),
        }
    }

    /// Emits the test+branch for one match arm, returning the jump placeholder
    /// that the caller must patch to skip this arm's body when the test fails.
    ///
    /// For `TagAndValue`, emits:
    ///   MATCH_TAG scr, type_tag, L_body    ; wrong type → fall through
    ///   <load literal> → lit_reg
    ///   EQ_OP eq_reg, scr, lit_reg         ; wrong value → fall through
    ///   JUMP L_body_past_eq                ; value matched → enter body
    /// L_body_past_eq is the label the caller patches to land inside the body.
    pub(super) fn emit_match_arm_test(
        &mut self,
        scrutinee_reg: u8,
        test: &ArmTest,
    ) -> Result<(usize, usize, usize), HandlerCompileError> {
        match test {
            ArmTest::Tag(tag) => {
                // Simple tag-only test.
                let index = self.code.len();
                let target_byte_offset = index + 6;
                let len = 10;
                self.code.push(raw::MATCH_TAG);
                self.code.push(scrutinee_reg);
                self.code.extend_from_slice(&tag.to_le_bytes());
                self.code.extend_from_slice(&[0u8; 4]);
                debug_assert_eq!(self.code.len() - index, len);
                Ok((index, target_byte_offset, len))
            }
            ArmTest::TagAndValue { tag, value } => {
                // Type gate + value equality (audit C4).
                let index = self.code.len();
                // MATCH_TAG scr, tag, L_body
                self.code.push(raw::MATCH_TAG);
                self.code.push(scrutinee_reg);
                self.code.extend_from_slice(&tag.to_le_bytes());
                let _tag_target_offset = self.code.len();
                self.code.extend_from_slice(&[0u8; 4]); // patched to L_body
                // Load the literal value.
                let lit_reg = self.emit_load_literal(value)?;
                // EQ compare: result = (scrutinee == literal)
                let eq_reg = self.emit_eq_compare(&value.kind, scrutinee_reg, lit_reg)?;
                // COND_JUMP_NOT eq_reg, L_body  (enter body when equal)
                self.code.push(raw::COND_JUMP_NOT);
                self.code.push(eq_reg);
                let eq_target_offset = self.code.len();
                self.code.extend_from_slice(&[0u8; 4]); // patched to L_body
                // Fall-through (type or value mismatch) → next arm.
                // Return the eq jump as the one to patch to skip the body.
                Ok((index, eq_target_offset, 10))
            }
        }
    }
}
