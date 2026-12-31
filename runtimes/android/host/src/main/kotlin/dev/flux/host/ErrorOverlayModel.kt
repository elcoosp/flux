package dev.flux.host

/**
 * FLUX-028 — the content the native on-device error overlay renders for a
 * [FluxError] (ADR-0057 §2: one visual language on both hosts).
 *
 * The overlay `Composable` in the `:app` module is a thin renderer over this
 * model, so the what/where/stack a developer sees is decided here, in the
 * Android-free `:host` module, and is pinned by plain-JVM tests — the row's
 * "same assertion on a `Composable` preview/test" decision. The iOS mirror is
 * `FluxHost.FluxErrorOverlayModel` (`runtimes/ios/FluxHost/Sources/FluxHost/
 * ErrorOverlay.swift`); both hosts render the same strings for the same error.
 *
 * @property title human title keyed by [FluxErrorKind] ("Flux VM fault").
 * @property kindLabel the wire taxonomy label ("VmError").
 * @property message the what/why/how message, authored server-side (PRD-K §3.11).
 * @property location `path:line:col` when the server shipped an excerpt, else
 *   `file <id>:<line>:<col>` for a bare span, else `null` (no source known).
 * @property snippet the cited source line and caret, when the server shipped an
 *   excerpt.
 * @property callSites the formatted stack through handler dispatch, when the
 *   fault carried one.
 * @property isFatal whether the fault replaces the tree (compile/parse/type/
 *   server) rather than sitting over the last good tree (Appendix E §E.6).
 */
public data class ErrorOverlayModel(
    val title: String,
    val kindLabel: String,
    val message: String,
    val location: String?,
    val snippet: Snippet?,
    val callSites: List<String>,
    val isFatal: Boolean,
) {
    /** The cited source line plus the caret line that marks the offending column. */
    public data class Snippet(
        /** The cited source line, exactly as the server trimmed it. */
        val line: String,
        /** Spaces followed by `^`, positioned under the cited column; `null`
         * when the column is unknown (0). */
        val caret: String?,
    )
}

/** Kinds that replace the tree rather than overlaying the last good one. */
private val FATAL_KINDS =
    setOf(FluxErrorKind.COMPILE, FluxErrorKind.PARSE, FluxErrorKind.TYPE, FluxErrorKind.SERVER)

/** The human title for a fault kind. */
private fun titleFor(kind: FluxErrorKind): String =
    when (kind) {
        FluxErrorKind.COMPILE, FluxErrorKind.PARSE, FluxErrorKind.TYPE, FluxErrorKind.SERVER -> "Flux compile error"
        FluxErrorKind.VM -> "Flux VM fault"
        FluxErrorKind.RUNTIME -> "Flux runtime error"
        FluxErrorKind.CAPABILITY -> "Flux capability error"
        FluxErrorKind.WIRE -> "Flux wire error"
    }

/**
 * The cited line plus caret for [excerpt], clamping the caret to the line so an
 * out-of-range column still renders a visible marker at the line's end.
 */
private fun snippetFor(excerpt: FluxErrorExcerpt?): ErrorOverlayModel.Snippet? {
    if (excerpt == null) return null
    if (excerpt.col == 0u) return ErrorOverlayModel.Snippet(line = excerpt.snippet, caret = null)
    val pad = minOf(excerpt.col.toInt(), excerpt.snippet.length) - 1
    return ErrorOverlayModel.Snippet(line = excerpt.snippet, caret = " ".repeat(pad.coerceAtLeast(0)) + "^")
}

/**
 * Derives the overlay content for [this] fault.
 *
 * A server-computed excerpt (ADR-0057) wins over the bare span because it
 * carries the resolved path and a real `line:col`; a bare span is rendered as
 * `file <id>:<line>:<col>`, and a fault with neither shows no location.
 */
public fun FluxError.toOverlayModel(): ErrorOverlayModel =
    ErrorOverlayModel(
        title = titleFor(kind),
        kindLabel = kind.raw,
        message = message,
        location =
            excerpt?.let { "${it.path}:${it.line}:${it.col}" }
                ?: span?.let { "file ${it.fileId}:${it.line}:${it.col}" },
        snippet = snippetFor(excerpt),
        callSites = callSites,
        isFatal = kind in FATAL_KINDS,
    )
