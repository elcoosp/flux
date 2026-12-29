package dev.flux.ui

import java.lang.ref.WeakReference
import kotlin.collections.List as KList

/**
 * Declarative adapter for `Icon` (FLUX-093; roadmap §4 media & input).
 *
 * Maps a Flux `Icon` node to a native vector symbol (a system symbol on iOS /
 * material icon on Android — the dev host renders the actual view). The
 * adapter is platform-neutral: it records the resolved `name` (plus the
 * optional `size`/`color`/a11y `label` props) onto the [FluxNativeView]; the
 * Android runtime reads these properties and renders the platform icon,
 * degrading to the default glyph when the name is unknown (Appendix F
 * degrade-to-default, never a crash — the same contract the codegen glyph
 * table honors at build time).
 *
 * Each node gets its own adapter instance via [create], so the resolved glyph
 * and tint never bleed into a sibling icon (FLUX-007).
 *
 * Props are read by name; the index is the FNV-1a-32 digest of the name masked
 * to `u16` ([PropsIndex.propIndexForName]), derived identically on server and
 * client (AGENTS.md §3.2) — never a hardcoded positional index. Fields:
 * - `name: String` (required) — platform-agnostic glyph name.
 * - `size: Option[Float]` — explicit point size.
 * - `color: Option[Color]` — tint.
 * - `label: Option[String]` — accessibility description (icons carry no
 *   visible text, so the label is the a11y contract, FLUX-044 from day one).
 */
public class IconAdapter private constructor() : FluxAdapter<FluxNativeView> {
    override val kind: String = KIND

    override fun create(nodeId: UInt): FluxNativeView = FluxNativeViewImpl(nodeId, kind)

    override fun update(
        view: FluxNativeView,
        props: Props,
    ) {
        val name = props.getString(PropsIndex.ICON_NAME)
        if (name.isNullOrEmpty()) {
            // A missing/empty `name` is a degrade, not a crash: clear the glyph
            // so the host shows its default rather than a stale symbol.
            if (view.getProperty(PROP_NAME) != null) view.setProperty(PROP_NAME, null)
            if (view.getProperty(PROP_HAS_NAME) != false) view.setProperty(PROP_HAS_NAME, false)
            return
        }
        if (view.getProperty(PROP_NAME) != name) view.setProperty(PROP_NAME, name)
        if (view.getProperty(PROP_HAS_NAME) != true) view.setProperty(PROP_HAS_NAME, true)

        val size = props.getFloat(PropsIndex.ICON_SIZE)
        if (view.getProperty(PROP_SIZE) != size) view.setProperty(PROP_SIZE, size)

        val color = props.getColor(PropsIndex.ICON_COLOR)
        if (view.getProperty(PROP_COLOR) != color) view.setProperty(PROP_COLOR, color)

        val label = props.getString(PropsIndex.ICON_LABEL)
        if (view.getProperty(PROP_LABEL) != label) view.setProperty(PROP_LABEL, label)
    }

    override fun setChildren(
        view: FluxNativeView,
        childIds: KList<UInt>,
        children: KList<FluxNativeView>,
    ) {
        // Icon is a leaf; the runtime never sends children.
    }

    override fun bindHandler(
        view: FluxNativeView,
        props: Props,
        executor: WeakReference<FluxExecutor>,
        nodeId: UInt,
    ) {
        // Icon has no handlers.
    }

    override fun destroy(view: FluxNativeView) {
        view.setProperty(PROP_NAME, null)
        view.setProperty(PROP_HAS_NAME, false)
        view.setProperty(PROP_SIZE, null)
        view.setProperty(PROP_COLOR, null)
        view.setProperty(PROP_LABEL, null)
        view.clearChildren()
    }

    internal companion object {
        /** The kind tag this adapter handles. Exposed for the factory map. */
        const val KIND: String = "icon"

        /** Builds a fresh [IconAdapter] for one IR node (FLUX-007). */
        fun create(): FluxAdapter<FluxNativeView> = IconAdapter()

        const val PROP_NAME = "iconName"
        const val PROP_HAS_NAME = "hasIconName"
        const val PROP_SIZE = "iconSize"
        const val PROP_COLOR = "iconColor"
        const val PROP_LABEL = "iconLabel"
    }
}
