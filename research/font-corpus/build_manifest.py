#!/usr/bin/env python3
"""
Build a curated, diverse manifest of ~75-85 font faces/variable instances from
locally installed system fonts (plus IBM Plex Sans if cached in ../ibm-plex/.fonts)
spanning:
  - Popular hinted & unhinted TrueType Sans, Serif, and Monospace fonts
  - CFF / OpenType (.otf) comparison fonts
  - Weight sweeps (Thin 100 -> Black 900) and Variable font wght axis sweeps
  - Writing systems: Latin, Cyrillic, Greek, Arabic, Hebrew, Devanagari,
    Bengali, Gujarati, Tamil, Thai, Armenian, and CJK (JP/SC/KR/TC)

Output TSV columns:
  id, path, face_index, wght_override, category, script, label
"""
import argparse
import hashlib
import os
import struct
import subprocess
import sys


def file_provenance(path: str):
    """Return (sha256_hex, head_font_revision_str) for cryptographic binary pinning."""
    h = hashlib.sha256()
    with open(path, "rb") as f:
        data = f.read()
    h.update(data)
    rev_str = "n/a"
    try:
        # Handle both single SFNT and TTC collections (use first face head if TTC)
        off0 = 0
        if data[:4] == b"ttcf":
            off0 = struct.unpack(">I", data[12:16])[0]
        _, nt = struct.unpack(">IH", data[off0 : off0 + 6])
        for i in range(nt):
            rec = off0 + 12 + i * 16
            tag = data[rec : rec + 4]
            if tag == b"head":
                _, toff, _ = struct.unpack(">III", data[rec + 4 : rec + 16])
                _, rev = struct.unpack(">II", data[toff : toff + 8])
                rev_str = f"{rev / 65536.0:.4f}"
                break
    except Exception:
        pass
    return h.hexdigest(), rev_str


