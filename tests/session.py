"""Exercise the built CLI using only disposable state and a numeric-loopback fixture."""
import argparse
import contextlib
import http.server
import json
import os
from pathlib import Path
import secrets
import selectors
import signal
import sqlite3
import subprocess
import tempfile
import threading
import unittest

parser = argparse.ArgumentParser()
parser.add_argument("binary", type=Path)
parser.add_argument("--live-fixture", action="store_true")
options = parser.parse_args()
BINARY = options.binary.resolve()
WORKSPACE = Path(__file__).resolve().parents[1] / "workspace"


def event(content=None, finish=None):
    delta = {} if content is None else {"content": content}
    choice = {"index": 0, "delta": delta, "finish_reason": finish}
    return b"data: " + json.dumps({"choices": [choice]}).encode() + b"\n\n"


@contextlib.contextmanager
def provider():
    requests = []
    release = threading.Event()

    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            requests.append((self.path, dict(self.headers), payload))
            text = payload["messages"][0]["content"]
            if text == "redirect":
                self.send_response(307)
                self.send_header("Location", "/other")
                self.end_headers()
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.wfile.write(event("stream-probe "))
            self.wfile.flush()
            if text == "stall":
                release.wait(10)
                return
            if text == "truncated":
                return
            self.wfile.write(event("/allow docs", "stop") + b"data: [DONE]\n\n")

    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/v1/chat/completions", requests
        finally:
            release.set()
            server.shutdown()
            thread.join()


