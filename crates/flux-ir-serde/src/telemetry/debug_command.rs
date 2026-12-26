//! The `0x11` DebugCommand frame (Server → Host, Appendix D §D.12).
//!
//! One control command (`Pause`, `Resume`, `Step`, `SetBreakpoint`, …)
//! driving VM execution, with a monotonic `command_id` the host echoes in its
//! response. The frame layout is
//! `MAGIC(4) version(1) kind(0x11) command_id(4) payload_len(2) payload`.

use crate::frame::{MAGIC, PROTOCOL_VERSION, PROTOCOL_VERSION_MIN};
use crate::wire::{Reader, WireError, Writer};

use super::FRAME_DEBUG_COMMAND;

/// A control command sent from the DevTools to the host VM.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum DebugCommand {
    /// Pause VM execution immediately.
    Pause,
    /// Resume VM execution.
    Resume,
    /// Execute exactly one VM instruction, then pause.
    Step,
    /// Set a breakpoint at a bytecode offset.
    SetBreakpoint {
        /// Bytecode offset to halt at.
        bytecode_offset: u32,
    },
    /// Remove a breakpoint.
    ClearBreakpoint {
        /// Bytecode offset to clear.
        bytecode_offset: u32,
    },
    /// Request a full state snapshot (base state for time-travel, ADR-0042).
    RequestSnapshot,
}

/// Tag byte for [`DebugCommand::Pause`].
const CMD_PAUSE: u8 = 0x01;
/// Tag byte for [`DebugCommand::Resume`].
const CMD_RESUME: u8 = 0x02;
/// Tag byte for [`DebugCommand::Step`].
const CMD_STEP: u8 = 0x03;
/// Tag byte for [`DebugCommand::SetBreakpoint`].
const CMD_SET_BREAKPOINT: u8 = 0x04;
/// Tag byte for [`DebugCommand::ClearBreakpoint`].
const CMD_CLEAR_BREAKPOINT: u8 = 0x05;
/// Tag byte for [`DebugCommand::RequestSnapshot`].
const CMD_REQUEST_SNAPSHOT: u8 = 0x06;

impl DebugCommand {
    /// Encodes the command payload (without the frame header) into `w`.
    fn encode_payload(&self, w: &mut Writer) {
        match self {
            DebugCommand::Pause => w.u8(CMD_PAUSE),
            DebugCommand::Resume => w.u8(CMD_RESUME),
            DebugCommand::Step => w.u8(CMD_STEP),
            DebugCommand::SetBreakpoint { bytecode_offset } => {
                w.u8(CMD_SET_BREAKPOINT);
                w.u32(*bytecode_offset);
            }
            DebugCommand::ClearBreakpoint { bytecode_offset } => {
                w.u8(CMD_CLEAR_BREAKPOINT);
                w.u32(*bytecode_offset);
            }
            DebugCommand::RequestSnapshot => w.u8(CMD_REQUEST_SNAPSHOT),
        }
    }

    /// Decodes a command payload (the bytes following `payload_len`).
    fn decode_payload(r: &mut Reader<'_>) -> Result<DebugCommand, WireError> {
        let tag = r.u8("debug_command.tag")?;
        match tag {
            CMD_PAUSE => Ok(DebugCommand::Pause),
            CMD_RESUME => Ok(DebugCommand::Resume),
            CMD_STEP => Ok(DebugCommand::Step),
            CMD_SET_BREAKPOINT => {
                let bytecode_offset = r.u32("debug_command.bp.offset")?;
                Ok(DebugCommand::SetBreakpoint { bytecode_offset })
            }
            CMD_CLEAR_BREAKPOINT => {
                let bytecode_offset = r.u32("debug_command.bp.clear")?;
                Ok(DebugCommand::ClearBreakpoint { bytecode_offset })
            }
            CMD_REQUEST_SNAPSHOT => Ok(DebugCommand::RequestSnapshot),
            other => Err(WireError::InvalidTag {
                tag: other,
                context: "debug_command",
                at: r.pos() - 1,
            }),
        }
    }
}

/// A decoded `DebugCommand` frame (Appendix D §D.12, kind `0x11`).
#[derive(Clone, Debug, PartialEq)]
pub struct DebugCommandFrame {
    /// Protocol version.
    pub version: u8,
    /// Monotonic command identifier (echoed by the host in its response).
    pub command_id: u32,
    /// The decoded command.
    pub command: DebugCommand,
}

impl DebugCommandFrame {
    /// Builds a `DebugCommand` frame for `command` with `command_id`.
    #[must_use]
    pub fn new(command_id: u32, command: DebugCommand) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            command_id,
            command,
        }
    }

    /// Encodes this frame per Appendix D §D.12 (kind `0x11`).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        // Compute the payload length first by encoding into a scratch writer.
        let mut scratch = Writer::new();
        self.command.encode_payload(&mut scratch);
        let payload = scratch.into_vec();

        let mut w = Writer::new();
        w.set_version(self.version);
        w.u32(MAGIC);
        w.u8(self.version);
        w.u8(FRAME_DEBUG_COMMAND);
        w.u32(self.command_id);
        w.u16_len(payload.len(), "telemetry.payload");
        w.bytes(&payload);
        w.into_vec()
    }

    /// Decodes a `DebugCommand` frame, or `None` if malformed / wrong kind.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<DebugCommandFrame> {
        let mut r = Reader::new(bytes);
        let magic = r.u32("debugcmd.magic").ok()?;
        if magic != MAGIC {
            return None;
        }
        let version = r.u8("debugcmd.version").ok()?;
        if !(PROTOCOL_VERSION_MIN..=PROTOCOL_VERSION).contains(&version) {
            return None;
        }
        let kind = r.u8("debugcmd.kind").ok()?;
        if kind != FRAME_DEBUG_COMMAND {
            return None;
        }
        let command_id = r.u32("debugcmd.id").ok()?;
        let payload_len = r.u16("debugcmd.payload_len").ok()? as usize;
        let payload = r.take(payload_len, "debugcmd.payload").ok()?;
        let mut inner = Reader::new(payload);
        let command = DebugCommand::decode_payload(&mut inner).ok()?;
        Some(DebugCommandFrame {
            version,
            command_id,
            command,
        })
    }
}
