#!/usr/bin/env python3
"""Participant-level statistical analyzer for Clearstem Public 3-Way Blind Study.

Reads one or more JSON / JSONL session files (exported from Cloudflare KV
STUDY_RESULTS or downloaded directly from public_blind_study.html) and produces:
  1. Whole-participant cluster-bootstrapped 95% CIs (10,000 resamples) for all
     3 pairwise comparisons (Unified Auto vs Stock, AutoNeedV2 vs Stock,
     AutoNeedV2 vs Unified Auto).
  2. 3-way Bradley-Terry preference model ratings (with clustered bootstrap CIs).
  3. Stratified breakdowns by Scale (1x/2x/3x), Language (Latin/Japanese/Chinese),
     Typeface (Sans/Serif/Thin/Mono), Polarity (Light/Dark), Reader Group
     (Native JP/ZH, Type Designers, General), and OS / DPR.
  4. Inclusion/exclusion sensitivity checks (ties split 0.5 vs excluded;
     completed-only vs partial; integer-DPR vs fractional-DPR; fast-click filter).
  5. Strict separation of Aesthetic Preference vs Legibility Divergence notes.

Usage:
  python3 analyze_sessions.py path/to/sessions.jsonl [more.json ...]
  python3 analyze_sessions.py --self-test
"""

from __future__ import annotations

import argparse
import json
import math
import pathlib
import random
import sys
from collections import Counter, defaultdict
from typing import Any

ARMS = ("stock", "auto", "v2")
ARM_NAMES = {
    "stock": "Stock (Unmodified)",
    "auto": "Unified Auto",
    "v2": "AutoNeedV2",
}
PAIR_SPECS = [
    ("stock_vs_auto", "auto", "stock", "Unified Auto vs Stock"),
    ("stock_vs_v2", "v2", "stock", "AutoNeedV2 vs Stock"),
    ("auto_vs_v2", "v2", "auto", "AutoNeedV2 vs Unified Auto"),
]


def load_sessions(paths: list[pathlib.Path]) -> list[dict[str, Any]]:
    sessions_by_id: dict[str, dict[str, Any]] = {}
    for p in paths:
        if p.is_dir():
            for child in sorted(p.glob("*.json*")):
                for s in load_sessions([child]):
                    sessions_by_id[s["session_id"]] = s
            continue
        text = p.read_text(encoding="utf-8").strip()
        if not text:
            continue
        if text.startswith("["):
            items = json.loads(text)
        elif text.startswith("{") and "\n{" not in text:
            items = [json.loads(text)]
        else:
            items = [json.loads(line) for line in text.splitlines() if line.strip()]
        for obj in items:
            if not isinstance(obj, dict) or not obj.get("trials"):
                continue
            sid = str(obj.get("session_id") or f"anon-{len(sessions_by_id)}")
            # Keep the latest/most complete submission if a participant continued
            prev = sessions_by_id.get(sid)
            if prev is None or len(obj["trials"]) >= len(prev["trials"]):
                sessions_by_id[sid] = obj
    return list(sessions_by_id.values())


def filter_sessions(
    sessions: list[dict[str, Any]],
    *,
    completed_only: bool = True,
    integer_dpr_only: bool = False,
    exclude_lowres_mobile_inspection: bool = False,
    min_response_ms: int = 0,
    min_trials: int = 1,
) -> list[dict[str, Any]]:
    out = []
    for s in sessions:
        if completed_only and not s.get("completed", False):
            continue
        client = s.get("client") or {}
        if integer_dpr_only and not client.get("is_integer_dpr", True):
            continue
        trials = [
            t
            for t in s.get("trials", [])
            if int(t.get("response_ms", 1000)) >= min_response_ms
            and not (exclude_lowres_mobile_inspection and t.get("inspection_class") == "mobile_lowres_inspection")
        ]
        if len(trials) < min_trials:
            continue
        copy = dict(s)
        copy["trials"] = trials
        out.append(copy)
    return out


