"""Regression gate for one matched offline neutral-bind probe pair."""
import argparse
import json
from pathlib import Path

from qa_style_fixtures import FIXTURES, evaluate, require


def motion(p, masked):
    require(p.get("ok") is True and p["live_verified"] is False and
            p["source_mask"] is masked, "Wrong evidence type")
    for k in ("guides", "mobile", "anchors", "moving_strands", "chain_checks"):
        require(type(p[k]) is int and p[k] > 0, "Missing coverage for " + k)
    require(p["chain_checks"] == 240 * p["guides"] and
            p["chain_failures"] == p["native_fallback"] == p["root_error"] == 0,
            "Guide failure, uncovered vertex, or root drift")
    # Applies only to the 10 mm drive with 1.9 seconds of settling.
    require(0 < p["peak_displacement"] <= .02 and
            0 <= p["residual"] <= min(.001, .1 * p["peak_displacement"]),
            "Excessive excursion or incomplete settling")
    kind = "masked_test_strands" if masked else "opaque_test_strands"
    require(p["strand_status"] == "Sampled" and p["moving_strands"] <= p[kind],
            "Unconfirmed strand motion")


def check(ea, cc):
    require(ea["game_sha256"] == cc["game_sha256"] and
            ea["probe_sha256"] == cc["probe_sha256"], "Mismatched inputs")
    rows = [r for r in ea["records"] if r["tag"] == "GEOM"]
    require([(r["review_role"], r["name"]) for r in rows] ==
            [(role, name) for role, name, *_ in FIXTURES], "Incomplete EA matrix")
    expected = dict(pony="CoherentPonytail", loose="LongDrape", short="ShortAnchored",
                    braid="CoherentBraid")
    for r, case in zip(rows, evaluate(rows), strict=True):
        p = r["probe"]
        motion(p, False)
        require(p["detected_style"] == expected[r["review_role"]] and case["tie_matches"]
                and (not case["expected_ponytail"] or case["moving_tail_observed"]),
                "Style or tail motion regression")
    tested = [r for r in cc["rows"] if "probe" in r]
    require(sorted(r["package"] for r in tested) == [0, 1, 3, 4, 5], "Incomplete CC matrix")
    for r in tested:
        require(r["source_mask_accepted"] is True and r["live_mask_verified"] is False,
                "Invalid CC source coverage")
        motion(r["probe"], True)
    for key in ("shader_mismatch", "geom_mismatch", "missing_mask_no_strands"):
        require(cc["controls"][key] is True, "Failed mask control " + key)
    probes = [r["probe"] for r in rows + tested]
    return {k: sum(p[k] for p in probes) for k in
            ("guides", "chain_checks", "mobile", "chain_failures", "native_fallback")}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ea", type=Path)
    parser.add_argument("cc", type=Path)
    args = parser.parse_args()
    print(json.dumps(check(*(json.loads(f.read_text(encoding="utf8")) for f in
                             (args.ea, args.cc)))))
