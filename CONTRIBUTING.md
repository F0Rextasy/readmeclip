# Contributing to `readmeclip`

Thank you for your interest in contributing to `readmeclip`.

## Development Setup

Requirements: Rust `1.80+` (`rustup` with `rustfmt` and `clippy`).

```bash
git clone https://github.com/F0Rextasy/readmeclip.git
cd readmeclip
cargo test --all-targets
```

## Quality Gates

Every pull request must pass all of the following checks cleanly:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
```

## Guidelines

- Keep `readmeclip` zero-FFmpeg and lightweight (avoid heavy native dependencies).
- Add regression unit or integration tests for every bug fix or new CLI flag.
- Ensure cross-platform compilation (`src/capture.rs` keeps Win32 code strictly behind `#[cfg(windows)]`).
- Use clear, concise commit messages (`feat:`, `fix:`, `docs:`, `test:`).
