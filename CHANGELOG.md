# Changelog

## Unreleased

## 0.4.24

### New

- A Telegram bot saved without a recipient says that messages have nowhere to go and offers to add one. Saving is not blocked.
- When the search cannot start, the work screen says why and has a button that creates or opens the profile.
- In a low window the work screen is set closer, so the journal stays in sight.
- Menus and the profile list work from the keyboard, and a closed dialog returns the focus to where it was.

### Fixes

- Escape no longer drops unsaved changes of a profile, webhook parameters or booking details without asking.
- A rejected timing or limit is outlined and the profile editor opens at it; the reason a profile was not saved stays visible on a long tab.
- Warnings, errors and captions are readable in both the light and the dark theme.
- The journal menu closes on a click outside and stays inside the window; an open list closes when its field scrolls away.
- The next step is shown in full in a small window, and a long chosen value is shown in full in its tooltip.
- Timing units follow the interface language.
- About names Recogida de TIE among the supported procedures.
- Main buttons have one colour, neighbouring buttons one height, and misplaced help marks, journal times and the profile choice of the statistics are aligned.

### Dependencies

- Rust: zbus 5.19.1 → 5.19.3, zvariant 5.15.1 → 5.15.3 (RUSTSEC-2026-0740, RUSTSEC-2026-0741, RUSTSEC-2026-0752).

## 0.4.23

### New

