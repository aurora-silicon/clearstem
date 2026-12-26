#!/usr/bin/env python3
"""Download and SHA-256-verify Erik's Unbroken Font into .fonts/ (gitignored).

Unbroken Font is created by Unbroken AB (https://unbroken.se/font) and licensed
under the SIL Open Font License, Version 1.1 (OFL-1.1). We keep third-party font
binaries out of git (.fonts/ is gitignored) and verify exact SHA-256 digests so
all experiments remain reproducible.

Usage:
    python3 fetch_fonts.py               # Download (if missing) and verify
    python3 fetch_fonts.py --verify-only # Only verify existing local files
"""

import argparse
import hashlib
import os
import sys
import urllib.request
import zipfile

BASE_DIR = os.path.dirname(os.path.abspath(__file__))
FONTS_DIR = os.path.join(BASE_DIR, ".fonts")
ZIP_URL = "https://unbroken.se/downloads/UnbrokenFont.zip"
ZIP_PATH = os.path.join(FONTS_DIR, "UnbrokenFont.zip")
ZIP_SHA256 = "4be004a002aa7b2f6d56f7110141ff77699e4615ef918b7c85cb28fb8fcf1c12"

EXPECTED_FILES = {
    "UnbrokenFont/LICENSE": "21e8a42032773496abac5ef312429ecff90cd331e0bd61e8e1c12112001e834f",
    "UnbrokenFont/Unbroken-Regular.ttf": "088388199469862d4f659438ad681da6db6ff3252589cfff901c4cb0fc4d8777",
    "UnbrokenFont/Unbroken-Bold.ttf": "a695e229ff957ee63c946178946b97bec2ab7363a84cd3f6a39df6a692e7a408",
    "UnbrokenFont/Unbroken-Italic.ttf": "be3572a9059fea191677dbd3b96ebbd43f7b78f0806ca88a5b25f5e3af15350a",
    "UnbrokenFont/Unbroken-BoldItalic.ttf": "0c1b08fe6e110914c8eaf225a4c8a378d837039848c1b18a9dccf72970c769ed",
    "UnbrokenFont/Unbroken-Retina-Regular.ttf": "4e72895b76241157e93cc7571394bf9150be8a9dcfe21eefdd9fa320265dada6",
    "UnbrokenFont/Unbroken-Retina-Bold.ttf": "f04fea784f89ecaabb28af255626c76c5b73a1d7d761a6a408cf2081f4217e83",
    "UnbrokenFont/Unbroken-Retina-Italic.ttf": "77f679db2b074013f5a11806c91754adb9fdb452c9d8bf6d340b135a377a0c25",
    "UnbrokenFont/Unbroken-Retina-BoldItalic.ttf": "0c9a9aaf516278d0063c9313216d09f8e8585c68f744c984376aaff77a88d30f",
    "UnbrokenFont/Unbroken12-Retina-Regular.ttf": "476647ce16a822cef3e2772e6ba307774fc5453948670bf2b0ab83149407f2f5",
    "UnbrokenFont/Unbroken12-Retina-Bold.ttf": "5099e946e81b421e901d31f2d173c45f425efff093ba6ff2270237a51b1bb0e6",
    "UnbrokenFont/Unbroken12-Retina-Italic.ttf": "a43ea0abeedefa9ccf9cd9a1baf7d1afeb52aca18688b91550d420c33e1bf982",
    "UnbrokenFont/Unbroken12-Retina-BoldItalic.ttf": "548753d830560ca032cd3191caeb864dce55a35f7d6cc79d9bbdf2b042facd5c",
}


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_extracted() -> bool:
    ok = True
    for rel, expected in EXPECTED_FILES.items():
        full = os.path.join(FONTS_DIR, rel)
        if not os.path.isfile(full):
            print(f"MISSING: {rel}", file=sys.stderr)
            ok = False
            continue
        actual = sha256_file(full)
        if actual != expected:
            print(f"MISMATCH: {rel}\n  expected: {expected}\n  actual:   {actual}", file=sys.stderr)
            ok = False
    return ok


def main() -> int:
    parser = argparse.ArgumentParser(description="Fetch & SHA-256-verify Unbroken Font (OFL-1.1)")
    parser.add_argument("--verify-only", action="store_true", help="Only verify existing extracted files")
    args = parser.parse_args()

    os.makedirs(FONTS_DIR, exist_ok=True)

    if args.verify_only:
        if verify_extracted():
            print(f"OK: all {len(EXPECTED_FILES)} UnbrokenFont files verified (SHA-256 match).")
            return 0
        return 1

    if not os.path.isfile(ZIP_PATH) or sha256_file(ZIP_PATH) != ZIP_SHA256:
        print(f"Downloading {ZIP_URL} -> {ZIP_PATH} ...")
        req = urllib.request.Request(ZIP_URL, headers={"User-Agent": "clearstem-research/1.0"})
        with urllib.request.urlopen(req, timeout=30) as resp:
            data = resp.read()
        actual = hashlib.sha256(data).hexdigest()
        if actual != ZIP_SHA256:
            print(
                f"ERROR: SHA-256 mismatch for {ZIP_URL}\n"
                f"  expected: {ZIP_SHA256}\n"
                f"  actual:   {actual}",
                file=sys.stderr,
            )
            return 1
        with open(ZIP_PATH, "wb") as f:
            f.write(data)
        print(f"Verified ZIP SHA-256: {actual}")
    else:
        print(f"Cached ZIP verified: {ZIP_SHA256}")

    with zipfile.ZipFile(ZIP_PATH, "r") as zf:
        for member in zf.namelist():
            if member in EXPECTED_FILES:
                zf.extract(member, FONTS_DIR)

    if not verify_extracted():
        return 1

    print(f"OK: extracted and verified {len(EXPECTED_FILES)} UnbrokenFont files (OFL-1.1) in {FONTS_DIR}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
