# Documentation strategy

Document stable responsibilities, not the history of how a feature was developed. Current behavior is authoritative in code and repository docs; the Obsidian vault owns requirements, decisions and future roadmaps. Milestone evidence belongs in `MILESTONE_STATUS.md`, not every subsystem description.

| Surface | Question |
| --- | --- |
| README | What is RIPUH and how do I start? |
| ARCHITECTURE | What structures exist and how do they interact? |
| IMPLEMENTATION | Which files own those structures and where should I edit? |
| Linux / Windows graph layers | How does the native platform implement the same contract? |
| Source comments | What local invariant, contract or non-obvious choice matters? |
| Operational docs | How do I perform a task or diagnose a failure? |

## ArchGraph

`.archgraph` discovers root/subsystem `ARCHITECTURE.md`, root/subsystem `IMPLEMENTATION.md`, and platform Markdown in `docs/arch_graph/layers/linux` and `docs/arch_graph/layers/windows`. Each file declares exactly one node. Canonical names are stable and may repeat across layers for inspector tabs, but never within one layer. Architecture and implementation names align. Platform layers only declare concepts with meaningful native details. References describe the source-to-target relationship; keep edges sparse rather than mirroring imports. Do not turn nodes into exhaustive source inventories; the implementation layer links the owning files and entrypoints. See [authoring rules](arch_graph/AUTHORING_RULES.md).

## Source and operational documentation

Use `//!` for module responsibility; `///` for important API/type contracts; local comments for trust assumptions, atomicity, error recovery and platform constraints. Avoid narrating obvious code. Tests are executable contracts, not a substitute for documenting non-obvious invariants. Avoid markers in every Rust file. Keep operational examples on the primary CLI hierarchy; document aliases only where compatibility matters. Preserve explicit limitations and verification status. The embedded `docs/workstation-setup.txt` is machine setup only. Temporary agent notes belong in ignored `.docs/`, not reviewed docs.

When changing a subsystem, update its owning source comments and implementation map if ownership changes, its architecture only if responsibilities/invariants change, and the operational docs when user-visible behavior changes. Record evidence separately; never infer native acceptance from cross-compilation.
