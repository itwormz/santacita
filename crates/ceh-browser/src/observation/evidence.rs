//! Read-only evidence for the diagnostics: the page environment (is the window visible and focused, what
//! does the page see of the browser), the NAMES of the cookies the browser holds for the site, and the
//! whole page for the diagnostics folder. Page scripts only read. Cookie and storage values are never
//! returned; the saved page keeps what its fields hold (personal data included, passwords left out), as
//! docs/PRIVACY.md says.
use crate::bidi::BidiConnection;
use serde_json::{Value, json};

const SITE_DOMAIN: &str = "administracionelectronica.gob.es";
const ENVIRONMENT_SCRIPT: &str = "JSON.stringify({visibility:document.visibilityState,has_focus:document.hasFocus(),\
inner:[window.innerWidth,window.innerHeight],outer:[window.outerWidth,window.outerHeight],dpr:window.devicePixelRatio,\
webdriver:navigator.webdriver,languages:navigator.languages,timezone:Intl.DateTimeFormat().resolvedOptions().timeZone,\
user_agent:navigator.userAgent,platform:navigator.platform})";
const ENVIRONMENT_KEYS: [&str; 10] = [
    "visibility", "has_focus", "inner", "outer", "dpr", "webdriver", "languages", "timezone", "user_agent", "platform",
];

/// Keep only the known environment fields of the script's JSON text.
pub fn summarize_environment(raw: &str) -> Option<Value> {
    let parsed: Value = serde_json::from_str(raw).ok()?;
    let object = parsed.as_object()?;
    Some(Value::Object(
        ENVIRONMENT_KEYS.iter().filter_map(|key| object.get(*key).map(|v| ((*key).to_owned(), v.clone()))).collect(),
    ))
}
/// `[{name, domain, path, expiry, secure, http_only, same_site}]` for the site's cookies, never a value.
pub fn summarize_cookies(result: &Value) -> Value {
    Value::Array(
        result["cookies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|cookie| {
                cookie["domain"].as_str().is_some_and(|d| {
                    let d = d.trim_start_matches('.');
                    d == SITE_DOMAIN || d.ends_with(&format!(".{SITE_DOMAIN}"))
                })
            })
            .map(|cookie| {
                json!({
                    "name": cookie["name"], "domain": cookie["domain"], "path": cookie["path"],
                    "expiry": cookie["expiry"], "secure": cookie["secure"], "http_only": cookie["httpOnly"],
                    "same_site": cookie["sameSite"],
                })
            })
            .collect(),
    )
}
/// The page environment of `context`; `None` when the page cannot be read (it never fails the search).
pub fn read_environment(connection: &mut BidiConnection, context: &str) -> Option<Value> {
    let result = connection
        .call("script.evaluate", json!({"expression":ENVIRONMENT_SCRIPT,"target":{"context":context},"awaitPromise":false}))
        .ok()?;
    summarize_environment(result["result"]["value"].as_str()?)
}
/// Cookies of the site's own domains, asked per domain so that other sites' cookies are never even read.
pub fn read_cookie_names(connection: &mut BidiConnection) -> Option<Value> {
    let mut all = Vec::new();
    for domain in [SITE_DOMAIN, "icp.administracionelectronica.gob.es", ".administracionelectronica.gob.es"] {
        if let Ok(result) = connection.call("storage.getCookies", json!({"filter":{"domain":domain}})) {
            all.extend(summarize_cookies(&result).as_array().cloned().unwrap_or_default());
        }
    }
    Some(Value::Array(all))
}

/// The whole page of a context as it is now, for the diagnostics folder.
pub struct PageEvidence {
    /// The realm of the read: another document gives another realm.
    pub realm: String,
    /// The page's HTML with what its fields hold (script bodies left out).
    pub html: String,
    /// The visible part of the page.
    pub image: Option<Vec<u8>>,
}

/// Read the page of `context`: a sandboxed copy of its HTML and, when asked, a screenshot of the viewport. Read only and bounded
/// (2 s each): nothing is focused, scrolled, typed or waited for, so the person's input on the page is never held.
pub fn read_page(connection: &mut BidiConnection, context: &str, screenshot: bool) -> Option<PageEvidence> {
    use base64::Engine;
    let deadline = || std::time::Instant::now() + std::time::Duration::from_secs(2);
    let reply = connection.call_before("script.callFunction", json!({
        "target":{"context":context,"sandbox":"ceh-evidence"},"awaitPromise":false,
        "functionDeclaration":include_str!("page-evidence.js")
    }), deadline()).ok()?;
    let html = reply["result"]["value"].as_str()?.to_owned();
    let realm = reply["realm"].as_str()?.to_owned();
    let image = if !screenshot { None } else { connection.call_before("browsingContext.captureScreenshot", json!({
        "context":context, "origin":"viewport", "format":{"type":"image/png"}
    }), deadline()).ok()
        .and_then(|result| result["data"].as_str().filter(|data| data.len() <= 8 * 1024 * 1024)
            .and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).ok()))
        .filter(|bytes| bytes.starts_with(b"\x89PNG\r\n\x1a\n")) };
    Some(PageEvidence { realm, html, image })
}

/// The realm of the document now in `context`, once it has finished loading: another document gives another realm, so
/// a caller can tell a new page from one it already saved without copying it. Read only and bounded (1 s).
pub fn loaded_document(connection: &mut BidiConnection, context: &str) -> Option<String> {
    let reply = connection.call_before("script.evaluate", json!({
        "expression":"document.readyState","target":{"context":context,"sandbox":"ceh-evidence"},"awaitPromise":false
    }), std::time::Instant::now() + std::time::Duration::from_secs(1)).ok()?;
    (reply["result"]["value"] == "complete").then(|| reply["realm"].as_str().map(str::to_owned)).flatten()
}

/// The protection script's cookie for the check is there (`TSPD_101`, set when its script has run on the page).
/// Names only; if the site renames it, nothing is lost but the shortcut (the start wait then runs its full length).
/// The device cookie `TSPD_101_DID` alone does not count, and `f5_cspm` only comes much later on this site.
pub fn challenge_cookies_ready(names: &Value) -> bool {
    names.as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()).any(|n| n == "TSPD_101")
}
