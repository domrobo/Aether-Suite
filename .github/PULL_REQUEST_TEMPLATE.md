## Summary

<!-- Describe what this pull request changes and why. -->

## Related Issue

<!-- Fixes #... -->

## Type of Change

- [ ] Bug fix (non-breaking change fixing an issue)
- [ ] New feature (non-breaking change adding functionality)
- [ ] Performance or memory optimization
- [ ] Documentation / CI / Refactor

## Engineering Checklist

- [ ] `cargo check --all-targets` passes with **0 warnings**
- [ ] `cargo test --lib` passes locally (offline)
- [ ] No blocking I/O, network calls, or modal loops inside `WndProc` / `with_app`
- [ ] No new external dependencies added to `Cargo.toml` (or justified above)
- [ ] Updated `src/i18n/translations.tsv` for all 30 languages if UI text changed
- [ ] Updated `README.md` / `docs/ARCHITECTURE.md` / `CHANGELOG.md` if applicable
