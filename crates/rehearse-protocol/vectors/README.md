# Protocol vectors

Each file is one example of something that crosses the socket. Both ends test against every file here: the Rust crates (`tests/vectors.rs`) and the Dart driver (`packages/rehearse_driver/test/vectors_test.dart`).

```json
{ "about": "what it shows", "type": "<type>", "json": { … } }
```

`type` is the shape `json` must read as: `hello`, `tree`, `action`, `event`, `settled` or `rpc`. A reader must read `json` and write it back to the same JSON, key order aside. A field a reader doesn't know must be ignored, never refused.
