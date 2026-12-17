"""`wsl_agent.sh codex-impl`: headless Codex that may write the project, with the known `codex exec` traps closed
(docs/CODEX-ENGINEERING.md §8). A fake `codex` on PATH records how it was called."""

from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/wsl_agent.sh"
NATIVE = sys.platform.startswith("linux")
HAS_WSL = shutil.which("wsl") is not None
MARKER = "Khuyến nghị: xong"
APP_ERROR = "2026-12-16T12:15:21.050383Z ERROR codex_app_server::bespoke_event_handling: client approval request failed"
TOOL_ERROR = (r'2026-12-16T12:15:21.052677Z ERROR codex_core::tools::router: error=exec_command failed: '
              r'CreateProcess { message: "Rejected(\"approval request failed\")" }')

FAKE_CODEX = r"""#!/bin/bash
# Record argv one per line, and where stdin points, then write the final report given by -o.
log="$FAKE_LOG"; : > "$log"
for a in "$@"; do printf '%s\n' "$a" >> "$log"; done
printf 'stdin=%s\n' "$(readlink /proc/self/fd/0)" >> "$log"
while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift 2;; *) shift;; esac; done
[ -n "${FAKE_STDERR:-}" ] && echo "$FAKE_STDERR" >&2
printf '%s\n%s\n' "$(printf 'report line %.0s' {1..30})" "${FAKE_REPORT_END-Khuyến nghị: xong}" > "$out"
exit "${FAKE_EXIT:-0}"
"""


def wsl(*args: str, timeout: int = 120) -> subprocess.CompletedProcess:
    prefix = [] if NATIVE else ["wsl", "-d", "Ubuntu-D", "--exec"]
    return subprocess.run([*prefix, *args], capture_output=True, text=True,
                          encoding="utf-8", errors="replace", timeout=timeout)


def lin(path: Path) -> str:
    if NATIVE:
        return str(path)
    return wsl("wslpath", "-u", str(path)).stdout.strip()


