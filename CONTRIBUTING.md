# Contributing to Beam

Thank you for helping improve **Beam**! Fixes, new languages and reports from different computers and networks are welcome.

## Development

```bash
cargo test -p beam-engine
cargo run -p beam-engine -- --open-window
```

`beam-app.py` is the Linux window and `packaging/macos/main.swift` the Mac one. GitHub runs the tests on
Linux, Windows and macOS for every pull request.

## Pull requests

1. Keep `cargo clippy -p beam-engine --all-targets -- -D warnings` clean.
2. Text in `ui/desktop.html` and `ui/mobile.html` exists in English and in Hebrew. Check both directions.
3. Never commit personal network addresses, network names or paths.

By submitting a contribution, you agree that your contribution is licensed under the project's [MIT License](LICENSE).
