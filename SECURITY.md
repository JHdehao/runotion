# Security Policy

## Supported Versions

Security fixes are applied to the latest published release and the `main` branch.

| Version | Supported |
| :--- | :--- |
| `main` / `v0.1.1` | Yes |
| `< 0.1.1` | No |

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues or discussions.

Use **GitHub Private Vulnerability Reporting** (Security Advisories):
- https://github.com/JHdehao/runotion/security/advisories/new

Please include:
- Affected version, commit SHA, and platform (macOS / Linux / Windows / iOS / Android).
- A clear description of the issue and minimal reproduction steps.
- Potential impact (e.g. secret exposure, MCP authorization bypass, sync server DoS, path traversal).

You can expect an initial acknowledgment within 72 hours. Once verified, we will coordinate a fix and credit you in the release notes unless you prefer to remain anonymous.

## Security Model & Hardening Notes

- **Local-first storage**: All pages, blocks, databases, and AI threads live locally in a single SQLite WAL database on your device. No data leaves your machine unless you explicitly configure an LLM endpoint or sync server.
- **Credentials & OS keychain**: Provider API keys are stored via the platform keychain (macOS Keychain, Linux Secret Service, Windows DPAPI) rather than plain text config files.
- **Local MCP boundary**: The built-in MCP server binds to `127.0.0.1:8789` by default. Avoid exposing it directly to untrusted networks; disable it with `RUNOTION_MCP_DISABLED=1` when not needed.
- **Self-hosted sync (`runotion-syncd`)**: Always run `runotion-syncd` with a strong `RUNOTION_SYNC_TOKEN` and place it behind TLS / a private mesh (such as Tailscale or WireGuard) when reachable beyond localhost.
- **Memory safety**: The workspace enforces `unsafe_code = "forbid"` and denies `unwrap`, `expect`, `todo`, `unimplemented`, and `panic` via Clippy across non-test code.
