# Upstream Desktop API snapshots

`scripts/sync-desktop-spec.sh` writes the files in this folder after it reads `/v1/info` and `/v1/spec` from a running Beeper Desktop server.

- `openapi.json`: the OpenAPI document that the running app served. Its base URL is the local server address.
- `info.json`: the response of `/v1/info`, including the Desktop version.
- `metadata.json`: the capture time, app version, API version, counts, and SHA-256 hash.

The bundled template is `crates/beeper-api/assets/openapi.json`. Its base URL fields are empty placeholders. Do not copy a raw snapshot over the template without restoring those placeholders. Use the difference report to update the route table, schemas, handlers, and tests.
