//! Handshake seeds (FLUX-088 slice 46): the `Hello` frames a real host sends
//! first — with and without the dev-pairing token — built through the
//! production `Frame::hello*` API so the bytes match the dev server.

use std::path::Path;

use flux_ir_serde::Frame;


/// Emits the two handshake seeds.
pub fn emit(dir: &Path) {
    let hello = Frame::hello(
        "ios",
        "iPhone17,2",
        &[
            ("storage".into(), 1, vec!["sync".into()]),
            ("http".into(), 1, vec!["async".into()]),
            ("persist".into(), 1, vec!["sync".into()]),
        ],
    )
    .to_bytes();
    super::emit(dir, "hello_ios", &hello);

    let hello_token = Frame::hello_with_token(
        "android",
        "Pixel9",
        &[("storage".into(), 1, vec!["sync".into()])],
        "dev-pairing-token-0123",
    )
    .to_bytes();
    super::emit(dir, "hello_android_token", &hello_token);
}
