package dev.flux.app

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.flux.host.ErrorOverlayModel
import dev.flux.host.toOverlayModel

/**
 * FLUX-028 / FLUX-075 (LANE-O) — native on-device error overlay.
 *
 * Renders the unified [FluxError] (ADR-0057) with the visual language shared
 * with iOS: a severity-tinted card showing the kind, the what/why/how message,
 * the cited `path:line:col`, a monospaced source snippet with a caret under the
 * offending column, and the dispatch stack. What the card says is decided by
 * [toOverlayModel] in the Android-free `:host` module (and pinned there by
 * `ErrorOverlayModelTest`), so this Composable only lays it out.
 *
 * Per AGENTS.md Appendix E §E.6 it is a native Composable, never a webview, and
 * never a crash. It is deliberately not gated on `BuildConfig.DEBUG`: the
 * executor reports malformed frames and undecodable handlers in every build
 * type, and ADR-0057 §4 requires a host that cannot decode a frame to refuse
 * with a red banner rather than mis-decode. A codegen'd release app carries no
 * executor at all (AGENTS.md §0.1). ADR-0049 does not apply (these are new
 * Android-native types).
 */

/** Material tokens for the overlay. */
private object OverlayTokens {
    val surfaceRed = Color(0xFFB00020)
    val onSurface = Color(0xFFFFFFFF)
    val snippetBg = Color(0x33FFFFFF)
    val caret = Color(0xFFFFD400)
}

/**
 * Presents a dev-mode [error]. Two tiers (ADR-0057):
 * - [fullScreen] = true → fatal compile/parse error that blanks the tree (Appendix E §E.6
 *   keeps the last good tree, so this is only used when there is no tree to keep).
 * - [fullScreen] = false → bottom card for VM/wire faults that keep the last good
 *   tree on screen.
 *
 * Safe to call repeatedly; it only updates content.
 */
@Composable
public fun ErrorOverlay(
    error: FluxError,
    modifier: Modifier = Modifier,
    fullScreen: Boolean = false,
) {
    val model = error.toOverlayModel()
    val alignment = if (fullScreen) Alignment.TopStart else Alignment.BottomCenter
    Box(modifier = modifier.fillMaxSize(), contentAlignment = alignment) {
        OverlayCard(model, fullScreen)
    }
}

/** The tinted surface holding the overlay's lines, full-bleed or as a card. */
@Composable
private fun OverlayCard(
    model: ErrorOverlayModel,
    fullScreen: Boolean,
) {
    Surface(
        color = OverlayTokens.surfaceRed,
        shape = if (fullScreen) RoundedCornerShape(0.dp) else RoundedCornerShape(12.dp),
        modifier =
            if (fullScreen) {
                Modifier.fillMaxSize()
            } else {
                Modifier
                    .fillMaxWidth(0.96f)
                    .padding(bottom = 12.dp)
            },
    ) {
        Column(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OverlayHeader(model)
            Text(
                model.message,
                style = MaterialTheme.typography.titleSmall,
                color = OverlayTokens.onSurface,
            )
            model.location?.let { location ->
                Text(location, style = MaterialTheme.typography.bodySmall, color = OverlayTokens.onSurface)
            }
            model.snippet?.let { OverlaySnippet(it) }
            OverlayStack(model.callSites)
        }
    }
}

/** The human title plus the wire kind label. */
@Composable
private fun OverlayHeader(model: ErrorOverlayModel) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            model.title,
            style = MaterialTheme.typography.titleSmall,
            fontWeight = FontWeight.Bold,
            color = OverlayTokens.onSurface,
        )
        Text(
            model.kindLabel,
            style = MaterialTheme.typography.labelSmall,
            color = OverlayTokens.onSurface,
        )
    }
}

/** The cited source line in monospace with the caret line under it. */
@Composable
private fun OverlaySnippet(snippet: ErrorOverlayModel.Snippet) {
    Box(
        modifier =
            Modifier
                .fillMaxWidth()
                .background(OverlayTokens.snippetBg)
                .padding(8.dp),
    ) {
        Text(
            listOfNotNull(snippet.line, snippet.caret).joinToString("\n"),
            fontFamily = FontFamily.Monospace,
            fontSize = 12.sp,
            color = OverlayTokens.caret,
        )
    }
}

/** The formatted stack through handler dispatch, when the fault carried one. */
@Composable
private fun OverlayStack(callSites: List<String>) {
    if (callSites.isNotEmpty()) {
        Text(
            callSites.joinToString("\n"),
            style = MaterialTheme.typography.labelSmall,
            fontFamily = FontFamily.Monospace,
            color = OverlayTokens.onSurface,
        )
    }
}
