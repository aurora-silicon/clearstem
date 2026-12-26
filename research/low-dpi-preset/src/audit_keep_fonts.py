#!/usr/bin/env python3
"""
Isolated Fontconfig sandbox audit for Clearstem `--keep-fonts` and experimental
low-DPI profiles. Simulates Ahmed's CachyOS Fontconfig aliases:
  - sans-serif  -> Adwaita Sans (+ Noto Sans Arabic fallback)
  - serif       -> Noto Serif (+ Noto Sans Arabic fallback)
  - monospace   -> JetBrainsMono Nerd Font
  - ui-monospace -> JetBrainsMono Nerd Font
  - system-ui   -> Adwaita Sans
Verifies whether each Clearstem Fontconfig file preserves 100% of resolved
families and fallback ordering while applying its intended rendering properties.
"""
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
OUT = REPO / "research/low-dpi-preset/results/keep_fonts_audit.txt"

USER_BASELINE_CONF = """<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <match target="pattern">
    <test name="family" qual="any"><string>sans-serif</string></test>
    <edit name="family" mode="prepend" binding="strong">
      <string>Adwaita Sans</string>
      <string>Noto Sans Arabic</string>
    </edit>
  </match>
  <match target="pattern">
    <test name="family" qual="any"><string>serif</string></test>
    <edit name="family" mode="prepend" binding="strong">
      <string>Noto Serif</string>
      <string>Noto Sans Arabic</string>
    </edit>
  </match>
  <match target="pattern">
    <test name="family" qual="any"><string>monospace</string></test>
    <edit name="family" mode="prepend" binding="strong">
      <string>JetBrainsMono Nerd Font</string>
      <string>Noto Sans Arabic</string>
    </edit>
  </match>
  <match target="pattern">
    <test name="family" qual="any"><string>ui-monospace</string></test>
    <edit name="family" mode="prepend" binding="strong">
      <string>JetBrainsMono Nerd Font</string>
    </edit>
  </match>
  <match target="pattern">
    <test name="family" qual="any"><string>system-ui</string></test>
    <edit name="family" mode="prepend" binding="strong">
      <string>Adwaita Sans</string>
    </edit>
  </match>
</fontconfig>
"""

QUERIES = [
    "sans-serif",
    "serif",
    "monospace",
    "ui-monospace",
    "system-ui",
    "sans-serif:lang=ar",
    "serif:lang=ar",
    "monospace:lang=ar",
]

PROFILES = [
    ("baseline_no_clearstem", None),
    ("old_buggy_60_clearstem", REPO / "fontconfig/60-clearstem.conf"),
    ("fixed_keep_fonts_rendering_only", REPO / "fontconfig/60-clearstem-rendering-only.conf"),
    ("exp_lowdpi_gray", REPO / "research/low-dpi-preset/fontconfig/60-clearstem-lowdpi-gray.conf"),
    ("exp_lowdpi_rgb", REPO / "research/low-dpi-preset/fontconfig/60-clearstem-lowdpi-rgb.conf"),
]


def run_profile(conf_path):
    with tempfile.TemporaryDirectory(prefix="clearstem_fc_audit_") as tmp:
        tmp_p = Path(tmp)
        confd = tmp_p / "conf.d"
        confd.mkdir()
        (confd / "50-user-aliases.conf").write_text(USER_BASELINE_CONF, encoding="utf-8")
        if conf_path is not None:
            shutil.copy2(conf_path, confd / "60-clearstem.conf")

        master = tmp_p / "fonts.conf"
        master.write_text(
            f"""<?xml version="1.0"?>
<!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
<fontconfig>
  <include ignore_missing="no">/etc/fonts/fonts.conf</include>
  <include ignore_missing="no">{confd}</include>
</fontconfig>
""",
            encoding="utf-8",
        )
        empty_home = tmp_p / "home"
        empty_home.mkdir()
        env = os.environ.copy()
        env["HOME"] = str(empty_home)
        env["XDG_CONFIG_HOME"] = str(empty_home / ".config")
        env["FONTCONFIG_FILE"] = str(master)

        res = {}
        for q in QUERIES:
            top = subprocess.check_output(
                [
                    "fc-match",
                    "-f",
                    "%{family[0]} | hint=%{hinting} style=%{hintstyle} rgba=%{rgba} lcd=%{lcdfilter}",
                    q,
                ],
                env=env,
                text=True,
            ).strip()
            stack = subprocess.check_output(
                ["fc-match", "-s", "-f", "%{family[0]}\n", q],
                env=env,
                text=True,
            ).splitlines()[:6]
            res[q] = (top, stack)
        return res


def main():
    lines = []
    results = {}
    for name, path in PROFILES:
        results[name] = run_profile(path)

    base = results["baseline_no_clearstem"]
    for name, _ in PROFILES:
        lines.append(f"=== Profile: {name} ===")
        r = results[name]
        mismatches = 0
        for q in QUERIES:
            top, stack = r[q]
            _, base_stack = base[q]
            ok = stack == base_stack
            if not ok:
                mismatches += 1
            status = "MATCH" if ok else "MUTATED"
            lines.append(f"  [{status:7s}] {q:20s} -> {top}")
            if not ok:
                lines.append(f"            baseline stack: {base_stack[:4]}")
                lines.append(f"            profile  stack: {stack[:4]}")
        lines.append(f"  Summary: {len(QUERIES) - mismatches}/{len(QUERIES)} fallback chains preserved identically\n")

    text = "\n".join(lines)
    OUT.write_text(text, encoding="utf-8")
    print(text)


if __name__ == "__main__":
    main()