- Recogida de TIE now covers 50 provinces with 176 offices instead of 10 provinces with 82, Asturias with its four offices among them (#164). The list has every office where the site offers this service; no office in Ceuta or Teruel does.

### Fixes

- Provinces in a Recogida de TIE profile are listed in the same order as in other profiles.

### Dependencies

- Rust: zbus 5.19.0 → 5.19.1 (RUSTSEC-2026-0724).

## 0.4.22

### Dependencies

- Rust: tokio 1.54.2 → 1.55.0, zip 9.9.0 → 9.10.1, uuid 1.29.3 → 1.30.0, libc 0.2.191 → 0.2.192.
- Interface build: svelte 5.61.1 → 5.63.0, @sveltejs/vite-plugin-svelte 7.3.3 → 7.4.0, svelte-check 4.8.1 → 4.8.2, vite 8.4.4 → 8.4.5.

## 0.4.21

### Fixes

- After the certificate is chosen at sign-in, a page of the appointment site that never finishes loading no longer leaves the search in "Action required" for hours: the alarm stops and the browser is restarted after the usual page timeout.

### Dependencies

- Rust: tokio 1.54.1 → 1.54.2, rusqlite 0.43.0 → 0.44.0, httpdate 1.0.3 → 1.0.4.
- Interface build: vite 8.4.2 → 8.4.4, svelte 5.60.2 → 5.61.1, svelte-check 4.7.9 → 4.8.1, @tauri-apps/cli 2.13.0 → 2.13.1, @types/node 26.6.11 → 26.6.12.
- CI: github/codeql-action 4.39.6 → 4.39.7.

## 0.4.20

### Fixes

- A cita taken from Telegram is booked in provinces whose site lives under another folder, such as Madrid's `/icpplustiem/`: the typed CAPTCHA was left unsent there and the booking number after «Confirmar» was not read.
- A booking from Telegram no longer stops on small markup changes of the site that do not change which cita is booked.
- After a cita is handed over to you, the alarm stops at your first click, key or scroll on the page; it used to repeat until the search ended.
- When the time choice in Telegram closes, the message says why (the time to choose ran out, or the booking page is no longer open) instead of ending at an empty "Available time".
- The browser is no longer restarted while the search waits in a hidden or minimized window, and a Firefox that relaunched itself to update no longer blocks the start.
- A copied report says why the connection to the browser broke and which command was the last one.

## 0.4.19

### New

- A copied report says what paused a search: the kind of input and element, never what was typed.

### Fixes

- Reloading the page (F5, ⌘R), arrow keys, a click on blank page or its scrollbar and events the site makes itself no longer pause the search while it waits; only typing and clicks on fields, buttons and links do.
- A pause says why: the journal names input in the browser and asks to press Resume, and a paused search says so instead of "No action needed".
- Pausing an already paused search no longer adds a second journal row.
- A search started from Telegram is in the copied report.

## 0.4.18

### New

- When the booking page shows a calendar, the CAPTCHA goes to Telegram at once with the days that have free citas, “Any day” chosen by default. Your code books a cita on the chosen day: SantaCita presses the day, picks one of its free times (not the very first ones, which other bookers take first) and reserves it, each step in its own message. If the day has no free times left, it says so, removes that day and keeps your code for the next day you choose. The clicks of this booking are quicker, while the cursor still moves like a person's.

## 0.4.17

### New

- Simplified Chinese interface, notifications and README (contributed by luoningshuai666-art).

### Fixes

- The first run opens in the system language, or in English when the app is not translated into it; it always opened in Russian.
- Chinese text on the achievement card wraps between characters and is drawn with a bundled font, so it no longer depends on a system Chinese font.
- Two reasons a search stops, the browser or tab being unavailable and the site certificate failing verification, reached Telegram in Russian whatever the language; they are now translated.

### Refactoring

- Translations live in one file per language with a single list of languages; the window, notifications and exports read the same texts.

## 0.4.16

### New

- Recogida de TIE: the app can now book the collection of a ready card. Choose the procedure and the office that holds your card in the profile; no certificate or Cl@ve is needed. The app picks exactly that office on the site and never “Cualquier oficina” or another one; if the office is missing from the page or does not offer the service, the search stops and says so.
- A Recogida search spends its ten daily attempts by plan: the first when you start (within working hours, 08:00–20:00 by default), the rest spread over the day, and two after each key moment you add, 30 s and 2:30 after it. Between attempts it waits on the office page and enters your data only when the attempt is due. “Try now” starts a pass at once.
- The search screen, the work journal and the Telegram /status show the last lot handed out at your office.

### Fixes

- While the search was waiting on a page, the app kept moving its cursor there even when you typed or clicked on the page yourself, which can look like a bot to the site. Now typing or clicking on the waited page pauses the search, and scrolling only stops the app's cursor for a minute.
- On macOS, Firefox started while the app was in the background could stay behind other windows, and every later step then failed with “navigate Unavailable”. The app now goes on without bringing the window forward.
- Replaced the unmaintained date libraries chrono and chrono-tz with jiff (security advisories RUSTSEC-2026-0543 and RUSTSEC-2026-0555). Saved history, statistics, profiles and calendar exports keep exactly the same format.

### Refactoring

- Time handling has one home: `ceh_core::time` holds moments, dates, zones and their arithmetic, and the new `ceh_core::wire` is the only place that writes and reads them as text. Before, every crate chose the stored timestamp form on its own: the same rule existed in six places, the parse with legacy fallbacks in three. The formats themselves are unchanged and stay pinned by the compatibility tests.
- Dates and times are built from parts (`date()`, `time()`, `add_days`) instead of a copy of every chrono accessor, and a zone answers one question for a local time: one moment, two moments (clock moved back) or none (clock moved forward). The calendar export no longer searches minute by minute for the offset before a clock change.
- Simplified the booking page checks, browser profile locks, the session recorder and the Telegram status details without changing what they do.

## 0.4.15

### New

- The Telegram status (/menu) now shows that the search is really working: the browser and how long it has run, the number of checks, how long ago the last action was, the current page and when the next check comes, and how many attempts are left today. A search stopped by an error says why.
- The stages of a booking answered in Telegram go into the report even with diagnostics off. If the app could not press a button, the report names the check that stopped it.

### Fixes

- “Copy report” in About copied the last saved report, which could be days old and come from another version or browser. The report is now built when you copy it: the app version, what the search is doing, recent app events (start, profile saved with the names of the changed settings, search started or refused, how each search ended) and the steps of the latest search. It keeps no data you entered.
- With diagnostics on, a long session that had used up its 512 page files no longer skips the booking and CAPTCHA pages that come after.
- After a CAPTCHA reply in Telegram, the booking no longer stops quietly when the page differs slightly from the expected one. The app now:
  - leaves checking the code to the site;
  - finds “Siguiente” by its id or its text;
  - checks the radio button it ticked itself rather than its label text;
  - accepts the reserve dialog and the review page with small differences in wording.
- If the app still cannot press a button after typing the code, it says in Telegram after a few seconds which button to press in the browser, instead of sending a general error a minute later.
- A browser profile is no longer reported as busy because another program now uses the process number the browser left behind. This could make the first start of a newly chosen browser fail.
- A start refused because the profile is busy now also saves a report.
- Updated dependencies: serde_json (security fixes RUSTSEC-2026-0649 and RUSTSEC-2026-0650), actions/setup-node.

## 0.4.14

### Fixes

- After the page changed while the search was preparing an action, every later “no appointments” check showed “Participation needed” with no alert or notification. The search now just reads the page again.
- In a hidden browser window, the search no longer tries to close the cookie banner once cookies have been accepted. The site could leave the closed banner on the page, and each reload tried a click the hidden window refused.
- The bell for the browser's certificate window now rings two seconds after the sign-in click instead of five, so a quickly chosen certificate no longer goes without an alert.

## 0.4.13

### New

- While a search runs, the computer no longer goes to sleep on its own: asleep, the browser and the search stop. The screen still turns off and locks as usual; closing a laptop's lid still puts it to sleep, and so does choosing Sleep on macOS and Windows. On Linux (`systemd-inhibit`), Sleep is refused while the search runs: choose it again once the search has stopped. Turn it off with “Keep the computer awake” in Settings.
- When the page stops answering the search for a minute, SantaCita sounds the alert and sends Telegram a message. This usually means a browser window is waiting for you, such as a certificate choice, a sign-in or a message from the site. Once the page answers again, the search continues by itself.
- With diagnostics on, pages you open while the search is paused are saved too, once each. On macOS, with the screen unlocked, a screenshot is saved as well. The page is only read, never typed into, clicked or scrolled. A booking handed over to you is left alone.
- The developer window's track recording keeps each page's HTML (and, on macOS with the screen unlocked, a screenshot), with profile data blanked in the text and the HTML.
- The developer window opens the latest session's diagnostics and the latest recording, says what each holds, and exports one zip for the developer. The environment goes into that zip.

### Fixes

- The Dock icon is set again if the system refused the change while the Mac was locked or asleep. Previously it could stay yellow for the rest of the search.
- Unlocking the Mac no longer logs “Connection to the search lost”: the window's own pause is not a lost connection.
- Updated dependencies: yaml-rust2, zip, sha2, apple-native-keyring-store, vite, svelte, svelte-check, @tauri-apps/cli, @types/node.

## 0.4.12

### New

- Book an appointment from Telegram. When the search finds free times, a linked private chat shows them as buttons: up to nine times per date, plus how many more there are; tap the date to see all its times. After you pick a time, SantaCita sends the CAPTCHA picture. Reply with its code, and SantaCita fills in the booking page, ticks the required boxes, presses “Confirmar” and sends you the appointment number (“Nº de Justificante de cita”) from the confirmation page. Clicks, scrolling and typing on these pages move like a person's. The page stays open in the browser, so you can check and save it yourself.
- If the CAPTCHA code was wrong, SantaCita answers the site's notice, picks the same time again if it is still offered and sends the new CAPTCHA. If that time is gone, it sends the times that are left.
- Decline the appointment with the button under the CAPTCHA picture. After an expired or unavailable booking page, a button restarts the search.
- Choose an office from Telegram when several are available. SantaCita accepts the first valid reply from a linked private chat and updates the message with the chosen office.
- Use `/menu` in a linked private Telegram chat to check a profile’s status and start, pause, resume, stop or restart its search. You can also receive a menu button when the search starts. Menu buttons expire after five minutes.
- The Telegram chat starts with the SantaCita picture and a short list of what the bot sends and when.
- Open Cl@ve Móvil from the sign-in button in a linked private Telegram chat. If the app opens without the sign-in request, tap the button again.
- Choose how the search continues when the “No appointments” notice clears on the applicant form. Refreshing the form uses a five-second delay by default. Choose separately what to do when a submitted request returns no appointments.
- Set the scroll speed in the profile timings (“Scrolling”). Scrolling is about three times faster by default.
- With diagnostics on, each saved moment includes the whole page, with what its fields hold, and a screenshot; booking pages are included. Passwords are never saved. Pages are only read when the app acts, so typing on the page is never held up.

### Fixes

- Chrome, Brave and Edge click much faster: a click no longer waits for the browser to answer each cursor move, which took 4–6 seconds on busy pages.
- “Aceptar” on the applicant form is clicked after a scroll even if a clock on the page ticked or the page header changed.
- A form click that the browser refused before making it is tried again at once, instead of the search waiting on the page.
- “Repeat the request” works in every browser: after a confirmed “No appointments” answer the app resends the same request, as F5 does. Each repeat uses an attempt.
- Large calendars can contribute up to 256 visible free times to Telegram alerts. Previously, the browser collected at most 32 labels and the parser kept at most eight times.
- The default base budget is now 10 appointment checks per day. Existing profile budgets stay as saved.
- Work history: the Work tab stays responsive with long journals and shows the latest 250 entries. Nothing is lost: older entries are kept in compressed segments, and the last-session export includes the full journal and the diagnostic segments of long runs.
- Work history: grouped “No appointments” rows are labelled as journal entries, and the Today and All totals count only real appointment checks.
- The Work tab shows why a search stopped when its browser or tab disappears. It also distinguishes a lost connection to the app from a background search that has stopped responding.
- After browser events are missed during pause or manual control, the app explains why the search cannot safely resume.
- Notifications about a stopped search are saved before delivery. Pending messages survive an app restart, and an uncertain delivery is recorded without sending a duplicate.
- Chromium browsers keep JavaScript confirmation dialogs open during manual control or pause.

### Refactoring

- Split browser integration into modules for installed browsers and their profiles, page observation, browser actions, and the BiDi and CDP transports.
- Grouped search flow, attempt budgets and activity tracking in the core. Split desktop search, notifications, diagnostics and window handling into separate modules, and reorganized profile and statistics storage.
- Separated storing saved notifications from sending them: the outbox keeps and hands out pending messages, and delivery sends them outside the HTTP transport.

## 0.4.11

### New

- "Change browser on a block" option in ban protection, on by default: if the site blocks again after the profile was cleared, the next session runs in another installed browser; if that is blocked too, the search goes back to the profile's browser and waits the block delay.
- The block pauses are now one "Delay on a block" value, 610 s by default; the first block no longer waits.

### Fixes

- Fix Chrome, Brave and Edge on a slow computer stopping the search with "the browser did not confirm the click", for example on "Sign in with Cl@ve": a click no longer has to finish within five seconds, and a click that was cut off before the button went down is tried again.
- Error messages that apply to every browser no longer name Firefox.
- The search no longer stops when the browser does not complete an action or a page read (for example "the browser did not confirm the click"): like the Python version, it reads the page again and goes on, or starts a new pass from the start page; when the browser stops answering, it opens a new browser with the same profile. A failure that comes back more than three times in 15 minutes still stops the search.

## 0.4.10

### New

- A developer window: three clicks on the small wrench in the corner of the About window. It records the pages a search passes through for adding new services later (their structure and the path between them, never what was typed), shows what the bot is doing right now, opens the app's folders, exports the last session as a zip into Downloads, shows the installed browsers and checks whether the site's start page opens in a browser.

### Fixes

- Fix a search that stopped on the applicant or contact form and waited for a person: the NIE field is now typed although scrolling to it changes the site's header, and the repeated email is typed to the end although the site shows a hint while the two addresses differ. A form entry that is cut off is tried twice more before the person is called.
- Fix Chrome, Brave and Edge sometimes opening the site on "Privacy error" at the start: the browser could not download the site's missing intermediate certificate and the search waited without moving on. The download now works every time, and if the browser still cannot verify the site's certificate, the app starts a new browser with the same profile; after three times in a row the search stops and says so.
- Problem reports now include the pages of every province, including Madrid: the diagnostics read any page of the site, not only two of its sections.

## 0.4.9

### New

- When the browser does not start, the report now says at which step it failed and carries the exit status, the browser version, the time it took and the last lines the browser wrote, so a failure like "browser unavailable" on Windows can be understood from it.

### Fixes

- A problem report no longer keeps the name of a Windows or Linux account folder, nor values after `token=`, `secret=`, `api_key=` or `Bearer`.
- Statistics no longer show an error when a search writes to the file at the same moment; they wait up to two seconds, and a damaged old row no longer breaks the statistics of today.
- An update check gives up on a server that does not answer after a minute, not after an hour.
- A search the system could not start is no longer shown as running.
- The window and the notifications use the same text for the same phrase (English and Spanish).
- The statistics panel and the search history ask for their data once when opened.
- Two switches meant for development previews no longer work in release builds.

## 0.4.8

- Stop the window from asking for the same statistics again while the previous answer is still being computed; this removes the high CPU load in a long search.
- Store active time as one row per hour of work instead of one per few seconds, so the statistics file no longer grows fast in a search that runs for days; the old rows are merged when the app starts.
- Shrink a statistics file that the merge leaves mostly empty, and trim its journal, in the background at launch (the first start on a large file can take up to a minute).
- Rewrite the README: what the program is, how the bot works, features, installation and limits by system.
- Update a library of the window (`cookie`, RUSTSEC-2026-0594) because an error was found in it. SantaCita is not expected to be affected by it.

## 0.4.7

- Update the libraries because an error was found in one of them (`url`, RUSTSEC-2026-0592). SantaCita is not expected to be affected by it; the update is made so that the dependency check passes and the release carries the fixed version. The interface libraries (`wry`, `tao`, `rfd`, `num-bigint`) are updated at the same time, with no behaviour changes expected.

## 0.4.6

- Stop macOS from showing "SantaCita was prevented from modifying apps on your Mac" when a browser starts. macOS counted SantaCita as responsible for everything the browser it had started did, including its accesses to its own application files, and refused them from time to time. The browser is now started so that it answers for itself.
- Import the site's intermediate certificate into the Firefox profile in a short helper process instead of inside the app. Firefox's own libraries (they bring their own memory allocator) are no longer loaded into SantaCita. Nothing changes for Chrome, Brave, Edge and Chromium, which do not need this step.
- Open the browser window of every session at its own size and place instead of always the same: a window that never changes is one more thing a session can be recognized by. Some sessions fill the free area of the screen, the others take 70–97 % of its width and 72–97 % of its height and are never smaller than 1024 × 700.
- Explain in the README why a digital certificate or Cl@ve is needed (getting a cita without one is practically impossible) and how the bot works: the site allows 5 requests per NIE a day, so the bot signs in and waits on the data page without entering anything, repeats the whole path when "no appointments" goes away, and enters your data only when the message does not come back.

## 0.4.5

- Fix the crash when you press *Browser* on macOS 13 and older: bringing the browser window forward used calls that exist only on macOS 14, and the app closed. The app now checks that the system has them, and an error in a system call no longer ends the app.
- Fix a search that stopped working when the site's error page went away while the app was about to click its recovery button: the click is dropped and the page is read again.
- Make typing faster: a field takes at most 70 % longer than the profile's typing delay, where the human-like rhythm had made it several times slower.
- Say more in the Telegram messages. A sign-in message names the way you sign in (certificate, Cl@ve Móvil, Cl@ve Permanente) and what to do; a stop message names the service, the time, the number of checks, the kind of page where the search stopped and the reason. A page the bot does not recognize is announced after a minute with what to do, and the bot goes on by itself when it recognizes the page; it is sent to the channels that have a stopped search enabled. Office and booking messages are unchanged.
- Keep the place of a panic for the next start: if the app ever panics, the *Diagnostic report* names the code location (never a message) after the next start.
- Handle a site that does not open. The browser's own error page (no connection, name not found, timeout) is recognized in Firefox and Chrome and shown as "Site unavailable"; the search no longer ends with "could not open the site" but tries again after one fixed pause, 5 minutes by default (1–30 minutes in a profile's timings, "Site does not open"). A page that did not load in time waits the same pause.
- Shorten the waits between pages. A start wait now ends as soon as the site has finished its own checks instead of after the full time, the explicit reload after the first start wait is gone, the pause for reading a page is shorter, and the cookie banner is accepted without that pause. The first click comes after about 10 s instead of about 27 s.
- Make every control answer at once. Start, pause, resume, stop and "continue search" show "Starting…", "Pausing…", "Resuming…" or "Stopping…" immediately; a double click on *Start* no longer pauses the search it started; the menu button next to *Browser* opens at the first click, also while a browser is starting.
- Build with Rust 1.100 and update the bundled libraries (Tauri, zip, zeroize, uuid, yaml-rust2, the interface packages). No behaviour changes are expected from the update.

