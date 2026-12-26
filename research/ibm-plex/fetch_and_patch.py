#!/usr/bin/env python3
"""
Fetch official IBM Plex Sans TTF binaries, verify metadata/hashes, inspect gasp
tables & prep/fpgm opcodes, and generate surgical 3-byte gasp-only patched TTFs.
"""
import argparse
import glob
import hashlib
import os
import struct
import sys
import urllib.request
import zipfile

SOURCES = {
    "v2.0.0": (
        "https://github.com/IBM/plex/releases/download/v2.0.0/TrueType.zip",
        "TrueType/IBM-Plex-Sans/IBMPlexSans-Regular.ttf",
        "IBMPlexSans-Regular-v2.0.0.ttf",
    ),
    "v6.4.0": (
        "https://github.com/IBM/plex/releases/download/v6.4.0/IBM-Plex-Sans.zip",
        "**/IBMPlexSans-Regular.ttf",
        "IBMPlexSans-Regular-v6.4.0.ttf",
    ),
    "1.3.6": (
        "https://github.com/IBM/plex/releases/download/%40ibm%2Fplex-sans%401.3.6/ibm-plex-sans.zip",
        "**/complete/ttf/IBMPlexSans-Regular.ttf",
        "IBMPlexSans-Regular-1.3.6.ttf",
    ),
    "google-var": (
        "https://raw.githubusercontent.com/google/fonts/main/ofl/ibmplexsans/IBMPlexSans%5Bwdth%2Cwght%5D.ttf",
        None,
        "IBMPlexSans-Variable-GoogleFonts.ttf",
    ),
}


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def calc_sfnt_checksum(data: bytes) -> int:
    pad = (-len(data)) % 4
    padded = data + b"\x00" * pad
    vals = struct.unpack(f">{len(padded) // 4}I", padded)
    return sum(vals) & 0xFFFFFFFF


def parse_tables(data: bytes):
    _, num_tables = struct.unpack(">IH", data[:6])
    tables = {}
    for i in range(num_tables):
        rec_off = 12 + i * 16
        tag = data[rec_off : rec_off + 4].decode("ascii", errors="replace")
        _, toff, tlen = struct.unpack(">III", data[rec_off + 4 : rec_off + 16])
        tables[tag] = (rec_off, toff, tlen)
    return tables


def find_tt_opcodes(bytecode: bytes, targets: dict):
    i = 0
    n = len(bytecode)
    found = []
    while i < n:
        op = bytecode[i]
        i += 1
        if op == 0x40:  # NPUSHB
            cnt = bytecode[i]
            i += 1 + cnt
        elif op == 0x41:  # NPUSHW
            cnt = bytecode[i]
            i += 1 + 2 * cnt
        elif 0xB0 <= op <= 0xB7:  # PUSHB[n]
            i += (op - 0xB0) + 1
        elif 0xB8 <= op <= 0xBF:  # PUSHW[n]
            i += 2 * ((op - 0xB8) + 1)
        elif op in targets:
            found.append((i - 1, targets[op]))
    return found


def inspect_ttf(label: str, path: str):
    data = open(path, "rb").read()
    tables = parse_tables(data)
    digest = sha256_file(path)
    print(f"=== {label}: {os.path.basename(path)} ({len(data)} bytes) ===")
    print(f"  sha256: {digest}")
    if "head" in tables:
        _, toff, _ = tables["head"]
        _, rev = struct.unpack(">II", data[toff : toff + 8])
        upem = struct.unpack(">H", data[toff + 18 : toff + 20])[0]
        print(f"  head: fontRevision={rev / 65536.0:.4f}, unitsPerEm={upem}")
    if "gasp" in tables:
        _, toff, _ = tables["gasp"]
        gver, num_ranges = struct.unpack(">HH", data[toff : toff + 4])
        print(f"  gasp: version={gver}, numRanges={num_ranges}")
        prev = 0
        for r in range(num_ranges):
            max_ppem, behav = struct.unpack(">HH", data[toff + 4 + r * 4 : toff + 8 + r * 4])
            flags = []
            if behav & 1:
                flags.append("GRIDFIT")
            if behav & 2:
                flags.append("DOGRAY")
            if behav & 4:
                flags.append("SYMMETRIC_GRIDFIT")
            if behav & 8:
                flags.append("SYMMETRIC_SMOOTHING")
            hi = "inf" if max_ppem == 0xFFFF else str(max_ppem)
            lo = prev + 1 if prev else 0
            print(f"    ppem {lo:2d}..{hi:>3s}: 0x{behav:04x} ({', '.join(flags) or 'NONE'})")
            prev = max_ppem
    for tbl in ("prep", "fpgm"):
        if tbl in tables:
            _, toff, tlen = tables[tbl]
            ops = find_tt_opcodes(
                data[toff : toff + tlen],
                {0x88: "GETINFO", 0x8E: "INSTCTRL", 0x85: "SCANCTRL", 0x8D: "SCANTYPE"},
            )
            print(f"  {tbl} ({tlen} B): {ops}")


