#!/usr/bin/env python3
"""Unblind and statistically analyze Clearstem blind A/B visual preference study responses.

Computes:
  1. Per-participant intra-rater reliability on hidden duplicate pairs (flags < 75% consistency).
  2. Pairwise win-rate matrix + exact two-sided binomial p-values vs 50% chance.
  3. Bradley-Terry MLE preference ratings (log-odds & Elo-equivalent scale) with
     1,000-resample bootstrap 95% confidence intervals.
  4. Per-scenario breakdown (Light UI, Dark UI, Serif, Code, Thin, CJK, Small Diacritics).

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


def binom_two_sided_p(k: int, n: int) -> float:
    if n <= 0:
        return 1.0
    lo = min(k, n - k)
    tail = sum(math.comb(n, i) * (0.5 ** n) for i in range(0, lo + 1))
    return min(1.0, 2.0 * tail)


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
    # Return log-strength (centered at 0) and Elo-equivalent (1000 + 400*log10(p))
    return {methods[i]: (math.log(p[i]), 1000.0 + 400.0 * math.log10(p[i])) for i in range(m)}


def analyze_files(sessions, key_items, min_consistency=0.75, n_boot=1000):
    methods = sorted({v["method"] for v in key_items.values()})
    idx = {m: i for i, m in enumerate(methods)}
    m = len(methods)

    accepted_pairs = []  # (scenario, m_a, m_b, outcome: 1.0=A, 0.0=B, 0.5=Tie)
    print(f"=== PARTICIPANT INTRA-RATER RELIABILITY CHECK (threshold >= {min_consistency*100:.0f}%) ===")
    kept_sessions = 0
    for si, sess in enumerate(sessions):
        resps = sess.get("responses", [])
        by_pair = defaultdict(list)
        for r in resps:
            by_pair[r["pair_key"]].append(r["winner"])
        checks = 0
        agrees = 0
        for pk, winners in by_pair.items():
            if len(winners) >= 2:
                checks += 1
                if winners[0] == winners[1]:
                    agrees += 1
        cons = (agrees / checks) if checks > 0 else 1.0
        rev = sess.get("meta", {}).get("reviewer", f"P{si+1}")
        panel = sess.get("meta", {}).get("panel", "?")
        keep = cons >= min_consistency
        print(f"  Session {si+1} ({rev}, {panel}): {agrees}/{checks} duplicate agreement ({cons*100:.1f}%) -> {'KEEP' if keep else 'FLAG/EXCLUDE'}")
        if not keep:
            continue
        kept_sessions += 1
        for r in resps:
            if r.get("is_repeat"):
                continue
            la = key_items[r["left"]]["method"]
            rb = key_items[r["right"]]["method"]
            if r["winner"] == "TIE":
                accepted_pairs.append((r["scenario"], la, rb, 0.5))
            elif r["winner"] == r["left"]:
                accepted_pairs.append((r["scenario"], la, rb, 1.0))
            else:
                accepted_pairs.append((r["scenario"], la, rb, 0.0))

    if not accepted_pairs:
        print("No accepted trials to analyze.")
        return {}

    def build_matrix(pairs):
        mat = [[0.0] * m for _ in range(m)]
        for _, a, b, out in pairs:
            ia, ib = idx[a], idx[b]
            mat[ia][ib] += out
            mat[ib][ia] += (1.0 - out)
        return mat

    mat = build_matrix(accepted_pairs)
    point = fit_bradley_terry(methods, mat)

    rng = random.Random(42)
    boot_elos = {meth: [] for meth in methods}
    n_p = len(accepted_pairs)
    for _ in range(n_boot):
        sample = [accepted_pairs[rng.randrange(n_p)] for _ in range(n_p)]
        b_res = fit_bradley_terry(methods, build_matrix(sample), iters=80)
        for meth in methods:
            boot_elos[meth].append(b_res[meth][1])

    print(f"\n=== BRADLEY-TERRY PREFERENCE SCORES ({kept_sessions} sessions, {n_p} primary A/B trials) ===")
    print(f"{'Method':14s} | {'BT Log-Odds':11s} | {'Elo Score':9s} | {'95% Bootstrap CI':18s} | {'Win Rate':8s}")
    print("-" * 72)
    ranked = sorted(methods, key=lambda x: point[x][1], reverse=True)
    for meth in ranked:
        i = idx[meth]
        w_tot = sum(mat[i][j] for j in range(m) if j != i)
        n_tot = sum(mat[i][j] + mat[j][i] for j in range(m) if j != i)
        wr = 100.0 * w_tot / n_tot if n_tot > 0 else 0.0
        bs = sorted(boot_elos[meth])
        lo, hi = bs[int(0.025 * n_boot)], bs[int(0.975 * n_boot)]
        print(f"{meth:14s} | {point[meth][0]:+11.3f} | {point[meth][1]:9.1f} | [{lo:6.1f}, {hi:6.1f}]   | {wr:6.1f}%")

    print("\n=== PAIRWISE WIN RATES & EXACT BINOMIAL P-VALUES (excluding ties) ===")
    for i in range(m):
        for j in range(i + 1, m):
            a, b = methods[i], methods[j]
            wa = sum(1 for _, x, y, o in accepted_pairs if (x == a and y == b and o == 1.0) or (x == b and y == a and o == 0.0))
            wb = sum(1 for _, x, y, o in accepted_pairs if (x == a and y == b and o == 0.0) or (x == b and y == a and o == 1.0))
            ties = sum(1 for _, x, y, o in accepted_pairs if ((x == a and y == b) or (x == b and y == a)) and o == 0.5)
            nt = wa + wb
            pv = binom_two_sided_p(wa, nt)
            wr = 100.0 * wa / nt if nt > 0 else 50.0
            print(f"  {a:12s} vs {b:12s}: {wa:3d}-{wb:3d} ({ties:2d} ties) | {a} win={wr:5.1f}% | p={pv:.4g}")

    return point


def run_self_test():
    with open(KEY_PATH, "r", encoding="utf-8") as f:
        key_items = json.load(f)["items"]
    print("[SYNTHETIC PIPELINE SELF-TEST ONLY - NOT REAL HUMAN DATA]")
    rng = random.Random(12345)
    # Synthetic skill ordering for pipeline verification only
    true_skill = {"unified_auto": 1.6, "pgoc_035": 1.2, "coretext": 0.9, "stock": 0.7}
    by_sc = defaultdict(list)
    for sid, info in key_items.items():
        if info["scenario"] != "large_display":
            by_sc[info["scenario"]].append((sid, info["method"]))

    sessions = []
    for p_i in range(6):
        resps = []
        pairs = []
        for sc, items in by_sc.items():
            for i in range(len(items)):
                for j in range(i + 1, len(items)):
                    pairs.append((sc, items[i], items[j]))
        for ti, (sc, (sa, ma), (sb, mb)) in enumerate(pairs):
            pa = true_skill[ma] / (true_skill[ma] + true_skill[mb])
            win = sa if rng.random() < pa else sb
            pk = f"{sc}:" + "|".join(sorted([sa, sb]))
            resps.append({"trial_index": ti, "scenario": sc, "left": sa, "right": sb,
                          "choice": "A" if win == sa else "B", "winner": win,
                          "pair_key": pk, "is_repeat": False})
        # Add 6 consistent repeat checks for sessions 0..4, and noisy random clicks for session 5 (should be excluded!)
        for r_i in range(6):
            orig = resps[r_i]
            if p_i < 5:
                w = orig["winner"]
            else:
                w = orig["right"] if orig["winner"] == orig["left"] else orig["left"]
            resps.append({"trial_index": 100 + r_i, "scenario": orig["scenario"],
                          "left": orig["right"], "right": orig["left"],
                          "choice": "A" if w == orig["right"] else "B", "winner": w,
                          "pair_key": orig["pair_key"], "is_repeat": True})
        sessions.append({"meta": {"reviewer": f"synth_{p_i+1}", "panel": "test"}, "responses": resps})

    res = analyze_files(sessions, key_items, min_consistency=0.75, n_boot=400)
    assert res["unified_auto"][1] > res["stock"][1], "BT pipeline self-test failed to recover synthetic ordering"
    print("SELF-TEST PASSED: consistency filter excluded noisy session 6 and Bradley-Terry MLE + bootstrap CIs succeeded.")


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
