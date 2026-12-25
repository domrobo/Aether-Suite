# Security Policy

## Supported Versions

Only the latest minor release series receives security updates and bug fixes.

| Version | Supported |
| --- | :---: |
| `3.2.x` | ✅ |
| `< 3.2.0` | ❌ |

---

## Security Architecture & Guarantees

Aether Suite runs locally on Windows 11 with **zero telemetry** and **no background analytics**:

- **Verified Self-Updater**: Release payloads downloaded from `github.com/domrobo/Widgets` enforce strict HTTPS-only redirects, `Content-Length` verification, IEEE CRC-32 checks for portable ZIP archives, and full PE section bounds validation before replacing `AetherSuite.exe` (with automatic `.exe.old` rollback if startup fails).
- **Non-Destructive External Config Sync**: Modifications to VS Code (`settings.json`) and Windows Terminal (`settings.json`) parse JSONC safely, create timestamped backups before writing, merge only visual theme keys, and write atomically via `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
- **Network Scope**: Outbound HTTPS requests are strictly limited to user-initiated or explicitly enabled features:
  - GitHub Releases (`github.com` / `api.github.com`) for update checks.
  - Open-Meteo (`api.open-meteo.com`) for local weather in Control Center.
  - LRCLIB (`lrclib.net`) for synced lyrics in Media Widget.

---

## Reporting a Vulnerability

If you discover a security vulnerability (such as arbitrary file overwrite, command injection, privilege escalation, memory unsafety in FFI/Win32 bindings, or updater bypass):

1. **Do not** open a public GitHub issue with exploit details.
2. Report privately via [GitHub Security Advisories](https://github.com/domrobo/Widgets/security/advisories/new).
3. Include:
   - Affected version and Windows 11 build.
   - Minimal reproduction steps or proof-of-concept.
   - Potential impact and suggested mitigation (if known).

We aim to acknowledge reports within **72 hours** and publish a patched release promptly once confirmed.
