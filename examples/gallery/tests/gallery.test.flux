// FLUX-036 slice-1 fixture: the component under test is the showcase app
// itself — the same Phase-2 stdlib surface `main.flux` renders — so the app
// doubles as a living integration test (roadmap §10 Phase 8). The companion
// spec (gallery.test.json) taps the real lowered handler bytecode on the
// reference VM and asserts real signal cells + the real dev shadow tree.
// View expectations use the dev tree's canonical names (`Switch` normalizes
// to `Toggle` through the shared view-name table).
// Run with: cargo run -p flux-cli -- test --root examples/gallery

compo Gallery
    state dark: Bool = false
    state subscribed: Bool = false
    state brightness: Float = 0.6
    state units: Int = 0
    state born: Int = 0
    state notes: String = ""
    state pressCount: Int = 0
    state modalOpen: Bool = false
    state sheetOpen: Bool = false
    state dialogOpen: Bool = false

    SafeArea edges: "top"
        ScrollView orientation: "vertical"
            Column gap: 16.0
                Text text: "Flux Gallery", color: RGB(0.0, 0.0, 1.0), font: Font("", 28.0, Bold, Normal)
                Text text: "units selected: {units}", font: Font("", 12.0, Regular, Normal)

                Grid columns: 2, gap: 8.0
                    Stack gap: 0.0
                        Text text: "Card A", color: RGB(0.0, 0.0, 1.0)
                        Text text: "badge"
                    Stack gap: 0.0
                        Text text: "Card B", color: RGB(0.0, 1.0, 0.0)
                    Spacer flex: 1.0

                Text text: "Forms", font: Font("", 17.0, Regular, Normal)
                Switch value: dark, onChange: fn() { dark = !dark }, enabled: true, label: "Dark mode", role: "toggle"
                Checkbox value: subscribed, onChange: fn() { subscribed = !subscribed }, label: "Subscribe", enabled: true, focusOrder: "1"
                Slider value: brightness, onChange: fn(v) { brightness = v }, min: 0.0, max: 1.0, step: 0.05, enabled: true, label: "Brightness", focusOrder: "2"
                Picker value: units, onChange: fn(v) { units = v }, items: ["Metric", "Imperial"], enabled: true, label: "Units", focusOrder: "3"
                DatePicker value: born, onChange: fn(v) { born = v }, enabled: true, label: "Birthday", focusOrder: "4"
                TextArea value: notes, onChange: fn(t) { notes = t }, placeholder: "Notes", maxLines: 4, enabled: true, label: "Notes", focusOrder: "5"

                Text text: "Gestures & motion", font: Font("", 17.0, Regular, Normal)
                Gesture kind: "longPress", onGesture: fn() { pressCount = pressCount + 1 }, threshold: 0.5
                    Text text: "long-press me"
                Animate signal: modalOpen, curve: "spring", duration: 0.3
                    Text text: "spring-driven card", color: RGB(1.0, 0.0, 0.0)

                Image source: "https://example.com/hero.png", width: 240.0, height: 120.0, resizeMode: "fit"
                // FLUX-093: the vector icon primitive — themed tint + a11y
                // label, resolved through the shared glyph table at codegen
                // time and rendered by both dev kits' `IconAdapter`.
                Icon name: "star", size: 24.0, color: RGB(1.0, 0.8, 0.0), label: "featured"

                Button text: "Open modal", onPress: fn() { modalOpen = true }
                Button text: "Open sheet", onPress: fn() { sheetOpen = true }
                Button text: "Show dialog", onPress: fn() { dialogOpen = true }

                Modal onDismiss: fn() { modalOpen = false }
                    Column gap: 8.0
                        Text text: "Modal title", font: Font("", 28.0, Bold, Normal)
                        Text text: "Centered modal over a dimmed scrim."
                        Button text: "Close modal", onPress: fn() { modalOpen = false }

                Sheet onDismiss: fn() { sheetOpen = false }
                    Column gap: 8.0
                        Text text: "Sheet title", font: Font("", 28.0, Bold, Normal)
                        Text text: "Bottom-anchored sheet sliding over the scene."

                Dialog onDismiss: fn() { dialogOpen = false }
                    Column gap: 8.0
                        Text text: "Dialog title", font: Font("", 28.0, Bold, Normal)
                        Text text: "Modal dialog with a dimmed scrim."
                        Button text: "Dismiss dialog", onPress: fn() { dialogOpen = false }
