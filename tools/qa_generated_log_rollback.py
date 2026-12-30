"""Close the isolated profile fixture scope while preserving one actual MCCC-generated log.
The original fixture actor and receipt remain unchanged; no prior log bytes are invented."""
import argparse
import importlib.util
import json
from pathlib import Path

spec = importlib.util.spec_from_file_location("qa_isolated_profile", Path(__file__).with_name("qa_isolated_profile.py"))
qa = importlib.util.module_from_spec(spec)
spec.loader.exec_module(qa)

def main():
    p = argparse.ArgumentParser()
    for key in ("profile", "protected", "stage-name", "receipt", "output"):
        p.add_argument("--" + key, required=True)
    p.add_argument("--close-receipt", required=True)
    args = p.parse_args()
    qa.game_closed()
    report, profile, protected, mods, stage, receipt = qa.load_stage(args)
    close = json.loads(Path(args.close_receipt).read_text(encoding="utf-8-sig"))
    qa.need(close.get("closed") is True, "Actual game closure required")
    output = Path(args.output).resolve()
    qa.need(not output.exists() and profile not in output.parents and protected not in output.parents,
            "Use new external evidence output")
    original = report["existing_test_mods"]
    cfg_receipt = receipt.with_name(receipt.stem + ".config.json")
    config = json.loads(cfg_receipt.read_text(encoding="utf-8"))
    qa.need(config["stage_receipt"] == qa.pin(receipt), "Stage config receipt differs")
    qa.exact(config["original"])
    cfg = mods / "Resource.cfg"
    actual_cfg = qa.pin(cfg)
    qa.need(actual_cfg == config["after"], "Expected exact isolated test Resource.cfg")
    log_path = mods / "MCCC" / "mc_cmd_center.log"
    current_log = qa.pin(log_path)
    old_log, = [row for row in original if row["path"] == str(log_path)]
    qa.need(old_log["device"] == current_log["device"] and old_log["file_id"] == current_log["file_id"],
            "Existing generated log file identity differs")
    qa.need(current_log["sha256"] != old_log["sha256"], "Expected observed actual log refresh")
    raw = log_path.read_bytes()
    qa.need(b"Initializing MC Command Center version: " in raw, "Unexpected generated log contents")
    expected = [actual_cfg if row["path"] == str(cfg) else current_log if row["path"] == str(log_path)
                else row for row in original]
    qa.need(qa.list_files(mods, exclude=stage) == expected, "Other test Mods changed")
    qa.need(qa.list_files(protected / "saves", hashes=False) == report["protected_save_metadata"], "Daily save metadata changed")
    original_saves = {row["path"]: row for row in report["existing_test_saves"]}
    actual_saves = {row["path"]: row for row in qa.list_files(profile / "saves")}
    qa.need(all(actual_saves.get(k) == v for k, v in original_saves.items()), "Preexisting test save changed")
    out_log = output.with_name(output.stem + ".mc_cmd_center.log")
    with out_log.open("xb") as f:
        f.write(raw)
    log_evidence = qa.pin(out_log)
    qa.need(log_evidence["sha256"] == current_log["sha256"] and log_evidence["bytes"] == current_log["bytes"], "Captured log mismatch")
    with cfg.open("wb") as f:
        f.write(Path(config["original"]["path"]).read_bytes())
        f.flush()
        qa.os.fsync(f.fileno())
    qa.need(qa.pin(cfg) == config["before"], "Exact prior Resource.cfg rollback mismatch")
    for row in report["copies"]:
        path = qa.unlinked(row["path"])
        qa.need(path.parent == stage and qa.exact(row) == row, "Exact owned fixture mismatch")
        path.unlink()
    stage.rmdir()
    post_expected = [current_log if row["path"] == str(log_path) else row for row in original]
    qa.need(qa.list_files(mods) == post_expected, "Post-rollback test Mods differ beyond retained generated log")
    qa.need([qa.exact(x) for x in report["fixtures"]] == report["fixtures"], "Protected fixture originals differ")
    qa.need(qa.list_files(protected / "saves", hashes=False) == report["protected_save_metadata"], "Daily save metadata changed")
    result = {"state":"EXACT_TEST_FIXTURES_AND_CONFIG_ROLLBACK_WITH_RETAINED_GENERATED_LOG",
        "fixtureCount":len(report["copies"]), "fixtureBytes":report["fixture_bytes"],
        "allOtherPreexistingTestModsExact":True, "originalConfigRestoredExact":True,
        "protectedFixtureOriginalsExact":True, "protectedDailySaveMetadataExact":True,
        "preexistingTestSavesExact":True, "newTestSavesRetained":len(actual_saves)-len(original_saves),
        "oldGeneratedLogPin":old_log, "retainedGeneratedLogPin":current_log, "capturedGeneratedLog":log_evidence,
        "oldLogBytesNotCapturedNoFabrication":True, "actualGameCloseReceipt":qa.pin(args.close_receipt),
        "noDailyWrites":True}
    qa.write_new(output, result)
    print(json.dumps(result, indent=2))

if __name__ == "__main__":
    main()
