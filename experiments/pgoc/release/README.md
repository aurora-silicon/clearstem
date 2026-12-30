# Experimental Release Bundle & Shareable Visual Study

This directory builds a single, self-contained, SHA-256-verified evaluation bundle for desktop testers and external reviewers without altering Clearstem's shipping presets.

## Building the Distributable Bundle

```bash
./experiments/pgoc/release/build-experimental-release.sh --version v0.1-exp
```

This outputs four release assets in `experiments/pgoc/release/dist/` (ignored by git so binary archives are not committed):

1. `clearstem-auto-experimental-v0.1-exp.tar.gz` + `.sha256` — Complete opt-in desktop evaluation bundle containing:
   - Frozen FreeType 2.15.0 patch (`0005-experimental-pgoc-optical-compensation.patch`)
   - Verified upstream Skia + Fontations patch (`0001-experimental-skia-fontations-optical-compensation.patch`)
   - Arch/Omarchy PKGBUILD + installer/rollback script (`arch/install-arch-pgoc.sh`)
   - Fedora/Aurora/Silverblue installer/rollback script (`fedora/install-fedora-pgoc.sh`)
   - `bin/clearstem` CLI
   - Standalone blind visual study (`study/clearstem-blind-study-v1.html`) + repeated-measures-valid analyzer (`analyze_study.py`)
   - `QUICKSTART.md`, `BROWSER_COVERAGE.md`, `LINEAR_HDR_ARCHITECTURE.md`, `PATENT_CLEARANCE_DOSSIER.md`, and `MAINTAINER_NOTES.md`
2. `clearstem-blind-study-v1.html` + `.sha256` — Standalone ~970 KB zero-backend HTML study ready to attach to a GitHub Release, deploy directly to GitHub Pages, or share as a single file for genuine external user feedback.

## Verification Dry Run

```bash
./experiments/pgoc/release/build-experimental-release.sh --check
```

Verifies every required artifact exists, asserts zero leaked method names inside `blind_study.html`, builds the deterministic tarball, verifies every internal and external SHA-256 checksum, and cleans up the temporary output directory.
