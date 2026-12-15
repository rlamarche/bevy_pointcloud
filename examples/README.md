# Examples

```bash
cargo run --release --example <name> [--features <list>] [-- <args>]
```

The list of examples, the features and assets they need, and their controls are documented in
the book: [`book/src/user_guide/examples.md`](../book/src/user_guide/examples.md). Each example
also starts with a doc comment giving its command line and controls.

`common/` is not an example: it holds the code shared by the interactive examples (settings
panel and widgets, camera/UI input arbitration, camera framing, node bounds gizmos, streaming
statistics, day/night cycle).
