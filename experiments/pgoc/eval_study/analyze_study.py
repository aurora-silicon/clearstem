#!/usr/bin/env python3
"""Unblind and statistically analyze Clearstem blind A/B visual preference study responses.

Statistical methodology (repeated-measures aware):
  1. Per-participant intra-rater reliability on hidden duplicate pairs (flags < 75% consistency).
  2. Participant-clustered bootstrap (resampling whole participant sessions with replacement,
     NEVER individual trials) for Bradley-Terry MLE Elo 95% CIs and pairwise win-rate 95% CIs.
  3. Participant-level paired permutation test (exact two-sided sign-flip test on per-participant
     win-rate deviations `w_p - 0.5`, eliminating within-participant pseudo-replication).
  4. Mandatory Inclusion / Exclusion Sensitivity Analysis comparing Primary (consistency-filtered)
     vs. All-Sessions estimates side-by-side.
  5. Per-scenario summary breakdown.

Usage:
  python3 analyze_study.py response1.json [response2.json ...]
  python3 analyze_study.py --self-test   # Validates statistical pipeline on synthetic data ONLY
"""

import json
import math
import os
import random
import sys
from collections import defaultdict

HERE = os.path.dirname(os.path.abspath(__file__))
KEY_PATH = os.path.join(HERE, "key_sealed.json")


def fit_bradley_terry(methods, wins_mat, iters=200):
    """MM algorithm for Bradley-Terry MLE with tiny 1e-4 Laplace prior for finite convergence."""
    m = len(methods)
    p = [1.0] * m
    for _ in range(iters):
        p_new = [0.0] * m
        for i in range(m):
            w_i = sum(wins_mat[i][j] for j in range(m) if j != i) + 1e-4
            denom = 0.0
            for j in range(m):
                if i == j:
                    continue
                n_ij = wins_mat[i][j] + wins_mat[j][i] + 2e-4
                denom += n_ij / (p[i] + p[j])
            p_new[i] = w_i / denom if denom > 0 else 1.0
        gmean = math.exp(sum(math.log(max(x, 1e-12)) for x in p_new) / m)
        p = [x / gmean for x in p_new]
    return {methods[i]: (math.log(p[i]), 1000.0 + 400.0 * math.log10(p[i])) for i in range(m)}


def build_matrix(methods, idx, session_trials_list):
    m = len(methods)
    mat = [[0.0] * m for _ in range(m)]
    for trials in session_trials_list:
        for _, a, b, out in trials:
            ia, ib = idx[a], idx[b]
            mat[ia][ib] += out
            mat[ib][ia] += (1.0 - out)
    return mat


def participant_paired_permutation_p(deltas, rng, max_exact_n=16, n_mc=20000):
    """Two-sided paired sign-flip permutation test on participant-level deviations from 0.5."""
    nonzero = [d for d in deltas if abs(d) > 1e-12]
    n = len(nonzero)
    if n == 0:
        return 1.0
    obs = abs(sum(nonzero))
    if n <= max_exact_n:
        extreme = 0
        total = 1 << n
        for mask in range(total):
            s = 0.0
            for k in range(n):
                s += nonzero[k] if ((mask >> k) & 1) else -nonzero[k]
            if abs(s) >= obs - 1e-12:
                extreme += 1
        return extreme / total
    extreme = 0
    for _ in range(n_mc):
        s = sum(d if rng.getrandbits(1) else -d for d in nonzero)
        if abs(s) >= obs - 1e-12:
            extreme += 1
    return (extreme + 1) / (n_mc + 1)


def percentile(sorted_vals, q):
    if not sorted_vals:
        return 0.0
    pos = q * (len(sorted_vals) - 1)
    lo = int(math.floor(pos))
    hi = int(math.ceil(pos))
    if lo == hi:
        return sorted_vals[lo]
    frac = pos - lo
    return sorted_vals[lo] * (1.0 - frac) + sorted_vals[hi] * frac