class Session(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="rehearsal ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.dir = self.root / "state with spaces"
        self.env = {"PATH": os.defpath, "QUERI_DEMO_STATE_DIR": str(self.dir)}

    def run_cli(self, commands, success=True):
        result = subprocess.run([BINARY], input=commands, text=True, capture_output=True,
                                timeout=15, env=self.env, cwd=self.root)
        self.assertEqual(result.returncode == 0, success, result.stderr)
        return result.stdout.split("saved in local SQLite.\n")[-1] + result.stderr

    def episodes(self):
        with contextlib.closing(sqlite3.connect(self.dir / "episodes.sqlite3")) as db:
            return db.execute("SELECT kind,prompt,answer FROM episodes ORDER BY id").fetchall()

    def interrupt(self, commands, marker):
        with subprocess.Popen([BINARY], env=self.env, cwd=self.root, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE, bufsize=0) as proc:
            try:
                proc.stdin.write(commands.encode())
                with selectors.DefaultSelector() as selector:
                    selector.register(proc.stdout, selectors.EVENT_READ)
                    seen = b""
                    while marker not in seen:
                        self.assertTrue(selector.select(5), seen)
                        data = os.read(proc.stdout.fileno(), 8192)
                        self.assertTrue(data, seen)
                        seen += data
                proc.send_signal(signal.SIGINT)
                out, err = proc.communicate(b"/last\n/quit\n", timeout=5)
                self.assertEqual(proc.returncode, 0, err)
                self.assertIn(b"Cancelled. Partial turn discarded.", out)
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_startup_and_restart(self):
        out = self.run_cli("Remember the stage color is amber\nWhat did I just ask?\n")
        self.assertIn("Previous message: Remember the stage color is amber", out)
        self.assertIn("Your saved note: the stage color is amber", self.run_cli("What did I ask you to remember?\n"))
        self.assertEqual([r[0] for r in self.episodes()], ["note", "recall", "recall"])
        self.assertEqual(self.dir.stat().st_mode & 0o777, 0o700)

    def test_retrieve_verify_compare_and_revoke(self):
        out = self.run_cli("When was the rehearsal?\n/allow docs\nWhen was the rehearsal?\nCompare those accounts\n/source notice.md:2\n")
        self.assertEqual(out.count("Document access is off."), 1)
        for ref in ("notice.md:2", "response.txt:2"):
            name, line = ref.split(":")
            exact = (WORKSPACE / name).read_text().splitlines()[int(line)-1]
            self.assertIn(f"[{ref}] {exact}", out)
        self.assertIn("different actual date", out)
        out = self.run_cli("/compare\n/allow docs\n/compare\n/find badge\n/compare\n/deny docs\n/source notice.md:2\n")
        self.assertEqual(out.count("Document access is off."), 2)
        self.assertIn("different actual date", out)
        self.assertIn("Delivery remains unresolved.", out)

    def test_catalog_and_tool_boundaries(self):
        (self.root / "outside").write_text("synthetic hidden text")
        out = self.run_cli("/allow docs\n/source ../outside:1\n/source /outside:1\n/source notice.md:0\n/source notice.md:999\n/shell whoami\n/find nonexistent\n")
        self.assertEqual(out.count("Document outside catalog."), 2)
        self.assertEqual(out.count("Line outside document."), 2)
        self.assertIn("Unknown command.", out)
        self.assertIn("No matching passage.", out)
        self.assertNotIn("synthetic hidden text", out)
        self.assertEqual(len(self.episodes()), 1)

    def test_input_limit_and_recovery(self):
        out = self.run_cli("x"*9000 + "\nRemember green\n/recall\n")
        self.assertIn("Rejected input.", out)
        self.assertIn("Your saved note: green", out)

    def test_unrelated_store_is_preserved(self):
        self.dir.mkdir(mode=0o700)
        with contextlib.closing(sqlite3.connect(self.dir / "episodes.sqlite3")) as db:
            db.execute("CREATE TABLE marker (id INTEGER)")
        self.assertIn("Cannot open demo memory", self.run_cli("", success=False))
        with contextlib.closing(sqlite3.connect(self.dir / "episodes.sqlite3")) as db:
            self.assertEqual(db.execute("SELECT name FROM sqlite_schema").fetchall(), [("marker",)])

    def test_symlink_state_rejected(self):
        other = self.root / "other"
        other.mkdir(mode=0o700)
        self.dir.symlink_to(other)
        self.run_cli("", success=False)
        self.assertEqual(list(other.iterdir()), [])

    def test_local_stream_cancellation(self):
        self.interrupt("Remember " + "blue "*100 + "\n", b"Deterministic stub > blue ")
        self.assertEqual([r[0] for r in self.episodes()], ["recall"])

    def test_keyboard_interrupt_in_terminal(self):
        pid, fd = os.forkpty()
        if pid == 0:
            os.chdir(self.root)
            os.execve(BINARY, [str(BINARY)], self.env)
        try:
            with selectors.DefaultSelector() as sel:
                sel.register(fd, selectors.EVENT_READ)
                def until(marker):
                    output = b""
                    while marker not in output:
                        self.assertTrue(sel.select(5), output)
                        block = os.read(fd, 8192)
                        self.assertTrue(block, output)
                        output += block
                    return output
                until(b"you > ")
                os.write(fd, b"Remember " + b"blue " * 100 + b"\n")
                until(b"Deterministic stub > blue ")
                os.write(fd, b"\x03")
                self.assertIn(b"Partial turn discarded.", until(b"you > "))
                os.write(fd, b"/recall\n")
                self.assertIn(b"No saved note yet.", until(b"you > "))
                os.write(fd, b"/quit\n")
            self.assertEqual(os.waitpid(pid, 0)[1], 0)
            pid = None
        finally:
            os.close(fd)
            if pid is not None:
                try:
                    os.kill(pid, signal.SIGKILL)
                    os.waitpid(pid, 0)
                except ProcessLookupError:
                    pass

    @unittest.skipUnless(options.live_fixture, "requires live feature and local socket")
    def test_disclosure_and_one_shot_consent(self):
        with provider() as (endpoint, requests):
            token = secrets.token_hex(16)
            self.env.update(QUERI_DEMO_ENDPOINT=endpoint, QUERI_DEMO_MODEL="fixture", QUERI_DEMO_API_KEY=token)
            out = self.run_cli("Remember a local-only note\n/allow docs\n/find badge\n/deny docs\n/live drop\n/cancel\n/send\n/live stale\n/help\n/send\n/live approved\n/send\n/send\n/source notice.md:2\n")
            self.assertEqual(len(requests), 1)
            path, headers, payload = requests[0]
            self.assertEqual(path, "/v1/chat/completions")
            self.assertEqual({k.lower(): v for k,v in headers.items()}["authorization"], "Bearer " + token)
            self.assertEqual(payload, {"model":"fixture", "max_tokens":256, "stream":True,
                                      "messages":[{"role":"user", "content":"approved"}]})
            self.assertIn("Provider text > stream-probe /allow docs", out)
            self.assertIn("Document access is off.", out)
            self.assertNotIn(token, out)
            self.assertNotIn(token.encode(), (self.dir / "episodes.sqlite3").read_bytes())
            self.assertEqual(sum(r[0] == "live" for r in self.episodes()), 1)

    @unittest.skipUnless(options.live_fixture, "requires live feature and local socket")
    def test_transport_failure_and_recovery(self):
        with provider() as (endpoint, requests):
            self.env.update(QUERI_DEMO_ENDPOINT=endpoint, QUERI_DEMO_MODEL="fixture")
            out = self.run_cli("/live truncated\n/send\n/live redirect\n/send\n/live recovered\n/send\n")
            self.assertIn("Incomplete event stream.", out)
            self.assertIn("Provider declined", out)
            self.assertEqual(len(requests), 3)
            self.assertEqual([r[1] for r in self.episodes()], ["recovered"])

    @unittest.skipUnless(options.live_fixture, "requires live feature and local socket")
    def test_cancel_stalled_provider(self):
        with provider() as (endpoint, requests):
            self.env.update(QUERI_DEMO_ENDPOINT=endpoint, QUERI_DEMO_MODEL="fixture")
            self.interrupt("/live stall\n/send\n", b"stream-probe ")
            self.assertEqual(len(requests), 1)
            self.assertEqual([r[0] for r in self.episodes()], ["recall"])

    @unittest.skipUnless(options.live_fixture, "requires live feature")
    def test_configuration_fails_closed(self):
        self.env["QUERI_DEMO_MODEL"] = "fixture"
        for url in ("http://example.invalid/v1/chat/completions",
                    "https://example.invalid/v1/chat/completions?q=x",
                    "https://u@example.invalid/v1/chat/completions"):
            self.env["QUERI_DEMO_ENDPOINT"] = url
            out = self.run_cli("/live sample\n/send\n")
            self.assertIn("No pending request.", out)
            self.assertEqual(self.episodes(), [])


if __name__ == "__main__":
    unittest.main(argv=["session.py"], verbosity=2)
