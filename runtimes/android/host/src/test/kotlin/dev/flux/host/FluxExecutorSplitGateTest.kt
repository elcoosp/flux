package dev.flux.host

import dev.flux.host.shadow.ShadowTree
import dev.flux.host.shadow.buttonHandlerId
import dev.flux.host.shadow.displayText
import dev.flux.host.signal.SignalGraph
import dev.flux.host.transport.MockTransport
import dev.flux.host.wire.FrameDeserializer
import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.jupiter.api.Test

/**
 * FLUX-088 slice gate: `runtimes/android/host/src/main/kotlin/dev/flux/host/FluxExecutor.kt`
 * is split into single-responsibility modules (state-root façade + per-responsibility
 * `FluxExecutor{Aspect}.kt` siblings).
 *
 * Plan row: `docs/issues/FLUX-088-split-oversized-files.md` — the oversized table is
 * exhausted (slices 1–13), and `FluxExecutor.kt` is the last VM-adjacent monolith in
 * the Android host runtime: the VM (`FluxBytecodeVM.kt`, slice 8), the wire codec
 * (`FrameDeserializer.kt`, slice 10) and the shadow tree (`ShadowTree.kt`, slice 9)
 * are already split, while the executor that drives them still concentrates the
 * frame intake, event dispatch, async resume, string interning and closure/lifecycle
 * registries in one 770-line file. The cap is AGENTS.md §1.2 "No files longer than
 * 300 lines", enforced repo-wide by `scripts/ci-size-gate.sh` (FLUX-087); the
 * Solution requires *"removing one entry from FLUX-087's allowlist per landed
 * split"* — so this gate pins both the cap and the allowlist re-arm, mirroring the
 * Rust-side gate at `crates/flux-ir/tests/lower_split_gate.rs`.
 *
 * The last two tests pin the public seam through the split: the async-resolver
 * vocabulary keeps its behavior, and a real counter init frame still drives handler
 * registration → tap dispatch → dirty reconcile through the façade.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class FluxExecutorSplitGateTest {

    /** Walks up from the Gradle working dir (the `:host` module) to the repo root. */
    private fun repoRoot(): Path {
        var dir: Path? = Path.of(System.getProperty("user.dir")).toAbsolutePath()
        while (dir != null) {
            if (dir.resolve("scripts/ci-size-gate.allowlist").toFile().exists()) return dir
            dir = dir.parent
        }
        error("repo root with scripts/ci-size-gate.allowlist not found above ${System.getProperty("user.dir")}")
    }

    private fun facadePath(): Path =
        repoRoot()
            .resolve("runtimes/android/host/src/main/kotlin/dev/flux/host/FluxExecutor.kt")

    /**
     * FLUX-088 / AGENTS.md §1.2: after the split, `FluxExecutor.kt` is the executor
     * state root (constructor, reactive-core state, the `KitExecutor` overrides and
     * the nested `Closure`/`LifecycleHooks` vocabulary) and must sit under the same
     * 300-line cap the FLUX-087 gate enforces on every other non-allowlisted file.
     */
    @Test
    fun `the FluxExecutor facade is under the 300-line cap`() {
        val lines = facadePath().readText().lines().count()
        check(lines <= 300) {
            "FLUX-088 gate: FluxExecutor.kt still has $lines lines (cap 300) — " +
                "split it into single-responsibility modules instead of allowlisting it"
        }
    }

    /**
     * FLUX-088 slice contract: the split file must not remain (or return) as an
     * active allowlist escape hatch — the fix is the split, not the exemption.
     */
    @Test
    fun `the FluxExecutor facade is not an active allowlist escape hatch`() {
        val allowlist = repoRoot().resolve("scripts/ci-size-gate.allowlist").readText()
        val active =
            allowlist
                .lines()
                .map { it.trim() }
                .filter { it.isNotEmpty() && !it.startsWith("#") }
        val entry = "runtimes/android/host/src/main/kotlin/dev/flux/host/FluxExecutor.kt"
        check(!active.contains(entry)) {
            "FLUX-088 gate: $entry is exempt in scripts/ci-size-gate.allowlist — " +
                "fix the file (split it) instead of allowlisting it"
        }
    }

    /**
     * The async-resolver vocabulary (ADR-0044) moves to `FluxExecutorAsyncResolver.kt`
     * but keeps its public behavior at the same `dev.flux.host` path: the passthrough
     * resolver settles the handle as its own value, the delay resolver settles an
     * empty cell to `NullVal` after the injected suspension, and the capability key
     * packs `(capId, methodId)` into one `UInt`.
     */
    @Test
    fun `the async resolver vocabulary keeps its public behavior`() =
        runTest {
            val handle = dev.flux.host.vm.FluxValue.IntVal(42L)
            val passed = PassthroughAsyncResolver.resolve(handle)
            check(passed == handle) { "passthrough must settle the handle as its own value" }

            var waited = 0L
            val delay =
                DelayAsyncResolver(delayMillis = 7, suspend = { waited = it })
            val settled = delay.resolve(handle)
            check(waited == 7L) { "the delay resolver must run the injected suspension, waited=$waited" }
            check(settled == dev.flux.host.vm.FluxValue.NullVal) {
                "an empty reference cell settles to NullVal, got $settled"
            }

            check(CapabilityAsyncResolver.key(capId = 14u, methodId = 3u) == 917_507u) {
                "the composite key packs capId<<16 | methodId"
            }
        }

    /**
     * The split keeps the real dispatch seam intact: the captured counter init frame
     * still registers the button handler through the frame-intake path, a tap
     * dispatches through the VM, and the dirty reconcile re-materialises the Text
     * label — the same end-to-end chain the executor drove before the split.
     */
    @Test
    fun `the executor still dispatches a real frame through the split seam`() =
        runTest {
            val dispatcher = StandardTestDispatcher(testScheduler)
            val scope = TestScope(dispatcher)
            val signals = SignalGraph()
            val bytes =
                CounterIncrementE2ETest::class.java
                    .classLoader
                    .getResourceAsStream("counter_init_frame.bin")!!
                    .readBytes()
            val tree = ShadowTree(AdapterRegistry.fromStringTable(emptyList()))
            val executor =
                FluxExecutor(
                    tree,
                    signals,
                    MockTransport(),
                    vmScope = scope,
                    reactiveDispatcher = ReactiveDispatcher.test(dispatcher),
                )
            executor.receiveFrame(bytes)
            dispatcher.scheduler.runCurrent()

            val root =
                tree.rootNode ?: error("no root after init frame")
            fun find(
                predicate: (dev.flux.host.shadow.ShadowNode) -> Boolean,
                node: dev.flux.host.shadow.ShadowNode?,
            ): dev.flux.host.shadow.ShadowNode? {
                if (node == null) return null
                if (predicate(node)) return node
                for (child in node.children) find(predicate, child)?.let { return it }
                return null
            }

            val button = find({ it.kind == "button" }, root) ?: error("no button node")
            val textNode = find({ it.displayText() != null }, root) ?: error("no text node")
            val handlerId = button.buttonHandlerId()

            executor.dispatch(dev.flux.ui.HandlerEvent(handlerId, 0u))
            dispatcher.scheduler.runCurrent()
            signals.flush()

            val textAfter = textNode.displayText()
            checkNotNull(textAfter) { "text node lost its label after dispatch" }
            check(textAfter.startsWith("tapped 1 times")) {
                "label must reflect count after one tap, got '$textAfter'"
            }
        }
}