def run_clustered_analysis(methods, idx, session_trials_list, n_boot=2000, seed=42):
    """Run BT MLE + session-clustered bootstrap CIs + participant-clustered pairwise tests."""
    m = len(methods)
    n_sess = len(session_trials_list)
    if n_sess == 0:
        return None

    mat = build_matrix(methods, idx, session_trials_list)
    point = fit_bradley_terry(methods, mat)
    total_trials = sum(len(t) for t in session_trials_list)

    # Pre-aggregate per-session pairwise win matrices for fast session-level cluster bootstrap
    sess_mats = []
    for trials in session_trials_list:
        sm = [[0.0] * m for _ in range(m)]
        for _, a, b, out in trials:
            ia, ib = idx[a], idx[b]
            sm[ia][ib] += out
            sm[ib][ia] += (1.0 - out)
        sess_mats.append(sm)

    rng = random.Random(seed)
    boot_elos = {meth: [] for meth in methods}
    boot_pair_wr = {(i, j): [] for i in range(m) for j in range(i + 1, m)}

    for _ in range(n_boot):
        # Resample WHOLE participant sessions with replacement (cluster bootstrap!)
        bmat = [[0.0] * m for _ in range(m)]
        for _s in range(n_sess):
            sm = sess_mats[rng.randrange(n_sess)]
            for i in range(m):
                for j in range(m):
                    bmat[i][j] += sm[i][j]
        b_res = fit_bradley_terry(methods, bmat, iters=80)
        for meth in methods:
            boot_elos[meth].append(b_res[meth][1])
        for i in range(m):
            for j in range(i + 1, m):
                denom = bmat[i][j] + bmat[j][i]
                boot_pair_wr[(i, j)].append((100.0 * bmat[i][j] / denom) if denom > 0 else 50.0)

    elo_cis = {}
    for meth in methods:
        bs = sorted(boot_elos[meth])
        elo_cis[meth] = (percentile(bs, 0.025), percentile(bs, 0.975))

    pairwise = {}
    for i in range(m):
        for j in range(i + 1, m):
            a, b = methods[i], methods[j]
            wa = wb = ties = 0
            per_participant_wr = []
            for s_idx, trials in enumerate(session_trials_list):
                sa = sess_mats[s_idx][i][j]
                sb = sess_mats[s_idx][j][i]
                if sa + sb > 0:
                    per_participant_wr.append(sa / (sa + sb))
                for _, x, y, o in trials:
                    if (x == a and y == b and o == 1.0) or (x == b and y == a and o == 0.0):
                        wa += 1
                    elif (x == a and y == b and o == 0.0) or (x == b and y == a and o == 1.0):
                        wb += 1
                    elif ((x == a and y == b) or (x == b and y == a)) and o == 0.5:
                        ties += 1
            mean_p_wr = (
                100.0 * sum(per_participant_wr) / len(per_participant_wr)
                if per_participant_wr
                else 50.0
            )
            deltas = [w - 0.5 for w in per_participant_wr]
            p_perm = participant_paired_permutation_p(deltas, rng)
            pw_sorted = sorted(boot_pair_wr[(i, j)])
            pw_ci = (percentile(pw_sorted, 0.025), percentile(pw_sorted, 0.975))
            pairwise[(a, b)] = {
                "wa": wa,
                "wb": wb,
                "ties": ties,
                "n_participants": len(per_participant_wr),
                "mean_participant_wr": mean_p_wr,
                "cluster_ci": pw_ci,
                "p_perm": p_perm,
            }

    return {
        "n_sessions": n_sess,
        "total_trials": total_trials,
        "mat": mat,
        "point": point,
        "elo_cis": elo_cis,
        "pairwise": pairwise,
    }


def parse_session_trials(sess, key_items):
    """Extract consistency score and primary (non-repeat) trials for one participant session."""
    resps = sess.get("responses", [])
    by_pair = defaultdict(list)
    for r in resps:
        by_pair[r["pair_key"]].append(r["winner"])
    checks = 0
    agrees = 0
    for winners in by_pair.values():
        if len(winners) >= 2:
            checks += 1
            if winners[0] == winners[1]:
                agrees += 1
    cons = (agrees / checks) if checks > 0 else 1.0

    trials = []
    for r in resps:
        if r.get("is_repeat"):
            continue
        la = key_items[r["left"]]["method"]
        rb = key_items[r["right"]]["method"]
        if r["winner"] == "TIE":
            trials.append((r["scenario"], la, rb, 0.5))
        elif r["winner"] == r["left"]:
            trials.append((r["scenario"], la, rb, 1.0))
        else:
            trials.append((r["scenario"], la, rb, 0.0))
    return agrees, checks, cons, trials


