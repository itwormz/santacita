//! Bounded public labels only. These reads must run after handoff, never delay it.
use crate::{BrowserError, bidi::BidiConnection, observer::ObservedPage};
use ceh_core::{
    booking::{MAX_LIVE_OFFERS, PublicBookingDetails, normalize_booking_details, parse_live_offers},
    model::PageKind,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
const MAX_RAW: usize = 128 * 1024;
fn public_label(raw: &Value) -> Result<String, BrowserError> {
    let text = raw
        .as_str()
        .filter(|s| s.chars().count() <= 320)
        .ok_or(BrowserError::NoObservation)?;
    normalize_booking_details(&json!({"office":text}))
        .office
        .ok_or(BrowserError::NoObservation)
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfficeFacts {
    pub offices: Vec<String>,
    pub selected: Option<String>,
}
impl OfficeFacts {
    pub fn decode(raw: &str) -> Result<Self, BrowserError> {
        if raw.len() > MAX_RAW {
            return Err(BrowserError::NoObservation);
        }
        let value: Value = serde_json::from_str(raw).map_err(|_| BrowserError::NoObservation)?;
        let map = value
            .as_object()
            .filter(|m| m.len() == 2 && m.contains_key("offices") && m.contains_key("selected"))
            .ok_or(BrowserError::NoObservation)?;
        let rows = map["offices"]
            .as_array()
            .filter(|v| v.len() <= 128)
            .ok_or(BrowserError::NoObservation)?;
        let mut offices = Vec::new();
        for raw in rows {
            offices.push(public_label(raw)?);
        }
        let selected = if map["selected"].is_null() {
            None
        } else {
            let label = public_label(&map["selected"])?;
            if !offices.contains(&label) {
                return Err(BrowserError::NoObservation);
            }
            Some(label)
        };
        Ok(Self { offices, selected })
    }
}
pub fn decode_offers(
    raw: &str,
    office: Option<&str>,
) -> Result<PublicBookingDetails, BrowserError> {
    if raw.len() > 32768 {
        return Err(BrowserError::NoObservation);
    }
    let labels: Value = serde_json::from_str(raw).map_err(|_| BrowserError::NoObservation)?;
    let rows = labels
        .as_array()
        .filter(|v| v.len() <= MAX_LIVE_OFFERS)
        .ok_or(BrowserError::NoObservation)?;
    if rows
        .iter()
        .any(|v| v.as_str().is_none_or(|s| s.chars().count() > 240))
    {
        return Err(BrowserError::NoObservation);
    }
    let offers = parse_live_offers(&labels);
    if offers.is_empty() {
        return Ok(PublicBookingDetails::default());
    }
    let office = office.and_then(|s| normalize_booking_details(&json!({"office":s})).office);
    Ok(PublicBookingDetails { office, offers })
}
fn read(
    connection: &mut BidiConnection,
    page: &ObservedPage,
    script: &'static str,
) -> Result<String, BrowserError> {
    if !page.page.snapshot.official {
        return Err(BrowserError::Unsupported);
    }
    let source = page
        .page
        .sources
        .get(page.recognition.source_frame)
        .ok_or(BrowserError::NoObservation)?;
    let result=connection.call_before("script.callFunction",json!({"target":{"realm":source.realm.as_str()},"awaitPromise":false,"functionDeclaration":script}),Instant::now()+Duration::from_millis(750)).map_err(|_|BrowserError::NoObservation)?;
    if result["type"] != "success" || result["result"]["type"] != "string" {
        return Err(BrowserError::NoObservation);
    }
    result["result"]["value"]
        .as_str()
        .filter(|s| s.len() <= MAX_RAW)
        .map(str::to_owned)
        .ok_or(BrowserError::NoObservation)
}
/// Whether the booking page is a calendar whose table a pressed day reloads (`booking-calendar-day.js`).
pub fn read_calendar_layout(connection: &mut BidiConnection, page: &ObservedPage) -> bool {
    if page.observation.kind != PageKind::Booking || !page.page.snapshot.official {
        return false;
    }
    let Some(source) = page.page.sources.get(page.recognition.source_frame) else { return false };
    connection.call_before("script.callFunction", json!({
        "target":{"realm":source.realm.as_str()},"awaitPromise":false,
        "functionDeclaration":include_str!("booking-calendar-day.js"),
        "arguments":[{"type":"string","value":r#"{"phase":"layout"}"#}]
    }), Instant::now() + Duration::from_millis(750))
        .is_ok_and(|reply| reply["type"] == "success" && reply["result"]["value"] == true)
}
pub fn read_offices(
    connection: &mut BidiConnection,
    page: &ObservedPage,
) -> Result<OfficeFacts, BrowserError> {
    if page.observation.kind != PageKind::Office {
        return Err(BrowserError::Unsupported);
    }
    OfficeFacts::decode(&read(connection, page, include_str!("public-offices.js"))?)
}
/// Invoke only after the core has handed control to the person. Failure keeps
/// the generic alert; it never authorizes reconnecting/closing a manual browser.
/// Office must come from this exact session's public office selection.
pub fn read_booking(
    connection: &mut BidiConnection,
    page: &ObservedPage,
    office: Option<&str>,
) -> Result<PublicBookingDetails, BrowserError> {
    if page.observation.kind != PageKind::Booking {
        return Err(BrowserError::Unsupported);
    }
    decode_offers(
        &read(connection, page, include_str!("public-offers.js"))?,
        office,
    )
}

#[cfg(test)]
mod calendar_day_tests {
    use serde_json::json;
    use std::time::{Duration, Instant};

    /// A calendar page as the site builds it: the month calendar, the CAPTCHA and the table of three days, which a
    /// pressed day replaces a moment later (`$("#CitaMAP_HORAS").load('citaMapGral', ...)`).
    const PAGE: &str = r##"<!doctype html><title>t</title><form name="procedimientos"><div id="datepicker" class="hasDatepicker"><table class="ui-datepicker-calendar"><tr>
<td data-handler="selectDay" data-month="11" data-year="2026"><a href="#">15</a></td>
<td data-handler="selectDay" data-month="11" data-year="2026"><a href="#">16</a></td>
<td class="ui-datepicker-unselectable ui-state-disabled"><span>19</span></td></tr></table></div>
<div id="comp19_captcha"><img alt="captcha" src="data:image/png;base64,AAAA"><input id="captcha" type="text"></div>
<div id="CitaMAP_HORAS"></div></form><script>
// 1: a free time; 2: a LIBRE the site has switched off, which the booking step would not press.
const libre = (free, id) => `<a role="button" href="#" onclick="confirmarHueco(this, ${id});">LIBRE</a>`;
const cell = (column, free, id) => `<td class="colFecha${column}">${free === 2 ? `<div aria-disabled="true">${libre(free, id)}</div>` : free ? libre(free, id) : 'OCUPADO'}</td>`;
const table = (days, rows) => `<table id="VistaMapa_Datatable"><thead><tr><td></td>${days.map((day, i) => `<th class="colFecha${i}">${day}/12/2026</th>`).join("")}</tr></thead><tbody>${rows.map(([time, ...free]) => `<tr><th>${time}</th>${free.map((f, i) => cell(i, f, 100 + i)).join("")}</tr>`).join("")}</tbody></table>`;
CitaMAP_HORAS.innerHTML = table([15, 16, 17], [["08:00", 0, 1, 0], ["08:05", 0, 1, 1], ["12:20", 0, 0, 1]]);
document.querySelectorAll("#datepicker a").forEach(link => link.addEventListener("click", event => {
  event.preventDefault();
  CitaMAP_HORAS.style.display = "none";
  setTimeout(() => {
    CitaMAP_HORAS.innerHTML = table([16, 17, 18], [["08:00", 1, 0, 0], ["08:05", 0, 0, 0], ["12:20", 1, 1, 0], ["12:25", 1, 0, 0], ["12:30", 2, 0, 0]]);
    CitaMAP_HORAS.style.display = "";
  }, 300);
}));
</script>"##;

    fn serve() -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buffer = [0u8; 2048];
                let _ = stream.read(&mut buffer);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}", PAGE.len());
            }
        });
        host
    }

    fn call(browser: &mut crate::firefox::OwnedFirefox, function: &str, arguments: serde_json::Value) -> serde_json::Value {
        let context = browser.context().to_owned();
        browser.connection().call("script.callFunction", json!({
            "target":{"context":context},"awaitPromise":false,"functionDeclaration":function,"arguments":arguments
        })).unwrap()
    }

    /// Presses a day as the site would see it and reads the free times before and after the table is replaced.
    fn the_calendar_day_script_reads_the_reloaded_table(mut browser: crate::firefox::OwnedFirefox) {
        let host = serve();
        let context = browser.context().to_owned();
        browser.connection().call("browsingContext.navigate", json!({"context":context,"url":format!("http://{host}/"),"wait":"complete"})).unwrap();
        // The page is served locally: the script's check of the site's origin is the one thing left out.
        let script = include_str!("booking-calendar-day.js")
            .replace(r#"location.origin !== "https://icp.administracionelectronica.gob.es""#, "false");
        let ask = |browser: &mut crate::firefox::OwnedFirefox, payload: serde_json::Value| {
            call(browser, &script, json!([{"type":"string","value":payload.to_string()}]))
        };
        let free = |reply: serde_json::Value| serde_json::from_str::<serde_json::Value>(reply["result"]["value"].as_str().unwrap()).unwrap();
        assert_eq!(ask(&mut browser, json!({"phase":"layout"}))["result"]["value"], true);
        assert_eq!(free(ask(&mut browser, json!({"phase":"free","date":null}))), json!({"date":"2026-12-16","times":["08:00","08:05"]}));
        assert_eq!(free(ask(&mut browser, json!({"phase":"free","date":"2026-12-15"}))), json!({"date":"2026-12-15","times":[]}));
        assert_eq!(ask(&mut browser, json!({"phase":"day","date":"2026-12-19"}))["result"]["type"], "null", "a disabled day");
        let before = ask(&mut browser, json!({"phase":"table"}))["result"]["sharedId"].as_str().unwrap().to_owned();
        let link = ask(&mut browser, json!({"phase":"day","date":"2026-12-16"}));
        assert_eq!(link["result"]["type"], "node");
        // A plain click here; the app presses the day with its trusted cursor and click.
        call(&mut browser, "link => link.click()", json!([{"sharedId":link["result"]["sharedId"]}]));
        assert_eq!(ask(&mut browser, json!({"phase":"table"}))["result"]["type"], "null", "the table is hidden while the day loads");
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let reply = ask(&mut browser, json!({"phase":"table"}));
            if reply["result"]["sharedId"].as_str().is_some_and(|shared| shared != before) { break }
            assert!(Instant::now() < until, "the table was not replaced");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(free(ask(&mut browser, json!({"phase":"free","date":"2026-12-16"}))), json!({"date":"2026-12-16","times":["08:00","12:20","12:25"]}));
        assert_eq!(free(ask(&mut browser, json!({"phase":"free","date":"2026-12-18"}))), json!({"date":"2026-12-18","times":[]}));
        let _ = browser.stop();
    }

    #[test]
    #[ignore = "launches the installed Firefox"]
    fn firefox_reads_the_free_times_of_a_pressed_calendar_day() {
        use crate::firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease};
        let Ok(installation) = FirefoxInstallation::discover() else { crate::skip_missing_browser("Firefox"); return };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary(runtime.path()).unwrap();
        the_calendar_day_script_reads_the_reloaded_table(
            OwnedFirefox::start(&installation, lease, false, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }

    #[test]
    #[ignore = "launches the installed Chrome"]
    fn chrome_reads_the_free_times_of_a_pressed_calendar_day() {
        use crate::firefox::{OwnedFirefox, ProfileKind, ProfileLease};
        let Ok(installation) = crate::chromium::ChromiumInstallation::discover(ProfileKind::Chrome) else {
            crate::skip_missing_browser("Chrome");
            return;
        };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary_kind(runtime.path(), ProfileKind::Chrome).unwrap();
        the_calendar_day_script_reads_the_reloaded_table(
            OwnedFirefox::start_chromium(&installation, lease, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
}
