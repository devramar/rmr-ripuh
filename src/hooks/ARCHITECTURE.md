# Trusted Hooks

ARCH_NODE:Trusted Hooks

Trusted hooks are administrator-installed, root-owned lifecycle extensions. Hook source is copied into RIPUH configuration storage; application artifacts can neither register nor modify hooks.

## Execution boundary

Hooks run as the unprivileged `updater` account through `runuser` and `timeout`. RIPUH provides a small `RIPUH_*` context environment but never injects application environment/secrets automatically.

## Recursion

Hook subprocesses receive `RIPUH_HOOK_DEPTH`. The updater sudo policy preserves only `RIPUH_HOOK_DEPTH`; `ripuh-priv` reads and clamps it. Nested lifecycle dispatch is suppressed by default, and recursive updater processing is rejected to avoid lock recursion.

ARCH_REFERENCE:Deployment Engine

Gate hooks can reject pre/post activation. Observer hooks receive deployment, health, and rollback results without being able to block rollback safety paths.
