package dev.flux.host.wire

/**
 * Builds the `Hello` handshake frame the dev server requires before it replies
 * with an `Init` (Appendix D §D.12.1). The byte layout matches
 * `flux_ir_serde::HelloFrame::to_bytes` exactly:
 *
 * ```
 * MAGIC(u32 LE = 0x465C5558) | version(u8 = 3) | kind(u8 = 0x01)
 *   | platform(u32 len + utf8) | device(u32 len + utf8)
 *   | cap_count(u16) [cap triples…] | token(u32 len + utf8)
 * ```
 *
 * String lengths are u32 in wire v3 (ADR-0059); the server's Hello decoder
 * dispatches on the version byte, so the prefix width MUST match it.
 *
 * Sending this on socket open is what lets the server answer with the full tree;
 * without it the connection hangs at "connecting" forever (the server only
 * fans out `Init` after a valid `Hello`). The trailing `token` field is optional
 * on the wire: an empty token is written as a zero-length string and means "no
 * token presented" (the server only requires a match when started with
 * `--token`).
 *
 * @property platform host platform string, e.g. `"android"`.
 * @property device device model string, e.g. `"Pixel 5"`.
 * @property userModules the FLUX-046 user-capability modules this build
 *   registered (name, derived id, method features), appended after the
 *   framework table so the server's `is_satisfied` check can match a
 *   user-declared `capability Notes { ... }` against what the host resolves.
 * @property token optional pairing token; the server rejects the handshake
 *   unless it was started with the same `--token`. Pass `null` for an open
 *   localhost session.
 * @return the wire bytes of the `Hello` frame.
 */
public fun helloFrameBytes(
    platform: String,
    device: String,
    token: String? = null,
    userModules: List<Triple<String, UInt, List<String>>> = emptyList(),
): ByteArray {
    val out = ArrayList<Byte>()
    // MAGIC "FLUX" little-endian (u32 = 0x465C5558): 0x58 0x55 0x5C 0x46.
    out.add(0x58.toByte())
    out.add(0x55.toByte())
    out.add(0x5C.toByte())
    out.add(0x46.toByte())
    out.add(3) // protocol version (must match flux_ir_serde::PROTOCOL_VERSION = 3, iOS sends 0x03)
    out.add(0x01) // FrameKind::Hello
    writeStr(out, platform)
    writeStr(out, device)
    // cap_count (u16 LE) + capability triples (name, version u32, features).
    // Framework caps come from the generated IDL table; user capabilities
    // (FLUX-046 native-module wrappers registered by this build) are appended
    // after them so the server's `is_satisfied` check sees every capability
    // this host can actually resolve.
    val caps = advertisedCapabilities + userModules
    out.add((caps.size and 0xFF).toByte())
    out.add(((caps.size ushr 8) and 0xFF).toByte())
    for ((name, version, features) in caps) {
        writeStr(out, name)
        out.add((version.toInt() and 0xFF).toByte())
        out.add(((version.toInt() ushr 8) and 0xFF).toByte())
        out.add(((version.toInt() ushr 16) and 0xFF).toByte())
        out.add(((version.toInt() ushr 24) and 0xFF).toByte())
        out.add((features.size and 0xFF).toByte())
        out.add(((features.size ushr 8) and 0xFF).toByte())
        for (feature in features) writeStr(out, feature)
    }
    // Pairing token (u32 len + utf8 in v3), appended last for backward compatibility.
    // An absent token is written as a zero-length string.
    writeStr(out, token ?: "")
    return out.toByteArray()
}

// ===== GENERATED-BEGIN (derived from flux-devserver capability_idl; do not edit) =====
private val idlCapabilities: List<Triple<String, UInt, List<Pair<String, UInt>>>> = listOf(
    Triple("Camera", 1u, listOf(
        "takePicture" to 1u,
        "startPreview" to 2u,
        "stopPreview" to 3u,
    )),
    Triple("Storage", 2u, listOf(
        "setItem" to 1u,
        "getItem" to 2u,
        "removeItem" to 3u,
        "devReferenceAsync" to 99u,
    )),
    Triple("RouterNav", 3u, listOf(
        "navigate" to 1u,
    )),
    Triple("Clipboard", 4u, listOf(
        "setString" to 1u,
        "getString" to 2u,
    )),
    Triple("Geolocation", 5u, listOf(
        "getCurrentPosition" to 1u,
    )),
    Triple("Push", 6u, listOf(
        "registerForNotifications" to 1u,
        "scheduleNotification" to 2u,
    )),
    Triple("Biometric", 7u, listOf(
        "authenticate" to 1u,
    )),
    Triple("Background", 8u, listOf(
        "schedule" to 1u,
    )),
    Triple("FileSystem", 9u, listOf(
        "readAsString" to 1u,
        "writeAsString" to 2u,
        "delete" to 3u,
    )),
    Triple("DeepLink", 10u, listOf(
        "openURL" to 1u,
    )),
    Triple("Sensors", 11u, listOf(
        "read" to 1u,
    )),
    Triple("WebView", 12u, listOf(
        "load" to 1u,
        "evaluate" to 2u,
        "sendMessage" to 3u,
    )),
    Triple("NativeModule", 13u, listOf(
        "invoke" to 1u,
    )),
    Triple("Http", 14u, listOf(
        "fetch" to 1u,
        "getJson" to 2u,
        "postJson" to 3u,
    )),
    Triple("Persist", 15u, listOf(
        "put" to 1u,
        "get" to 2u,
        "query" to 3u,
        "delete" to 4u,
    )),
)
// ===== GENERATED-END =====


/**
 * The capabilities this host build advertises (Appendix D §D.12.1, §24.4),
 * as `(name, version, features)` triples. The dev server validates the set
 * against the compiled `.flux` requirements; a mismatch is a clear `Error`
 * frame rather than a silent runtime fault. The ids/names here are generated
 * from the framework's capability IDL and match the native `CapabilityRegistry`
 * table and `stdlib/capabilities.flux`.
 */
public val advertisedCapabilities: List<Triple<String, UInt, List<String>>> =
    idlCapabilities.map { (name, version, methods) -> Triple(name, version, methods.map { it.first }) }

private fun writeStr(
    out: ArrayList<Byte>,
    s: String,
) {
    val bytes = s.toByteArray(Charsets.UTF_8)
    // u32 LE length prefix (wire v3, ADR-0059) — matches the version byte (3)
    // this Hello frame carries; the server decoder dispatches on it.
    out.add((bytes.size and 0xFF).toByte())
    out.add(((bytes.size ushr 8) and 0xFF).toByte())
    out.add(((bytes.size ushr 16) and 0xFF).toByte())
    out.add(((bytes.size ushr 24) and 0xFF).toByte())
    out.addAll(bytes.toList())
}
