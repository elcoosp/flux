//! String opcode family: `STR_INTERN`/`STR_EQ`/`STR_LEN`/`STR_CONCAT` and
//! `TO_STRING`, plus the value-rendering and synthetic-id helpers they share.
//! Split out of the former monolithic `exec_tail` dispatch (FLUX-088); every
//! arm body is verbatim.

use flux_syntax::opcode::Opcode;
use flux_syntax::{StringTable, Value};

use super::expect::{expect_str, expect_strs};
use super::memory_pool::AllocationPool;
use crate::decode::Instruction;
use crate::error::VmError;

/// `STR_INTERN`/`STR_EQ`/`STR_LEN`/`STR_CONCAT`/`TO_STRING`.
pub(crate) fn step(
    op: Opcode,
    instr: &Instruction,
    regs: &mut [Value; 16],
    off: u32,
    strings: &StringTable,
    pool: &mut AllocationPool,
) -> Result<(), VmError> {
    let dst = usize::from(instr.u8(0));
    match op {
        Opcode::StrIntern => {
            regs[dst] = Value::Str(instr.u32(1));
        }
        Opcode::StrEq => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let a = regs[usize::from(instr.u8(1))].clone();
            let b = regs[usize::from(instr.u8(2))].clone();
            let (x, y) = expect_strs(a, b, off)?;
            regs[dst] = Value::Bool(x == y);
        }
        Opcode::StrLen => {
            // Audit H23: returns the real byte length of the interned string
            // (Appendix E §E.5). Strings missing from the table degrade to
            // length 0, matching the host contract's missing-string policy.
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let id = expect_str(regs[usize::from(instr.u8(1))].clone(), off)?;
            let len = strings.resolve(id).map(|s| s.len() as i64).unwrap_or(0);
            regs[dst] = Value::Int(len);
        }
        Opcode::StrConcat => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            pool.charge_value(&regs[usize::from(instr.u8(2))], off)?;
            let a = regs[usize::from(instr.u8(1))].clone();
            let b = regs[usize::from(instr.u8(2))].clone();
            let (x, y) = expect_strs(a, b, off)?;
            // Resolve both operands to real text via the intern table (matching
            // the Swift/Kotlin `TableStringResolver`). IDs not present in the
            // table — e.g. synthetic ids from `TO_STRING` — degrade to their
            // decimal rendering, matching the oracle's no-table rendering policy
            // (§3.8). The joined text is then assigned a fresh synthetic id so
            // the result is deterministic within a single run, mirroring
            // `synthetic_str_id`. This replaces the old `x*10_000_000 + y`
            // proxy, which silently wrapped on 32-bit overflow (audit P3:
            // StrConcat no longer relies on wrapping arithmetic).
            // Every materialization charges the pool (ADR-0060): the two
            // resolved copies, then the joined text — charged *before* the
            // `format!` allocates it, so an `x = x + x` doubling loop faults
            // at the pool ceiling instead of growing the table without bound.
            let x_text = strings
                .resolve(x)
                .map(str::to_owned)
                .unwrap_or_else(|| x.to_string());
            pool.charge_bytes(u64::try_from(x_text.len()).unwrap_or(u64::MAX), off)?;
            let y_text = strings
                .resolve(y)
                .map(str::to_owned)
                .unwrap_or_else(|| y.to_string());
            pool.charge_bytes(u64::try_from(y_text.len()).unwrap_or(u64::MAX), off)?;
            let joined_len = x_text.len() + y_text.len();
            pool.charge_bytes(u64::try_from(joined_len).unwrap_or(u64::MAX), off)?;
            let joined = format!("{x_text}{y_text}");
            regs[dst] = Value::Str(synthetic_str_id(&joined));
        }
        Opcode::ToString => {
            pool.charge_value(&regs[usize::from(instr.u8(1))], off)?;
            let rendered = render_value(regs[usize::from(instr.u8(1))].clone());
            pool.charge_bytes(u64::try_from(rendered.len()).unwrap_or(u64::MAX), off)?;
            regs[dst] = Value::Str(synthetic_str_id(&rendered));
        }
        _ => unreachable!(),
    }
    Ok(())
}

/// Renders `value` as the text `TO_STRING` (0xD0) produces. The production
/// runtimes render the same shapes; only `Value::Str` differs, because the
/// oracle has no live string table and therefore cannot resolve an id back to
/// its text (it renders the id, which the vectors pin).
pub(crate) fn render_value(value: Value) -> String {
    match value {
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format_float(f),
        Value::Bool(b) => b.to_string(),
        Value::Str(id) => id.to_string(),
        Value::Null => "null".to_owned(),
        Value::HandlerRef(id) => format!("handler({id})"),
        Value::List(items) => {
            let rendered: Vec<String> = items.into_iter().map(render_value).collect();
            format!("[{}]", rendered.join(", "))
        }
        Value::Record(fields) => {
            let rendered: Vec<String> = fields
                .into_iter()
                .map(|(idx, v)| format!("{idx}: {}", render_value(v)))
                .collect();
            format!("{{{}}}", rendered.join(", "))
        }
        // `Value` is `#[non_exhaustive]`: a variant added later has no agreed
        // rendering across the three runtimes yet, so it renders as `null`
        // rather than silently inventing text the hosts would not reproduce.
        _ => "null".to_owned(),
    }
}

/// Formats a float the way every runtime must: an integral value keeps a single
/// fractional digit (`1.0`), so Rust, Swift and Kotlin agree byte for byte.
fn format_float(f: f64) -> String {
    if f.is_finite() && f.fract() == 0.0 {
        format!("{f:.1}")
    } else {
        f.to_string()
    }
}

/// Derives the [`flux_syntax::StringId`] the oracle assigns to text it had to
/// synthesise. The oracle owns no string table, so it interns into the reserved
/// high half (mirroring the hosts' reverse-intern range) via FNV-1a. This keeps
/// `TO_STRING` deterministic and self-consistent within one program run.
pub(crate) fn synthetic_str_id(text: &str) -> flux_syntax::StringId {
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in text.as_bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    0x8000_0000 | (hash & 0x7FFF_FFFF)
}
