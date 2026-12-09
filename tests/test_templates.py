"""Tests for starter templates/AGENTS.md, check_brief.py, check_review.py, and ratchet_report.py."""

from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "templates"))

from check_brief import validate_brief_text
from check_review import infer_round, validate_review_text
from ratchet_report import scan_reviews


class TemplateStarterTests(unittest.TestCase):
    def test_starter_agents_template_is_within_80_lines(self):
        lines = (ROOT / "templates" / "AGENTS.md").read_text(encoding="utf-8").splitlines()
        self.assertLessEqual(len(lines), 80)
        self.assertGreaterEqual(len(lines), 15)


class CheckBriefTests(unittest.TestCase):
    VALID_FEATURE = (
        "task_id: add-total\n"
        "owner: worker-mid\n"
        "tier: vừa\n"
        "snc: 1/1/1\n"
        "phase: feature\n"
        "work_type: feature\n"
        "ponytail: compact\n"
        "skills: test-driven-development, rust-best-practices\n"
        "skill_refs: skill://tdd/SKILL.md, skill://rust/SKILL.md\n"
        "files_allowed: src/total.rs, tests/total.rs\n"
        "goal: Return documented total.\n"
        "out_of_scope: Changing storage.\n"
        "verify: cargo test --offline\n"
    )

    def test_valid_feature_and_mechanical_briefs_pass(self):
        self.assertEqual(validate_brief_text(self.VALID_FEATURE), [])
        mech = (
            "task_id: rename-label\nowner: worker-fast\ntier: nhanh\nsnc: 0/0/0\n"
            "phase: mechanical\nwork_type: mechanical\nponytail: compact\nskills:\n"
            "skill_refs: none\nfiles_allowed: docs/a.md\ngoal: Rename.\n"
            "out_of_scope: Code.\nverify: python -B scripts/lint_harness.py\n"
        )
        self.assertEqual(validate_brief_text(mech), [])

    def test_invalid_brief_conditions_rejected(self):
        # Wrong tier for SNC C=2
        bad_tier = self.VALID_FEATURE.replace("tier: vừa", "tier: nhanh").replace("snc: 1/1/1", "snc: 0/0/2")
        self.assertTrue(validate_brief_text(bad_tier))
        # Multiline YAML list for skills
        yaml_skills = self.VALID_FEATURE.replace(
            "skills: test-driven-development, rust-best-practices",
            "skills:\n  - test-driven-development",
        )
        self.assertTrue(validate_brief_text(yaml_skills))
        # Mechanical with non-empty skills
        bad_mech = self.VALID_FEATURE.replace("work_type: feature", "work_type: mechanical")
        self.assertTrue(validate_brief_text(bad_mech))
        # Missing verify
        missing_verify = self.VALID_FEATURE.replace("verify: cargo test --offline\n", "")
        self.assertTrue(validate_brief_text(missing_verify))


class CheckReviewTests(unittest.TestCase):
    def test_valid_pass_review_passes(self):
        text = "Đối tượng: HEAD abc1234def56\nverdict: ĐẠT\n- 0 blockers\n"
        self.assertEqual(validate_review_text(text, expected_sha="abc1234def56", round_num=1, require_pass=True), [])

    def test_mismatched_sha_invalid_class_and_round_3_fail(self):
        text = "sha: deadbeef1234\nverdict: CHƯA ĐẠT\n- Blocker: bad catch\n  class: try-except-in-tests\n"
        self.assertTrue(validate_review_text(text, expected_sha="abc1234", round_num=1))
        self.assertTrue(validate_review_text(text, expected_sha="deadbeef", round_num=1, require_pass=True))
        self.assertEqual(validate_review_text(text, expected_sha="deadbeef", round_num=2), [])
        self.assertTrue(validate_review_text(text, expected_sha="deadbeef", round_num=3))

        bad_class = text.replace("try-except-in-tests", "invented-tag")
        self.assertTrue(validate_review_text(bad_class, expected_sha="deadbeef", round_num=1))

        missing_class = "sha: deadbeef\nverdict: CHƯA ĐẠT\n- Blocker: untagged blocker\n"
        self.assertTrue(validate_review_text(missing_class, expected_sha="deadbeef", round_num=1))
        self.assertEqual(infer_round(Path("feat-1-2.md"), None), 2)


class RatchetReportTests(unittest.TestCase):
    def test_aggregates_counts_and_flags_pushdown_candidates(self):
        with TemporaryDirectory(prefix="harness-ratchet-") as tmp:
            reviews = Path(tmp)
            (reviews / "a-1.md").write_text("class: try-except-in-tests\n", encoding="utf-8")
            (reviews / "b-1.md").write_text("class: try-except-in-tests\n", encoding="utf-8")
            (reviews / "c-1.md").write_text("class: security\nseverity: high\n", encoding="utf-8")
            (reviews / "d-1.md").write_text("class: other\n", encoding="utf-8")
            report = scan_reviews(reviews, threshold=2)
            flagged = {entry["class"] for entry in report["pushdown_candidates"]}
            self.assertEqual(flagged, {"try-except-in-tests", "security"})


if __name__ == "__main__":
    unittest.main()