def pair_score(
    sessions: list[dict[str, Any]],
    pair_type: str,
    win_arm: str,
    lose_arm: str,
    *,
    tie_mode: str = "split",
    predicate=None,
) -> tuple[float, int, int, int, int]:
    """Return (rate, wins, losses, ties, n_participants_contributing)."""
    wins = 0
    losses = 0
    ties = 0
    part_count = 0
    for s in sessions:
        contributed = False
        for t in s["trials"]:
            if t.get("pair_type") != pair_type:
                continue
            if predicate and not predicate(s, t):
                continue
            contributed = True
            p = t.get("pick_arm")
            if p == win_arm:
                wins += 1
            elif p == lose_arm:
                losses += 1
            else:
                ties += 1
        if contributed:
            part_count += 1
    if tie_mode == "exclude":
        denom = wins + losses
        rate = (wins / denom) if denom > 0 else float("nan")
    else:
        denom = wins + losses + ties
        rate = ((wins + 0.5 * ties) / denom) if denom > 0 else float("nan")
    return rate, wins, losses, ties, part_count


def cluster_bootstrap_pair(
    sessions: list[dict[str, Any]],
    pair_type: str,
    win_arm: str,
    lose_arm: str,
    *,
    tie_mode: str = "split",
    predicate=None,
    n_boot: int = 10000,
    seed: int = 42,
) -> dict[str, Any]:
    # Pre-aggregate per participant cluster for fast O(N_participants) resampling
    clusters: list[tuple[int, int, int]] = []
    for s in sessions:
        w = l = ti = 0
        for t in s["trials"]:
            if t.get("pair_type") != pair_type:
                continue
            if predicate and not predicate(s, t):
                continue
            p = t.get("pick_arm")
            if p == win_arm:
                w += 1
            elif p == lose_arm:
                l += 1
            else:
                ti += 1
        if w + l + ti > 0:
            clusters.append((w, l, ti))

    tot_w = sum(c[0] for c in clusters)
    tot_l = sum(c[1] for c in clusters)
    tot_t = sum(c[2] for c in clusters)
    n_c = len(clusters)
    if n_c == 0:
        return {
            "n_participants": 0,
            "n_trials": 0,
            "wins": 0,
            "losses": 0,
            "ties": 0,
            "rate": float("nan"),
            "ci_lo": float("nan"),
            "ci_hi": float("nan"),
        }

    def calc(w: int, l: int, ti: int) -> float:
        if tie_mode == "exclude":
            d = w + l
            return (w / d) if d > 0 else float("nan")
        d = w + l + ti
        return ((w + 0.5 * ti) / d) if d > 0 else float("nan")

    point = calc(tot_w, tot_l, tot_t)
    rng = random.Random(seed)
    samples: list[float] = []
    for _ in range(n_boot):
        bw = bl = bt = 0
        for _ in range(n_c):
            w, l, ti = clusters[rng.randrange(n_c)]
            bw += w
            bl += l
            bt += ti
        val = calc(bw, bl, bt)
        if not math.isnan(val):
            samples.append(val)
    samples.sort()
    if samples:
        lo = samples[int(0.025 * (len(samples) - 1))]
        hi = samples[int(0.975 * (len(samples) - 1))]
    else:
        lo = hi = float("nan")

    return {
        "n_participants": n_c,
        "n_trials": tot_w + tot_l + tot_t,
        "wins": tot_w,
        "losses": tot_l,
        "ties": tot_t,
        "rate": point,
        "ci_lo": lo,
        "ci_hi": hi,
    }


