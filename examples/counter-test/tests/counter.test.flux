// FLUX-034 example: the component under test (real dream grammar).
// Tap spec: tests/counter.test.json — run with
//   cargo run -p flux-cli -- test --root examples/counter-test

compo Counter
    $count: Int = 0

    Column gap: 8.0
        Text text: "tapped {count} times"
        Button text: "Increment", onPress: || { count = count + 1 }
