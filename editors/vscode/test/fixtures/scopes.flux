// Counter: the canonical Flux vertical slice (examples/counter), used by the
// token-scope fixture test. One token per grammar rule lives on each line.
compo Counter
    $count: Int = 0
    visible: true
    Column gap: 8.0
        Text text: "tapped {count} times"
        Button text: "Increment", onPress: || { count = count + 1 }