## 0.4.4

- Fix the search after you close the browser: closing the window, even on the first page, now ends the search as a stop, without the "search stopped with an error" message and an error report, and the window no longer keeps showing the page that was closed. Firefox on Windows needs a few seconds to quit, so the stop can take up to about 20 seconds.
- Name the browser and the reason in the report of a browser that did not start: the *Diagnostic report* now says which browser (Firefox, Chrome, Brave, Chromium or Edge) failed and why, for example a start timeout, instead of always naming Firefox.
- Update the bundled libraries (rusqlite 0.43, base64 0.23, libloading 0.9, x11rb 0.14, uuid 1.29.2) and the CI actions. No behaviour changes are expected.

## 0.4.3

- Add a stop report. When a search stops because it cannot continue on its own, or fails after a page has opened, SantaCita saves a short report. Open About and press Copy on the "Diagnostic report" card to copy it for a bug report. It holds the app and browser versions, the province and service of the profile, the sign-in and no-slots settings, the place where the search stopped and the latest steps; it never holds the document number, name, phone, e-mail, office, cookies or page text.
- Correct the hint in Settings: the timeline file is written only while "Diagnostics recording" is on; the report you can copy is always collected.
- Build the application with Node 26 and TypeScript 6. No behaviour changes are expected.
- Fix a search that stopped on the first page and waited for a person: the site's cookie banner is now clicked where it is, without scrolling the page under it (#70).
- Fix the first start with Firefox on Windows: the site's missing intermediate certificate was added on macOS only, so the site opened on "Warning: Security Risk"; Firefox's terms-of-use dialog no longer covers the first page.
- Fix the first start with Firefox on Linux in the same way: the site's intermediate certificate is now added to the profile there too (Mozilla's build and distribution packages such as Debian, Kali and Arch).
- Show the error message readably in the light theme; after an error the timeline shows the step as failed instead of stopped by the user.

