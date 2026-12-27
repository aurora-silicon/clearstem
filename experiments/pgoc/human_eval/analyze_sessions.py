#!/usr/bin/env python3
"""Participant-level statistical analyzer for Clearstem Public 3-Way Blind Study.

Supports both clearstem-public-eval-v1 and clearstem-public-eval-v2 payloads
and both v1 and v2 versioned stimuli sets.

Produces strictly separated sections so subjective preference, subjective reasons,
observed interaction behavior, objective fidelity, and actual legibility are
never conflated:
  1. Whole-participant cluster-bootstrapped 95% CIs (10,000 resamples) for all
     3 pairwise comparisons (Unified Auto vs Stock, AutoNeedV2 vs Stock,
     AutoNeedV2 vs Unified Auto).
  2. 3-way Bradley-Terry preference model ratings (with clustered bootstrap CIs).
  3. Stratified breakdowns by Stimuli Version (v1/v2), Scale (1x/2x/3x),
     Inspection Class, Language, Typeface, Polarity, and Reader Group.
  4. Inclusion/exclusion sensitivity checks (ties split 0.5 vs excluded;
     completed-only vs partial; integer-DPR vs fractional-DPR; fast-click filter).
  5. Observed Interaction Timing & Behavioral Telemetry (median, IQR, P10-P90,
     and participant-level distributions — background-tab time excluded; decision
     speed is NOT interpreted as confidence without independent evidence).
  6. Subjective Qualitative Preference & Rejection Attribution (Stock vs Optical
     Compensation spotlight, plus breakdowns by renderer, typeface, language,
     rasterization size, and light/dark polarity).

Usage:
  python3 analyze_sessions.py path/to/sessions.jsonl [more.json ...]
  python3 analyze_sessions.py --stimuli-version v2 path/to/sessions.jsonl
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

PREFERRED_REASON_LABELS = {
    "better_weight": "More natural weight",
    "sharper_edges": "Sharper, crisper edges",
    "smoother_rendering": "Smoother curves & strokes",
    "easier_to_read": "Easier to read smoothly",
    "clearer_characters": "Clearer character definition",
    "better_fine_detail": "Better fine detail & open spaces",
    "more_comfortable": "More visually comfortable",
    "better_aesthetics": "More pleasing overall look",
    "not_sure": "Not sure",
    "no_meaningful_diff": "No meaningful difference",
}

REJECTED_REASON_LABELS = {
    "too_thin_light": "Too thin or faint",
    "too_heavy_dark": "Too heavy or dark",
    "too_soft_blurry": "Too soft or blurry",
    "too_harsh_jagged": "Too harsh or jagged",
    "harder_to_read": "Harder to read smoothly",
    "muddier_characters": "Less distinct characters",
    "lost_fine_detail": "Lost fine detail / tighter spaces",
    "less_comfortable": "Less visually comfortable",
    "not_sure": "Not sure",
    "no_meaningful_diff": "No meaningful difference",
}


def session_stimuli_version(session: dict[str, Any]) -> str:
    sv = session.get("stimuli_version")
    if sv in ("v1", "v2"):
        return str(sv)
    trials = session.get("trials") or []
    if trials and trials[0].get("stimuli_version") in ("v1", "v2"):
        return str(trials[0]["stimuli_version"])
    return "v2" if session.get("schema_version") == "clearstem-public-eval-v2" else "v1"


def trial_stimuli_version(session: dict[str, Any], trial: dict[str, Any]) -> str:
    sv = trial.get("stimuli_version")
    if sv in ("v1", "v2"):
        return str(sv)
    return session_stimuli_version(session)


def _session_rank(obj: dict[str, Any]) -> tuple[int, int, str]:
    return (
        len(obj.get("trials") or []),
        len(obj.get("qualitative_followups") or []),
        str(obj.get("submitted_at") or ""),
    )


def load_sessions(paths: list[pathlib.Path]) -> list[dict[str, Any]]:
    sessions_by_id: dict[str, dict[str, Any]] = {}
    for p in paths:
        if p.is_dir():
            for child in sorted(p.glob("*.json*")):
                for s in load_sessions([child]):
                    sid = str(s.get("session_id") or f"anon-{len(sessions_by_id)}")
                    prev = sessions_by_id.get(sid)
                    if prev is None or _session_rank(s) >= _session_rank(prev):
                        if prev and not s.get("qualitative_followups") and prev.get("qualitative_followups"):
                            s = dict(s)
                            s["qualitative_followups"] = prev["qualitative_followups"]
                        sessions_by_id[sid] = s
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
            prev = sessions_by_id.get(sid)
            if prev is None or _session_rank(obj) >= _session_rank(prev):
                if prev and not obj.get("qualitative_followups") and prev.get("qualitative_followups"):
                    obj = dict(obj)
                    obj["qualitative_followups"] = prev["qualitative_followups"]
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
    stimuli_version: str = "all",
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
            and (stimuli_version == "all" or trial_stimuli_version(s, t) == stimuli_version)
        ]
        if len(trials) < min_trials:
            continue
        copy = dict(s)
        copy["trials"] = trials
        out.append(copy)
    return out


def percentile_linear(sorted_vals: list[float], p: float) -> float:
    """Linear-interpolated percentile for p in [0.0, 1.0]."""
    if not sorted_vals:
        return float("nan")
    if len(sorted_vals) == 1:
        return float(sorted_vals[0])
    pos = p * (len(sorted_vals) - 1)
    lo = int(math.floor(pos))
    hi = int(math.ceil(pos))
    if lo == hi:
        return float(sorted_vals[lo])
    frac = pos - lo
    return float(sorted_vals[lo] * (1.0 - frac) + sorted_vals[hi] * frac)


def summarize_dist(values: list[float]) -> dict[str, float]:
    clean = sorted(float(v) for v in values if v is not None and not math.isnan(float(v)))
    if not clean:
        return {
            "n": 0,
            "median": float("nan"),
            "q1": float("nan"),
            "q3": float("nan"),
            "iqr": float("nan"),
            "p10": float("nan"),
            "p90": float("nan"),
        }
    q1 = percentile_linear(clean, 0.25)
    med = percentile_linear(clean, 0.50)
    q3 = percentile_linear(clean, 0.75)
    return {
        "n": len(clean),
        "median": med,
        "q1": q1,
        "q3": q3,
        "iqr": q3 - q1,
        "p10": percentile_linear(clean, 0.10),
        "p90": percentile_linear(clean, 0.90),
    }


def fmt_ms(ms: float) -> str:
    if math.isnan(ms):
        return "—"
    if ms >= 10000:
        return f"{ms / 1000.0:.1f}s"
    return f"{int(round(ms)):,} ms"


def fmt_dist_ms(d: dict[str, float]) -> str:
    if d["n"] == 0 or math.isnan(d["median"]):
        return "—"
    return f"**{fmt_ms(d['median'])}** (IQR {fmt_ms(d['q1'])}–{fmt_ms(d['q3'])}; P10–P90 {fmt_ms(d['p10'])}–{fmt_ms(d['p90'])})"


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


def fmt_top_reasons(counter: Counter[str], total_items: int, labels: dict[str, str], top_k: int = 3) -> str:
    if not counter or total_items <= 0:
        return "—"
    parts = []
    for rid, cnt in counter.most_common(top_k):
        lbl = labels.get(rid, rid)
        pct = 100.0 * cnt / total_items
        parts.append(f"{lbl} ({cnt}, {pct:.0f}%)")
    return "; ".join(parts)


def raster_size_bucket(item: dict[str, Any]) -> str:
    sc = str(item.get("scale") or "unknown")
    ppem = int(item.get("ppem") or 0)
    if sc == "1x":
        return f"1x ({ppem}px)" if ppem else "1x"
    if sc == "2x":
        return f"2x ({ppem}px)" if ppem else "2x"
    if sc in ("3x_mobile", "3x"):
        if ppem <= 39:
            return f"{sc} (36-39px)"
        if ppem <= 45:
            return f"{sc} (42-45px)"
        return f"{sc} (48px+)"
    return f"{sc} ({ppem}px)" if ppem else sc


def print_timing_section(sessions: list[dict[str, Any]]) -> None:
    print("## 5. Observed Interaction Timing & Behavioral Telemetry (Observed Behavior Only)")
    print(
        "*(Strictly separate from subjective preference reasons, objective fidelity, and legibility. "
        "Active timing starts after both specimens decode & paint and excludes hidden/background-tab time. "
        "Reported via medians, IQRs, and participant-level distributions; decision speed is NOT interpreted as confidence.)*"
    )
    print()

    all_trial_ms: list[float] = []
    part_median_ms: list[float] = []
    ms_by_pair: dict[str, list[float]] = defaultdict(list)
    ms_by_ver: dict[str, list[float]] = defaultdict(list)

    session_active_ms: list[float] = []
    trials_active_ms: list[float] = []
    followup_active_ms: list[float] = []
    hidden_ms_vals: list[float] = []

    n_trials_total = 0
    n_loupe_trials = 0
    loupe_dur_ms: list[float] = []
    n_part_with_loupe = 0
    n_part_with_undo = 0
    total_undos = 0
    total_revisited = 0
    total_changed = 0
    v2_timing_sessions = 0

    for s in sessions:
        p_ms: list[float] = []
        used_loupe_any = False
        for t in s.get("trials", []):
            n_trials_total += 1
            rm = t.get("response_ms")
            if isinstance(rm, (int, float)) and rm > 0:
                all_trial_ms.append(float(rm))
                p_ms.append(float(rm))
                ms_by_pair[str(t.get("pair_type") or "unknown")].append(float(rm))
                ms_by_ver[trial_stimuli_version(s, t)].append(float(rm))
            if t.get("used_loupe"):
                n_loupe_trials += 1
                used_loupe_any = True
                la = t.get("loupe_active_ms")
                if isinstance(la, (int, float)) and la > 0:
                    loupe_dur_ms.append(float(la))
            if t.get("was_undone_and_revisited"):
                total_revisited += 1
            if t.get("decision_changed"):
                total_changed += 1
        if p_ms:
            part_median_ms.append(percentile_linear(sorted(p_ms), 0.50))
        if used_loupe_any:
            n_part_with_loupe += 1

        timing = s.get("timing")
        if isinstance(timing, dict):
            v2_timing_sessions += 1
            if timing.get("total_active_session_ms", 0) > 0:
                session_active_ms.append(float(timing["total_active_session_ms"]))
            if timing.get("trials_active_ms", 0) > 0:
                trials_active_ms.append(float(timing["trials_active_ms"]))
            if timing.get("followup_active_ms", 0) > 0:
                followup_active_ms.append(float(timing["followup_active_ms"]))
            hidden_ms_vals.append(float(timing.get("excluded_hidden_ms", 0)))
            uc = int(timing.get("undo_count", 0))
            total_undos += uc
            if uc > 0:
                n_part_with_undo += 1

    print("| Metric | N | Median (IQR; P10–P90) |")
    print("|---|---:|---|")
    d_pooled = summarize_dist(all_trial_ms)
    d_part = summarize_dist(part_median_ms)
    print(f"| Per-trial active decision time (pooled trials) | {d_pooled['n']} | {fmt_dist_ms(d_pooled)} |")
    print(f"| Participant-level median decision time (distribution across participants) | {d_part['n']} | {fmt_dist_ms(d_part)} |")
    for ptype, _, _, title in PAIR_SPECS:
        d = summarize_dist(ms_by_pair.get(ptype, []))
        if d["n"] > 0:
            print(f"| Active decision time — {title} | {d['n']} | {fmt_dist_ms(d)} |")
    for ver in ("v1", "v2"):
        d = summarize_dist(ms_by_ver.get(ver, []))
        if d["n"] > 0:
            print(f"| Active decision time — Stimuli `{ver}` | {d['n']} | {fmt_dist_ms(d)} |")
    if v2_timing_sessions > 0:
        d_sess = summarize_dist(session_active_ms)
        d_tr = summarize_dist(trials_active_ms)
        d_fu = summarize_dist(followup_active_ms)
        d_hid = summarize_dist([v for v in hidden_ms_vals if v > 0])
        print(f"| Total active session duration (v2 sessions) | {d_sess['n']} | {fmt_dist_ms(d_sess)} |")
        print(f"| Primary trials active duration (v2 sessions) | {d_tr['n']} | {fmt_dist_ms(d_tr)} |")
        if d_fu["n"] > 0:
            print(f"| Qualitative follow-up active duration | {d_fu['n']} | {fmt_dist_ms(d_fu)} |")
        if d_hid["n"] > 0:
            print(f"| Excluded background/hidden-tab time (sessions with >0 hidden) | {d_hid['n']} | {fmt_dist_ms(d_hid)} |")
    print()

    n_part = len(sessions)
    loupe_trial_pct = (100.0 * n_loupe_trials / n_trials_total) if n_trials_total else 0.0
    loupe_part_pct = (100.0 * n_part_with_loupe / n_part) if n_part else 0.0
    print("### Behavioral Interaction Summary")
    d_loupe = summarize_dist(loupe_dur_ms)
    loupe_dur_txt = f"; active loupe duration {fmt_dist_ms(d_loupe)}" if d_loupe["n"] > 0 else ""
    print(
        f"- **2× Loupe usage:** {n_loupe_trials}/{n_trials_total} trials ({loupe_trial_pct:.1f}%), "
        f"{n_part_with_loupe}/{n_part} participants ({loupe_part_pct:.1f}%){loupe_dur_txt}"
    )
    if v2_timing_sessions > 0:
        undo_part_pct = (100.0 * n_part_with_undo / v2_timing_sessions) if v2_timing_sessions else 0.0
        chg_rate_trials = (100.0 * total_changed / n_trials_total) if n_trials_total else 0.0
        chg_given_revisit = (100.0 * total_changed / total_revisited) if total_revisited else 0.0
        print(
            f"- **Undo & decision changes (v2 sessions={v2_timing_sessions}):** "
            f"{total_undos} undo events across {n_part_with_undo}/{v2_timing_sessions} participants ({undo_part_pct:.1f}%); "
            f"{total_changed} changed decisions ({chg_rate_trials:.1f}% of trials; "
            f"{chg_given_revisit:.1f}% of {total_revisited} undone/revisited trials)"
        )
    print()


def print_qualitative_section(sessions: list[dict[str, Any]]) -> None:
    print("## 6. Subjective Qualitative Preference & Rejection Attribution (Subjective Reasons Only)")
    print(
        "*(Collected strictly BEFORE unblinding renderer identities; kept strictly separate from "
        "observed interaction timing, objective pixel/metric fidelity, and actual legibility measurements.)*"
    )
    print()

    # Collect (session_id, followup_item)
    items: list[tuple[str, dict[str, Any]]] = []
    part_with_fu: set[str] = set()
    custom_notes: list[tuple[str, dict[str, Any]]] = []

    for s in sessions:
        sid = str(s.get("session_id") or "")
        fus = s.get("qualitative_followups") or []
        for f in fus:
            if not isinstance(f, dict):
                continue
            items.append((sid, f))
            part_with_fu.add(sid)
            if (f.get("custom_text") or "").strip():
                custom_notes.append((sid, f))

    if not items:
        print("- No v2 qualitative follow-up responses recorded in this dataset yet.")
    else:
        print(
            f"- **Follow-up coverage:** {len(items)} revisited comparisons across "
            f"{len(part_with_fu)}/{len(sessions)} participants ({len(custom_notes)} with optional custom notes)."
        )
        print()

        # 6A. Spotlight: Why Stock Wins vs Why Optical Compensation Wins
        stock_vs_opt_stock_wins = [
            (sid, f) for sid, f in items
            if f.get("preferred_arm") == "stock" and f.get("rejected_arm") in ("auto", "v2")
        ]
        stock_vs_opt_opt_wins = [
            (sid, f) for sid, f in items
            if f.get("preferred_arm") in ("auto", "v2") and f.get("rejected_arm") == "stock"
        ]
        auto_vs_v2_items = [
            (sid, f) for sid, f in items
            if {f.get("preferred_arm"), f.get("rejected_arm")} == {"auto", "v2"}
        ]

        print("### 6A. Why Participants Prefer Stock vs Optical Compensation")
        for heading, group in [
            ("When Stock Won (over Auto or AutoNeedV2)", stock_vs_opt_stock_wins),
            ("When Optical Compensation Won (Auto or AutoNeedV2 over Stock)", stock_vs_opt_opt_wins),
            ("AutoNeedV2 vs Unified Auto Head-to-Head", auto_vs_v2_items),
        ]:
            if not group:
                print(f"- **{heading}:** 0 follow-up items.")
                continue
            pref_c: Counter[str] = Counter()
            rej_c: Counter[str] = Counter()
            ctx_lang: Counter[str] = Counter()
            ctx_tf: Counter[str] = Counter()
            ctx_pol: Counter[str] = Counter()
            ctx_sz: Counter[str] = Counter()
            parts = set()
            for sid, f in group:
                parts.add(sid)
                for r in f.get("preferred_reasons") or []:
                    pref_c[r] += 1
                for r in f.get("rejected_reasons") or []:
                    rej_c[r] += 1
                ctx_lang[str(f.get("language") or "unknown")] += 1
                ctx_tf[str(f.get("typeface") or "unknown")] += 1
                ctx_pol[str(f.get("theme") or "unknown")] += 1
                ctx_sz[raster_size_bucket(f)] += 1

            print(f"#### {heading} (n={len(group)} items, {len(parts)} participants)")
            print(f"- **Top reasons preferred sample was better:** {fmt_top_reasons(pref_c, len(group), PREFERRED_REASON_LABELS, top_k=5)}")
            print(f"- **Top reasons rejected sample was worse:** {fmt_top_reasons(rej_c, len(group), REJECTED_REASON_LABELS, top_k=5)}")
            top_ctx = (
                f"Languages={dict(ctx_lang.most_common(3))}, "
                f"Typefaces={dict(ctx_tf.most_common(3))}, "
                f"Polarity={dict(ctx_pol.most_common(2))}, "
                f"Sizes={dict(ctx_sz.most_common(3))}"
            )
            print(f"- **Where these choices occurred:** {top_ctx}")
            print()

        # 6B. Attribution by Renderer
        print("### 6B. Attribution Aggregated by Renderer")
        print("| Renderer | Preferred (n) | Top Reasons Chosen | Rejected (n) | Top Reasons Rejected |")
        print("|---|---:|---|---:|---|")
        for arm in ARMS:
            p_items = [f for _, f in items if f.get("preferred_arm") == arm]
            r_items = [f for _, f in items if f.get("rejected_arm") == arm]
            pc: Counter[str] = Counter(r for f in p_items for r in (f.get("preferred_reasons") or []))
            rc: Counter[str] = Counter(r for f in r_items for r in (f.get("rejected_reasons") or []))
            print(
                f"| {ARM_NAMES[arm]} | {len(p_items)} | {fmt_top_reasons(pc, len(p_items), PREFERRED_REASON_LABELS, 3)} | "
                f"{len(r_items)} | {fmt_top_reasons(rc, len(r_items), REJECTED_REASON_LABELS, 3)} |"
            )
        print()

        # 6C. Attribution by Typeface, Language, Rasterization Size, and Polarity
        print("### 6C. Attribution by Typeface, Language, Rasterization Size, and Polarity")
        print("| Dimension | Group | Outcome | N | Top Preferred Reasons | Top Rejection Reasons |")
        print("|---|---|---|---:|---|---|")
        dim_extractors = [
            ("Typeface", lambda f: str(f.get("typeface") or "unknown")),
            ("Language", lambda f: str(f.get("language") or "unknown")),
            ("Rasterization Size", raster_size_bucket),
            ("Polarity", lambda f: str(f.get("theme") or "unknown")),
        ]
        for dim_name, fn in dim_extractors:
            grouped: dict[tuple[str, str], list[dict[str, Any]]] = defaultdict(list)
            for _, f in items:
                pref_arm = f.get("preferred_arm")
                rej_arm = f.get("rejected_arm")
                if pref_arm == "stock" and rej_arm in ("auto", "v2"):
                    outcome = "Stock won"
                elif pref_arm in ("auto", "v2") and rej_arm == "stock":
                    outcome = "Optical Comp won"
                else:
                    continue
                grouped[(fn(f), outcome)].append(f)
            for (gval, outcome) in sorted(grouped.keys()):
                flist = grouped[(gval, outcome)]
                pc = Counter(r for f in flist for r in (f.get("preferred_reasons") or []))
                rc = Counter(r for f in flist for r in (f.get("rejected_reasons") or []))
                print(
                    f"| {dim_name} | {gval} | {outcome} | {len(flist)} | "
                    f"{fmt_top_reasons(pc, len(flist), PREFERRED_REASON_LABELS, 2)} | "
                    f"{fmt_top_reasons(rc, len(flist), REJECTED_REASON_LABELS, 2)} |"
                )
        print()

        if custom_notes:
            print("### 6D. Sample Optional Custom Notes (Sanitized, <=240 chars)")
            for _, f in custom_notes[:10]:
                pref_lbl = ARM_NAMES.get(str(f.get("preferred_arm")), str(f.get("preferred_arm")))
                rej_lbl = ARM_NAMES.get(str(f.get("rejected_arm")), str(f.get("rejected_arm")))
                note = str(f.get("custom_text") or "").replace("\n", " ").strip()
                print(
                    f"- [{f.get('language')} · {f.get('typeface')} · {f.get('scale')} · {f.get('theme')} | "
                    f"{pref_lbl} > {rej_lbl}]: \"{note}\""
                )
            if len(custom_notes) > 10:
                print(f"- *(+{len(custom_notes) - 10} additional custom notes in raw JSON)*")
            print()

    # Legacy v1 per-trial note_tag summary (strictly separated from v2 followups)
    note_counts: Counter[str] = Counter()
    diverged_by_winner: Counter[str] = Counter()
    for s in sessions:
        for t in s["trials"]:
            tag = t.get("note_tag") or ""
            if tag:
                note_counts[tag] += 1
                if tag == "legibility_diverged":
                    diverged_by_winner[t.get("pick_arm", "tie")] += 1
    if note_counts:
        print("### Legacy v1 Per-Trial Optional Tags (Backward-Compatibility Summary)")
        for tag, cnt in note_counts.most_common():
            print(f"- `{tag}`: {cnt} trials")
        if diverged_by_winner:
            parts = ", ".join(f"{ARM_NAMES.get(k, k)}={v}" for k, v in diverged_by_winner.items())
            print(f"- **Beauty-vs-sharpness divergence breakdown (chosen aesthetic winner):** {parts}")
        print()


def print_report(
    sessions: list[dict[str, Any]],
    *,
    n_boot: int = 10000,
    stimuli_version: str = "all",
    label: str = "Human Evaluation",
) -> None:
    print(f"# Clearstem 3-Way Blinded Evaluation Report ({label})")
    print()
    n_raw = len(sessions)
    n_trials_raw = sum(len(s["trials"]) for s in sessions)
    n_completed = sum(1 for s in sessions if s.get("completed"))
    n_int_dpr = sum(1 for s in sessions if (s.get("client") or {}).get("is_integer_dpr", True))
    ver_counts = Counter(session_stimuli_version(s) for s in sessions)
    ver_txt = ", ".join(f"`{k}`={v}" for k, v in sorted(ver_counts.items()))
    print(f"- **Loaded unique participant sessions:** {n_raw} ({n_completed} completed, {n_int_dpr} integer-DPR; stimuli: {ver_txt})")
    print(f"- **Total trials across loaded sessions:** {n_trials_raw}")
    if stimuli_version != "all":
        print(f"- **Active stimuli filter:** `{stimuli_version}`")
    print()

    primary = filter_sessions(
        sessions,
        completed_only=True,
        integer_dpr_only=True,
        exclude_lowres_mobile_inspection=True,
        min_trials=3,
        stimuli_version=stimuli_version,
    )
    if not primary:
        primary = filter_sessions(
            sessions,
            completed_only=False,
            integer_dpr_only=False,
            min_trials=1,
            stimuli_version=stimuli_version,
        )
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
    all_completed_int = filter_sessions(
        sessions,
        completed_only=True,
        integer_dpr_only=True,
        min_trials=1,
        stimuli_version=stimuli_version,
    )
    strata_defs = [
        ("Stimuli Version", ["v1", "v2"], lambda v: (lambda s, t, v=v: trial_stimuli_version(s, t) == v)),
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
        (
            "Primary (Completed, Int DPR, Native Sizes, Ties=0.5)",
            filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=True, stimuli_version=stimuli_version),
            "split",
        ),
        (
            "Include Mobile Low-Res Inspection Trials",
            filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=False, stimuli_version=stimuli_version),
            "split",
        ),
        (
            "Decided Only (Exclude Ties)",
            filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=True, stimuli_version=stimuli_version),
            "exclude",
        ),
        (
            "Include Partial Sessions (>=6 trials)",
            filter_sessions(sessions, completed_only=False, integer_dpr_only=True, exclude_lowres_mobile_inspection=True, min_trials=6, stimuli_version=stimuli_version),
            "split",
        ),
        (
            "Include Fractional DPR Displays",
            filter_sessions(sessions, completed_only=True, integer_dpr_only=False, exclude_lowres_mobile_inspection=True, stimuli_version=stimuli_version),
            "split",
        ),
        (
            "Exclude Fast Clicks (<800 ms)",
            filter_sessions(sessions, completed_only=True, integer_dpr_only=True, exclude_lowres_mobile_inspection=True, min_response_ms=800, stimuli_version=stimuli_version),
            "split",
        ),
    ]
    for title, sub, tmode in sens_specs:
        r = cluster_bootstrap_pair(sub, "auto_vs_v2", "v2", "auto", tie_mode=tmode, n_boot=min(n_boot, 4000))
        print(
            f"| {title} | {r['n_participants']} | {r['n_trials']} | "
            f"**{fmt_pct(r['rate'])}** ({fmt_pct(r['ci_lo'])}–{fmt_pct(r['ci_hi'])}) |"
        )
    print()

    print_timing_section(primary)
    print_qualitative_section(primary)


def run_self_test() -> None:
    """Synthetic dry-run verifying v1+v2 backward compatibility, timing IQRs, and qualitative attribution (NOT human data)."""
    rng = random.Random(2026)
    synth_sessions = []
    specs_v1 = [
        ("lat_sans_1x_light", "Latin", "Sans", "1x", 14, "light"),
        ("lat_sans_2x_light", "Latin", "Sans", "2x", 24, "light"),
        ("lat_serif_2x_light", "Latin", "Serif", "2x", 24, "light"),
        ("jp_serif_2x_dark", "Japanese", "Serif", "2x", 24, "dark"),
        ("zh_serif_2x_light", "Chinese", "Serif", "2x", 24, "light"),
    ]
    specs_v2 = [
        ("mob3x_lat_sans_36_light_v2", "Latin", "Sans", "3x_mobile", 36, "light"),
        ("mob3x_lat_serif_48_light_v2", "Latin", "Serif", "3x_mobile", 48, "light"),
        ("mob3x_lat_mono_36_dark_v2", "Latin", "Mono", "3x_mobile", 36, "dark"),
        ("mob3x_jp_serif_45_dark_v2", "Japanese", "Serif", "3x_mobile", 45, "dark"),
        ("mob3x_zh_serif_sc_42_light_v2", "Chinese", "Serif", "3x_mobile", 42, "light"),
        ("lat_sans_2x_dark_v2", "Latin", "Sans", "2x", 26, "dark"),
        ("lat_serif_2x_light_v2", "Latin", "Serif", "2x", 28, "light"),
        ("lat_thin_2x_dark_v2", "Latin", "Thin", "2x", 28, "dark"),
    ]

    for pid in range(20):
        is_v1 = pid < 6
        is_jp_zh = pid % 3 == 0
        is_td = 6 <= pid < 10
        dpr = 3.0 if (not is_v1 and pid % 2 == 0) else (2.0 if pid % 3 != 0 else (1.0 if pid % 2 == 0 else 1.5))
        cell_specs = specs_v1 if is_v1 else specs_v2
        trials = []
        followups = []
        idx = 0
        undo_count = 0
        changed_count = 0
        loupe_total = 0
        loupe_trials = 0
        trials_ms = 0

        for cid, lang, tf, sc, ppem, theme in cell_specs:
            for ptype, a1, a2 in [
                ("stock_vs_auto", "stock", "auto"),
                ("stock_vs_v2", "stock", "v2"),
                ("auto_vs_v2", "auto", "v2"),
            ]:
                r = rng.random()
                if ptype == "stock_vs_auto":
                    pick = "auto" if r < 0.62 else ("stock" if r < 0.90 else "tie")
                elif ptype == "stock_vs_v2":
                    pick = "v2" if r < 0.70 else ("stock" if r < 0.92 else "tie")
                else:
                    pick = "v2" if r < 0.56 else ("auto" if r < 0.86 else "tie")
                rm = rng.randint(1400, 6800)
                trials_ms += rm
                used_loupe = (not is_v1) and (idx % 7 == 0)
                loupe_ms = rng.randint(1200, 4200) if used_loupe else 0
                if used_loupe:
                    loupe_trials += 1
                    loupe_total += loupe_ms
                was_undone = (not is_v1) and (idx == 4) and (pid % 4 == 0)
                changed = was_undone and (pid % 8 == 0)
                if was_undone:
                    undo_count += 1
                if changed:
                    changed_count += 1

                note = ("cleaner_counters" if (idx % 5 == 0) else ("legibility_diverged" if idx % 11 == 0 else "")) if is_v1 else ""
                insp = (
                    "native_3x_mobile"
                    if sc == "3x_mobile"
                    else ("native_2x_desktop" if sc == "2x" else "native_1x_desktop")
                )
                tr: dict[str, Any] = {
                    "trial_idx": idx,
                    "cell_id": cid,
                    "language": lang,
                    "typeface": tf,
                    "scale": sc,
                    "ppem": ppem,
                    "logical_px": round(ppem / max(1.0, dpr), 1),
                    "inspection_class": insp,
                    "used_loupe": used_loupe,
                    "theme": theme,
                    "pair_type": ptype,
                    "left_arm": a1,
                    "right_arm": a2,
                    "pick_side": "A" if pick == a1 else ("B" if pick == a2 else "tie"),
                    "pick_arm": pick,
                    "note_tag": note,
                    "response_ms": rm,
                }
                if not is_v1:
                    tr.update(
                        {
                            "stimuli_version": "v2",
                            "hidden_ms": rng.randint(0, 5000) if idx % 9 == 0 else 0,
                            "loupe_toggles": 2 if used_loupe else 0,
                            "loupe_active_ms": loupe_ms,
                            "was_undone_and_revisited": was_undone,
                            "decision_changed": changed,
                            "prior_pick_arm": (a2 if pick == a1 else a1) if changed else (pick if was_undone else ""),
                            "input_method": "card_tap" if dpr >= 3 else "keyboard",
                        }
                    )
                trials.append(tr)
                idx += 1

        if not is_v1:
            # Synthesize 4 blinded qualitative follow-ups including both Stock wins & Auto/V2 wins
            stock_wins = [t for t in trials if t["pick_arm"] == "stock"]
            opt_wins = [t for t in trials if t["pick_arm"] in ("auto", "v2") and t["pair_type"] != "auto_vs_v2"]
            v2_auto = [t for t in trials if t["pair_type"] == "auto_vs_v2" and t["pick_arm"] != "tie"]
            chosen = stock_wins[:1] + opt_wins[:2] + v2_auto[:1]
            for cf in chosen:
                rej_arm = cf["right_arm"] if cf["pick_arm"] == cf["left_arm"] else cf["left_arm"]
                if cf["pick_arm"] == "stock":
                    p_reasons = ["sharper_edges", "better_weight"] if cf["theme"] == "dark" else ["better_fine_detail", "smoother_rendering"]
                    r_reasons = ["too_heavy_dark", "lost_fine_detail"] if cf["theme"] == "dark" else ["too_soft_blurry"]
                    ctext = "The rejected sample looked slightly heavier than expected on dark background." if cf["theme"] == "dark" else ""
                else:
                    p_reasons = ["better_weight", "easier_to_read", "more_comfortable"][: rng.randint(2, 3)]
                    r_reasons = ["too_thin_light", "less_comfortable"]
                    ctext = "Much easier to read across the full paragraph without straining." if (pid % 5 == 0) else ""
                followups.append(
                    {
                        "trial_idx": cf["trial_idx"],
                        "cell_id": cf["cell_id"],
                        "language": cf["language"],
                        "typeface": cf["typeface"],
                        "scale": cf["scale"],
                        "ppem": cf["ppem"],
                        "theme": cf["theme"],
                        "pair_type": cf["pair_type"],
                        "preferred_arm": cf["pick_arm"],
                        "rejected_arm": rej_arm,
                        "preferred_reasons": p_reasons,
                        "rejected_reasons": r_reasons,
                        "custom_text": ctext,
                        "active_ms": rng.randint(5500, 14000),
                    }
                )

        sess: dict[str, Any] = {
            "schema_version": "clearstem-public-eval-v1" if is_v1 else "clearstem-public-eval-v2",
            "session_id": f"synth-{pid:03d}",
            "completed": pid != 19,
            "client": {
                "os_family": "ios" if dpr >= 3 else ["macos", "linux", "windows"][pid % 3],
                "browser_family": "safari" if dpr >= 3 else "chrome",
                "dpr": dpr,
                "is_integer_dpr": abs(dpr - round(dpr)) < 0.01,
                "is_mobile_3x": dpr >= 3,
            },
            "profile": {
                "primary_languages": ["Japanese"] if is_jp_zh else ["English"],
                "role": "type_designer" if is_td else "general_reader",
            },
            "trials": trials,
        }
        if not is_v1:
            fu_ms = sum(f["active_ms"] for f in followups)
            sess["stimuli_version"] = "v2"
            sess["submission_phase"] = "followup"
            sess["timing"] = {
                "total_active_session_ms": trials_ms + fu_ms + 3200,
                "trials_active_ms": trials_ms,
                "followup_active_ms": fu_ms,
                "excluded_hidden_ms": rng.randint(0, 18000) if pid % 3 == 0 else 0,
                "undo_count": undo_count,
                "changed_decision_count": changed_count,
                "loupe_trial_count": loupe_trials,
                "loupe_total_active_ms": loupe_total,
            }
            sess["qualitative_followups"] = followups
        synth_sessions.append(sess)

    print_report(synth_sessions, n_boot=2000, label="SYNTHETIC SELF-TEST ONLY — NOT HUMAN DATA")


def main() -> None:
    ap = argparse.ArgumentParser(description="Analyze Clearstem Public 3-Way Blind Study sessions.")
    ap.add_argument("paths", nargs="*", type=pathlib.Path, help="JSON / JSONL files or directories")
    ap.add_argument("--boot", type=int, default=10000, help="Bootstrap resamples (default: 10000)")
    ap.add_argument(
        "--stimuli-version",
        choices=("all", "v1", "v2"),
        default="all",
        help="Filter trials by stimuli version (default: all)",
    )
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
    print_report(sessions, n_boot=args.boot, stimuli_version=args.stimuli_version)


if __name__ == "__main__":
    main()
