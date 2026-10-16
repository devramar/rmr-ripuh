# Documentation Strategy

RIPUH uses **code first, architecture second** documentation.

Do **not** use `docs/` as an agent scratchpad. Temporary notes belong in `.docs/`, which is git-ignored. `docs/` contains reviewed product/operational documentation and ArchGraph authoring references.

## Rust source is the implementation documentation

Every Rust file should be understandable before a reader reaches for an architecture document.

- Prefer normal Rust structure and descriptive types/functions over commentary.
- Use `//!` when a module owns an important responsibility or trust boundary.
- Use `///` for public/domain abstractions whose purpose is not obvious from the type itself.
- Use local comments for invariants, privilege assumptions, atomicity, failure recovery, or a non-obvious security decision.
- Do not narrate straightforward code or duplicate the function body in prose.
- Security-sensitive paths (`ripuh-priv`, archive extraction, hooks, installer, SSH ingress, edge config) should put the relevant trust assumption beside the implementation.
- Keep orchestration readable: if a function becomes a wall of compressed expressions, split phases/helpers before adding documentation around it.

## ArchGraph is for genuinely higher-level structure

ArchGraph should answer questions that are awkward to answer from one Rust file:

- where a trust boundary begins/ends;
- which subsystem owns a source of truth;
- how a multi-step lifecycle crosses modules/processes;
- why two independently understandable modules are related.

Use `ARCHITECTURE.md` for those concepts. References should remain sparse and architecturally meaningful rather than mirroring imports or the directory tree.

The root `IMPLEMENTATION.md` is a newcomer map into the source tree. RIPUH does **not** require per-folder `IMPLEMENTATION.md` files; those become stale copies of filenames and code too easily.

Rust source files may contain decorated ArchGraph declarations only when doing so materially improves a high-level architecture graph. The normal case is plain Rust documentation plus a subsystem `ARCHITECTURE.md` when the subsystem warrants one.
