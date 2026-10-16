# Documentation Strategy

This document defines how RIPUH keeps human and architecture documentation maintained.

Do **not** use `docs/` as an agent scratchpad. Temporary notes belong in `.docs/`, which is git-ignored. `docs/` contains the reviewed documentation contract and supporting authoring references.

## Code-wise documentation

RIPUH is Rust-first.

- Do not narrate every function call.
- Use `//!` module documentation when a module owns an important architectural responsibility.
- Use `///` on public/domain types where the reason for the abstraction is not self-evident.
- Prefer comments explaining invariants, trust boundaries, atomicity, or why an unsafe-looking operation is actually constrained.
- Group related implementation areas with clear section comments when a module becomes large; do not emulate C# `#region` mechanically.
- Security-sensitive paths (`ripuh-priv`, archive extraction, hooks, installer, SSH ingress) should document their trust assumptions directly beside the code.

## Higher-level documentation (ArchGraph)

This repository uses ArchGraph. Authoring context lives in `docs/arch_graph/`.

RIPUH uses two layers:

- `ARCHITECTURE.md` — architectural concepts, ownership, boundaries, and relationships.
- `IMPLEMENTATION.md` — practical implementation map for the folder/module: important Rust modules/types and where behavior is implemented.

`IMPLEMENTATION.md` should generally contain:

```markdown
## Purpose
Why this folder/module exists.

## Design
How the implementation is divided and the important invariants.

### module.rs / ImportantType
Where a reviewer should look for the important behavior.
```

`ARCHITECTURE.md` should generally contain:

```markdown
ARCH_NODE:Canonical Name

## Boundary
What this node owns and explicitly does not own.

## Data flow
How control/data moves through the subsystem.

ARCH_REFERENCE:Other Node
How this node relates to that node.
```

References should remain sparse. Link concepts because the relationship is architecturally meaningful, not merely because one Rust module imports another.

Rust source files may contain decorated ArchGraph declarations using normal Rust doc comments when doing so materially clarifies an implementation concept. Architecture-level nodes should normally remain in `ARCHITECTURE.md`.
