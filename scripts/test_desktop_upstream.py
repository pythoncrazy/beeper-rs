#!/usr/bin/env python3
"""Tests for scripts/desktop_upstream.py."""

from __future__ import annotations

import contextlib
import io
import json
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import desktop_upstream as du  # noqa: E402


def template_spec() -> dict:
    return du.read_json(du.BASELINE)


def live_spec(base: str) -> dict:
    spec = template_spec()
    spec["servers"][0]["url"] = base
    flow = spec["components"]["securitySchemes"]["oauth2"]["flows"]["authorizationCode"]
    flow["authorizationUrl"] = base + "/oauth/authorize"
    flow["tokenUrl"] = base + "/oauth/token"
    return spec


class FakeDesktop:
    """A small HTTP server that serves /v1/info, /v1/spec, and the update feed."""

    def __init__(self, spec: dict, version: str = "4.3.462", feed_version: str = "9.9.9"):
        self.spec = spec
        self.version = version
        self.feed_version = feed_version
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:  # noqa: N802
                path = self.path.split("?", 1)[0]
                if path == "/v1/info":
                    body = {
                        "app": {"version": outer.version, "name": "Beeper"},
                        "server": {"base_url": outer.base_url},
                    }
                elif path == "/v1/spec":
                    body = outer.spec
                elif path == "/update-feed.json":
                    body = {
                        "version": outer.feed_version,
                        "url": "https://example.invalid/Beeper.AppImage",
                        "pub_date": "2026-12-23T01:06:15+00:00",
                        "sha512": "abc",
                        "download_size": "1",
                    }
                else:
                    self.send_error(404)
                    return
                payload = json.dumps(body).encode("utf-8")
                self.send_response(200)
                self.send_header("content-type", "application/json")
                self.send_header("content-length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

            def log_message(self, *args) -> None:
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        self.base_url = f"http://127.0.0.1:{self.port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def __enter__(self) -> "FakeDesktop":
        self.thread.start()
        return self

    def __exit__(self, *args) -> None:
        self.server.shutdown()
        self.server.server_close()


class NormalizeTests(unittest.TestCase):
    def test_live_and_template_specs_normalize_to_the_same_document(self) -> None:
        base = "http://127.0.0.1:23373"
        live = du.normalize_spec(live_spec(base), [base])
        reference = du.normalize_spec(template_spec(), template=True)
        self.assertEqual(live, reference)
        self.assertEqual(live["servers"][0]["url"], du.BASE_PLACEHOLDER)
        flow = live["components"]["securitySchemes"]["oauth2"]["flows"]["authorizationCode"]
        self.assertEqual(flow["authorizationUrl"], du.BASE_PLACEHOLDER + "/oauth/authorize")
        self.assertEqual(flow["tokenUrl"], du.BASE_PLACEHOLDER + "/oauth/token")

    def test_normalize_infers_the_base_from_a_snapshot(self) -> None:
        base = "http://localhost:24567"
        spec = live_spec(base)
        normalized = du.normalize_spec(spec)
        self.assertEqual(normalized["servers"][0]["url"], du.BASE_PLACEHOLDER)


class CompareTests(unittest.TestCase):
    def normalized_pair(self) -> tuple[dict, dict]:
        return (
            du.normalize_spec(live_spec("http://127.0.0.1:23373"), ["http://127.0.0.1:23373"]),
            du.normalize_spec(template_spec(), template=True),
        )

    def test_identical_specs_have_no_changes(self) -> None:
        upstream, reference = self.normalized_pair()
        report = du.compare_specs(upstream, reference)
        self.assertTrue(report["same"])
        self.assertEqual(report["summary"]["total"], 0)

    def test_spec_differences_are_classified(self) -> None:
        upstream, reference = self.normalized_pair()
        upstream["info"]["version"] = "5.1.0"
        upstream["paths"]["/v1/upstream-test"] = {
            "get": {"operationId": "getUpstreamTest", "responses": {"200": {"description": "ok"}}}
        }
        removed_path = next(iter(reference["paths"]))
        del upstream["paths"][removed_path]
        upstream["components"]["schemas"]["Error"]["properties"]["upstreamField"] = {"type": "string"}
        report = du.compare_specs(upstream, reference)
        self.assertFalse(report["same"])
        self.assertEqual(report["api_version"], {"upstream": "5.1.0", "reference": "5.0.0"})
        self.assertEqual(
            [(op["method"], op["path"], op["operation_id"]) for op in report["operations_added"]],
            [("GET", "/v1/upstream-test", "getUpstreamTest")],
        )
        self.assertTrue(any(op["path"] == removed_path for op in report["operations_removed"]))
        changed = {schema["name"]: schema for schema in report["schemas_changed"]}
        self.assertIn("Error", changed)
        self.assertIn("properties", changed["Error"]["fields"])
        self.assertTrue(report["summary"]["api_version_changed"])

    def test_changed_operation_lists_fields(self) -> None:
        upstream, reference = self.normalized_pair()
        upstream["paths"]["/v1/info"]["get"]["summary"] = "Different summary"
        report = du.compare_specs(upstream, reference)
        self.assertEqual(len(report["operations_changed"]), 1)
        self.assertEqual(report["operations_changed"][0]["fields"], ["summary"])


class CommandTests(unittest.TestCase):
    def test_check_reports_update_from_the_feed(self) -> None:
        with FakeDesktop(live_spec("http://127.0.0.1:1"), feed_version="99.0.0") as server:
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = du.main(
                    [
                        "check",
                        "--platform",
                        "linux",
                        "--arch",
                        "x86_64",
                        "--feed-url",
                        server.base_url + "/update-feed.json",
                        "--json",
                    ]
                )
            self.assertEqual(code, 0)
            result = json.loads(out.getvalue())
            self.assertTrue(result["drift"])
            self.assertEqual(result["latest_version"], "99.0.0")
            self.assertEqual(result["local_version"], du.cargo_workspace_version())

    def test_check_reports_current_version(self) -> None:
        local = du.cargo_workspace_version()
        with FakeDesktop(live_spec("http://127.0.0.1:1"), feed_version=local) as server:
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = du.main(
                    [
                        "check",
                        "--feed-url",
                        server.base_url + "/update-feed.json",
                        "--platform",
                        "linux",
                        "--arch",
                        "x86_64",
                        "--json",
                    ]
                )
            self.assertEqual(code, 0)
            result = json.loads(out.getvalue())
            self.assertFalse(result["drift"])
            self.assertEqual(result["status"], "current")

    def test_sync_matches_and_writes_snapshot(self) -> None:
        spec = live_spec("http://127.0.0.1:23373")
        with FakeDesktop(spec) as server:
            spec = live_spec(server.base_url)
            server.spec = spec
            with tempfile.TemporaryDirectory() as tmp:
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    code = du.main(
                        [
                            "sync",
                            "--base-url",
                            server.base_url,
                            "--snapshot-dir",
                            tmp,
                            "--json",
                        ]
                    )
                self.assertEqual(code, 0)
                result = json.loads(out.getvalue())
                self.assertTrue(result["same"])
                self.assertEqual(result["desktop_version"], "4.3.462")
                self.assertTrue((Path(tmp) / "openapi.json").is_file())
                self.assertTrue((Path(tmp) / "info.json").is_file())
                metadata = json.loads((Path(tmp) / "metadata.json").read_text(encoding="utf-8"))
                self.assertEqual(metadata["desktop_version"], "4.3.462")
                self.assertEqual(metadata["api_version"], "5.0.0")

    def test_sync_reports_upstream_changes(self) -> None:
        with FakeDesktop(live_spec("http://127.0.0.1:1")) as server:
            server.spec = live_spec(server.base_url)
            server.spec["paths"]["/v1/new"] = {
                "post": {"operationId": "postNew", "responses": {"200": {"description": "ok"}}}
            }
            with tempfile.TemporaryDirectory() as tmp:
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    code = du.main(["sync", "--base-url", server.base_url, "--snapshot-dir", tmp])
                self.assertEqual(code, 1)
                self.assertIn("+ POST /v1/new (postNew)", out.getvalue())
                self.assertNotIn("Traceback", out.getvalue())

    def test_diff_reads_a_snapshot_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "upstream.json"
            path.write_text(json.dumps(live_spec("http://127.0.0.1:23373")), encoding="utf-8")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = du.main(["diff", str(path), "--json"])
            self.assertEqual(code, 0)
            self.assertTrue(json.loads(out.getvalue())["same"])

            spec = live_spec("http://127.0.0.1:23373")
            spec["info"]["version"] = "5.1.0"
            path.write_text(json.dumps(spec), encoding="utf-8")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = du.main(["diff", str(path), "--json"])
            self.assertEqual(code, 1)
            result = json.loads(out.getvalue())
            self.assertTrue(result["report"]["summary"]["api_version_changed"])

    def test_version_key_orders_numeric_versions(self) -> None:
        self.assertGreater(du.version_key("4.3.462"), du.version_key("4.3.308"))
        self.assertEqual(du.version_key("4.3.462"), du.version_key("4.3.462"))


if __name__ == "__main__":
    unittest.main()
