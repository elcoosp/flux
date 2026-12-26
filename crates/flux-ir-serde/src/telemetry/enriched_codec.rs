//! The enriched telemetry event wire codec (ADR-0039, Appendix D §D.12).
//!
//! Same length-prefixed union shape as the raw codec
//! ([`super::event_codec`]), with the optional `source_span` field appended
//! to every span-carrying variant before the back-patched length lands.

use crate::wire::{Reader, WireError, Writer, decode_value, encode_value};
use flux_syntax::Value;

use super::core::{Rect, decode_optional_span, decode_str, encode_optional_span, encode_str};
use super::enriched::EnrichedTelemetryEvent;
use super::event::{
    EVENT_HANDLER_INVOCATION, EVENT_NETWORK_REQUEST, EVENT_NETWORK_RESPONSE, EVENT_PERF_RECORD,
    EVENT_SIGNAL_WRITE, EVENT_VIEW_MUTATION, EVENT_VM_STEP,
};

impl EnrichedTelemetryEvent {
    /// Encodes this enriched event into `w` as a length-prefixed union.
    pub(super) fn encode_into(&self, w: &mut Writer) {
        let start = w.buf_len();
        w.u32(0);
        match self {
            EnrichedTelemetryEvent::VmStep {
                bytecode_offset,
                opcode,
                registers,
                gas_remaining,
                source_span,
            } => {
                w.u8(EVENT_VM_STEP);
                w.u32(*bytecode_offset);
                w.u8(*opcode);
                for reg in registers.iter() {
                    // Scaffold: event encoder returns `()`; length overflow
                    // in a register value panics with context (audit H14).
                    encode_value(w, reg)
                        .expect("vm_step.register: value exceeds wire length limits");
                }
                w.u32(*gas_remaining);
                encode_optional_span(w, *source_span);
            }
            EnrichedTelemetryEvent::SignalWrite {
                signal_id,
                old_value,
                new_value,
                triggered_effect_ids,
                source_span,
            } => {
                w.u8(EVENT_SIGNAL_WRITE);
                w.u32(*signal_id);
                encode_value(w, old_value)
                    .expect("signal_write.old: value exceeds wire length limits");
                encode_value(w, new_value)
                    .expect("signal_write.new: value exceeds wire length limits");
                w.u16_len(triggered_effect_ids.len(), "telemetry.triggered_effect_ids");
                for id in triggered_effect_ids {
                    w.u32(*id);
                }
                encode_optional_span(w, *source_span);
            }
            EnrichedTelemetryEvent::ViewMutation {
                node_id,
                native_view_id,
                parent_id,
                mutation_kind,
                frame,
                source_span,
                component_name,
            } => {
                w.u8(EVENT_VIEW_MUTATION);
                w.u32(*node_id);
                w.u64(*native_view_id);
                w.u32(*parent_id);
                w.u8(*mutation_kind);
                match frame {
                    Some(rect) => {
                        w.u8(1);
                        Rect::encode(w, rect);
                    }
                    None => w.u8(0),
                }
                encode_optional_span(w, *source_span);
                let name_bytes = component_name.as_bytes();
                // Checked (audit H14): a silent `as u32` here would truncate
                // the declared length and desync the decoder's cursor on the
                // very next field.
                w.u32_len_checked(name_bytes.len(), "telemetry.component_name")
                    .expect("component name exceeds u32::MAX bytes");
                w.bytes(name_bytes);
            }
            EnrichedTelemetryEvent::HandlerInvocation {
                handler_id,
                is_start,
                gas_used,
                source_span,
            } => {
                w.u8(EVENT_HANDLER_INVOCATION);
                w.u32(*handler_id);
                w.u8(u8::from(*is_start));
                match gas_used {
                    Some(gas) => {
                        w.u8(1);
                        w.u32(*gas);
                    }
                    None => w.u8(0),
                }
                encode_optional_span(w, *source_span);
            }
            EnrichedTelemetryEvent::NetworkRequest {
                request_id,
                method,
                url,
                body,
                capability_id,
                source_span,
            } => {
                w.u8(EVENT_NETWORK_REQUEST);
                w.u32(*request_id);
                encode_str(w, method);
                encode_str(w, url);
                match body {
                    Some(b) => {
                        w.u8(1);
                        encode_str(w, b);
                    }
                    None => w.u8(0),
                }
                w.u32(*capability_id);
                encode_optional_span(w, *source_span);
            }
            EnrichedTelemetryEvent::NetworkResponse {
                request_id,
                status_code,
                latency_ms,
                body,
                result_kind,
                source_span,
            } => {
                w.u8(EVENT_NETWORK_RESPONSE);
                w.u32(*request_id);
                w.u16(*status_code);
                w.u32(*latency_ms);
                match body {
                    Some(b) => {
                        w.u8(1);
                        encode_str(w, b);
                    }
                    None => w.u8(0),
                }
                w.u8(*result_kind);
                encode_optional_span(w, *source_span);
            }
            EnrichedTelemetryEvent::PerfRecord { json } => {
                w.u8(EVENT_PERF_RECORD);
                encode_str(w, json);
            }
        }
        let end = w.buf_len();
        let len =
            u32::try_from(end - start - 4).expect("enriched event body exceeds u32::MAX bytes");
        w.patch_u32_at(start, len);
    }

