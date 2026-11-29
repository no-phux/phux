"""Strict publication snapshots, independently of earlier input readiness."""
import copy
import unittest

from test_ios_build import valid_report
from test_ios_evidence import collect_invalid, paired_evidence, qualify, reports


def report_for(transport, resumed):
    value = valid_report()
    value.update(transport="paired-" + transport, resumed_identity=resumed,
                 onboarding_import=not resumed, onboarding_confirmed=not resumed)
    if resumed:
        value.pop("composer_through_native")
        value.pop("composer")
    return value


class PublicationReportTests(unittest.TestCase):
    def test_ready_zero_snapshots_pass_for_both_transports_and_phases(self):
        for transport in ("quic", "wss"):
            for resumed in (False, True):
                with self.subTest(transport=transport, resumed=resumed):
                    reports.validate_report(report_for(transport, resumed), transport, resumed)

    def test_readiness_and_refusal_counts_are_present_and_strictly_typed(self):
        invalid = {
            "input_ready": [None, False, 0, 1, "true", [], {}],
            "input_refusals": [None, 1, -1, False, True, 0.0, "0", [], {}],
        }
        for transport in ("quic", "wss"):
            for resumed in (False, True):
                for field, values in invalid.items():
                    for bad in values:
                        report = report_for(transport, resumed)
                        report[field] = bad
                        with self.subTest(transport=transport, resumed=resumed, field=field, bad=bad):
                            with self.assertRaises(ValueError):
                                reports.validate_report(report, transport, resumed)
                    report = report_for(transport, resumed)
                    del report[field]
                    with self.assertRaises(ValueError):
                        reports.validate_report(report, transport, resumed)

    def test_initial_composer_claim_requires_completed_strict_state(self):
        invalid = [None, [], "empty", {}, {"draft_empty": True}, {"pending": False},
                   {"draft_empty": False, "pending": False},
                   {"draft_empty": True, "pending": True},
                   {"draft_empty": 1, "pending": False},
                   {"draft_empty": True, "pending": 0},
                   {"draft_empty": "true", "pending": False}]
        for transport in ("quic", "wss"):
            for bad in invalid:
                report = report_for(transport, False)
                report["composer"] = bad
                with self.subTest(transport=transport, bad=bad), self.assertRaises(ValueError):
                    reports.validate_report(report, transport)
            report = report_for(transport, False)
            del report["composer"]
            with self.assertRaises(ValueError):
                reports.validate_report(report, transport)

    def test_resumed_composer_claim_requires_state_but_absence_does_not(self):
        report = report_for("quic", True)
        reports.validate_report(report, resumed=True)
        report["composer_through_native"] = True
        with self.assertRaises(ValueError):
            reports.validate_report(report, resumed=True)
        report["composer"] = {"draft_empty": True, "pending": False}
        reports.validate_report(report, resumed=True)

    def test_invalid_published_report_fails_before_capture_or_lifecycle(self):
        for resumed in (False, True):
            marker = qualify.MARKER + ("_RESUMED" if resumed else "")
            tree, original = paired_evidence(marker)
            for field, bad in (("input_ready", False), ("input_refusals", 1),
                               ("input_ready", None), ("input_refusals", False)):
                report = copy.deepcopy(original)
                report[field] = bad
                with self.subTest(resumed=resumed, field=field, bad=bad):
                    collect_invalid(self, tree, report, resumed)


if __name__ == "__main__":
    unittest.main()