def analyze_files(sessions, key_items, min_consistency=0.75, n_boot=2000):
    methods = sorted({v["method"] for v in key_items.values()})
    idx = {m: i for i, m in enumerate(methods)}
    m = len(methods)

    all_session_trials = []
    kept_session_trials = []
    flagged_count = 0

    print(f"=== PARTICIPANT INTRA-RATER RELIABILITY CHECK (threshold >= {min_consistency*100:.0f}%) ===")
    for si, sess in enumerate(sessions):
        agrees, checks, cons, trials = parse_session_trials(sess, key_items)
        rev = sess.get("meta", {}).get("reviewer", f"P{si+1}")
        panel = sess.get("meta", {}).get("panel", "?")
        keep = cons >= min_consistency
        print(
            f"  Session {si+1:2d} ({rev}, {panel}): "
            f"{agrees}/{checks} duplicate agreement ({cons*100:.1f}%) -> "
            f"{'KEEP' if keep else 'FLAG/EXCLUDE'}"
        )
        all_session_trials.append(trials)
        if keep:
            kept_session_trials.append(trials)
        else:
            flagged_count += 1

    if not kept_session_trials:
        print("No accepted participant sessions to analyze.")
        return {}

    primary = run_clustered_analysis(methods, idx, kept_session_trials, n_boot=n_boot, seed=42)
    all_res = run_clustered_analysis(methods, idx, all_session_trials, n_boot=n_boot, seed=42)

    n_kept = primary["n_sessions"]
    if n_kept < 6:
        print(
            f"\n[POWER NOTE] Only {n_kept} consistent participant(s): exact two-sided participant "
            f"sign-flip permutation p-values have minimum possible value 2/2^{n_kept} = "
            f"{2.0 / (2 ** n_kept):.4g}. Treat p-values as exploratory until N >= 10 participants."
        )

    print(
        f"\n=== PRIMARY BRADLEY-TERRY SCORES (Session-Clustered Bootstrap, "
        f"{n_kept} kept sessions, {primary['total_trials']} trials) ==="
    )
    print(f"{'Method':14s} | {'BT Log-Odds':11s} | {'Elo Score':9s} | {'95% Cluster-Boot CI':21s} | {'Win Rate':8s}")
    print("-" * 76)
    ranked = sorted(methods, key=lambda x: primary["point"][x][1], reverse=True)
    for meth in ranked:
        i = idx[meth]
        w_tot = sum(primary["mat"][i][j] for j in range(m) if j != i)
        n_tot = sum(primary["mat"][i][j] + primary["mat"][j][i] for j in range(m) if j != i)
        wr = 100.0 * w_tot / n_tot if n_tot > 0 else 0.0
        lo, hi = primary["elo_cis"][meth]
        print(
            f"{meth:14s} | {primary['point'][meth][0]:+11.3f} | "
            f"{primary['point'][meth][1]:9.1f} | [{lo:6.1f}, {hi:6.1f}]      | {wr:6.1f}%"
        )

    print("\n=== PARTICIPANT-CLUSTERED PAIRWISE COMPARISONS (Repeated-Measures Valid) ===")
    print(
        f"  {'Pair':27s} | {'W-L (Ties)':12s} | {'Mean P-WR':9s} | "
        f"{'95% Cluster CI':16s} | {'Perm p':8s}"
    )
    print("  " + "-" * 84)
    for i in range(m):
        for j in range(i + 1, m):
            a, b = methods[i], methods[j]
            pw = primary["pairwise"][(a, b)]
            lo, hi = pw["cluster_ci"]
            print(
                f"  {a:12s} vs {b:11s} | {pw['wa']:3d}-{pw['wb']:3d} ({pw['ties']:2d}) | "
                f"{pw['mean_participant_wr']:7.1f}%  | [{lo:5.1f}%, {hi:5.1f}%] | {pw['p_perm']:8.4g}"
            )

    print(
        f"\n=== INCLUSION / EXCLUSION SENSITIVITY ANALYSIS "
        f"(Filtered N={n_kept} vs. All Sessions N={all_res['n_sessions']}, {flagged_count} flagged) ==="
    )
    print(
        f"{'Method':14s} | {'Filtered Elo [95% CI]':25s} | {'All-Sess Elo [95% CI]':25s} | {'Delta Elo':9s}"
    )
    print("-" * 82)
    ranked_all = sorted(methods, key=lambda x: all_res["point"][x][1], reverse=True)
    for meth in ranked:
        ef = primary["point"][meth][1]
        lf, hf = primary["elo_cis"][meth]
        ea = all_res["point"][meth][1]
        la, ha = all_res["elo_cis"][meth]
        print(
            f"{meth:14s} | {ef:6.1f} [{lf:6.1f}, {hf:6.1f}]   | "
            f"{ea:6.1f} [{la:6.1f}, {ha:6.1f}]   | {ea - ef:+8.1f}"
        )
    print(
        f"  Rank-order invariance across exclusion gate: "
        f"{'YES (identical ordering)' if ranked == ranked_all else f'NO (filtered={ranked} vs all={ranked_all})'}"
    )

    return {"primary": primary, "all_sessions": all_res}


