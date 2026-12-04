<!--
Sync Impact Report
- Version change: template → 1.0.0 (first ratification)
- Principles defined: I. Local and Private; II. Reversible by Design; III. Never Destroy User Work;
  IV. Pure Core, Thin Win32; V. Light and Lazy-Friendly
- Added sections: Platform and Product Constraints; Development Workflow and Quality Gates; Governance
- Removed sections: none
- Templates: plan/spec/tasks templates read this file at runtime; no template edits needed
- Deferred TODOs: none
-->

# Rustle Constitution

## Core Principles

### I. Local and Private

- Rustle MUST contain no network code: no HTTP clients, sockets, update checks, crash upload or
  telemetry of any kind.
- Everything Rustle learns about the machine (process lists, folder sizes, history) MUST stay in
  `%APPDATA%\Rustle` on that machine.
- Browser integration MUST use the browser's own documented local mechanisms (for example policy
  registry keys); Rustle MUST NOT ship or require a browser extension.

Rationale: a tool that sees every process and file must be trustworthy by construction, and a
no-network rule is easy to verify in review.

### II. Reversible by Design

- Every change Rustle makes to the system (priorities, services, power plan, registry, browser
  policies, startup entries, debloat tweaks) MUST be recorded to disk before it is applied, with
  what is needed to undo it (`session.json`, `debloat-backup.json` or a successor).
- Restore MUST work after a crash, a reboot or a killed process, from the record alone.
- A tweak whose previous state cannot be captured and restored exactly MUST NOT be offered.
- Rustle MUST NOT disable Windows Defender or Tamper Protection; only folder exclusions are allowed.

Rationale: users hand Rustle control of their PC; getting it back must never depend on luck.

### III. Never Destroy User Work

- Idle apps MUST be rested (lower priority, EcoQoS, low memory priority, optional trim), not
  killed. The only processes Rustle may end are ones the user listed to close, and language
  servers of idle agents (verified to restart on use).
- File deletion MUST follow three tiers:
  - Safe: regenerable data (temp, caches of closed apps, crash dumps, thumbnail cache, installed
    Windows Update leftovers, Recycle Bin). One click, permanent delete allowed.
  - Review: anything else that is suggested (stale `node_modules`/`target` next to their manifest,
    old Downloads, used installers, large rarely opened files). Nothing pre-ticked; Recycle Bin by
    default; permanent delete needs a deliberate hold and shows the size that cannot be undone.
  - Never: `C:\Windows`, `Program Files*`, `ProgramData`, drive roots, AppData of installed apps,
    files in use, cloud-only OneDrive files, git repos with uncommitted changes, and any path
    outside the allow-listed locations. This blocklist MUST be enforced in code and covered by tests.
- Every deletion MUST be previewed (count and size) before it runs and logged after it runs.
- Apps MUST be uninstalled only through their own registered uninstaller.

Rationale: one wrong delete destroys trust in the whole product.

### IV. Pure Core, Thin Win32

- Decisions (which unit is idle, which rest level applies, what to trim, what may be deleted, how
  the treemap is laid out) MUST live in pure Rust modules with no Win32 calls and MUST have unit
  tests. Today: `src/engine/units.rs`, `src/engine/brain.rs`; new rule modules follow the same shape.
- Win32 access MUST go through the hand-written bindings in `src/sys/` (no `windows` crate).
- Safety-critical rules (deletion tiers, blocklist, restore records) MUST be written test-first.

Rationale: the risky logic stays easy to test on any machine; the OS layer stays small and auditable.

### V. Light and Lazy-Friendly

- The tray watcher MUST stay small (target about 2 MB private memory) and MUST NOT poll faster
  than needed; the window MUST repaint only when its data changes or the user interacts.
- Rustle MUST work with zero setup: sensible defaults, automatic game detection, no first-run
  wizard. Every automatic action MUST be visible (tray state, banner, history) and undoable.
- Numbers shown to the user MUST be measured, not estimated, unless labelled as an estimate.

Rationale: an optimizer that wastes resources or needs tuning defeats its own purpose.

## Platform and Product Constraints

- Rust stable, MSVC target `x86_64-pc-windows-msvc`, Windows 10 and 11. One executable with three
  roles: window, `--watch` tray watcher, `--restore`.
- UI is egui 0.38 drawn with flat shapes (no web views). Design tokens come from the chosen design
  direction; fonts MUST be OFL or otherwise licensed for embedding and redistribution.
- Elevation happens once through the "Rustle" scheduled task that points at the running exe.
- README and UI copy are English; "Made by Lamng" stays in the README footer.

## Development Workflow and Quality Gates

- Before any change is called done: `cargo fmt`, `cargo test`, `cargo clippy --all-targets -- -D warnings`
  all pass; CI runs the same and publishes `Rustle.exe` on `v*` tags.
- Each version (v0.2 to v0.5) gets its own Spec Kit feature: spec, plan, tasks, reviewed by the
  user before implementation starts.
- Behaviour that depends on the real OS (resting, trimming, browser policies, MFT scan, restore) MUST
  be verified on a real Windows machine and reported with measured before/after numbers; anything
  not verified is reported as such.
- Secrets scan (gitleaks) runs before every push.

## Governance

This constitution overrides other project guidance where they conflict; `AGENTS.md` carries the
day-to-day notes and MUST stay consistent with it. Amendments are made by editing this file with a
version bump (MAJOR for removing or redefining a principle, MINOR for adding one, PATCH for
wording) and recorded in the commit message. Every plan's Constitution Check and every review MUST
confirm compliance; a deliberate exception MUST be written down in the plan with its reason.

**Version**: 1.0.0 | **Ratified**: 2026-12-04 | **Last Amended**: 2026-12-04
