"""Review evidence is written outside Git, so it can never be committed."""
from pathlib import Path
import subprocess
import tempfile
import unittest

import visual_review as review

SCRIPTS = Path(__file__).resolve().parent


class OutputOutsideGit(unittest.TestCase):
    def test_output_inside_the_worktree_is_refused(self):
        with tempfile.TemporaryDirectory() as temporary:
            repo = Path(temporary) / "repo"
            subprocess.run(["git", "init", "-q", str(repo)], check=True)
            with self.assertRaisesRegex(ValueError, "outside the Git worktree"):
                review.refuse_inside_worktree(repo / "scratch/before", repo)
            review.refuse_inside_worktree(Path(temporary) / "before", repo)

    def test_the_runner_refuses_before_creating_anything(self):
        inside = SCRIPTS / "visual-review-refused-output"
        result = subprocess.run(["bash", str(SCRIPTS / "visual-review.sh"), str(inside)],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("outside the Git worktree", result.stderr)
        self.assertFalse(inside.exists())


if __name__ == "__main__":
    unittest.main()