## 0.4.2 — Update block and library refresh

- Show the update buttons in About in one row of equal-width buttons under the text; the download button is now labelled "Download".
- Update the bundled libraries: the window's web view (wry 0.57.2), the built-in SQLite database (rusqlite 0.42), ZIP and compression handling (zip 9.4, flate2 1.1.11) and the SHA-256 hashing used to verify update packages (sha2 0.11). No behaviour changes are expected.

## 0.4.1 — Chrome input fix

- Fix a regression in 0.4.0 that stopped searches in Chrome and other Chromium-based browsers at the province step and asked for your participation immediately. The check that the clicked element is unchanged after scrolling compared browser handles that Chromium renews on every read; it now compares the elements themselves. Firefox was not affected.
- Fix the update block in About: its buttons no longer cover the "new version available" text when the window is narrow or the labels are long.

## 0.4.0 — First stable SantaCita

- Introduce SantaCita, a new desktop application built with Rust, Tauri and Svelte for Toma de huellas / TIE and Autorización de regreso searches. It replaces the Python application as the main line; supported on macOS (Apple Silicon and Intel), Windows 10/11 x64 and Linux x64.
- Use an installed Chrome, Brave, Edge (Windows), Chromium or Firefox in a separate browser profile; a browser is not bundled. New profiles start with the first Chromium-based browser found and fall back to Firefox. Linux snap versions of Firefox and Chromium are not supported.
- Control Firefox through its own remote-control mode, so the page no longer sees an automation marker (Firefox 155 or newer); older versions use a compatible fallback. Chrome-based browsers keep a native, unmasked setup.
- Make input behave like a person at the keyboard and mouse: clicks land inside the element from the last cursor position, move at a natural pace and hold for varying times; pages are scrolled with the mouse wheel; typing has its own rhythm per key; the app pauses to read a new page and moves the cursor slightly while it waits. Page reads run in an isolated context that the website cannot observe.
- Import profiles, statistics, achievements and journals from the installed Python application, repeatedly and without replacing your current data. The original data stays untouched; notification credentials stay in the system vault.
- Keep appointment dates, times, CAPTCHA and final confirmation manual. Continue to use per-profile search settings, protective pauses, persistent statistics and Telegram/webhook notifications. The separate `cod. oper` pauses and the minimum pause between attempts are no longer applied.
- Apply timing and ban-protection changes throughout the current search, including new browser sessions. Use the configured click-retry, result-wait and restart delays, retry only actions proven not to have been sent, and never replay uncertain submissions. Preserve attempt budgets and restriction history across imports and days.
- Redesign the journal: one row per step with short texts, passes separated and repeated waiting collapsed, selectable rows, resizable columns, and long office lists that wrap over several lines instead of one hidden line. Correct an existing booking from Statistics without creating another achievement; Enter in a profile field keeps editing.
- Show the owned browser window on macOS, Windows and Linux (X11/XWayland); if the desktop cannot activate it, the app explains how to continue manually. Check console availability before saving a diagnostic image.
- Fix the Windows build that opened an extra console window. Save a Telegram bot token before adding recipients, explain a missing recipient without blocking the profile, and make manual Chat ID entry a visible button.
- Run a single copy per data folder: starting SantaCita again shows the open window instead of a second instance.
- Offer stable and optional beta updates, verifying checksums and Sigstore build provenance before installation. On Linux the update replaces the AppImage you started from; Windows portable updates preserve the adjacent data folder. Beta releases of later versions (0.5.0 and above) stay opt-in.
- Provide optimized packages: macOS DMG, Windows MSI (installs the WebView2 runtime when it is missing) and portable ZIP, and Linux AppImage. Packages are not signed with a paid developer certificate.
- Document Linux requirements: FUSE 3 (`fuse3`) or `--appimage-extract-and-run` for the AppImage, and a non-snap browser.

## 0.4.0-beta.2 — Search recovery and reliable migration

- Apply timing and ban-protection changes throughout the current search, including new browser sessions. Updating an active recovery pause no longer leaves the search waiting indefinitely.
- Use the configured click-retry, result-wait and restart delays. Retry only actions proven not to have been sent; uncertain submissions are never replayed. Refresh intervals and recovery jitter are sampled for each new wait, and sound reminders follow the profile interval.
- Preserve imported attempt budgets when SantaCita already has data. Restriction history survives a change of day without reviving recovered episodes. Repeated statistics imports retain `cod. oper` evidence, update existing episodes without duplicating them, and allow an interrupted first import to resume.
- Correct an existing booking from Statistics without creating another achievement. Enter in a profile field keeps editing; saving remains an explicit action. The Work screen shows today's checks across runs, and Telegram recipient links display their actual lifetime.
- Show the owned Chrome, Chromium, Brave or Firefox window on macOS, restore the owned browser window on Windows, and request activation under X11/XWayland on Linux. If the desktop cannot activate the window, the app explains how to continue manually.
- Check console availability before requesting a diagnostic image and again before saving it. An unavailable lock state is reported separately from a confirmed screen lock; Windows/Linux images remain disabled until that state can be verified.

## 0.4.0-beta.1 — First SantaCita beta

- Introduce SantaCita, a new desktop application built with Rust, Tauri and Svelte for Toma de huellas / TIE and Autorización de regreso searches.
- Use an installed Chrome, Chromium, Brave or Firefox, or Edge on Windows, in a separate browser profile. A browser is no longer bundled. Linux snap versions of Firefox and Chromium are not supported.
- Import profiles, statistics, achievements and journals from the installed Python application while preserving the original data. Keep notification credentials in the system vault.
- Keep appointment dates, times, CAPTCHA and final confirmation manual. Continue to use per-profile search settings, protective pauses, persistent statistics and Telegram/webhook notifications.
- Offer stable and optional beta updates, verifying checksums and Sigstore build provenance before installation. Windows portable updates preserve the adjacent data folder.
- Provide optimized packages for macOS Apple Silicon and Intel, Windows MSI and portable, and Linux AppImage. This beta does not replace the stable Python release.

## 0.3.8 — SantaCita migration and beta updates

- Prepare the updater for the move to SantaCita. Updates from both repository names keep the same checksum and build provenance checks; previously downloaded updates remain verifiable.
- Add **Offer beta versions**, off by default, to check stable releases and SantaCita betas. Beta versions are clearly marked, and downloading and installation remain manual.
- Explain the upcoming rename in all three README files, show a SantaCita migration notice in the update window, and point to manual downloads if an update cannot be verified. Document the manual Windows portable update steps.

## 0.3.7 — Windows search stability and interface translations

- Keep the search running on Windows when the window reads the attempt budget, profiles or achievements while the search process saves them. Saving now retries briefly instead of stopping the search process with `PermissionError`.
- Make every unexpected search-process failure produce a startup report with code locations. Failed background budget saves are logged and retried on the next save; failures in background tasks and at process start are reported instead of ending with only an exit code. Reports keep module paths, line numbers and function names, never folders or profile data.

- Fix garbled English and Spanish interface text such as “Untilбавить” on the Telegram recipient button. Short dictionary entries no longer translate parts of other words, and buttons, statistics labels and search timeline messages that were missing translations are now translated.
- Keep the Camoufox button caption visible in the light theme when control is handed over for booking; it was white on a white background.

## 0.3.6 — Windows folder fixes and achievement card

- Start the browser on Windows when the application or its data is in a folder with non-ASCII characters, such as a Cyrillic user name or `Загрузки`. The fingerprint model is now read through a Unicode-aware file handle, and the TLS intermediate cache loads the browser's NSS library through the folder's short Windows path. If the cache still cannot be opened, the browser starts anyway; HTTPS validation stays strict.