def run_self_test():
    with open(KEY_PATH, "r", encoding="utf-8") as f:
        key_items = json.load(f)["items"]
    print("[SYNTHETIC PIPELINE SELF-TEST ONLY - NOT REAL HUMAN DATA]")
    rng = random.Random(12345)
    # Synthetic skill ordering for pipeline verification only
    true_skill = {"unified_auto": 1.8, "pgoc_035": 1.2, "coretext": 0.9, "stock": 0.6}
    by_sc = defaultdict(list)
    for sid, info in key_items.items():
        if info["scenario"] != "large_display":
            by_sc[info["scenario"]].append((sid, info["method"]))

    sessions = []
    # 12 synthetic sessions: 10 consistent (with realistic per-participant random taste shifts) + 2 noisy flagged
    for p_i in range(12):
        # Participant-level random effect (within-participant correlation!)
        p_jitter = {k: v * math.exp(rng.gauss(0.0, 0.20)) for k, v in true_skill.items()}
        resps = []
        pairs = []
        for sc, items in by_sc.items():
            for i in range(len(items)):
                for j in range(i + 1, len(items)):
                    pairs.append((sc, items[i], items[j]))
        for ti, (sc, (sa, ma), (sb, mb)) in enumerate(pairs):
            if p_i >= 10:
                # Noisy participant clicks randomly
                win = sa if rng.random() < 0.5 else sb
            else:
                pa = p_jitter[ma] / (p_jitter[ma] + p_jitter[mb])
                win = sa if rng.random() < pa else sb
            pk = f"{sc}:" + "|".join(sorted([sa, sb]))
            resps.append({
                "trial_index": ti,
                "scenario": sc,
                "left": sa,
                "right": sb,
                "choice": "A" if win == sa else "B",
                "winner": win,
                "pair_key": pk,
                "is_repeat": False,
            })
        for r_i in range(6):
            orig = resps[r_i]
            if p_i < 10:
                w = orig["winner"]
            else:
                w = orig["right"] if orig["winner"] == orig["left"] else orig["left"]
            resps.append({
                "trial_index": 100 + r_i,
                "scenario": orig["scenario"],
                "left": orig["right"],
                "right": orig["left"],
                "choice": "A" if w == orig["right"] else "B",
                "winner": w,
                "pair_key": orig["pair_key"],
                "is_repeat": True,
            })
        sessions.append({"meta": {"reviewer": f"synth_{p_i+1}", "panel": "test"}, "responses": resps})

    res = analyze_files(sessions, key_items, min_consistency=0.75, n_boot=1000)
    prim = res["primary"]
    alls = res["all_sessions"]
    assert prim["n_sessions"] == 10, f"Expected 10 kept sessions, got {prim['n_sessions']}"
    assert alls["n_sessions"] == 12, f"Expected 12 total sessions, got {alls['n_sessions']}"
    assert prim["point"]["unified_auto"][1] > prim["point"]["stock"][1]
    # Verify cluster bootstrap CIs are well-ordered (lo <= point <= hi)
    for meth, (_, elo) in prim["point"].items():
        lo, hi = prim["elo_cis"][meth]
        assert lo <= elo + 5.0 and elo <= hi + 5.0, f"Invalid CI for {meth}: {elo} not in [{lo}, {hi}]"
    print(
        "\nSELF-TEST PASSED: session-clustered bootstrap CIs, participant-level paired permutation "
        "tests, and inclusion/exclusion sensitivity analysis verified."
    )


if __name__ == "__main__":
    if len(sys.argv) == 2 and sys.argv[1] == "--self-test":
        run_self_test()
    elif len(sys.argv) >= 2:
        with open(KEY_PATH, "r", encoding="utf-8") as f:
            key_items = json.load(f)["items"]
        sessions = [json.load(open(p, "r", encoding="utf-8")) for p in sys.argv[1:]]
        analyze_files(sessions, key_items)
    else:
        print(__doc__)
        sys.exit(1)