    /// Decodes one length-prefixed enriched event from `r`.
    pub(super) fn decode_from(r: &mut Reader<'_>) -> Result<EnrichedTelemetryEvent, WireError> {
        let body_len = r.u32("enriched.event.len")? as usize;
        let body = r.take(body_len, "enriched.event.body")?;
        let mut inner = Reader::new(body);
        let tag = inner.u8("enriched.event.tag")?;
        match tag {
            EVENT_VM_STEP => {
                let bytecode_offset = inner.u32("vm_step.offset")?;
                let opcode = inner.u8("vm_step.opcode")?;
                let mut registers = Box::new(core::array::from_fn(|_| Value::Null));
                for slot in registers.iter_mut() {
                    *slot = decode_value(&mut inner)?;
                }
                let gas_remaining = inner.u32("vm_step.gas")?;
                let source_span = decode_optional_span(&mut inner)?;
                Ok(EnrichedTelemetryEvent::VmStep {
                    bytecode_offset,
                    opcode,
                    registers,
                    gas_remaining,
                    source_span,
                })
            }
            EVENT_SIGNAL_WRITE => {
                let signal_id = inner.u32("signal_write.id")?;
                let old_value = decode_value(&mut inner)?;
                let new_value = decode_value(&mut inner)?;
                let count = inner.u16("signal_write.effects.count")?;
                let mut triggered_effect_ids = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    triggered_effect_ids.push(inner.u32("signal_write.effect")?);
                }
                let source_span = decode_optional_span(&mut inner)?;
                Ok(EnrichedTelemetryEvent::SignalWrite {
                    signal_id,
                    old_value,
                    new_value,
                    triggered_effect_ids,
                    source_span,
                })
            }
            EVENT_VIEW_MUTATION => {
                let node_id = inner.u32("view_mutation.node")?;
                let native_view_id = inner.u64("view_mutation.native")?;
                let parent_id = inner.u32("view_mutation.parent")?;
                let mutation_kind = inner.u8("view_mutation.kind")?;
                let frame = match inner.u8("view_mutation.frame.present")? {
                    0 => None,
                    _ => Some(Rect::decode(&mut inner)?),
                };
                let source_span = decode_optional_span(&mut inner)?;
                let name_len = inner.u32("enriched.view_mutation.name.len")? as usize;
                let name_raw = inner.bytes(name_len, "enriched.view_mutation.name")?;
                let component_name = String::from_utf8_lossy(name_raw).into_owned();
                Ok(EnrichedTelemetryEvent::ViewMutation {
                    node_id,
                    native_view_id,
                    parent_id,
                    mutation_kind,
                    frame,
                    source_span,
                    component_name,
                })
            }
            EVENT_HANDLER_INVOCATION => {
                let handler_id = inner.u32("handler_invocation.id")?;
                let is_start = inner.u8("handler_invocation.is_start")? != 0;
                let gas_used = match inner.u8("handler_invocation.gas.present")? {
                    0 => None,
                    _ => Some(inner.u32("handler_invocation.gas")?),
                };
                let source_span = decode_optional_span(&mut inner)?;
                Ok(EnrichedTelemetryEvent::HandlerInvocation {
                    handler_id,
                    is_start,
                    gas_used,
                    source_span,
                })
            }
            EVENT_NETWORK_REQUEST => {
                let request_id = inner.u32("enriched.network_request.id")?;
                let method = decode_str(&mut inner, "enriched.network_request.method")?;
                let url = decode_str(&mut inner, "enriched.network_request.url")?;
                let body = match inner.u8("enriched.network_request.body.present")? {
                    0 => None,
                    _ => Some(decode_str(&mut inner, "enriched.network_request.body")?),
                };
                let capability_id = inner.u32("enriched.network_request.cap")?;
                let source_span = decode_optional_span(&mut inner)?;
                Ok(EnrichedTelemetryEvent::NetworkRequest {
                    request_id,
                    method,
                    url,
                    body,
                    capability_id,
                    source_span,
                })
            }
            EVENT_NETWORK_RESPONSE => {
                let request_id = inner.u32("enriched.network_response.id")?;
                let status_code = inner.u16("enriched.network_response.status")?;
                let latency_ms = inner.u32("enriched.network_response.latency")?;
                let body = match inner.u8("enriched.network_response.body.present")? {
                    0 => None,
                    _ => Some(decode_str(&mut inner, "enriched.network_response.body")?),
                };
                let result_kind = inner.u8("enriched.network_response.result")?;
                let source_span = decode_optional_span(&mut inner)?;
                Ok(EnrichedTelemetryEvent::NetworkResponse {
                    request_id,
                    status_code,
                    latency_ms,
                    body,
                    result_kind,
                    source_span,
                })
            }
            EVENT_PERF_RECORD => {
                let json = decode_str(&mut inner, "enriched.perf_record.json")?;
                Ok(EnrichedTelemetryEvent::PerfRecord { json })
            }
            other => Err(WireError::InvalidTag {
                tag: other,
                context: "enriched.event",
                at: r.pos() - 1,
            }),
        }
    }
}
