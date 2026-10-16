# Hook implementation

## Purpose

Store trusted hook definitions/scripts and dispatch them with bounded privileges and time.

### `model.rs`
Validated hook IDs, supported event names, gate classification, and TOML schema.

### `registry.rs`
Root-owned copy-based hook persistence under `/etc/ripuh/hooks/<uuid>/`.

### `executor.rs`
Ordered matching and execution through `timeout` + `runuser`, structured hook history, deployment event adapter, and recursion suppression.
