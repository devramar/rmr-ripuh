# Privileged boundary implementation

## Purpose

Keep root-only host mutation small, explicit, and independently validating.

### `client.rs`
Unprivileged façade that decides whether sudo is necessary and encodes semantic helper arguments. Artifact deployment uses an already-open input file rather than passing a caller-controlled archive path to root.

### `operations.rs`
Root-side implementations for application registration/removal, service lifecycle, deployment/rollback/prune, hook management, and updater processing. Each operation resolves trusted config and constructs its own host paths/commands.

### `src/bin/ripuh-priv.rs`
Small Clap parser/dispatcher for the privileged executable. It validates root execution and clamps the one hook-recursion context value that may cross updater sudo policy.