- Update the README workflow diagrams in all three languages and both themes: refresh the applicant form while the no-appointments message is visible, restart from sign-in when it disappears, and submit only after a pass without that message.

- Add Reddit to achievement sharing and include the full current statistics in prepared text posts as well as PNG cards.

- Refresh the shareable booking achievement card with a celebratory header, application icons and the full current search statistics in all three languages and both themes. New achievements preserve no-appointment counters, cod. oper responses, search days and first-event durations; unavailable fields in older snapshots remain unknown.

- Keep translated donation buttons and the achievement header inside narrow windows. Size the Camoufox action to its label and preserve button content space when focused.

## 0.3.5 — Submission pacing and Telegram alerts

- Include available office names and addresses in Telegram office-selection alerts. Repeated checks of the same office-selection page no longer send the alert again.
- Make daily attempt scheduling opt-in, including existing profiles. Clean passes can submit after protective pauses without waiting for a calendar window; the daily budget and adaptive statistics remain available.
- Show why a request is waiting, its deadline and a countdown. Keep today's scheduling choice when applicant details are copied from authentication and apply profile scheduling changes during the current search.
- Make **Try now** open the next opportunity from now and start a fresh pass in the same browser session. A warning prevents submission without consuming the opportunity. Minimum submission intervals and HTTP 429 protection remain active.
- Fit the **Continue searching** button to its translated label, icon and theme padding.

## 0.3.4 — Search continuation and calendar offers

- **Resume searching after the date-selection screen without clearing the browser session.** Start a new pass in the same Camoufox window while preserving cookies, the attempt budget and protective pauses. Refreshing the site alone does not resume automation.
- Read offered dates and times from visible LIBRE cells in the appointment calendar, alongside the existing radio-button layout. Occupied, hidden and disabled cells are excluded.
- Restore the normal Start action after the booking browser has closed.

## 0.3.3 — Daily budgets and interface improvements

- **Adaptive budgets now have a minimum of five attempts**, including previously saved estimates.
- **Set a manual budget for today without disabling adaptation.** It applies from the next action and expires at midnight. Used attempts and active restriction pauses are preserved, while the adaptive algorithm continues to learn for tomorrow.
- **Edit the daily budget from Monitor, Statistics or profile settings.** A compact pencil button opens a dialog showing the daily total, sent requests and remaining attempts. Restore the adaptive or base budget at any time.
- **Read budget information more easily.** The budget source appears in the edit button’s tooltip, and the next probe during a possible restriction appears on a separate line.
- **Confirm booking appears after a date selection screen has been detected.** Recording a booking remains manual. If detection was missed, use the actions menu to confirm it manually.
- **Notification credentials are prepared before the search starts.** Sending an office or booking alert no longer reads the secret store. Telegram settings on macOS explain when the system may ask for a Keychain password.
- Count each separate applicant page showing “No appointments”, even when the warning stays visible across refreshes. Recover earlier observations from saved journals when they can be matched to a recorded search session.
- Telegram recipient connection links now remain valid for five minutes.
- Stop search startup if notification credentials cannot be prepared; restore vault access or disable the affected channel before retrying.
- Allow disabling an unreadable notification channel or saving replacement credentials without losing the existing secret reference when disabling. Report profile-read failures instead of silently cancelling startup.
- Resume recipient detection when reusing a Telegram link after a polling error.
- Preserve journal visits beyond the last heartbeat and retry unmatched visits when their search session becomes available.
- Use “Try now” to bring the next attempt forward once, bypassing the budget window or `cod. oper` pause while keeping other protective delays and the clean-round check.
- Changes to `cod. oper` pause settings recalculate an ongoing pause from its original start without restarting the search.
- Fix repeated layout updates in a populated bot token field.
- Keep schedule calculations responsive when a very large attempt budget is configured.

## 0.3.2 — Statistics and profile settings

- The “No appointments” counters now follow the Today or All time filter. The attempt budget still shows what remains today.
- Scroll through Settings and Timings without accidentally changing a number or a selection, even when the field is focused.
- Changes to ban protection take effect during the current search. To use your own attempt budget, turn off Adaptive budget and save the profile. The bot recalculates its attempt windows, keeps track of attempts already used today, and respects any ongoing pause after a `cod. oper` response.
- Fix an app startup crash when a saved browser error contains braces. A damaged journal entry no longer prevents the rest of the timeline from opening.

## 0.3.1 — Search and browser reliability

### Search and statistics

- **See today's attempt budget while the bot is running.** The Work tab shows how many attempts remain and when the next attempt or restriction check can happen.
- **Slow down after HTTP 429.** With adaptive timing enabled, each HTTP 429 response adds 30 seconds to the wait before refreshing the applicant form.
- **Understand “No appointments” results.** Statistics distinguish notices shown before submitting a request from replies received after submission. Replies containing `cod. oper` are counted for the selected period.
- **Review earlier searches.** The timeline keeps recent entries across runs and app restarts. It also explains when a new pass starts to confirm that the “No appointments” notice has cleared.

### Profile and startup fixes

- Saved timing changes take effect during the current search and survive browser restarts.
- Protection settings use switches with explanations on hover.
- Pressing Enter in a profile field no longer triggers validation. Validation runs when you save the profile.
- Camoufox retries startup on macOS if the display size prevents it from generating a browser fingerprint. This addresses the startup error reported in #23.

## 0.3.0.dev13 — Local testing

- Observe ICP traffic without holding page resources and increase applicant form refresh intervals after HTTP 429.
- Show the daily budget and restriction timing in the work tab, restore the previous journal, and apply saved timing settings during the run.

## 0.3.0 — Appointment pacing and restriction history

- Pace desktop appointment submissions with a daily attempt budget, confirmation after a no-appointments notice and a minimum interval. Existing profiles receive the new defaults. A fresh search pass replaces result POST reloads in the desktop worker.
- Pause after no-appointments responses with cod oper, adapt the next day’s budget from the first such response, and show daily counts and possible restriction history in Statistics.
- Thank BCN Today and Испанский Паспорт for supporting the project in the English, Russian, and Spanish READMEs.

## 0.2.5 — Responsive Windows controls

- Keep the Windows control window responsive during a search. Statistics are read off the interface thread, and a status update no longer reloads them. Discard results from an outdated read, keep a range chosen during a read, and clear the previous profile's totals and history when the profile changes. On Windows, Camoufox no longer suspends its window when another window covers it.
- Update fonttools to 4.68.0, tzdata to 2026.6 and pytest to 9.2.0, and use setup-uv 10.3.3 in CI.

## 0.2.4 — AppImage packaging and updates

- Rename Linux AppImages to `Cita_Extranjeria_Helper-<version>-x86_64.AppImage`, align desktop metadata, and embed AppImageUpdate information. Publish checksummed and attested `.zsync` files alongside the AppImage. **Breaking:** Linux users on 0.2.3 or earlier must download the first renamed release manually; no legacy filename is published. The system glibc 2.35 baseline is unchanged.

## 0.2.3 — Search options and booking details

- Keep real-browser navigation tests on supported navigation budgets, await visible source/destination controls, and exercise a delayed Regreso POST response without resubmission. Collect all regular browser-suite failures without retries, and retain browser JUnit reports and failed Regreso traces as separate short-lived CI diagnostics.

- Separate real-browser offer extraction from deterministic handoff/history checks. Test successful enrichment and timeout fallback independently instead of requiring a loaded CI browser to beat the production read deadline.

