"""Contract tests; these fixtures are not a real independent PDF/X engine."""
import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("gate", Path(__file__).with_name("pdfx_release_check.py"))
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


class EvidenceTests(unittest.TestCase):
    def fixture(self):
        return {"engine": "Independent test fixture", "engine_version": "test-only", "profile": "PDFX4 contract fixture", "standard": "PDF/X-4", "pdf_sha256": "a" * 64, "conforms": True}

    def test_requires_matching_identity_and_standard(self):
        evidence = self.fixture()
        self.assertTrue(gate.independent_result(evidence, "a" * 64)["conforms"])
        for field, value in [("pdf_sha256", "b" * 64), ("standard", "PDF/A-4")]:
            invalid = dict(evidence, **{field: value})
            with self.assertRaises(ValueError):
                gate.independent_result(invalid, "a" * 64)

    def test_does_not_accept_missing_engine_or_failed_checks(self):
        evidence = self.fixture()
        for field, value in [("engine", ""), ("profile", ""), ("engine_version", ""), ("conforms", False), ("conforms", "true"), ("engine", "Zine built-in")]:
            with self.assertRaises(ValueError):
                gate.independent_result(dict(evidence, **{field: value}), "a" * 64)


if __name__ == "__main__":
    unittest.main()
