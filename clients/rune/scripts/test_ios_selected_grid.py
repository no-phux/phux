"""Input and composer witnesses must share the captured selected terminal grid."""

import unittest

from test_ios_evidence import collect_invalid, paired_evidence, qualify, reports


class SelectedGridEvidenceTests(unittest.TestCase):
    def test_marker_can_wrap_over_multiple_rows_or_styled_runs(self):
        for marker in (qualify.MARKER, qualify.MARKER + "_RESUMED"):
            tree, report = paired_evidence(marker)
            grid = tree["children"][1]
            witness = "[[" + marker + "]]"
            for split in range(1, len(witness)):
                with self.subTest(marker=marker, split=split):
                    grid["children"] = [
                        {"role": "generic", "children": [{"role": "label", "name": witness[:split]}]},
                        {"role": "generic", "children": [{"role": "label", "name": witness[split:]}]},
                    ]
                    if marker == qualify.MARKER:
                        grid["children"].append({"role": "label", "name": "[[RUNE_IOS_COMPOSER_OK]]"})
                    reports.validate_tree(tree, report, marker)
                    grid["children"] = [{"role": "label", "name": witness[:split] + "\n" + witness[split:]}]
                    if marker == qualify.MARKER:
                        grid["children"].append({"role": "label", "name": "[[RUNE_IOS_COMPOSER_OK]]"})
                    reports.validate_tree(tree, report, marker)

    def test_exact_marker_on_a_separate_row_is_not_hidden_by_flattening(self):
        tree, report = paired_evidence()
        tree["children"][1]["children"] = [
            {"role": "label", "name": "prefix"},
            {"role": "label", "name": "[[" + qualify.MARKER + "]]"},
            {"role": "label", "name": "suffix"},
            {"role": "label", "name": "[[RUNE_IOS_COMPOSER_OK]]"},
        ]
        reports.validate_tree(tree, report, qualify.MARKER)

    def test_composer_claim_rejects_stale_tree_without_recapture(self):
        tree, report = paired_evidence()
        tree["children"][1]["children"] = [
            {"role": "label", "name": "[[" + qualify.MARKER + "]]"},
            {"role": "label", "name": r"printf '\133\133RUNE_IOS_COMPOSER_OK\135\135'"},
        ]
        collect_invalid(self, tree, report)

    def test_composer_claim_requires_closed_output_in_the_selected_grid(self):
        for text in ("", "RUNE_IOS_COMPOSER_OK", "[RUNE_IOS_COMPOSER_OK]",
                     "[[RUNE_IOS_COMPOSER_OK", "[[RUNE_IOS_COMPOSER_OK_OLD]]"):
            tree, report = paired_evidence()
            tree["children"][1]["children"][1]["name"] = text
            tree["children"].append({"role": "group", "key": "grid-other", "children": [
                {"role": "label", "name": "[[RUNE_IOS_COMPOSER_OK]]"}]})
            tree["qualification"]["composer"] = "[[RUNE_IOS_COMPOSER_OK]]"
            with self.subTest(text=text), self.assertRaises(ValueError):
                reports.validate_tree(tree, report, qualify.MARKER)

    def test_composer_output_can_wrap_within_the_same_selected_grid(self):
        witness = "[[RUNE_IOS_COMPOSER_OK]]"
        for split in range(1, len(witness)):
            tree, report = paired_evidence()
            tree["children"][1]["children"][1:] = [
                {"role": "label", "name": witness[:split]},
                {"role": "label", "name": witness[split:]},
            ]
            with self.subTest(split=split):
                reports.validate_tree(tree, report, qualify.MARKER)
            tree["children"][1]["children"][1:] = [
                {"role": "label", "name": witness[:split] + "\n" + witness[split:]}]
            reports.validate_tree(tree, report, qualify.MARKER)

    def test_composer_root_names_and_non_label_nodes_cannot_supply_output(self):
        for role in ("generic", "button", "text-input"):
            tree, report = paired_evidence()
            grid = tree["children"][1]
            grid["name"] = "[[RUNE_IOS_COMPOSER_OK]]"
            grid["children"][1] = {"role": role, "name": "[[RUNE_IOS_COMPOSER_OK]]"}
            with self.subTest(role=role), self.assertRaises(ValueError):
                reports.validate_tree(tree, report, qualify.MARKER)

    def test_resumed_composer_claim_also_requires_its_selected_grid_output(self):
        marker = qualify.MARKER + "_RESUMED"
        tree, report = paired_evidence(marker)
        reports.validate_tree(tree, report, marker)
        report["composer_through_native"] = True
        with self.assertRaises(ValueError):
            reports.validate_tree(tree, report, marker)
        tree["children"][1]["children"].append({"role": "label", "name": "[[RUNE_IOS_COMPOSER_OK]]"})
        reports.validate_tree(tree, report, marker)


if __name__ == "__main__":
    unittest.main()