- Keep simulated human input independent of the bounded details reader in the offline booking regression; wait for confirmed input delivery and eventual acknowledgement instead of assuming two manual ticks.

- Keep manual booking active when the bounded human-attention probe times out. Preserve the alert and retry the passive probe on the next tick instead of aborting the search.

- Match booking-radio names case-insensitively and keep the generic notification when no valid explicit offers are recognized. Strengthen the handoff regression so swallowed callback assertions cannot hide a failure.

- Preserve the selected office/address and explicitly offered appointment dates/times on the original detected-booking event in local statistics, independently of diagnostics. Enrichment keeps the detection timestamp and counters unchanged.
- Show these details in booking marker hover and selection cards, and in the user journal and session timeline log. Each office stays associated with its own offers; old history without details remains unchanged. CAPTCHA, hidden identifiers, applicant data and confirmation numbers are excluded.

- Refresh the timings screenshot from the current profile editor while keeping the gallery’s shared dimensions.
- Redraw the English, Russian and Spanish light/dark workflow diagrams with a straight main path, blue option-labelled return arrows, a shared Salir/Aceptar restart and manual booking ownership. Both search choices are retained as typed session context.
- Keep applicant-warning fill/submission and confirmed transitions accurate in the user journal when continue mode is enabled.
- Configure two independent profile choices: wait on the applicant form while it reports no appointments, or fill/copy applicant data and continue; separately follow Salir or reload an ordinary result. Existing profiles keep their saved result mode and default to waiting on the applicant form. Intervals, recovery cooldowns and ambiguous-POST safeguards remain in force.
- Telegram appointment alerts can include the current office/address and explicit visible appointment date/time offers from the known ICP radio layout. Time filters, applicant data, CAPTCHA, hidden identifiers and confirmation numbers are excluded. Unsupported layouts and failed reads fall back to the general notification; webhook payloads remain unchanged.
- Hand control and sound alerts to the user before the bounded passive read, without scrolling, focusing or changing booking fields. Recognize the official rdbCita radio control regardless of letter case.

## 0.2.2 — Search modes and automation statistics

### Search and profiles

- Default ordinary no-appointment checks to the website’s real **Salir** control after the configured pause, following recognized pages including the request menu at `acOpcDirect`. Profiles can still select result reloads; explicitly saved choices are preserved. A missing or ambiguous Salir button requires review instead of an automatic fallback.
- If the applicant form already reports no appointments, wait and reload that form without entering or copying identity data. Resume filling only after the warning disappears. No daily document-input threshold is assumed, and a reduction in submissions or blocking risk is not claimed.
- Never replay an applicant-form POST. Reload confirmed GET forms; after the acEntrada authentication return, refresh the recognized no-appointments form with a separate GET and the configured pause, without filling identity fields or requesting manual attention. Other POST and unknown origins still require review.
- Recover entry-page Bad Gateway/server failures after the configured pause using a fresh GET, preserving protection against ambiguous contact submissions.
- Keep evidence translatable when switching languages without a new bot state. Destroy notification-test windows between cases to prevent accumulating Qt objects and Intel CI timeouts.
- Remember the last working profile and initially show its statistics. The statistics selector remains independent while exploring other profiles.
- Keep startup usable if saving the last-profile preference fails, exclude certificate-attention pages from automated effort, localize applicant evidence, and tolerate malformed script/base URLs in diagnostics.
- Read notification credentials only when opening the Notifications tab. Saving other profile fields preserves notification settings and secret references without accessing the system credential store.

### Statistics and timeline

- Add confirmed automated actions and unique recognized pages to Today/All time statistics, selected-period summaries, achievements, posts and PNG cards. Focus, individual keystrokes, failed actions, repeated recognition and manual work are excluded. Historic unmeasured counters stay unknown; the tracking-start date is available in the metric tooltip.
- Place both effort counters in a compact Automation section with distinct icons below availability and site-error statistics.
- Keep Cod. Oper. periods through intermediate navigation until a normal availability result is observed, retaining errors, manual work and observation gaps separately.
- Remove the dotted office-count underline; hover previews no longer capture focus and close when the pointer leaves the count and preview. Click/keyboard activation retains an interactive popup.
- Clear transient statistics read errors after a successful refresh and log only the failing component and exception type, without profile values or raw error text.
- Remove automatic first/last-clip selection. Cleared selection stays cleared through refresh and zoom; Escape clears a selection, and an explicitly selected valid clip remains selected.
- Record applicant-form submissions separately from availability checks without storing submitted values, and retain the selected repeat mode in typed session context.

### Diagnostics, updates and maintenance

- Passively archive already-loaded first-party ICP JavaScript when diagnostics are enabled. Gzip objects are deduplicated by content hash, with sanitized session manifests, exact-reference links from snapshots, bounded capture and reference-aware retention. External authentication scripts are excluded; capture makes no extra network requests and does not touch manual browser control.
- Accept numbered local development versions in native metadata and stable-update comparisons, while keeping development releases outside stable publication.
- Update Sigstore to 4.5.1, fonttools to 4.67.0 and tzdata to 2026.5. Sigstore no longer brings pyOpenSSL or pyasn1 into the locked dependency set.
- Run explicit Python and GitHub Actions CodeQL analyses for Dependabot PRs. PRs run lightweight tests; full native packages run manually or for release tags. Pin updated checkout/setup-uv Actions and temporarily exclude Playwright versions incompatible with Camoufox.
- Make the copy-from-authentication browser regression wait for the rendered fixture before a single processing step, with explicit delayed-render coverage. Production action timeouts and POST replay protection are unchanged.

## 0.2.1 — Search history and security fixes

- Added persistent per-profile SQLite statistics, independent of page diagnostics: Today/All time counters, cumulative active search, office appearances and dates, appointment-selection screens, site errors and repeated passes.
- Existing JSON totals migrate once with the original and backup preserved. Undated totals remain undated; incomplete history is marked rather than converted into invented daily observations. Duplicate event replays no longer add activity days.
- Added a compact timeline of continuous search, Cod. Oper. waits, site failures, session anomalies, manual control and observation gaps. Raised building/calendar/reset markers show availability and browser resets; office-to-date handoff stays one availability episode.
- Hover highlights complete clips, events and empty periods. Drag selects whole clips; additive selection reports union duration and recorded counters without duplicated events. Historical reconstruction remains labelled; period/profile changes and daylight-saving boundaries preserve valid selections.
- Corrected grouped-office selection bounds to fit the counter text. HTTP 429 recognition no longer depends on a body-text branch skipped for rate-limit responses. Sleep/resume records the missing interval from the last worker tick, without extending the previous page through suspended time. Manual form revisits preserve manual state and avoid screenshots.
- Updated certifi, cryptography/PyOpenSSL, Pillow, fonttools and setuptools to patched locked versions. TLS certificate discovery explicitly requires TLS 1.2 or newer; complete certificate verification remains mandatory before caching. Cleaned up URL matching in updater test fixtures flagged by CodeQL.
- Updated contributor guidance, issue forms and all three READMEs for both supported services and their document fields. Calendar preview, Google Calendar and ICS now use the accurate shared title “Extranjería — Cita”; saved appointment data is unchanged. Windows package details mention both services.
- Made the manual-office browser regression separate fixture navigation from the unchanged five-second production handoff bound, avoiding false failures on slow Intel runners.
- Source-built cryptography links OpenSSL statically, preventing a macOS Intel bundle conflict with Python’s older OpenSSL libraries.
- Windows packaging validates the runner-provided .NET 8 SDK/runtime instead of re-downloading them through an unavailable Microsoft redirect; pinned WiX and package checks remain unchanged.
- Appointment selection, CAPTCHA and confirmation remain manual. Statistics stay local, with no automatic upload or diagnostic-archive importer shipped to users.

