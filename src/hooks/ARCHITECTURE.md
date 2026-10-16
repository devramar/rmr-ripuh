# Trusted Hooks

ARCH_NODE:Trusted Hooks

Trusted hooks are administrator-installed, root-owned lifecycle extensions. Hook source is copied into RIPUH configuration storage; application artifacts can neither register nor modify hooks.

## Execution boundary

Hooks run as the unprivileged `updater` account through `runuser` and `timeout`. RIPUH provides a small `RIPUH_*` context environment but never injects application environment/secrets automatically.

## Recursion

Hook subprocesses receive `RIPUH_HOOK_DEPTH`. A nested `ripuh` invocation converts that environment value into an explicit semantic argument to `ripuh-priv`; nested lifecycle dispatch is suppressed by default.

ARCH_REFERENCE:Deployment Engine

Gate hooks can reject pre/post activation. Observer hooks receive deployment, health, and rollback results without being able to block rollback safety paths.
