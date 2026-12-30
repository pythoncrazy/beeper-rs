#!/usr/bin/env python3
"""Keep beeper-rs aligned with Beeper Desktop releases and the Desktop API specification.

Subcommands:
  check   Compare the version of this checkout with the official Beeper Desktop update feed.
  sync    Fetch /v1/info and /v1/spec from a running Desktop API server and compare them with the bundled spec.
  diff    Compare a saved OpenAPI document with the bundled spec or another document.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import json
import platform
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Iterable

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "crates/beeper-api/assets/openapi.json"
CONFIG_RS = ROOT / "crates/beeper-core/src/config.rs"
CARGO_TOML = ROOT / "Cargo.toml"
DEFAULT_FEED_URL = "https://api.beeper.com/desktop/update-feed.json"
BUNDLE_ID = "com.automattic.beeper.desktop"
DEFAULT_BASE_URL = "http://127.0.0.1:23373"
DEFAULT_SNAPSHOT_DIR = ROOT / "upstream-spec"
BASE_PLACEHOLDER = "<base>"
USER_AGENT = "beeper-rs-upstream-check"
HTTP_METHODS = ("get", "put", "post", "delete", "options", "head", "patch", "trace")


class UpstreamError(Exception):
    """A problem that prevents the check or comparison from completing."""


def read_json(path: Path) -> Any:
    try:
        with path.open(encoding="utf-8") as f:
            return json.load(f)
    except OSError as e:
        raise UpstreamError(f"cannot read {path}: {e.strerror or e}") from e
    except json.JSONDecodeError as e:
        raise UpstreamError(f"{path} is not valid JSON: {e}") from e


def fetch_json(url: str, timeout: float = 30.0) -> Any:
    request = urllib.request.Request(url, headers={"Accept": "application/json", "User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            body = response.read()
    except urllib.error.HTTPError as e:
        raise UpstreamError(f"GET {url}: HTTP {e.code} {e.reason}") from e
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        reason = getattr(e, "reason", e)
        raise UpstreamError(f"GET {url}: {reason}") from e
    try:
        return json.loads(body)
    except json.JSONDecodeError as e:
        raise UpstreamError(f"GET {url}: the response is not valid JSON: {e}") from e


def cargo_workspace_version() -> str:
    section = None
    try:
        lines = CARGO_TOML.read_text(encoding="utf-8").splitlines()
    except OSError as e:
        raise UpstreamError(f"cannot read {CARGO_TOML}: {e.strerror or e}") from e
    for raw in lines:
        line = raw.strip()
        if line.startswith("[") and line.endswith("]"):
            section = line[1:-1].strip()
            continue
        if section != "workspace.package":
            continue
        match = re.match(r'version\s*=\s*"([^"]+)"', line)
        if match:
            return match.group(1)
    raise UpstreamError("cannot find [workspace.package] version in Cargo.toml")


def app_version() -> str:
    try:
        text = CONFIG_RS.read_text(encoding="utf-8")
    except OSError as e:
        raise UpstreamError(f"cannot read {CONFIG_RS}: {e.strerror or e}") from e
    match = re.search(r'pub const APP_VERSION: &str = "([^"]+)";', text)
    if not match:
        raise UpstreamError("cannot find APP_VERSION in crates/beeper-core/src/config.rs")
    return match.group(1)


def local_versions() -> tuple[str, str]:
    cargo = cargo_workspace_version()
    app = app_version()
    if cargo != app:
        raise UpstreamError(
            f"Cargo.toml version {cargo} and APP_VERSION {app} differ; align them before comparing with Beeper Desktop"
        )
    return cargo, app


def version_key(version: str) -> tuple[int, ...]:
    parts = []
    for part in str(version).split("."):
        match = re.match(r"(\d+)", part)
        if match:
            parts.append(int(match.group(1)))
    return tuple(parts) or (0,)


def default_platform_arch() -> tuple[str, str]:
    machine = platform.machine().lower()
    arm = machine in ("aarch64", "arm64")
    if sys.platform.startswith("linux"):
        return "linux", "arm64" if arm else "x86_64"
    if sys.platform == "darwin":
        return "macos", "arm64" if arm else "x64"
    if sys.platform == "win32":
        return "win32", "arm64" if arm else "x64"
    return "linux", "x86_64"


def display_path(path: Path) -> str:
    try:
        return str(path.resolve().relative_to(ROOT))
    except ValueError:
        return str(path)


def escape_pointer(key: Any) -> str:
    return str(key).replace("~", "~0").replace("/", "~1")


def join_pointer(prefix: str, key: Any) -> str:
    escaped = escape_pointer(key)
    return f"{prefix}/{escaped}" if prefix else escaped


def replace_strings(value: Any, old: str, new: str) -> Any:
    if isinstance(value, str):
        return value.replace(old, new)
    if isinstance(value, list):
        return [replace_strings(item, old, new) for item in value]
    if isinstance(value, dict):
        return {key: replace_strings(item, old, new) for key, item in value.items()}
    return value


def oauth_flow(doc: dict[str, Any]) -> dict[str, Any] | None:
    components = doc.get("components")
    if not isinstance(components, dict):
        return None
    schemes = components.get("securitySchemes")
    if not isinstance(schemes, dict):
        return None
    oauth2 = schemes.get("oauth2")
    if not isinstance(oauth2, dict):
        return None
    flows = oauth2.get("flows")
    if not isinstance(flows, dict):
        return None
    flow = flows.get("authorizationCode")
    return flow if isinstance(flow, dict) else None


def normalize_spec(spec: Any, base_urls: Iterable[str] = (), template: bool = False) -> dict[str, Any]:
    """Replace the dynamic base URL so that live and bundled documents compare by structure.

    The bundled template has empty base placeholders. A live server fills those fields with its
    address. Both forms become <base> here.
    """
    if not isinstance(spec, dict):
        raise UpstreamError("the OpenAPI document is not a JSON object")
    doc = copy.deepcopy(spec)
    if template:
        servers = doc.get("servers")
        if (
            isinstance(servers, list)
            and servers
            and isinstance(servers[0], dict)
            and servers[0].get("url") == ""
        ):
            servers[0]["url"] = BASE_PLACEHOLDER
        flow = oauth_flow(doc)
        if flow is not None:
            if flow.get("authorizationUrl") == "":
                flow["authorizationUrl"] = f"{BASE_PLACEHOLDER}/oauth/authorize"
            if flow.get("tokenUrl") == "":
                flow["tokenUrl"] = f"{BASE_PLACEHOLDER}/oauth/token"
    candidates = {str(base).rstrip("/") for base in base_urls if base}
    servers = doc.get("servers")
    if isinstance(servers, list):
        for server in servers:
            if not isinstance(server, dict):
                continue
            url = server.get("url")
            if isinstance(url, str) and url.startswith(("http://", "https://")):
                candidates.add(url.rstrip("/"))
    flow = oauth_flow(doc)
    if flow is not None:
        for key in ("authorizationUrl", "tokenUrl"):
            url = flow.get(key)
            if isinstance(url, str) and url.startswith(("http://", "https://")):
                parsed = urllib.parse.urlsplit(url)
                candidates.add(f"{parsed.scheme}://{parsed.netloc}")
    for base in sorted(
        (candidate for candidate in candidates if candidate and candidate != BASE_PLACEHOLDER),
        key=len,
        reverse=True,
    ):
        doc = replace_strings(doc, base, BASE_PLACEHOLDER)
    return doc


def deep_diff(upstream: Any, reference: Any, prefix: str = "") -> Iterable[tuple[str, str]]:
    """Yield leaf changes as (JSON pointer path, added|removed|changed)."""
    if isinstance(upstream, dict) and isinstance(reference, dict):
        for key in sorted(set(upstream) | set(reference)):
            path = join_pointer(prefix, key)
            if key not in reference:
                yield path, "added"
            elif key not in upstream:
                yield path, "removed"
            else:
                yield from deep_diff(upstream[key], reference[key], path)
        return
    if isinstance(upstream, list) and isinstance(reference, list):
        if len(upstream) != len(reference):
            yield prefix, "changed"
            return
        for index, (left, right) in enumerate(zip(upstream, reference)):
            yield from deep_diff(left, right, join_pointer(prefix, index))
        return
    if type(upstream) is not type(reference) or upstream != reference:
        yield prefix, "changed"


def leaf_changes(upstream: Any, reference: Any, prefix: str = "") -> list[dict[str, str]]:
    return [{"path": path, "kind": kind} for path, kind in deep_diff(upstream, reference, prefix)]


def changed_fields(details: Iterable[dict[str, str]]) -> list[str]:
    fields: list[str] = []
    for detail in details:
        field = detail["path"].split("/", 1)[0] if detail["path"] else "(root)"
        if field not in fields:
            fields.append(field)
    return fields


def operation_entry(method_key: str, path: str, operation: dict[str, Any]) -> dict[str, Any]:
    return {
        "method": method_key.upper(),
        "path": path,
        "operation_id": operation.get("operationId"),
    }


def compare_specs(upstream: dict[str, Any], reference: dict[str, Any]) -> dict[str, Any]:
    """Compare two normalized OpenAPI documents."""
    upstream_version = (upstream.get("info") or {}).get("version")
    reference_version = (reference.get("info") or {}).get("version")
    report: dict[str, Any] = {
        "api_version": {"upstream": upstream_version, "reference": reference_version},
        "path_count": {
            "upstream": len(upstream.get("paths") or {}),
            "reference": len(reference.get("paths") or {}),
        },
        "operations_added": [],
        "operations_removed": [],
        "operations_changed": [],
        "schemas_added": [],
        "schemas_removed": [],
        "schemas_changed": [],
        "other_changes": [],
    }

    upstream_paths = upstream.get("paths") or {}
    reference_paths = reference.get("paths") or {}
    for path in sorted(set(upstream_paths) | set(reference_paths)):
        upstream_item = upstream_paths.get(path)
        reference_item = reference_paths.get(path)
        if not isinstance(upstream_item, dict) or not isinstance(reference_item, dict):
            if upstream_item is not None and reference_item is None:
                if isinstance(upstream_item, dict):
                    for key, value in sorted(upstream_item.items()):
                        if key.lower() in HTTP_METHODS and isinstance(value, dict):
                            report["operations_added"].append(operation_entry(key, path, value))
                        else:
                            report["other_changes"].append(
                                {"path": join_pointer(join_pointer("paths", path), key), "kind": "added"}
                            )
            elif upstream_item is None and reference_item is not None:
                if isinstance(reference_item, dict):
                    for key, value in sorted(reference_item.items()):
                        if key.lower() in HTTP_METHODS and isinstance(value, dict):
                            report["operations_removed"].append(operation_entry(key, path, value))
                        else:
                            report["other_changes"].append(
                                {"path": join_pointer(join_pointer("paths", path), key), "kind": "removed"}
                            )
            continue
        for key in sorted(set(upstream_item) | set(reference_item)):
            if key.lower() in HTTP_METHODS:
                upstream_op = upstream_item.get(key)
                reference_op = reference_item.get(key)
                if key not in reference_item and isinstance(upstream_op, dict):
                    report["operations_added"].append(operation_entry(key, path, upstream_op))
                elif key not in upstream_item and isinstance(reference_op, dict):
                    report["operations_removed"].append(operation_entry(key, path, reference_op))
                elif isinstance(upstream_op, dict) and isinstance(reference_op, dict):
                    details = leaf_changes(upstream_op, reference_op)
                    if details:
                        entry = operation_entry(key, path, upstream_op)
                        entry["fields"] = changed_fields(details)
                        entry["details"] = details
                        report["operations_changed"].append(entry)
                else:
                    report["other_changes"].append(
                        {"path": join_pointer(join_pointer("paths", path), key), "kind": "changed"}
                    )
            else:
                prefix = join_pointer(join_pointer("paths", path), key)
                if key not in reference_item:
                    report["other_changes"].append({"path": prefix, "kind": "added"})
                elif key not in upstream_item:
                    report["other_changes"].append({"path": prefix, "kind": "removed"})
                else:
                    report["other_changes"].extend(leaf_changes(upstream_item[key], reference_item[key], prefix))

    upstream_schemas = ((upstream.get("components") or {}).get("schemas") or {})
    reference_schemas = ((reference.get("components") or {}).get("schemas") or {})
    for name in sorted(set(upstream_schemas) | set(reference_schemas)):
        if name not in reference_schemas:
            report["schemas_added"].append(name)
        elif name not in upstream_schemas:
            report["schemas_removed"].append(name)
        else:
            details = leaf_changes(upstream_schemas[name], reference_schemas[name])
            if details:
                report["schemas_changed"].append(
                    {"name": name, "fields": changed_fields(details), "details": details}
                )

    for key in sorted(set(upstream) | set(reference)):
        if key in ("paths", "components"):
            continue
        if key not in reference:
            report["other_changes"].append({"path": escape_pointer(key), "kind": "added"})
        elif key not in upstream:
            report["other_changes"].append({"path": escape_pointer(key), "kind": "removed"})
        else:
            for detail in leaf_changes(upstream[key], reference[key], escape_pointer(key)):
                if detail["path"] == "info/version":
                    continue
                report["other_changes"].append(detail)

    upstream_components = upstream.get("components") or {}
    reference_components = reference.get("components") or {}
    for key in sorted(set(upstream_components) | set(reference_components)):
        if key == "schemas":
            continue
        prefix = join_pointer("components", key)
        if key not in reference_components:
            report["other_changes"].append({"path": prefix, "kind": "added"})
        elif key not in upstream_components:
            report["other_changes"].append({"path": prefix, "kind": "removed"})
        else:
            report["other_changes"].extend(
                leaf_changes(upstream_components[key], reference_components[key], prefix)
            )

    api_changed = upstream_version != reference_version
    total = (
        len(report["operations_added"])
        + len(report["operations_removed"])
        + len(report["operations_changed"])
        + len(report["schemas_added"])
        + len(report["schemas_removed"])
        + len(report["schemas_changed"])
        + len(report["other_changes"])
        + (1 if api_changed else 0)
    )
    report["summary"] = {
        "operations_added": len(report["operations_added"]),
        "operations_removed": len(report["operations_removed"]),
        "operations_changed": len(report["operations_changed"]),
        "schemas_added": len(report["schemas_added"]),
        "schemas_removed": len(report["schemas_removed"]),
        "schemas_changed": len(report["schemas_changed"]),
        "other_changes": len(report["other_changes"]),
        "api_version_changed": api_changed,
        "total": total,
    }
    report["same"] = total == 0
    return report


def print_report(report: dict[str, Any]) -> None:
    api = report["api_version"]
    if api["upstream"] == api["reference"]:
        print(f"API version: {api['upstream']} (reference and upstream)")
    else:
        print(f"API version: reference {api['reference']} -> upstream {api['upstream']}")
    summary = report["summary"]
    line = (
        f"Changes: {summary['operations_added']} operations added, {summary['operations_removed']} removed, "
        f"{summary['operations_changed']} changed; {summary['schemas_added']} schemas added, "
        f"{summary['schemas_removed']} removed, {summary['schemas_changed']} changed; "
        f"{summary['other_changes']} other"
    )
    if summary["api_version_changed"]:
        line += "; API version changed"
    print(line)
    if report["same"]:
        print("No differences: the documents match.")
        return
    for entry in report["operations_added"]:
        print(f"+ {entry['method']} {entry['path']} ({entry['operation_id'] or 'no operationId'})")
    for entry in report["operations_removed"]:
        print(f"- {entry['method']} {entry['path']} ({entry['operation_id'] or 'no operationId'})")
    for entry in report["operations_changed"]:
        print(
            f"~ {entry['method']} {entry['path']} ({entry['operation_id'] or 'no operationId'}): "
            f"{', '.join(entry['fields'])}"
        )
    for name in report["schemas_added"]:
        print(f"+ schema {name}")
    for name in report["schemas_removed"]:
        print(f"- schema {name}")
    for entry in report["schemas_changed"]:
        print(f"~ schema {entry['name']}: {', '.join(entry['fields'])}")
    for entry in report["other_changes"]:
        symbol = {"added": "+", "removed": "-", "changed": "~"}[entry["kind"]]
        print(f"{symbol} {entry['path']}")


def check_release(
    platform_name: str,
    arch: str,
    channel: str = "stable",
    feed_url: str = DEFAULT_FEED_URL,
) -> dict[str, Any]:
    query = urllib.parse.urlencode(
        {"bundleID": BUNDLE_ID, "platform": platform_name, "arch": arch, "channel": channel}
    )
    url = f"{feed_url}?{query}"
    feed = fetch_json(url)
    if not isinstance(feed, dict) or not isinstance(feed.get("version"), str):
        raise UpstreamError(f"{url} returned no version")
    local, app = local_versions()
    baseline = read_json(BASELINE)
    latest = feed["version"]
    if version_key(latest) > version_key(local):
        status = "update_available"
    elif version_key(latest) < version_key(local):
        status = "ahead"
    else:
        status = "current"
    release = {key: feed.get(key) for key in ("version", "url", "sha512", "pub_date", "download_size", "notes")}
    return {
        "local_version": local,
        "app_version": app,
        "latest_version": latest,
        "status": status,
        "drift": status != "current",
        "api_spec_version": (baseline.get("info") or {}).get("version"),
        "platform": platform_name,
        "arch": arch,
        "channel": channel,
        "feed_url": url,
        "release": release,
    }


def print_check(result: dict[str, Any]) -> None:
    print(f"beeper-rs version:      {result['local_version']}")
    print(
        f"Latest Beeper Desktop:  {result['latest_version']} "
        f"({result['platform']}/{result['arch']}, {result['channel']})"
    )
    print(f"Bundled API spec:       {result['api_spec_version']}")
    if not result["drift"]:
        print("Status:                 up to date")
        return
    status = "update available" if result["status"] == "update_available" else "checkout is ahead of the feed"
    print(f"Status:                 {status}")
    release = result["release"]
    if release.get("url"):
        print(f"Download:               {release['url']}")
    if release.get("pub_date"):
        print(f"Published:              {release['pub_date']}")
    print("Next: start the new Beeper Desktop, then run scripts/sync-desktop-spec.sh.")


def json_bytes(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, indent=2) + "\n"


def count_operations(spec: dict[str, Any]) -> int:
    return sum(
        1
        for item in (spec.get("paths") or {}).values()
        if isinstance(item, dict)
        for key in item
        if key.lower() in HTTP_METHODS
    )


def write_snapshot(
    snapshot_dir: Path,
    info: dict[str, Any],
    spec: dict[str, Any],
    base_url: str,
) -> dict[str, Any]:
    snapshot_dir.mkdir(parents=True, exist_ok=True)
    openapi_path = snapshot_dir / "openapi.json"
    info_path = snapshot_dir / "info.json"
    metadata_path = snapshot_dir / "metadata.json"
    canonical = json.dumps(spec, ensure_ascii=False, sort_keys=True, separators=(",", ":")).encode("utf-8")
    metadata = {
        "desktop_version": ((info.get("app") or {}).get("version")),
        "api_version": ((spec.get("info") or {}).get("version")),
        "base_url": base_url,
        "captured_at": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "paths": len(spec.get("paths") or {}),
        "operations": count_operations(spec),
        "sha256": hashlib.sha256(canonical).hexdigest(),
    }
    try:
        openapi_path.write_text(json_bytes(spec), encoding="utf-8")
        info_path.write_text(json_bytes(info), encoding="utf-8")
        metadata_path.write_text(json_bytes(metadata), encoding="utf-8")
    except OSError as e:
        raise UpstreamError(f"cannot write the snapshot in {snapshot_dir}: {e}") from e
    return {
        "directory": str(snapshot_dir),
        "openapi": str(openapi_path),
        "info": str(info_path),
        "metadata": str(metadata_path),
    }


def cmd_check(args: argparse.Namespace) -> int:
    platform_name, arch = default_platform_arch()
    platform_name = args.platform or platform_name
    arch = args.arch or arch
    result = check_release(platform_name, arch, args.channel, args.feed_url)
    if args.json:
        print(json_bytes(result), end="")
    else:
        print_check(result)
    return 0


def cmd_sync(args: argparse.Namespace) -> int:
    base = args.base_url.rstrip("/")
    info = fetch_json(f"{base}/v1/info")
    if not isinstance(info, dict):
        raise UpstreamError(f"{base}/v1/info is not a JSON object")
    spec = fetch_json(f"{base}/v1/spec")
    if not isinstance(spec, dict) or not isinstance(spec.get("paths"), dict):
        raise UpstreamError(f"{base}/v1/spec is not an OpenAPI document with paths")
    version = str(((info.get("app") or {}).get("version")) or "unknown")
    server_base = ((info.get("server") or {}).get("base_url")) or base
    upstream = normalize_spec(spec, [base, str(server_base)])

    reference_path = None
    reference_url = None
    if args.reference_url:
        reference_url = args.reference_url.rstrip("/")
        reference_raw = fetch_json(f"{reference_url}/v1/spec")
        if not isinstance(reference_raw, dict) or not isinstance(reference_raw.get("paths"), dict):
            raise UpstreamError(f"{reference_url}/v1/spec is not an OpenAPI document with paths")
        reference = normalize_spec(reference_raw, [reference_url])
    else:
        reference_path = BASELINE
        reference = normalize_spec(read_json(BASELINE), template=True)

    report = compare_specs(upstream, reference)
    snapshot = None
    if not args.no_save:
        snapshot = write_snapshot(Path(args.snapshot_dir), info, spec, base)
    result = {
        "desktop_version": version,
        "base_url": base,
        "reference_url": reference_url,
        "reference_path": display_path(reference_path) if reference_path else None,
        "snapshot": snapshot,
        "same": report["same"],
        "report": report,
    }
    if args.json:
        print(json_bytes(result), end="")
    else:
        print(f"Beeper Desktop {version}")
        print(f"Base URL:  {base}")
        print(f"Reference: {reference_url or display_path(reference_path)}")
        if snapshot:
            print(
                "Snapshot:  "
                + ", ".join(display_path(Path(snapshot[key])) for key in ("openapi", "info", "metadata"))
            )
        print()
        print_report(report)
        if not report["same"]:
            print()
            print(
                "Update crates/beeper-api/assets/openapi.json, crates/beeper-api/src/server/routes.rs, "
                "and the affected tests."
            )
    return 0 if report["same"] else 1


def cmd_diff(args: argparse.Namespace) -> int:
    upstream_path = Path(args.spec)
    reference_path = Path(args.reference)
    upstream = normalize_spec(read_json(upstream_path))
    reference = normalize_spec(read_json(reference_path), template=True)
    report = compare_specs(upstream, reference)
    result = {
        "upstream": str(upstream_path),
        "reference": str(reference_path),
        "same": report["same"],
        "report": report,
    }
    if args.json:
        print(json_bytes(result), end="")
    else:
        print(f"Upstream:  {upstream_path}")
        print(f"Reference: {reference_path}")
        print()
        print_report(report)
    return 0 if report["same"] else 1


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    subparsers = parser.add_subparsers(dest="command", required=True)

    check = subparsers.add_parser("check", help="compare the checkout version with Beeper's update feed")
    check.add_argument("--platform", choices=["linux", "macos", "win32"], help="Beeper Desktop platform")
    check.add_argument("--arch", choices=["x86_64", "arm64", "x64"], help="Beeper Desktop architecture")
    check.add_argument("--channel", default="stable", help="update channel (default: stable)")
    check.add_argument("--feed-url", default=DEFAULT_FEED_URL, help=argparse.SUPPRESS)
    check.add_argument("--json", action="store_true", help="print a JSON result")
    check.set_defaults(func=cmd_check)

    sync = subparsers.add_parser("sync", help="fetch and compare the spec of a running Desktop API server")
    sync.add_argument("--base-url", default=DEFAULT_BASE_URL, help=f"Desktop API base URL (default: {DEFAULT_BASE_URL})")
    sync.add_argument("--reference-url", help="compare with this running beeper-rs server instead of the bundled spec")
    sync.add_argument(
        "--snapshot-dir",
        default=str(DEFAULT_SNAPSHOT_DIR),
        help="folder for the captured info and OpenAPI snapshot (default: upstream-spec)",
    )
    sync.add_argument("--no-save", action="store_true", help="do not write the snapshot")
    sync.add_argument("--json", action="store_true", help="print a JSON result")
    sync.set_defaults(func=cmd_sync)

    diff = subparsers.add_parser("diff", help="compare a saved OpenAPI document with the bundled spec")
    diff.add_argument("spec", help="path to the upstream OpenAPI JSON file")
    diff.add_argument("--reference", default=str(BASELINE), help="path to the reference OpenAPI JSON file")
    diff.add_argument("--json", action="store_true", help="print a JSON result")
    diff.set_defaults(func=cmd_diff)
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        return args.func(args)
    except UpstreamError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