def patch_gasp_only(src_path: str, dst_path: str, target_max_ppem: int = 16, new_flag: int = 0x000F):
    orig = open(src_path, "rb").read()
    data = bytearray(orig)
    tables = parse_tables(orig)
    g_rec, g_off, g_len = tables["gasp"]
    _, num_ranges = struct.unpack(">HH", data[g_off : g_off + 4])
    patched = False
    for r in range(num_ranges):
        ro = g_off + 4 + r * 4
        max_ppem, _ = struct.unpack(">HH", data[ro : ro + 4])
        if max_ppem == target_max_ppem:
            struct.pack_into(">H", data, ro + 2, new_flag)
            patched = True
    if not patched:
        raise RuntimeError(f"maxPPEM={target_max_ppem} range not found in {src_path}")

    # Recompute gasp table checksum
    new_gasp_csum = calc_sfnt_checksum(bytes(data[g_off : g_off + g_len]))
    struct.pack_into(">I", data, g_rec + 4, new_gasp_csum)

    # Zero head.checkSumAdjustment and recompute whole-font checksum
    h_rec, h_off, h_len = tables["head"]
    struct.pack_into(">I", data, h_off + 8, 0)
    new_head_csum = calc_sfnt_checksum(bytes(data[h_off : h_off + h_len]))
    struct.pack_into(">I", data, h_rec + 4, new_head_csum)
    whole_csum = calc_sfnt_checksum(bytes(data))
    adj = (0xB1B0AFBA - whole_csum) & 0xFFFFFFFF
    struct.pack_into(">I", data, h_off + 8, adj)

    with open(dst_path, "wb") as f:
        f.write(data)

    changed = sum(1 for a, b in zip(orig, data) if a != b)
    print(f"  patched {os.path.basename(src_path)} -> {os.path.basename(dst_path)} ({changed} bytes changed)")


def download_if_needed(out_dir: str):
    os.makedirs(out_dir, exist_ok=True)
    for tag, (url, member_glob, out_name) in SOURCES.items():
        out_path = os.path.join(out_dir, out_name)
        if os.path.exists(out_path):
            continue
        print(f"Fetching {tag} from {url} ...")
        if member_glob is None:
            urllib.request.urlretrieve(url, out_path)
        else:
            zip_path = os.path.join(out_dir, f"{tag}.zip")
            urllib.request.urlretrieve(url, zip_path)
            with zipfile.ZipFile(zip_path) as zf:
                matches = [
                    m for m in zf.namelist()
                    if m.endswith("IBMPlexSans-Regular.ttf") and (
                        "complete/ttf" in m or tag != "1.3.6"
                    )
                ]
                if not matches:
                    raise RuntimeError(f"Could not locate IBMPlexSans-Regular.ttf in {zip_path}")
                with zf.open(matches[0]) as src, open(out_path, "wb") as dst:
                    dst.write(src.read())
            os.remove(zip_path)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out-dir", required=True, help="Directory to store downloaded & patched TTFs")
    args = ap.parse_args()

    download_if_needed(args.out_dir)

    for tag, (_, _, out_name) in SOURCES.items():
        inspect_ttf(tag, os.path.join(args.out_dir, out_name))

    print("\n=== Surgical gasp-only patches (9..16 ppem -> 0x000f) ===")
    patch_gasp_only(
        os.path.join(args.out_dir, "IBMPlexSans-Regular-v2.0.0.ttf"),
        os.path.join(args.out_dir, "IBMPlexSans-Regular-v2.0.0-gasp000f.ttf"),
    )
    patch_gasp_only(
        os.path.join(args.out_dir, "IBMPlexSans-Regular-1.3.6.ttf"),
        os.path.join(args.out_dir, "IBMPlexSans-Regular-1.3.6-gasp000f.ttf"),
    )


if __name__ == "__main__":
    main()
