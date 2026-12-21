# Working on SantaCita

This is the Rust/Tauri/Svelte line for **Toma de huellas / TIE**, **Autorización de regreso** and **Recogida de TIE** on ICP Plus. The Python 0.3.x line lives in the `ceh-python` branch. SantaCita is developed on `dev` and released to `main`; its betas (0.5.0 and above) go through `santacita-beta`. Do not merge or rename branches, publish, tag or push without the user's instruction. The repository is `itwormz/santacita`; the updaters still accept the old `itwormz/extranjeria-cita-helper` name.

Read README.md, CHANGELOG.md and relevant modules before changing behavior.

## Behavior boundaries

- The person selects the slot and reads the CAPTCHA. In Telegram, their reply to the current CAPTCHA prompt authorizes booking that slot; on a calendar page it authorizes a day (any day of the table by default), and the app picks a free time of it. Preserve the user's scroll, input and current page during handoff and pause; do not capture screenshots then, except the read-only booking-page captures right after an action the person asked for from Telegram. After “Confirmar” never navigate away: the person reviews the confirmation page.
- Exactly one valid office can be selected automatically; multiple offices require user choice. Recogida selects only the office set in the profile. Fill applicant data before requesting an appointment.
- Recogida has no sign-in and a daily limit of attempts: spend them by the planned day, enter the applicant's data only when an attempt is due and wait on the office page in between.
- Recognize the actual document before acting. Embedded session-expiry messages take precedence over surrounding forms.
- A dispatched action is not proof of navigation. Never replay an ambiguous POST or discard protective timings in favor of tight retries.
- Browser behavior is tested separately from native window visibility and lock behavior. Do not claim Windows/Linux/macOS native verification from source or headless tests.
- Keep profiles, credentials, browser data and real diagnostics out of Git. Use synthetic profiles in tests and preserve any active booking.

## Code map

| Area | Location |
| --- | --- |
| Flow, recognition, timing, budgets | `crates/ceh-core/` |
| Installed browser discovery, CDP/BiDi, input and page capture | `crates/ceh-browser/` |
| YAML profiles, SQLite, history and Python import | `crates/ceh-store/` |
| Notifications, native vault, exports and verified updates | `crates/ceh-services/` |
| Desktop commands, search controller and view models | `crates/ceh-desktop/` |
| Svelte interface and UI contracts | `desktop-ui/` |
| Interface languages and translations | `assets/locales/` |
| Public resources and contract fixtures | `assets/`, `contracts/fixtures/`, `catalogs/` |
| Examples, rehearsal fixtures and read-only site probes | `crates/ceh-cli/` |
| Native packaging, release metadata and workflows | `packaging/`, `.github/workflows/` |

## Checks and release preparation

Use `rust-toolchain.toml`, Node 26, locked Cargo/npm dependencies. Run checks appropriate to the changed behavior, once per meaningful completed block:

```sh
cargo test --workspace --locked --features ceh-browser/bidi,ceh-desktop/shell
cargo clippy --workspace --all-targets --features ceh-browser/bidi,ceh-desktop/shell --locked -- -D warnings
deslop-please --lang rust
node desktop-ui/scripts/prepare.mjs
node --test desktop-ui/tests/*.test.mjs packaging/tests/*.test.mjs
node packaging/check-docs.mjs
```

`deslop-please` flags sloppy code structure. Fix what it reports from first principles, never by moving code just to hide a finding:

- `module-cycle`, `tangle`: decide which layer of abstraction each module belongs to.
- `field-leak`, `shallow-module`: ask why these fields or functions exist and how they are used; hide them behind a narrow interface, and fix the leaks together rather than one at a time.
- `time-in-test`: wait for what the test actually waits for, or pass the clock in and let the test set it.

Explain a structural fix to the user with a before/after diagram.

Browser/vault live checks are opt-in and require authorization. Never repeat a real booking attempt as a test side effect, and never let a development build press «Confirmar» on the live site. Native packages must be built on their target OS; see docs/BUILD.md.

Work lands on `dev` directly, one problem per commit; every push to `dev` carries a `node packaging/release.mjs dev-bump` commit (`X.Y.Z-dev.N`), and local test builds use that version, never the plain release number. A release is a `release/X.Y.Z` branch with the release commit and a pull request into `main`; after the merge `dev` is fast-forwarded to `main`. Contributor pull requests target `dev`; other pull requests into `main` are infrastructure-only and do not tag. Answer each review comment with its own fix commit or a reason in the thread.

Release version is declared in `.github/release-version` and prepared with `node packaging/release.mjs prepare`. Keep Cargo.toml, all workspace versions in Cargo.lock, frontend package/lock and the versioned CHANGELOG section consistent. Tags are `vX.Y.Z-beta.N` for beta, `vX.Y.Z` for stable. A release PR has final notes and versions before merge. Manual builds do not publish; normal infrastructure PRs do not tag.

CHANGELOG sections, release notes and release PR bodies split each version into `### New` (what a person gets that they did not have) and `### Fixes` (what was wrong and now is not); a major refactoring also gets `### Refactoring` (what was restructured and why, with behavior and formats unchanged), and dependency updates that reach the release get `### Dependencies` (package, old → new version, grouped as Rust, interface build and CI). Other internal work (tests, clippy, docs, tooling, small cleanups) is not listed. Published versions are not rewritten.

Keep the build workflow path `.github/workflows/build.yml`, GitHub-hosted push tag identity, exact package names and strict SHA256/Sigstore policy compatible with Python 0.3.8. Never skip verification on errors or substitute an arbitrary repository/URL.

## UI, data and documentation

Reuse existing components, spacing and theme variables. Texts are written in Russian; translate each one in every `assets/locales/<code>.json` listed in `assets/locales/languages.json`, keyed by the Russian text. Chinese is drawn by a bundled Noto Sans SC subset; a new Chinese character needs `node packaging/cjk-font.mjs <NotoSansSC[wght].ttf>` (source and tools in its header), and the font test names it. Keep all README files consistent and screenshots fictitious. Public booking details enrich the original event without changing its time or recounting it; hidden IDs, CAPTCHA and confirmation numbers are not public statistics.

Preserve original Python data when importing. Native secrets retain compatible references; there is no plaintext fallback. Runtime and preview artifacts belong in ignored `.local/builds/`; preparation notes and audits belong under `.local/`. `tasks.yml` is private UI-managed storage, not a shipped sample.

Review actual candidate files before staging. Do not change Git author identity implicitly, clean up unrelated worktrees, overwrite parallel edits or commit other work. Preserve PolyForm Noncommercial 1.0.0 and third-party licence notices.