def fc_find(pattern: str):
    try:
        out = subprocess.check_output(
            ["fc-match", "-f", "%{file}\t%{index}\t%{family}\t%{style}\n", pattern],
            text=True,
        ).strip()
        if not out:
            return None
        parts = out.split("\t")
        if len(parts) >= 2 and os.path.exists(parts[0]):
            return parts[0], int(parts[1]), parts[2], parts[3] if len(parts) > 3 else ""
    except Exception:
        return None
    return None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True, help="Output TSV manifest path")
    args = ap.parse_args()

    here = os.path.dirname(os.path.abspath(__file__))
    plex_dir = os.path.abspath(os.path.join(here, "..", "ibm-plex", ".fonts"))

    entries = []
    seen = set()

    def add(fid, path, face_idx, wght, cat, script, label):
        if not path or not os.path.exists(path):
            return
        key = (os.path.realpath(path), face_idx, wght, script)
        if key in seen:
            return
        seen.add(key)
        entries.append((fid, path, face_idx, wght, cat, script, label))

    # 1. Explicit curated static & variable Latin Sans/Serif/Mono + weights
    curated_paths = [
        # IBM Plex Sans (if downloaded by research/ibm-plex)
        ("ibm_plex_sans_reg", f"{plex_dir}/IBMPlexSans-Regular-1.3.6.ttf", 0, 0, "latin-sans", "latin", "IBM Plex Sans Regular (1.3.6)"),
        ("ibm_plex_var_300", f"{plex_dir}/IBMPlexSans-Variable-GoogleFonts.ttf", 0, 300, "variable-wght", "latin", "IBM Plex Sans Var (wght=300)"),
        ("ibm_plex_var_400", f"{plex_dir}/IBMPlexSans-Variable-GoogleFonts.ttf", 0, 400, "variable-wght", "latin", "IBM Plex Sans Var (wght=400)"),
        ("ibm_plex_var_500", f"{plex_dir}/IBMPlexSans-Variable-GoogleFonts.ttf", 0, 500, "variable-wght", "latin", "IBM Plex Sans Var (wght=500)"),
        ("ibm_plex_var_700", f"{plex_dir}/IBMPlexSans-Variable-GoogleFonts.ttf", 0, 700, "variable-wght", "latin", "IBM Plex Sans Var (wght=700)"),
        # Inter static weight ladder
        ("inter_100", "/usr/share/fonts/inter/Inter-Thin.otf", 0, 0, "weight-ladder", "latin", "Inter Thin (OTF)"),
        ("inter_300", "/usr/share/fonts/inter/Inter-Light.otf", 0, 0, "weight-ladder", "latin", "Inter Light (OTF)"),
        ("inter_400", "/usr/share/fonts/inter/Inter-Regular.otf", 0, 0, "weight-ladder", "latin", "Inter Regular (OTF)"),
        ("inter_500", "/usr/share/fonts/inter/Inter-Medium.otf", 0, 0, "weight-ladder", "latin", "Inter Medium (OTF)"),
        ("inter_600", "/usr/share/fonts/inter/Inter-SemiBold.otf", 0, 0, "weight-ladder", "latin", "Inter SemiBold (OTF)"),
        ("inter_700", "/usr/share/fonts/inter/Inter-Bold.otf", 0, 0, "weight-ladder", "latin", "Inter Bold (OTF)"),
        ("inter_900", "/usr/share/fonts/inter/Inter-Black.otf", 0, 0, "weight-ladder", "latin", "Inter Black (OTF)"),
        # Inter Variable (TrueType) weight sweep
        ("inter_var_200", "/usr/share/fonts/inter/InterVariable.ttf", 0, 200, "variable-wght", "latin", "Inter Variable TTF (wght=200)"),
        ("inter_var_300", "/usr/share/fonts/inter/InterVariable.ttf", 0, 300, "variable-wght", "latin", "Inter Variable TTF (wght=300)"),
        ("inter_var_400", "/usr/share/fonts/inter/InterVariable.ttf", 0, 400, "variable-wght", "latin", "Inter Variable TTF (wght=400)"),
        ("inter_var_500", "/usr/share/fonts/inter/InterVariable.ttf", 0, 500, "variable-wght", "latin", "Inter Variable TTF (wght=500)"),
        ("inter_var_600", "/usr/share/fonts/inter/InterVariable.ttf", 0, 600, "variable-wght", "latin", "Inter Variable TTF (wght=600)"),
        ("inter_var_700", "/usr/share/fonts/inter/InterVariable.ttf", 0, 700, "variable-wght", "latin", "Inter Variable TTF (wght=700)"),
        ("inter_var_800", "/usr/share/fonts/inter/InterVariable.ttf", 0, 800, "variable-wght", "latin", "Inter Variable TTF (wght=800)"),
        # Adwaita Sans Variable (TrueType) weight sweep
        ("adwaita_var_300", "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf", 0, 300, "variable-wght", "latin", "Adwaita Sans Var (wght=300)"),
        ("adwaita_var_400", "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf", 0, 400, "variable-wght", "latin", "Adwaita Sans Var (wght=400)"),
        ("adwaita_var_600", "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf", 0, 600, "variable-wght", "latin", "Adwaita Sans Var (wght=600)"),
        ("adwaita_var_700", "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf", 0, 700, "variable-wght", "latin", "Adwaita Sans Var (wght=700)"),
        # Adwaita Mono
        ("adwaita_mono_reg", "/usr/share/fonts/Adwaita/AdwaitaMono-Regular.ttf", 0, 0, "latin-mono", "latin", "Adwaita Mono Regular"),
        ("adwaita_mono_bold", "/usr/share/fonts/Adwaita/AdwaitaMono-Bold.ttf", 0, 0, "latin-mono", "latin", "Adwaita Mono Bold"),
        # Source Serif 4 (CFF OTF + Variable)
        ("source_serif_light", "/usr/share/fonts/adobe-source-serif/SourceSerif4-Light.otf", 0, 0, "latin-serif-cff", "latin", "Source Serif 4 Light (CFF)"),
        ("source_serif_reg", "/usr/share/fonts/adobe-source-serif/SourceSerif4-Regular.otf", 0, 0, "latin-serif-cff", "latin", "Source Serif 4 Regular (CFF)"),
        ("source_serif_bold", "/usr/share/fonts/adobe-source-serif/SourceSerif4-Bold.otf", 0, 0, "latin-serif-cff", "latin", "Source Serif 4 Bold (CFF)"),
        ("source_serif_var_400", "/usr/share/fonts/adobe-source-serif/SourceSerif4Variable-Roman.otf", 0, 400, "variable-wght", "latin", "Source Serif 4 Var (CFF wght=400)"),
        # GeistMono Nerd Font (CFF)
        ("geist_mono_light", "/usr/share/fonts/OTF/GeistMonoNerdFont-Light.otf", 0, 0, "latin-mono-cff", "latin", "GeistMono NF Light (CFF)"),
        ("geist_mono_reg", "/usr/share/fonts/OTF/GeistMonoNerdFont-Regular.otf", 0, 0, "latin-mono-cff", "latin", "GeistMono NF Regular (CFF)"),
        ("geist_mono_bold", "/usr/share/fonts/OTF/GeistMonoNerdFont-Bold.otf", 0, 0, "latin-mono-cff", "latin", "GeistMono NF Bold (CFF)"),
    ]
    for row in curated_paths:
        add(*row)

    # 2. Fontconfig queries for popular Linux desktop fonts & multi-script families
    fc_queries = [
        # Popular hinted TrueType Latin Sans / Serif / Mono
        ("liberation_sans_reg", "Liberation Sans:style=Regular", "latin-sans", "latin"),
        ("liberation_sans_bold", "Liberation Sans:style=Bold", "latin-sans", "latin"),
        ("liberation_serif_reg", "Liberation Serif:style=Regular", "latin-serif", "latin"),
        ("liberation_serif_bold", "Liberation Serif:style=Bold", "latin-serif", "latin"),
        ("liberation_mono_reg", "Liberation Mono:style=Regular", "latin-mono", "latin"),
        ("liberation_mono_bold", "Liberation Mono:style=Bold", "latin-mono", "latin"),
        ("noto_sans_thin", "Noto Sans:style=Thin", "weight-ladder", "latin"),
        ("noto_sans_light", "Noto Sans:style=Light", "weight-ladder", "latin"),
        ("noto_sans_reg", "Noto Sans:style=Regular", "latin-sans", "latin"),
        ("noto_sans_med", "Noto Sans:style=Medium", "weight-ladder", "latin"),
        ("noto_sans_semi", "Noto Sans:style=SemiBold", "weight-ladder", "latin"),
        ("noto_sans_bold", "Noto Sans:style=Bold", "weight-ladder", "latin"),
        ("noto_sans_black", "Noto Sans:style=Black", "weight-ladder", "latin"),
        ("noto_serif_light", "Noto Serif:style=Light", "latin-serif", "latin"),
        ("noto_serif_reg", "Noto Serif:style=Regular", "latin-serif", "latin"),
        ("noto_serif_bold", "Noto Serif:style=Bold", "latin-serif", "latin"),
        ("noto_mono_reg", "Noto Sans Mono:style=Regular", "latin-mono", "latin"),
        ("noto_mono_bold", "Noto Sans Mono:style=Bold", "latin-mono", "latin"),
        ("jetbrains_mono_reg", "JetBrainsMono Nerd Font:style=Regular", "latin-mono", "latin"),
        ("jetbrains_mono_bold", "JetBrainsMono Nerd Font:style=Bold", "latin-mono", "latin"),
        ("ia_writer_mono", "iA Writer Mono S:style=Regular", "latin-mono", "latin"),
        ("ia_writer_duo", "iA Writer Duo S:style=Regular", "latin-mono", "latin"),
        ("ia_writer_quattro", "iA Writer Quattro S:style=Regular", "latin-sans", "latin"),
        ("nimbus_sans_reg", "Nimbus Sans:style=Regular", "latin-sans-cff", "latin"),
        ("nimbus_roman_reg", "Nimbus Roman:style=Regular", "latin-serif-cff", "latin"),
        ("nimbus_mono_reg", "Nimbus Mono PS:style=Regular", "latin-mono-cff", "latin"),
        ("c059_reg", "C059:style=Roman", "latin-serif-cff", "latin"),
        ("dejavu_sans_reg", "DejaVu Sans:style=Book", "latin-sans", "latin"),
        ("dejavu_serif_reg", "DejaVu Serif:style=Book", "latin-serif", "latin"),
        ("dejavu_mono_reg", "DejaVu Sans Mono:style=Book", "latin-mono", "latin"),
        # Cyrillic & Greek on major fonts
        ("noto_sans_cyr", "Noto Sans:style=Regular", "script-cyrillic", "cyrillic"),
        ("liberation_sans_cyr", "Liberation Sans:style=Regular", "script-cyrillic", "cyrillic"),
        ("inter_var_cyr", "Inter Variable:style=Regular", "script-cyrillic", "cyrillic"),
        ("noto_serif_cyr", "Noto Serif:style=Regular", "script-cyrillic", "cyrillic"),
        ("noto_sans_grk", "Noto Sans:style=Regular", "script-greek", "greek"),
        ("liberation_sans_grk", "Liberation Sans:style=Regular", "script-greek", "greek"),
        ("noto_serif_grk", "Noto Serif:style=Regular", "script-greek", "greek"),
        # Arabic & Hebrew
        ("noto_sans_arabic_reg", "Noto Sans Arabic:style=Regular", "script-arabic", "arabic"),
        ("noto_sans_arabic_bold", "Noto Sans Arabic:style=Bold", "script-arabic", "arabic"),
        ("noto_naskh_arabic_reg", "Noto Naskh Arabic:style=Regular", "script-arabic", "arabic"),
        ("noto_kufi_arabic_reg", "Noto Kufi Arabic:style=Regular", "script-arabic", "arabic"),
        ("noto_sans_hebrew_reg", "Noto Sans Hebrew:style=Regular", "script-hebrew", "hebrew"),
        ("noto_sans_hebrew_bold", "Noto Sans Hebrew:style=Bold", "script-hebrew", "hebrew"),
        ("noto_rashi_hebrew_reg", "Noto Rashi Hebrew:style=Regular", "script-hebrew", "hebrew"),
        # Indic & Southeast Asian
        ("noto_devanagari_reg", "Noto Sans Devanagari:style=Regular", "script-indic", "devanagari"),
        ("noto_devanagari_bold", "Noto Sans Devanagari:style=Bold", "script-indic", "devanagari"),
        ("noto_serif_devanagari_reg", "Noto Serif Devanagari:style=Regular", "script-indic", "devanagari"),
        ("noto_bengali_reg", "Noto Sans Bengali:style=Regular", "script-indic", "bengali"),
        ("noto_gujarati_reg", "Noto Sans Gujarati:style=Regular", "script-indic", "gujarati"),
        ("noto_tamil_reg", "Noto Sans Tamil:style=Regular", "script-indic", "tamil"),
        ("noto_thai_reg", "Noto Sans Thai:style=Regular", "script-thai", "thai"),
        ("noto_serif_thai_reg", "Noto Serif Thai:style=Regular", "script-thai", "thai"),
        ("noto_armenian_reg", "Noto Sans Armenian:style=Regular", "script-armenian", "armenian"),
        ("noto_georgian_reg", "Noto Sans Georgian:style=Regular", "script-georgian", "georgian"),
        # CJK (JP / SC / KR / TC — multiple weights)
        ("noto_cjk_jp_light", "Noto Sans CJK JP:style=Light", "script-cjk", "cjk"),
        ("noto_cjk_jp_reg", "Noto Sans CJK JP:style=Regular", "script-cjk", "cjk"),
        ("noto_cjk_jp_bold", "Noto Sans CJK JP:style=Bold", "script-cjk", "cjk"),
        ("noto_cjk_jp_black", "Noto Sans CJK JP:style=Black", "script-cjk", "cjk"),
        ("noto_cjk_sc_reg", "Noto Sans CJK SC:style=Regular", "script-cjk", "cjk"),
        ("noto_cjk_kr_reg", "Noto Sans CJK KR:style=Regular", "script-cjk", "cjk"),
        ("noto_cjk_tc_reg", "Noto Sans CJK TC:style=Regular", "script-cjk", "cjk"),
        ("noto_serif_cjk_jp_reg", "Noto Serif CJK JP:style=Regular", "script-cjk", "cjk"),
        ("noto_mono_cjk_jp_reg", "Noto Sans Mono CJK JP:style=Regular", "script-cjk", "cjk"),
    ]

    for fid, pat, cat, script in fc_queries:
        res = fc_find(pat)
        if not res:
            continue
        path, fidx, fam, style = res
        # Guard against fontconfig falling back to an unrelated family
        want_fam = pat.split(":")[0].lower()
        if want_fam not in fam.lower() and want_fam.replace(" ", "") not in os.path.basename(path).lower():
            continue
        label = f"{fam} {style}".strip()
        add(fid, path, fidx, 0, cat, script, label)

    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    prov_cache = {}
    with open(args.out, "w") as f:
        f.write("id\tpath\tface_index\twght_override\tcategory\tscript\tlabel\tsha256\tfont_revision\n")
        for row in entries:
            p = row[1]
            if p not in prov_cache:
                prov_cache[p] = file_provenance(p)
            sha, rev = prov_cache[p]
            f.write("\t".join([str(x) for x in row] + [sha, rev]) + "\n")

    print(f"Wrote {len(entries)} curated font faces/instances (with SHA-256 provenance) to {args.out}")


if __name__ == "__main__":
    main()
