// main.flux — the FLUX-046 native-module escape hatch reference app.
//
// This is the USER half of the escape-hatch story the row pins: a project
// DECLARES its own capability (`capability Notes` — a name outside the frozen
// framework manifest) and calls it from a handler. The compiler resolves the
// call to the shared derivation (`deriveCapabilityId("Notes") == 0x1B6A`,
// `deriveMethodId("add") == 0x1274`) into the reserved user band, and the
// native hosts that registered the wrapper under exactly those derived ids
// perform the real side effect (an append to the app's notes file on disk).
//
// The HOST half — registering the wrapper, the `.native` grant, and the
// per-platform binding snippets — is documented in the native-modules guide
// (`flux-docs/src/content/docs/guides/native-modules.mdx`). The reference
// wrapper itself lives in
// `runtimes/android/host/src/main/kotlin/dev/flux/host/vm/NotesModule.kt` and
// `runtimes/ios/FluxHost/Sources/FluxHost/NotesModule.swift`; the wire ids are
// pinned identically in the Kotlin, Swift, and Rust-oracle tests.

capability Notes {
    fn add(note: String) -> Bool
}

compo NotesApp
    state taps: Int = 0
    state saved: Bool = false

    Column gap: 12.0
        Text text: "notes saved: {taps}"
        Button text: "Save note", onPress: || { saved = Notes.add("sticky note") }
        Text text: "{saved}"