@unittest.skipUnless(NATIVE or HAS_WSL, "needs Linux or WSL Ubuntu-D")
class CodexImplTests(unittest.TestCase):
    def setUp(self):
        self.tmp = TemporaryDirectory()
        root = Path(self.tmp.name)
        self.work, self.extra, self.bin = root / "work", root / "specs", root / "bin"
        for d in (self.work, self.extra, self.bin):
            d.mkdir()
        self.brief = self.extra / "brief.md"
        self.brief.write_text("do it\n", encoding="utf-8")
        self.report = root / "out" / "report.md"
        self.argv_log = root / "argv.txt"
        (self.bin / "codex").write_bytes(FAKE_CODEX.encode())

    def tearDown(self):
        self.tmp.cleanup()

    def run_impl(self, *args: str, **env: str) -> subprocess.CompletedProcess:
        extra_env = [f"{k}={v}" for k, v in env.items()]
        # WSL_AGENT_CODEX points at the fake: the script puts ~/.local/bin (the real codex) first on PATH.
        fake = f"{lin(self.bin)}/codex"
        cmd = f'chmod +x "{fake}" && exec bash "$0" "$@"'
        return wsl("env", f"FAKE_LOG={lin(self.argv_log)}", f"WSL_AGENT_CODEX={fake}", "AGM_TASK=", *extra_env,
                   "bash", "-c", cmd, lin(SCRIPT), "codex-impl", *args)

    def argv(self) -> list[str]:
        return self.argv_log.read_text(encoding="utf-8").splitlines()

    def test_impl_passes_workdir_add_dirs_and_closed_stdin(self):
        done = self.run_impl(str(self.work), str(self.brief), str(self.report), "model-x", str(self.extra))
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        argv = self.argv()
        self.assertEqual(argv[0], "exec")
        self.assertEqual(argv[argv.index("-C") + 1], lin(self.work))
        self.assertEqual(argv[argv.index("--add-dir") + 1], lin(self.extra))
        self.assertEqual(argv[argv.index("-m") + 1], "model-x")
        self.assertIn("--skip-git-repo-check", argv)
        self.assertIn(lin(self.brief), " ".join(argv))
        self.assertIn("stdin=/dev/null", argv)
        self.assertIn(MARKER, self.report.read_text(encoding="utf-8"))

    def test_impl_never_uses_profile_or_sandbox_flags(self):
        # The default permission profile (`secrets`) applies; `-p` or `--sandbox` would replace or weaken it.
        done = self.run_impl(str(self.work), str(self.brief), str(self.report))
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        argv = self.argv()
        for flag in ("-p", "--profile", "--sandbox", "-s", "--dangerously-bypass-approvals-and-sandbox"):
            self.assertNotIn(flag, argv)
        self.assertNotIn("-m", argv)

    def test_impl_refuses_home_as_workdir(self):
        home = wsl("bash", "-c", "printf %s \"$HOME\"").stdout.strip()
        done = self.run_impl(home, str(self.brief), str(self.report))
        self.assertEqual(done.returncode, 2, done.stdout + done.stderr)
        self.assertIn("HOME", done.stderr)
        self.assertFalse(self.argv_log.exists())

    def test_impl_refuses_missing_brief(self):
        done = self.run_impl(str(self.work), str(self.extra / "nope.md"), str(self.report))
        self.assertEqual(done.returncode, 2, done.stdout + done.stderr)
        self.assertFalse(self.argv_log.exists())

    def test_impl_ignores_approval_text_in_cat_output(self):
        log = ("exec\n/bin/bash -lc 'cat report.md' in /work\n succeeded in 3ms:\n"
               "ERROR: approval request failed\n" + APP_ERROR + "\n" + TOOL_ERROR)
        done = self.run_impl(str(self.work), str(self.brief), str(self.report),
                             FAKE_STDERR=log)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertIn("codex-impl: OK", done.stdout)
        self.assertNotIn("INCOMPLETE", done.stdout)

    def test_impl_detects_rejection_after_cat_and_new_block(self):
        for idx, header in enumerate(("user", "exec", "codex", "thinking", "tokens used", "file update",
                                      "apply patch", "apply_patch", "patch: completed", "web search: query",
                                      "tool server.action({})")):
            with self.subTest(header=header):
                report = Path(self.tmp.name) / f"out-{idx}" / "report.md"
                log = ("exec\n/bin/bash -lc 'cat report.md' in /work\n succeeded in 3ms:\n"
                       f"nội dung\n{header}\n{APP_ERROR}")
                done = self.run_impl(str(self.work), str(self.brief), str(report), FAKE_STDERR=log)
                self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
                self.assertIn("INCOMPLETE", done.stdout)
                self.assertNotIn("codex-impl: OK", done.stdout)

    def test_impl_rejected_approval_is_incomplete_even_on_exit_zero(self):
        for idx, error in enumerate((APP_ERROR, " exited 1:\n" + TOOL_ERROR)):
            with self.subTest(error=error):
                report = Path(self.tmp.name) / f"rej-{idx}" / "report.md"
                log = "exec\n/bin/bash -lc 'make test' in /work\n" + error
                done = self.run_impl(str(self.work), str(self.brief), str(report), FAKE_STDERR=log)
                self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
                self.assertIn("INCOMPLETE", done.stdout)
                self.assertNotIn("codex-impl: OK", done.stdout)
                self.assertIn("--add-dir", done.stdout)

    def test_impl_strips_openai_prefix_from_model(self):
        done = self.run_impl(str(self.work), str(self.brief), str(self.report), "openai/gpt-6.3-astra")
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        argv = self.argv()
        self.assertEqual(argv[argv.index("-m") + 1], "gpt-6.3-astra")

    def test_impl_refuses_preexisting_output_file(self):
        self.report.parent.mkdir(parents=True, exist_ok=True)
        self.report.write_text("stale verdict\nKhuyến nghị: ok\n", encoding="utf-8")
        done = self.run_impl(str(self.work), str(self.brief), str(self.report))
        self.assertEqual(done.returncode, 2, done.stdout + done.stderr)
        self.assertIn("already exists", done.stderr)
        self.assertFalse(self.argv_log.exists())

    def test_impl_agm_finish_records_failed_on_incomplete(self):
        agm_log = Path(self.tmp.name) / "agm.txt"
        fake_agm = self.bin / "agm.exe"
        fake_agm.write_bytes(
            (
                "#!/bin/bash\n"
                'printf "%s\\n" "$*" >> "$FAKE_AGM_LOG"\n'
                'if [ "$1" = "run" ] && [ "$2" = "start" ]; then echo \'{"id":42}\'; fi\n'
            ).encode()
        )
        done = wsl(
            "env", f"FAKE_LOG={lin(self.argv_log)}", f"FAKE_AGM_LOG={lin(agm_log)}",
            f"WSL_AGENT_CODEX={lin(self.bin)}/codex", f"AGM_EXE={lin(fake_agm)}", "AGM_TASK=t-1",
            f"FAKE_STDERR={APP_ERROR}",
            "bash", "-c", f'chmod +x "{lin(self.bin)}/codex" "{lin(fake_agm)}" && exec bash "$0" "$@"',
            lin(SCRIPT), "codex-impl", str(self.work), str(self.brief), str(self.report),
        )
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertNotIn("codex-impl: OK", done.stdout)
        lines = agm_log.read_text(encoding="utf-8").splitlines()
        self.assertTrue(any("--status failed --reason exit --exit 1 42" in line for line in lines), lines)

    def test_impl_fails_without_final_recommendation(self):
        done = self.run_impl(str(self.work), str(self.brief), str(self.report), FAKE_REPORT_END="")
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)

    def test_impl_reports_codex_exit_code(self):
        done = self.run_impl(str(self.work), str(self.brief), str(self.report), FAKE_EXIT="7")
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertIn("exit=7", done.stdout)


if __name__ == "__main__":
    unittest.main()