## 0.2.0 — Autorización de regreso

- Added **Autorización de regreso** alongside Toma de huellas / TIE, selected per profile and shown on the Monitor screen.
- Regreso profiles support NIE, DNI and passport, manual applicant entry or copying authenticated data; citizenship remains specific to fingerprinting profiles.
- Kept separate document drafts when switching services or document types, with document validation and protection against silent passport truncation.
- Corrected keyboard Tab order after switching services; applicant fields and timing values follow their visual order.
- Reduced the default first blocked-session pause to 30 seconds, followed by 60, 120, 300 and 600 seconds for repeated blocks. Existing profiles using the former default schedule migrate automatically; custom schedules are preserved. HTTP 429 keeps its separate 3-minute pause.
- Appointment selection, CAPTCHA and final confirmation remain manual; Camoufox stays open and under user control.

## 0.1.5 — Attested updates

- GitHub tag builds automatically generate Sigstore build provenance for final DMG, MSI, AppImage and portable ZIP packages. Publication verifies every signature, package digest, repository, workflow, tag, hosted runner and source commit before uploading a draft. All Actions are pinned to commit SHAs.
- The desktop updater requires immutable releases and signed build bundles, compares provenance against the tag commit, and rechecks it before installer launch. Missing or invalid proof blocks installation; no GitHub CLI, account, private signing key or manual release approval is required.
- Verification uses only production trust roots shipped in the locked Sigstore dependency, not the mutable user TUF cache. Trust-root changes require a verifier/application update. Packaged smoke tests exercise a real public signature offline.
- About highlights failed provenance verification with a red shield warning and blocks installation. Long update messages remain fully visible in both themes.
- All three README headers show the latest published release dynamically, with download/change links and prominent language selectors. Local metadata checks no longer require a source-version number in README.
- Existing installations retain their previous checksum-only updater until upgraded. Provenance establishes build origin; it is not a guarantee that source code or dependencies are safe.
- Offline expiry-recovery tests wait for rendered fixture text and controls before recognition, avoiding a cold-start Firefox loading race on Windows CI; delayed rendering is covered explicitly.

## 0.1.4 — Profile notifications

- Optional Telegram and HTTPS webhook notifications per profile, with independent authentication, office, appointment and terminal-error events.
- Compact notification settings reuse the profile fields and theme, with themed request-method/body selectors, collapsible event choices and fixed-size inline test results; one-time recipient pairing supports private chats, groups and manual Chat ID entry. Existing Telegram webhooks are preserved.
- GET or POST, custom headers and URL parameters, standard/custom JSON, masked values and test delivery. Tokens and webhook configuration use native system credential storage; profile files contain references only.
- Background delivery with finite retries and stale-event cancellation. No appointment forms, authentication secrets, page captures or confirmation numbers are included. Profile display name and province are included intentionally.

- Added a local pre-push gate for workflow lint, release metadata, privacy, unit and offline browser tests, with an optional native bundle smoke check.
- Windows tag builds include the optional portable ZIP alongside MSI. Offline manual-office tests allow normal page-recognition latency while separately bounding the handoff regression.

## 0.1.3 — Procedure selection across provinces

### Fixed

- Select the configured fingerprint procedure across all visible service groups instead of assuming it is in the first group. Provinces such as Bizkaia separate Extranjería and Policía Nacional services; the office selector remains unchanged.
- Recognize procedure forms even when the first service group is hidden. An absent procedure does not trigger Aceptar or select an office with a similar name.

### Verification

- Audited the public procedure forms for all 52 provinces: 46 place the fingerprint service in the second group, six in the first.
- Before release, verified selection and a simulated Aceptar transition offline in Camoufox for all 52 captured field sets. Added browser regressions to CI for multiple groups, hidden groups, and a missing service. This does not assert live end-to-end booking verification for every province.

## 0.1.2 — Bundled browser startup on clean installations

### Fixed

- Bundled Camoufox reads its Firefox version from its own application metadata, including macOS Contents/Resources, instead of falling back to a user cache. This fixes CamoufoxNotInstalled on clean installations where the bundled browser exists.

## 0.1.1 — Startup diagnostics and copyable error reports

### Added

- Tag pushes automatically publish the GitHub Release after all platform checks/builds and package uploads succeed. Release notes include the matching changelog entry; incomplete uploads remain drafts.

- Automatic local technical reports for browser startup failures, even with page diagnostics disabled: application/OS versions, architecture, executable paths, exception type and sanitized stack frame locations.
- A compact error panel with **Copy report**, a copied confirmation and a retry action in English, Russian and Spanish. Copying preserves the complete structured report; sending it remains a manual action.
- macOS checks comparing the browser paths in the main app and worker, resource symlink targets and resolution, exact filesystem error codes, executable permissions, quarantine presence and App Translocation detection.
- Bounded read-only signature integrity checks for the main app and Camoufox. Results distinguish valid, invalid, timed-out and unavailable checks; signature validity does not assert notarization or Gatekeeper approval.

### Fixed

- macOS bundle tests construct relative symlink targets with native path separators, allowing the same relocation and worker-resource checks to pass on Windows CI.

- Browser startup crashes reported as `TargetClosedError` are no longer mistaken for normal user closure.
- Access denial is distinguished from a missing bundled browser in the error panel.
- Unexpected worker exits retain exception types and missing-module names instead of silently discarding the failure reason.
- The GUI crash fallback skips external diagnostic commands and explicitly marks them as not performed, keeping the interface responsive.

### Privacy and verification

- Reports do not collect profile settings, cookies or page contents. Known applicant values and home paths are masked; stack source lines and arbitrary worker stderr are excluded. Reports are stored locally with a ten-report retention limit and are never uploaded automatically.
- Added regressions for disabled diagnostics, missing files, access denial, broken worker links, bundle relocation, signature timeouts, report copying and worker crashes.
- The originally reported macOS startup failure has not been reproduced. This release improves diagnosis and error handling; it does not claim a confirmed fix for that user's installation.

## 0.1.0 — Initial release

First standalone desktop version of Cita Extranjeria Helper. It assists with **Toma de huellas** appointments for TIE on the official ICP Plus website. Other procedures are outside the supported scope.

### Desktop application

- Marking an appointment as obtained stops the search while preserving Camoufox for viewing or managing the booking.
- Manual office submission hands processing to the contact screen without waiting for the previous office control; its attention alert stops when the page changes.
- Compact profile editor with field icons, inline prompts and labels that remain visible after entry. Authentication data mode hides NIE/name inputs while preserving the manual draft.
- Separate control window with a bundled Camoufox browser; profile selection on Monitor and profile creation/editing in Settings.
- Compact Monitor layout with a profile selector above the status and compact controls below it, fixed rows for the recognized page, bot status and next action, plus a separate countdown column. User participation is highlighted when needed; counters sit below the status block. The timeline keeps four columns, icon-only copying, and selection clearing through empty-space clicks or Escape.
- Timing settings use compact labeled fields in two columns, including retry sequences, with the existing saved values and defaults preserved.
- Start, Pause/Resume, Show Camoufox and session actions. Reset the selected browser profile before starting, or restart it during a run without deleting applicant settings.
- Once date/time booking controls are recognized, automation stays disabled through subsequent manual navigation and errors until an explicit session restart. The panel shows control handed over; screenshots and automatic recovery remain disabled.
- Closing the application ends the worker and closes its browser session. Manual booking screens remain available while the application hands control to the user.
- Application icon with a static status dot: green while searching (including timers and recovery), gray when paused, amber for user participation, and red for worker failure or lost connection. No dot before launch or after a normal stop; update-check errors do not change the search indicator.
- One browser-check chime when the transition after selecting certificate authentication takes more than five seconds, cancelled on completion and deduplicated against a detected approval prompt. This reminder does not assert that a certificate dialog is open.
- English, Russian and Spanish; initial language follows the system locale, falling back to English. Light/dark themes and a toolbar sound toggle; preferences persist locally.
- Compact About with the application icon, GitHub-first links, an update status row and local-data note. Neutral Russian and Spanish interface instructions without mixed forms of address.
- About with version information, manual and optional automatic latest-release checks, verified package downloads and explicit installer launch, localized README, repository and issue links.
- Hidden appointment-catching game, opened by five clicks on the version, with a visual celebration and localized proverbs.