def fit_bradley_terry(
    win_matrix: dict[tuple[str, str], float],
    *,
    max_iter: int = 200,
    tol: float = 1e-9,
) -> dict[str, float]:
    """MM algorithm for 3-way Bradley-Terry strengths normalized to sum = 1.0."""
    p = {a: 1.0 / len(ARMS) for a in ARMS}
    for _ in range(max_iter):
        next_p = {}
        for i in ARMS:
            w_i = sum(win_matrix.get((i, j), 0.0) for j in ARMS if j != i)
            denom = 0.0
            for j in ARMS:
                if j == i:
                    continue
                n_ij = win_matrix.get((i, j), 0.0) + win_matrix.get((j, i), 0.0)
                if n_ij > 0:
                    denom += n_ij / (p[i] + p[j])
            next_p[i] = (w_i / denom) if denom > 0 and w_i > 0 else 1e-6
        s = sum(next_p.values())
        next_p = {k: v / s for k, v in next_p.items()}
        diff = max(abs(next_p[k] - p[k]) for k in ARMS)
        p = next_p
        if diff < tol:
            break
    return p


def bradley_terry_with_ci(
    sessions: list[dict[str, Any]],
    *,
    tie_mode: str = "split",
    n_boot: int = 4000,
    seed: int = 99,
) -> dict[str, dict[str, float]]:
    # Per-participant win matrices
    per_part: list[dict[tuple[str, str], float]] = []
    for s in sessions:
        mat: dict[tuple[str, str], float] = defaultdict(float)
        has_any = False
        for t in s["trials"]:
            la, ra, pa = t.get("left_arm"), t.get("right_arm"), t.get("pick_arm")
            if la not in ARMS or ra not in ARMS or la == ra:
                continue
            has_any = True
            if pa == la:
                mat[(la, ra)] += 1.0
            elif pa == ra:
                mat[(ra, la)] += 1.0
            elif tie_mode == "split":
                mat[(la, ra)] += 0.5
                mat[(ra, la)] += 0.5
        if has_any:
            per_part.append(mat)

    if not per_part:
        return {a: {"score": float("nan"), "ci_lo": float("nan"), "ci_hi": float("nan")} for a in ARMS}

    total_mat: dict[tuple[str, str], float] = defaultdict(float)
    for m in per_part:
        for k, v in m.items():
            total_mat[k] += v
    point = fit_bradley_terry(total_mat)

    rng = random.Random(seed)
    boot_vals: dict[str, list[float]] = {a: [] for a in ARMS}
    n_c = len(per_part)
    for _ in range(n_boot):
        bm: dict[tuple[str, str], float] = defaultdict(float)
        for _ in range(n_c):
            m = per_part[rng.randrange(n_c)]
            for k, v in m.items():
                bm[k] += v
        est = fit_bradley_terry(bm)
        for a in ARMS:
            boot_vals[a].append(est[a])

    out = {}
    for a in ARMS:
        vals = sorted(boot_vals[a])
        out[a] = {
            "score": point[a],
            "ci_lo": vals[int(0.025 * (len(vals) - 1))],
            "ci_hi": vals[int(0.975 * (len(vals) - 1))],
        }
    return out


def fmt_pct(x: float) -> str:
    return "—" if math.isnan(x) else f"{x * 100:5.1f}%"


