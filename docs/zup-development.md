# Development with Zup

Routine agent deliveries are working-tree-only merge ZIPs; never replace `.git`.
Metadata in `.docs/zup-delivery.json` is ignored. External validation scripts
live in `../zup/` relative to the repository and are reviewed/installed separately.

The current workflow uses local Zup validation. Review or edit applied files
before approving checks. The external v2 validator runs eight development checks,
then stages all nonignored changes and calls the reviewed sibling `agent_commit.py`
using the delivered identity and message. The ninth step is part of validation;
failed checks never commit, and a commit failure prevents a passing result.
A clean rerun records NO_CHANGES. Return the transcript from `zup logs ripuh`.
No automatic push, pull, deployment or rollback. Do not edit during validation.

Optional linked mode runs checks on the VM and requires the separate workstation
`../zup/commit-ripuh` finaliser after matching remote evidence. Do not commit on the VM.

The gate retains native and Windows cross-target checks, Clippy, tests, script
syntax and Git whitespace. Formatting and clean builds are deferred until
consolidation/release. Cross-builds do not demonstrate native Windows behaviour;
manual infrastructure acceptance is separate.
