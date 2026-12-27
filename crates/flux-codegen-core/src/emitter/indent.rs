//! Indentation whitespace for [`Emitter`]: the per-backend prefix tables and
//! the process-global memo for depths beyond the tables.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use super::Emitter;
use crate::backend::Backend;

impl<'a, B: Backend> Emitter<'a, B> {
    /// Returns the whitespace prefix for `indent` levels (each level =
    /// `INDENT_UNIT` spaces).
    ///
    /// Fast path: the pre-computed tables cover the common depths (0..=16)
    /// with zero allocation and zero locking.
    ///
    /// Slow path (indent >= 17): previously `Box::leak`ed a fresh string
    /// *per call* — a deep component emitting 1 000 lines at level 20
    /// leaked 1 000 copies, growing without bound proportional to output
    /// size. Now the leaked strings are memoized once per (unit, depth)
    /// pair for the process lifetime, so the leak is bounded by the number
    /// of *distinct* indent levels the emitter ever produces.
    ///
    /// Kept as a free-standing associated function (no `self`) so the
    /// dozens of existing `Self::indent_prefix(indent)` call sites stay
    /// untouched; the memo table is a process-global.
    pub(crate) fn indent_prefix(indent: usize) -> &'static str {
        const KOTLIN_TABLE: &[&str] = &[
            "",
            "    ",
            "        ",
            "            ",
            "                ",
            "                    ",
            "                        ",
            "                            ",
            "                                ",
            "                                    ",
            "                                        ",
            "                                            ",
            "                                                ",
            "                                                    ",
            "                                                        ",
            "                                                            ",
            "                                                                ",
        ];
        const SWIFT_TABLE: &[&str] = &[
            "",
            " ",
            "  ",
            "   ",
            "    ",
            "     ",
            "      ",
            "       ",
            "        ",
            "         ",
            "          ",
            "           ",
            "            ",
            "             ",
            "              ",
            "               ",
            "                ",
        ];
        let table: &[&str] = if B::INDENT_UNIT == 4 {
            KOTLIN_TABLE
        } else {
            SWIFT_TABLE
        };
        if let Some(s) = table.get(indent).copied() {
            return s;
        }
        static MEMO: OnceLock<Mutex<HashMap<(usize, usize), &'static str>>> = OnceLock::new();
        let memo = MEMO.get_or_init(|| Mutex::new(HashMap::new()));
        let key = (B::INDENT_UNIT, indent);
        let mut guard = memo.lock().expect("indent memo mutex poisoned");
        if let Some(&s) = guard.get(&key) {
            return s;
        }
        let s: &'static str = Box::leak(" ".repeat(indent * B::INDENT_UNIT).into_boxed_str());
        guard.insert(key, s);
        s
    }
}