### Profile statistics and achievements

- Appointment notes suggest the profile’s latest observed office when no current selection is available; saved appointments keep their own values. Date/time selections use a contrasting highlight, and saved office/address and confirmation values support text selection and copying.
- Clean profile statistics with paired metric rows, explicit time to first office/appointment selection, and an explanatory action to mark an obtained appointment. Achievements become visible after the first saved appointment.
- Independent Statistics tab with persistent per-profile counters for checks, office appearances and distinct offices, booking screens, server errors, HTTP 429, blocks, passes from the beginning, active search time and first availability. Repeated observations of the same document are deduplicated.
- Manually confirmed appointments with locally stored date, time, office, address and confirmation number; private details can be corrected without changing the achievement statistics.
- Compact appointment note with validated, automatically formatted date/time, a themed popup calendar and separate office/address fields populated from profile office history.
- Calendar choice: open a prefilled Google Calendar event or save an ICS and explicitly open it in the local calendar application. Both exports omit the confirmation number; ICS preserves a stable event identity and mainland/Canary timezone support. Public PNG cards and editable social-post text contain statistics only; Telegram, X, Facebook and Instagram links do not publish automatically.
- Localized sharing dialog with Text/Card modes, complete statistics posts, local PNG preparation and one Prepare and open action. Social posting remains manual; public captions contain the application name without a repository link.
- Compact achievement card, save/copy PNG actions and optional author support through GitHub Sponsors or NOWPayments.

### Profiles and appointment flow

- Automatic restarts default to a 30–60 second cooldown. Longer recovery waits remain in force; completed cooldowns are not duplicated and explicit user restarts stay immediate.
- Recognize @Firma certificate-validation service failures and wait before retrying authentication. Server-error backoff survives a return through province/service/sign-in and resets only after actual progress past authentication.
- Empty loading documents have a bounded wait followed by a delayed new pass without replaying uncertain form submissions. Native browser load-error pages use recovery; manual attention alerts repeat.
- Certificate login alerts only after a detected native approval prompt or five seconds waiting after selecting certificate authentication. Choosing the authentication method itself does not start the reminder.
- Optional certificate-cache network preparation failures no longer prevent Camoufox from opening; HTTPS validation remains enabled.
- Separate applicant profiles with province selection, contact details and either entered NIE/name or values copied from the authenticated page.
- Authentication-data mode uses the official Copy data button, waits for populated NIE/name before submitting, and supports read-only copied fields.
- Three authentication choices: electronic certificate, Cl@ve Móvil and Cl@ve Permanente. The assistant selects the configured method and waits for interactive authentication when required.
- Fill applicant details even when the form includes a no-appointments warning; check the result after requesting an appointment.
- Refresh recognized no-appointments results using profile timings. Follow Aceptar/Salir for results that require another pass instead of repeatedly replaying the previous form submission.
- Select and continue automatically when exactly one valid office is available; wait for user choice when several are offered. Fill contact details after office selection.
- Repeated sound alerts when manual participation is needed. Appointment date/time and final booking confirmation remain manual.
- Per-profile action/typing timings, check intervals, retry pauses, alert intervals and recovery jitter. Check counts include both the current session and a persistent total for the selected profile.

### Recovery and visibility

- Recognize expired-session messages, including messages embedded in an otherwise expected page, and prioritize their own recovery controls.
- Timed recovery for recognized server errors, request limits and blocks. HTTP 429 preserves the session and retries after a cooldown; recognized blocking can reset the browser session.
- Restart an ordinary flow in the existing browser window where possible; distinguish a new pass from a browser-profile reset in the timeline.
- Retry action timeouts and wait for late navigation after an already-sent click without submitting the action twice. Province/procedure buttons that time out before pointer dispatch can recover through trusted Enter activation without raising the browser or changing its configuration.
- Require a recognized outcome before recording a transition as completed; unfamiliar screens can require manual intervention.
- Explicit Show Camoufox requests restore the owned Windows browser window, including minimized windows, with foreground permission passed from the control panel to its worker.
- A server error after Aceptar ends a no-appointments pass is recovered with a delayed entry-page GET instead of replaying the exit POST.
- On a locked macOS desktop, use browser keyboard activation for standard controls instead of compositor-dependent mouse dispatch.
- Remove completed flow listeners so restarts do not multiply timeline events and appointment-check counts.

### Logs, diagnostics and local data

- Page-visit timeline with action, status and confirmed outcome, distinct event colors, compact page addresses and copying selected rows or the complete tab through a button, context menu or Cmd/Ctrl+C.
- Separate office-availability history with detection time and available offices, without repeating one observation as several display rows.
- Optional page diagnostics, **off by default**, stored in a separate directory for each recorded session. Navigation responses, changing documents, nested site screens and popups can be captured.
- Suspend screenshot rendering during manual control, pause and macOS screen lock while preserving HTML/navigation diagnostics.
- The action timeline persists independently of page captures. External authentication pages are excluded from HTML/screenshots; only limited metadata is retained.
- Profiles, preferences, browser sessions, counters and diagnostics stay in local application data. Private files, build output and preparation notes are excluded from the repository.
- Discover and validate the site's current TLS chain, cache verified intermediates and import them into the selected browser profile without disabling HTTPS checks or adding root certificates.

### Packaging and project

- Native application bundles for macOS, Windows and Linux, with an included browser and reduced runtime resources. Legacy Windows font bundles are filtered by Camoufox’s configured Windows faces, preserving matching collections and unknown files.
- Optional Windows portable ZIP uses an adjacent data directory; MSI remains the default release format.
- Native release formats: **macOS DMG, Windows MSI and Linux AppImage**, with SHA256 sidecars. Windows installs for the current user, creates a Start Menu shortcut and supports upgrades while preserving application data.
- GitHub Actions configuration for source/privacy tests, isolated browser regressions, native builds, packaged GUI/browser/worker smoke checks, archives and draft releases.
- Russian, English and Spanish README, a clickable gallery of equal-size Monitor, Profile, Timings and Settings screenshots with fictitious data, localized workflow diagrams, source-run instructions and support links.
- Project code licensed under **PolyForm Noncommercial 1.0.0**; third-party components retain their own licenses.

### Limitations

- On macOS, another application running full-screen in a separate Space can coincide with stalled Camoufox clicks and text entry, action timeouts and repeated passes. Use regular windows with Camoufox open in the same Space as a workaround; the underlying cause remains unconfirmed.
- Browser automation works best with the window open behind other windows; minimizing it can interfere with actions. Locked-desktop keyboard handling is currently implemented for macOS.
- Authentication may require manual certificate approval or Cl@ve confirmation. Unknown site screens may require user intervention.
- macOS uses an ad-hoc signature without notarization; Windows packages do not have an Authenticode publisher signature.
- Website availability, an appointment and uninterrupted operation are not guaranteed.
