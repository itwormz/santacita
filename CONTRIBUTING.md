# Contributing

I welcome bug reports, documentation fixes, translations and focused code changes.
Issues and pull requests are welcome in **English, Spanish or Russian**.

## Report a problem or suggest a change

Use [Discussions](https://github.com/itwormz/santacita/discussions)
for usage questions, early ideas and experiences with the app. See the
[pinned welcome](https://github.com/itwormz/santacita/discussions/1)
for categories and guidance.

Use the [issue forms](https://github.com/itwormz/santacita/issues/new/choose)
for an application bug, a changed website screen or an improvement.
Describe what happened and what was expected. Include the application version and
operating system; for website problems, include the province and selected service.
Share additional technical details only if available. There is no need to repeat a live search or
risk an open appointment to reproduce a problem.

For a startup failure or a search that stopped because it could not continue, the
*Diagnostic report* card in About (**Copy**) provides technical information.
Review it before posting. Screenshots and timeline excerpts are
optional. Do not publish NIE, DNI or passport numbers, names, phone/email,
appointment confirmation numbers, credentials, cookies, certificates, browser
profiles or raw page captures.
See [privacy notes](docs/PRIVACY.md). Report vulnerabilities through
[the security policy](SECURITY.md), rather than a public bug report.

This is an independent project maintained in my spare time. I cannot promise a
response time, a fix or an appointment.

## Scope

The supported procedures are **Toma de huellas / TIE**, **Autorización de regreso**
and **Recogida de TIE** on the official ICP Plus site. Select the service in each
profile. Fingerprinting uses NIE and citizenship; Regreso supports NIE, DNI or
passport; Recogida needs the office that holds the card. Other procedures are
outside the supported scope. The person chooses the date and time and reads the
CAPTCHA; in Telegram, their reply to the current CAPTCHA confirms that slot.
Changes must preserve user control of manual screens and existing request pauses.
Bulk appointment capture, resale, CAPTCHA solving and aggressive polling are
outside this project's scope.

## Pull requests

1. **Open an issue first** that describes the change, so its scope can be agreed
   before any code is written. Typos and small documentation fixes can go straight
   to a pull request; a translation or a new language needs an issue too.
2. **Target the `dev` branch.** `main` only receives release pull requests
   (`release/X.Y.Z`); a pull request against another branch will be retargeted.
3. **Keep one problem per commit.** Start the subject with `feat`, `fix`, `docs`,
   `refactor`, `test` or `chore`, and say in the body why the change is needed,
   not only what it does.
4. **Leave versions and CHANGELOG.md alone.** The maintainer bumps versions and
   writes the release notes; describe in the pull request what changes for the
   person using the app. Contributors are credited in the notes.
5. **Add or update tests** for changed behaviour, with fictitious profiles and
   synthetic pages. Screenshots must show fictitious data.
6. **Update the documentation** the change touches: every README stays
   consistent, so a change of behaviour is described in all of them.
7. **Answer the review.** The maintainer reviews pull requests into `dev`, and
   CodeRabbit reviews the release pull request that carries them into `main`; fix
   each comment in its own commit or reply why it does not apply. The first
   workflow run of a new contributor waits for the maintainer's approval.

## Texts and languages

Interface and notification texts are written in Russian. Translate each new or
changed text in every `assets/locales/<code>.json` listed in
`assets/locales/languages.json`, keyed by the Russian text and keeping its
placeholders (`{count}`, `{date}`, …); the tests reject a missing text or a
changed placeholder. Chinese is drawn by a bundled Noto Sans SC subset: a new
Chinese character needs `node packaging/cjk-font.mjs <NotoSansSC[wght].ttf>`.

A new language is an entry in `assets/locales/languages.json`, its catalog
`assets/locales/<code>.json` registered in `desktop-ui/src/i18n.ts` and
`crates/ceh-core/src/text/i18n.rs` (a test keeps both lists equal to the registry),
a `README.<code>.md` linked from the other READMEs and `packaging/check-docs.mjs`,
and a font if Plex lacks its script.

## Development and checks

SantaCita development happens on `dev`; releases are merged into `main`, and Python maintenance stays on `ceh-python`. Use the pinned Rust toolchain and Node.js 26. These are the checks CI runs:

```sh
cargo test --workspace --locked --features ceh-browser/bidi,ceh-desktop/shell
cargo clippy --workspace --all-targets --features ceh-browser/bidi,ceh-desktop/shell --locked -- -D warnings
node desktop-ui/scripts/prepare.mjs
node --test desktop-ui/tests/*.test.mjs packaging/tests/*.test.mjs
node packaging/check-docs.mjs
```

[Build instructions](docs/BUILD.md) cover optimized native packages and isolated development data. Do not publish packages, move release tags or claim native platforms were verified by source tests alone.

Use fictitious profiles and synthetic browser pages. Do not run tests against the live appointment service or disrupt an open booking. Keep user-controlled manual steps and protective timings intact.

State in the pull request the resulting behaviour, the checks run and the platforms actually tested. Never commit runtime data, credentials, captures or generated builds. Review the actual candidate list before staging.

## Licence and conduct

Contributions must be compatible with [PolyForm Noncommercial 1.0.0](LICENSE).
Preserve third-party licence notices. Submitting a contribution does not require
transferring copyright to me.

Follow the [code of conduct](CODE_OF_CONDUCT.md) when participating.
