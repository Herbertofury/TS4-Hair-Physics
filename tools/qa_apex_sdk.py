"""Scoped SDK binding for a moved Daily sibling. Preserve the Apex journal."""
import argparse
import json
import sys
from pathlib import Path
from qa_isolated_profile import unlinked, need, pin, write_new, exact


def load(path):
    return json.loads(unlinked(path).read_bytes())


def same_or_new(path, value):
    if path.exists():
        need(load(path) == value, "Earlier binding differs, use a new workspace")
    else:
        write_new(path, value)


def client(config, receipt, work, *, baseline=False, inspect_only=False):
    config = unlinked(config)
    cfg = load(config)
    root = unlinked(cfg["apex"])
    original = unlinked(cfg["state"])
    before = pin(original)
    state = load(original)
    report = load(receipt)
    profile = unlinked(state["profile"])
    daily = unlinked(report["protected"])
    old = Path(state["protected_original"])
    need(report["profile"] == str(profile) and profile.name == "The Sims 4"
         and daily == profile.with_name("The Sims 4 Daily")
         and old.parent == profile.parent and not old.exists()
         and exact(report["marker"]) == pin(profile / ".apex-disposable-profile.json"),
         "Expected the prior marked test fixture and displaced protected sibling")
    for row in report["fixtures"]:
        need(daily / "Mods" in Path(row["path"]).parents and exact(row) == row,
             "Daily fixture provenance changed")
    work = unlinked(work, exists=False)
    need(all(work != x and x not in work.parents for x in (profile, daily, root, old)),
         "Keep QA bindings outside profiles and Apex")
    work.mkdir(exist_ok=True)
    sys.path[:0] = [str(root / "tools"), str(root / "agent-harness")]
    import test_profile
    need(old.name in test_profile.PROTECTED_NAMES, "Unknown previous sibling")
    # Expand protection in this client process only. No alias or profile swap.
    test_profile.PROTECTED_NAMES = test_profile.PROTECTED_NAMES.union({daily.name})
    import reusable_profile
    need(daily.name in reusable_profile.PROTECTED_NAMES, "Start a fresh client")
    state["protected_original"] = str(daily)
    local = work / "test-binding.json"
    same_or_new(local, state)
    scopes = {"read", "launch", "live", "preview", "exit"} if baseline else {"read"}
    need(scopes.issubset(cfg["scopes"]), "Required scopes not granted by Apex")
    cfg.update(state=str(local), scratch=str(work), scopes=sorted(scopes), original=str(daily))
    direct = work / ("baseline.json" if baseline else "read-only.json")
    same_or_new(direct, cfg)
    from cli_anything.sims4.sdk import Client
    sdk = Client(direct, grants={"read"} if inspect_only else scopes)
    need(pin(original) == before, "Canonical journal changed")
    return sdk


def bind(config, receipt, work, baseline_plan=False):
    sdk = client(config, receipt, work, baseline=baseline_plan)
    result = sdk.apex_status()
    if baseline_plan:
        need(result.get("ok") and result["result"]["isolated"] and
             result["result"]["state"] == "disconnected", "Require closed, intact fixture")
        return sdk.game_launch_plan()
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("config", "receipt", "work"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--baseline-plan", action="store_true")
    print(json.dumps(bind(**vars(parser.parse_args())), indent=2))
