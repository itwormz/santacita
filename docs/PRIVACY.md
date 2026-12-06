# Privacy and local data

SantaCita stores profiles, statistics, browser sessions and journals on your computer. It has no usage telemetry and does not automatically upload profiles, logs or captures.

## Data locations and migration

- macOS: `~/Library/Application Support/SantaCita/`.
- Windows installed app: `%LOCALAPPDATA%\SantaCita\`.
- Linux: `$XDG_DATA_HOME/SantaCita/` or `~/.local/share/SantaCita/`.
- Windows portable: `data` beside the program when `portable.flag` is present.
- Development: `CEH_DATA_DIR` can select a separate runtime, preferably under `.local/builds/`.

The first-run importer reads the installed Python application's `Cita Extranjeria Helper` folder and copies supported data into SantaCita's separate folder. The original remains in place. Repeated imports add missing profiles, statistics and achievements and back up changed destination files. Close Python before importing its statistics. Browser profiles, certificates and screenshots are not imported. An arbitrary old portable location is not searched automatically.

Authentication takes place on the official website in the selected installed browser. The application does not save authentication passwords or PINs. App-owned browser profiles retain session data and must be treated as private.

## Diagnostics and reports

Diagnostics are optional and local. Saved HTML, screenshots and browser/site resources may contain document numbers, names, contacts, cookies or session identifiers. Saved pages keep what their fields hold, except passwords. While the search is paused, each new page you open is saved once, with its screenshot (the page is read every 1.5 s, never typed into, clicked or scrolled). During manual control (a booking handed to you) pages are not saved, with one exception: while booking from Telegram, the booking page is saved right after each step the app takes on your request (time selected, CAPTCHA read, code entered, page reloaded). These captures only read the page; they never type, click, scroll or wait on it. Every screenshot also requires a confirmed unlocked console before and after capture. Currently this state is available on macOS; images are skipped on Windows/Linux with `lock_state_unavailable`. Review and redact any diagnostic material before sharing it; prefer a short timeline excerpt when reporting a problem.

Startup reports contain bounded technical error information and code locations, not full applicant profiles. A report of a browser that did not start names the browser (Firefox, Chrome, Brave, Chromium or Edge) and a short fixed reason such as a start timeout. When a search stops because it cannot continue on its own (it waits for a person without an expected reason such as a CAPTCHA, a choice of office or a free date), or fails after it has opened a page, the app saves a report of the same kind, which the **Copy** button of the *Diagnostic report* card in About copies: the app version, system and browser version, the province, the service and the behaviour settings of the profile (sign-in method, fill mode, no-slots mode), the place in the flow where the search stopped, the kinds of the last pages and steps with times, and for the newest pages the names of the recognized page elements and counts. It is collected in memory whether or not diagnostics are on. It never contains the document number, name, phone, e-mail, office, cookies, session ids, page text or typed values. **Copy report** copies to the clipboard and does not submit it. Inspect reports before posting.

The developer window's recording writes, for each new page, its structure and visible text with typed values, profile fields, phones, emails and DNI/NIE blanked, a copy of its HTML with profile fields, phones, emails and DNI/NIE blanked (other values typed into the page stay), and a screenshot that shows the page as it is, your data included; it stays in the data folder until you delete it. "Export as a zip" puts the newest diagnostics timeline and request log, the work log, the newest report (scrubbed as when copied) and the environment (versions, browsers, paths) into a zip in Downloads; the timeline is diagnostics data, so treat the file as private and share it only with someone you trust. The site check opens only the site's start page in a temporary browser profile and deletes it afterwards. A report of a stopped search also names the form field and the check where typing stopped, never what was typed.

Statistics and journals persist across searches. They contain counters, timing, page/action outcomes and recognized public office/appointment offers. The runtime also contains private profile fields and, for manually confirmed bookings, appointment details. Treat the entire data directory and SQLite sidecars as private, not as a public sharing format.

Public achievement images and prepared social posts contain statistics rather than private booking details or profile names. Calendar exports intentionally include appointment time and office/address, excluding the confirmation number. Opening Google Calendar can transmit these event fields to Google. Social actions prepare content and open a service; publication and attaching an image remain manual.

## Notifications

Telegram and webhooks are optional and configured per profile. Events can send the profile display name, province and action message; Telegram office/booking alerts can include recognized public office/address and offered dates/times. Sign-in and stop alerts also name the service, how you sign in, the kind of page where the search stopped, a short fixed reason, the time and the number of checks (never page text). The alert for a page the bot does not recognize (sent with the stopped-search alerts) names the same. Avoid personal details in display names if they should not be shared. Applicant documents, contact fields and passwords are not notification payloads. Booking from Telegram sends the CAPTCHA picture of the booking page and, after ICP confirms the appointment, its number to the linked private chat only, with forwarding and saving disabled; the CAPTCHA code you reply with is used once and not stored.

Tokens and webhook connection settings stay in macOS Keychain, Windows Credential Manager or Linux Secret Service. Profile YAML stores opaque references. A file copy between computers does not transfer vault secrets. Notification credentials are prepared before searching; if the vault is inaccessible, restore access or disable the affected channel. There is no plaintext-secret fallback.

Telegram pairing reads updates to match an expiring random code and requires approval of the recipient. It never deletes an existing bot webhook. Test actions explicitly contact the configured provider. Delivery success means provider acceptance, not that the recipient read the message.

## Updates and HTTPS

Update checks contact GitHub Releases, revealing ordinary network metadata to GitHub, but no applicant profiles. Both exact project repository names are allowed during migration. Downloading and installation require user action.

Packages must match the release checksum and signed Sigstore provenance for the exact repository, build workflow, tag, source commit and filename. Verification runs offline against the trust root embedded in the pinned library, without GitHub credentials or a mutable trust cache. Packages are checked again before installation; failed verification blocks installation.

The browser's HTTPS verification remains enabled. Public intermediate certificate preparation is restricted to the application's browser configuration; the application does not install root certificates into the system store. Chrome, Brave and Edge are started without DNS HTTPS-record lookups, so the browser can download the site's missing intermediate certificate over plain HTTP from the certificate authority, as the certificate names it. This changes no certificate check.

## Repository hygiene

Only source, public resources, licences and synthetic/public verification fixtures belong in Git. Never commit runtime folders, real applicant data, vault values, browser profiles, diagnostic captures or build output. A privacy scan is useful evidence, not proof that no unknown secret exists.
