#!/usr/bin/env python3
"""Gate PDF/X release on Zine's checks AND a separately installed preflight adapter.

The adapter receives {pdf} and {report} argument placeholders. It must write the
JSON contract documented in docs/pdfx.md. No shell is invoked; no file is uploaded.
Without an independent engine this writes a pending report and exits 2.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


def digest(path):
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def independent_result(result, pdf_digest):
    required = ("engine", "engine_version", "profile")
    if not all(isinstance(result.get(key), str) and result[key].strip() for key in required):
        raise ValueError("Independent report must identify engine, engine_version and profile")
    if result["engine"].strip().lower().startswith("zine"):
        raise ValueError("Zine's own checks cannot be independent preflight")
    if result.get("standard") != "PDF/X-4" or result.get("pdf_sha256") != pdf_digest:
        raise ValueError("Independent report standard or PDF fingerprint does not match")
    if result.get("conforms") is not True:
        raise ValueError("Independent preflight did not report PDF/X-4 conformance")
    return {key: result[key] for key in (*required, "standard", "pdf_sha256", "conforms")}


def run_check(binary, pdf, validator=None):
    pdf = pdf.resolve(strict=True)
    before = digest(pdf)
    result = {"pdf": str(pdf), "pdf_sha256": before,
              "release_gate_passed": False, "independent_preflight": "pending",
              "scope": "Per-file preflight evidence; not an ISO accreditation or printer proof"}
    with tempfile.TemporaryDirectory(prefix="zine-pdfx-check-") as temporary:
        builtin = Path(temporary) / "builtin.json"
        completed = subprocess.run([str(binary), "--check-pdfx4", str(pdf), "--report", str(builtin)],
                                   capture_output=True, timeout=600, check=False)
        if not builtin.is_file():
            raise ValueError("Built-in checker did not produce its report")
        result["builtin"] = json.loads(builtin.read_text(encoding="utf-8"))
        if completed.returncode != 0 or result["builtin"].get("passed") is not True:
            result["independent_preflight"] = "blocked_by_builtin_checks"
            return result
        if validator:
            if not isinstance(validator, list) or not validator or not all(isinstance(v, str) for v in validator):
                raise ValueError("Validator command must be a nonempty JSON array of arguments")
            if not any("{pdf}" in v for v in validator) or not any("{report}" in v for v in validator):
                raise ValueError("Validator command requires {pdf} and {report} placeholders")
            external = Path(temporary) / "independent.json"
            command = [v.replace("{pdf}", str(pdf)).replace("{report}", str(external)) for v in validator]
            checked = subprocess.run(command, capture_output=True, timeout=600, check=False)
            if checked.returncode != 0 or not external.is_file():
                raise ValueError("Independent preflight adapter failed; release remains blocked")
            evidence = independent_result(json.loads(external.read_text(encoding="utf-8")), before)
            if digest(pdf) != before:
                raise ValueError("The PDF changed while checking; rerun preflight on the final file")
            result["external"] = evidence
            result["independent_report_sha256"] = digest(external)
            result["independent_preflight"] = "passed"
            result["release_gate_passed"] = True
    if digest(pdf) != before:
        raise ValueError("The PDF changed while checking")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pdf", type=Path)
    parser.add_argument("--binary", type=Path, default=Path("target/release/zine.exe" if os.name == "nt" else "target/release/zine"))
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--validator-command", help="JSON argument array for an installed independent preflight adapter")
    parser.add_argument("--allow-pending", action="store_true", help="Allow a local pending result to exit 0; never marks it passed")
    args = parser.parse_args()
    if args.output.resolve() == args.pdf.resolve():
        parser.error("Evidence output must not overwrite the PDF")
    try:
        validator = json.loads(args.validator_command) if args.validator_command else None
        result = run_check(args.binary.resolve(strict=True), args.pdf, validator)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        result = {"release_gate_passed": False, "independent_preflight": "failed", "error": str(error)}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=args.output.parent, delete=False) as handle:
        temporary = Path(handle.name)
        json.dump(result, handle, indent=2, sort_keys=True)
        handle.write("\n")
    os.replace(temporary, args.output)
    print(json.dumps(result, indent=2))
    pending_allowed = args.allow_pending and result.get("independent_preflight") == "pending"
    return 0 if result["release_gate_passed"] or pending_allowed else 2


if __name__ == "__main__":
    raise SystemExit(main())