def print_report(sessions: list[dict[str, Any]], *, n_boot: int = 10000, label: str = "Human Evaluation") -> None:
    print(f"# Clearstem 3-Way Blinded Evaluation Report ({label})")
    print()
    n_raw = len(sessions)
    n_trials_raw = sum(len(s["trials"]) for s in sessions)
    n_completed = sum(1 for s in sessions if s.get("completed"))
    n_int_dpr = sum(1 for s in sessions if (s.get("client") or {}).get("is_integer_dpr", True))
    print(f"- **Loaded unique participant sessions:** {n_raw} ({n_completed} completed, {n_int_dpr} integer-DPR)")
    print(f"- **Total trials across loaded sessions:** {n_trials_raw}")
    print()

    primary = filter_sessions(
        sessions,
        completed_only=True,
        integer_dpr_only=True,
        exclude_lowres_mobile_inspection=True,
        min_trials=3,
    )
    if not primary:
        primary = filter_sessions(sessions, completed_only=False, integer_dpr_only=False, min_trials=1)
        cohort_name = "All Available Sessions (Fallback)"
    else:
        cohort_name = "Primary Cohort (Completed · Integer DPR · Native Reading Sizes · Ties Split 0.5)"

    print(f"## 1. Headline Pairwise Aesthetic Preference — {cohort_name}")
    print(f"*(Whole-participant cluster bootstrap, {n_boot:,} resamples, 95% CI)*")
    print()
    print("| Comparison | Participants | Trials | Win / Loss / Tie | Win Rate (95% CI) |")
    print("|---|---:|---:|---:|---:|")
    for ptype, w_arm, l_arm, title in PAIR_SPECS:
        r = cluster_bootstrap_pair(primary, ptype, w_arm, l_arm, tie_mode="split", n_boot=n_boot)
        print(
            f"| {title} | {r['n_participants']} | {r['n_trials']} | "
            f"{r['wins']} / {r['losses']} / {r['ties']} | "
            f"**{fmt_pct(r['rate'])}** ({fmt_pct(r['ci_lo'])}–{fmt_pct(r['ci_hi'])}) |"
        )
    print()

    print("## 2. 3-Way Bradley-Terry Latent Preference Strength")
    print("*(Normalized shares summing to 100%; equal preference = 33.3%)*")
    print()
    bt = bradley_terry_with_ci(primary, tie_mode="split", n_boot=min(n_boot, 4000))
    print("| Candidate | Bradley-Terry Share | 95% Cluster Bootstrap CI |")
    print("|---|---:|---:|")
    for a in ARMS:
        b = bt[a]
        print(f"| {ARM_NAMES[a]} | **{fmt_pct(b['score'])}** | {fmt_pct(b['ci_lo'])}–{fmt_pct(b['ci_hi'])} |")
    print()

    print("## 3. Stratified Breakdowns (AutoNeedV2 vs Unified Auto & vs Stock)")
    all_completed_int = filter_sessions(sessions, completed_only=True, integer_dpr_only=True, min_trials=1)
    strata_defs = [
        ("Scale", ["1x", "2x", "3x", "3x_mobile"], lambda v: (lambda s, t, v=v: t.get("scale") == v)),
        (
            "Inspection Class",
            ["native_3x_mobile", "native_2x_desktop", "native_1x_desktop", "mobile_lowres_inspection", "cross_scale_inspection"],
            lambda v: (lambda s, t, v=v: t.get("inspection_class") == v),
        ),
        ("Language", ["Latin", "Japanese", "Chinese"], lambda v: (lambda s, t, v=v: t.get("language") == v)),
        ("Typeface", ["Sans", "Serif", "Thin", "Mono"], lambda v: (lambda s, t, v=v: t.get("typeface") == v)),
        ("Polarity", ["light", "dark"], lambda v: (lambda s, t, v=v: t.get("theme") == v)),
        (
            "Reader Group",
            ["Native JP/ZH", "Type Designers", "General / Dev"],
            lambda v: (
                (lambda s, t: any(x in (s.get("profile") or {}).get("primary_languages", []) for x in ("Japanese", "Chinese_SC", "Chinese_TC")))
                if v == "Native JP/ZH"
                else (lambda s, t: (s.get("profile") or {}).get("role") == "type_designer")
                if v == "Type Designers"
                else (lambda s, t: (s.get("profile") or {}).get("role") in ("general_reader", "designer_dev", "unspecified"))
            ),
        ),
    ]
    print("| Stratum | Group | Auto vs Stock (95% CI) | V2 vs Stock (95% CI) | V2 vs Auto (95% CI) | N_part |")
    print("|---|---|---|---|---|---:|")
    for s_name, vals, make_pred in strata_defs:
        cohort = all_completed_int if s_name == "Inspection Class" else primary
        for v in vals:
            pred = make_pred(v)
            r_as = cluster_bootstrap_pair(cohort, "stock_vs_auto", "auto", "stock", predicate=pred, n_boot=min(n_boot, 3000))
            r_vs = cluster_bootstrap_pair(cohort, "stock_vs_v2", "v2", "stock", predicate=pred, n_boot=min(n_boot, 3000))
            r_va = cluster_bootstrap_pair(cohort, "auto_vs_v2", "v2", "auto", predicate=pred, n_boot=min(n_boot, 3000))
            np_max = max(r_as["n_participants"], r_vs["n_participants"], r_va["n_participants"])
            if np_max == 0:
                continue
            print(
                f"| {s_name} | {v} | "
                f"{fmt_pct(r_as['rate'])} ({fmt_pct(r_as['ci_lo'])}–{fmt_pct(r_as['ci_hi'])}) | "
                f"{fmt_pct(r_vs['rate'])} ({fmt_pct(r_vs['ci_lo'])}–{fmt_pct(r_vs['ci_hi'])}) | "
                f"{fmt_pct(r_va['rate'])} ({fmt_pct(r_va['ci_lo'])}–{fmt_pct(r_va['ci_hi'])}) | "
                f"{np_max} |"
            )
    print()

    print("## 4. Inclusion / Exclusion Sensitivity Analysis (AutoNeedV2 vs Unified Auto)")
    print("| Specification | Participants | Trials | V2 vs Auto Rate (95% CI) |")
    print("|---|---:|---:|---:|")
    sens_specs = [
        ("Primary (Completed, Int DPR, Native Sizes, Ties=0.5)", filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=True), "split"),
        ("Include Mobile Low-Res Inspection Trials", filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=False), "split"),
        ("Decided Only (Exclude Ties)", filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=True), "exclude"),
        ("Include Partial Sessions (>=6 trials)", filter_sessions(sessions, completed_only=False, integer_dpr_only=True, exclude_lowres_mobile_inspection=True, min_trials=6), "split"),
        ("Include Fractional DPR Displays", filter_sessions(sessions, completed_only=True, integer_dpr_only=False, exclude_lowres_mobile_inspection=True), "split"),
        ("Exclude Fast Clicks (<800 ms)", filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=True, min_response_ms=800), "split"),
    ]
    for title, sub, tmode in sens_specs:
        r = cluster_bootstrap_pair(sub, "auto_vs_v2", "v2", "auto", tie_mode=tmode, n_boot=min(n_boot, 4000))
        print(
            f"| {title} | {r['n_participants']} | {r['n_trials']} | "
            f"**{fmt_pct(r['rate'])}** ({fmt_pct(r['ci_lo'])}–{fmt_pct(r['ci_hi'])}) |"
        )
    print()

    print("## 5. Aesthetic Preference vs Legibility Divergence Notes")
    note_counts: Counter[str] = Counter()
    diverged_by_winner: Counter[str] = Counter()
    for s in primary:
        for t in s["trials"]:
            tag = t.get("note_tag") or ""
            if tag:
                note_counts[tag] += 1
                if tag == "legibility_diverged":
                    diverged_by_winner[t.get("pick_arm", "tie")] += 1
    if not note_counts:
        print("- No optional qualitative tags recorded in this dataset.")
    else:
        for tag, cnt in note_counts.most_common():
            print(f"- `{tag}`: {cnt} trials")
        if diverged_by_winner:
            parts = ", ".join(f"{ARM_NAMES.get(k, k)}={v}" for k, v in diverged_by_winner.items())
            print(f"- **Beauty-vs-sharpness divergence breakdown (chosen aesthetic winner):** {parts}")


