# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.2.x` | Yes |
| `< 0.2.0` | No (upgrade to `0.2.0`) |

## Privacy & Input Capture Model

`readmeclip record` and `readmeclip shoot` are designed to avoid accidental credential capture:

- Input sampling is strictly gated to `GetForegroundWindow() == target_hwnd` (events outside the target window are never recorded).
- By default, only cursor coordinates, left clicks, navigation/function keys (`Enter`, `Esc`, `Tab`, `Backspace`, `F1`-`F12`, arrows), and modifier shortcuts (`Ctrl/Alt/Win + key`) are recorded.
- Raw alphanumeric typing is **disabled by default** and requires explicit `--record-typing` opt-in.
- `events.json` loading caps file size at `16 MB` and keystroke labels at `64` characters with control characters stripped.

## Reporting a Vulnerability

Please do not open public GitHub issues for security vulnerabilities. Report them privately via GitHub Security Advisories at:

https://github.com/F0Rextasy/readmeclip/security/advisories/new

Include a minimal reproduction, affected version, and OS details. You can expect an initial response within 72 hours.