def run_self_test() -> None:
    """Synthetic dry-run verifying cluster bootstrap & Bradley-Terry math (NOT real human data)."""
    rng = random.Random(2026)
    synth_sessions = []
    specs = [
        ("lat_sans_1x_light", "Latin", "Sans", "1x", 14, "light"),
        ("lat_sans_2x_light", "Latin", "Sans", "2x", 24, "light"),
        ("lat_serif_2x_light", "Latin", "Serif", "2x", 24, "light"),
        ("jp_serif_2x_dark", "Japanese", "Serif", "2x", 24, "dark"),
        ("zh_serif_2x_light", "Chinese", "Serif", "2x", 24, "light"),
    ]
    for pid in range(18):
        is_jp_zh = pid < 6
        is_td = 6 <= pid < 10
        dpr = 2.0 if pid % 3 != 0 else (1.0 if pid % 2 == 0 else 1.5)
        trials = []
        idx = 0
        for cid, lang, tf, sc, ppem, theme in specs:
            for ptype, a1, a2 in [
                ("stock_vs_auto", "stock", "auto"),
                ("stock_vs_v2", "stock", "v2"),
                ("auto_vs_v2", "auto", "v2"),
            ]:
                # Synthetic ground truth just to exercise every code path
                r = rng.random()
                if ptype == "stock_vs_auto":
                    pick = "auto" if r < 0.65 else ("stock" if r < 0.9 else "tie")
                elif ptype == "stock_vs_v2":
                    pick = "v2" if r < 0.72 else ("stock" if r < 0.92 else "tie")
                else:
                    pick = "v2" if r < 0.58 else ("auto" if r < 0.88 else "tie")
                note = "cleaner_counters" if (idx % 5 == 0) else ("legibility_diverged" if idx % 11 == 0 else "")
                trials.append(
                    {
                        "trial_idx": idx,
                        "cell_id": cid,
                        "language": lang,
                        "typeface": tf,
                        "scale": sc,
                        "ppem": ppem,
                        "logical_px": round(ppem / max(1.0, dpr), 1),
                        "inspection_class": "native_3x_mobile" if sc == "3x_mobile" else ("native_2x_desktop" if sc == "2x" else "native_1x_desktop"),
                        "used_loupe": False,
                        "theme": theme,
                        "pair_type": ptype,
                        "left_arm": a1,
                        "right_arm": a2,
                        "pick_side": "A" if pick == a1 else ("B" if pick == a2 else "tie"),
                        "pick_arm": pick,
                        "note_tag": note,
                        "response_ms": rng.randint(1200, 6500),
                    }
                )
                idx += 1
        synth_sessions.append(
            {
                "schema_version": "clearstem-public-eval-v1",
                "session_id": f"synth-{pid:03d}",
                "completed": pid != 17,
                "client": {
                    "os_family": ["macos", "linux", "windows"][pid % 3],
                    "browser_family": "chrome",
                    "dpr": dpr,
                    "is_integer_dpr": abs(dpr - round(dpr)) < 0.01,
                },
                "profile": {
                    "primary_languages": ["Japanese"] if is_jp_zh else ["English"],
                    "role": "type_designer" if is_td else "general_reader",
                },
                "trials": trials,
            }
        )
    print_report(synth_sessions, n_boot=2000, label="SYNTHETIC SELF-TEST ONLY — NOT HUMAN DATA")


def main() -> None:
    ap = argparse.ArgumentParser(description="Analyze Clearstem Public 3-Way Blind Study sessions.")
    ap.add_argument("paths", nargs="*", type=pathlib.Path, help="JSON / JSONL files or directories")
    ap.add_argument("--boot", type=int, default=10000, help="Bootstrap resamples (default: 10000)")
    ap.add_argument("--self-test", action="store_true", help="Run synthetic dry-run self-test")
    args = ap.parse_args()

    if args.self_test:
        run_self_test()
        return

    if not args.paths:
        ap.error("Provide one or more session JSON/JSONL paths, or pass --self-test.")

    sessions = load_sessions(args.paths)
    if not sessions:
        print("No valid sessions found.", file=sys.stderr)
        sys.exit(1)
    print_report(sessions, n_boot=args.boot)


if __name__ == "__main__":
    main()
