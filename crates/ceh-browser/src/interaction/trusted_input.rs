//! Internal typed-action primitive. Never accepts UI/page-provided selectors or scripts.
use crate::{
    BrowserError, DispatchGate, DispatchOutcome,
    bidi::{BidiConnection, ProtocolError},
    dom::{FrameSource, INSPECT_DOCUMENT, read_document},
    observer::{ObservedPage, PageObserver},
};
use ceh_core::{model::{ActionKind, DocumentGuard, PageKind}, recognition::PageSnapshot};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
const GUARD: &str = include_str!("mutation-guard.js");
/// Resolve an element in the guarded realm, reobserve, then publish one trusted
/// pointer sequence bound to that element reference. No coordinate or JS fallback.
/// Acknowledgement is not evidence of a page transition; the core observes next.
#[derive(Clone, Copy)]
enum TargetOrigin {
    Icp,
    Provider,
}
impl TargetOrigin {
    fn predicate(self) -> &'static str {
        match self {
            Self::Icp => "origin=>origin==='https://icp.administracionelectronica.gob.es'",
            Self::Provider => {
                "origin=>origin==='https://pasarela.clave.gob.es'||origin==='https://pasarela-ident.clave.gob.es'"
            }
        }
    }
}
pub(crate) struct Target<'a> {
    action: ActionKind,
    payload: Value,
    script: &'static str,
    origin: TargetOrigin,
    source: Option<FrameSource>,
    published: Option<&'a mut (dyn FnMut() + Send)>,
}
impl Target<'static> {
    pub fn recovery(payload: Value, source: FrameSource) -> Self {
        Self {
            action: ActionKind::Recovery,
            payload,
            script: include_str!("../recovery/recovery-step.js"),
            origin: TargetOrigin::Icp,
            source: Some(source),
            published: None,
        }
    }
    pub fn icp(action: ActionKind, payload: Value, script: &'static str) -> Self {
        Self {
            action,
            payload,
            script,
            origin: TargetOrigin::Icp,
            source: None,
            published: None,
        }
    }
}
impl<'a> Target<'a> {
    pub fn provider(
        payload: Value,
        script: &'static str,
        published: Option<&'a mut (dyn FnMut() + Send)>,
    ) -> Self {
        Self {
            action: ActionKind::Auth,
            payload,
            script,
            origin: TargetOrigin::Provider,
            source: None,
            published,
        }
    }
}
pub(crate) fn click(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    fresh: ObservedPage,
    target: Target<'_>,
) -> Result<DispatchOutcome, BrowserError> {
    activate(connection, observer, gate, guard, fresh, target, true)
}
pub(crate) fn focus(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    fresh: ObservedPage,
    target: Target<'_>,
) -> Result<DispatchOutcome, BrowserError> {
    activate(connection, observer, gate, guard, fresh, target, false)
}
fn activate(
    connection: &mut BidiConnection,
    observer: &mut PageObserver,
    gate: &DispatchGate,
    guard: &DocumentGuard,
    fresh: ObservedPage,
    target: Target<'_>,
    submission: bool,
) -> Result<DispatchOutcome, BrowserError> {
    let Target {
        action,
        mut payload,
        script: target_script,
        origin,
        source,
        mut published,
    } = target;
    let mut permit = gate.begin_preparation(guard, &fresh.observation, action)?;
    let fill_mode = if payload["fillMode"] == "copy" {
        "copy"
    } else {
        "manual"
    };
    let scoped_document = if let Some(source) = &source {
        if !fresh
            .page
            .sources
            .iter()
            .any(|s| s.context == source.context && s.realm == source.realm)
        {
            return Err(stale("source_missing_from_observation"));
        }
        let document = read_document(connection, &source.context, fill_mode)
            .map_err(|_| unseen("source_read_failed"))?;
        if document.realm != source.realm {
            return Err(stale("source_realm_changed"));
        }
        Some(document)
    } else {
        None
    };
    let snapshot = scoped_document
        .as_ref()
        .map(|d| &d.snapshot)
        .unwrap_or(&fresh.page.snapshot);
    let frame = snapshot.frames.first().ok_or(BrowserError::NoObservation)?;
    let context = source
        .as_ref()
        .or_else(|| fresh.page.sources.first())
        .ok_or(BrowserError::NoObservation)?
        .context
        .clone();
    let realm = source
        .as_ref()
        .map(|s| &s.realm)
        .unwrap_or(&fresh.observation.document);
    let allowed = origin.predicate();
    let declaration = format!(
        "raw=>{{const inspect={INSPECT_DOCUMENT};const validate={GUARD};const operation={target_script};const allowed={allowed};const target=validate(raw,inspect,operation,allowed);return target;}}"
    );
    let declaration = crate::site_script(&declaration).into_owned();
    payload["expectedText"] = json!(frame.text);
    payload["expectedVisible"] = json!(snapshot.visible);
    payload["expectedEndpoint"] = json!(snapshot.endpoint);
    let mut ticket = None;
    // A late answer is awaited before the dispatch lock is taken (see `BidiConnection::settle_late`).
    connection.settle_late();
    let sent=permit.send(&fresh.observation,||{
  let Some(now)=SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d|u64::try_from(d.as_millis()).ok()) else{return DispatchOutcome::NotDispatched;};
  payload["issuedAt"]=json!(now);
  let params=json!({"target":{"realm":realm.as_str()},"awaitPromise":false,"functionDeclaration":declaration,"arguments":[{"type":"string","value":payload.to_string()}]});
  send(connection,"script.callFunction",params,&mut ticket)
 })?;
    let Some(ticket) = ticket else {
        if sent == DispatchOutcome::Unknown {
            permit.complete_step(sent)?;
        }
        return Ok(permit.finish());
    };
    let result = match connection.receive(ticket) {
        Ok(result) => result,
        Err(_) => {
            permit.complete_step(DispatchOutcome::Unknown)?;
            return Ok(permit.finish());
        }
    };
    if result["type"] != "success" {
        permit.complete_step(DispatchOutcome::Unknown)?;
        return Ok(permit.finish());
    }
    if result["result"]["type"] != "node" {
        permit.complete_step(DispatchOutcome::NotDispatched)?;
        return Ok(permit.finish());
    }
    // The node resolved; a person scrolls it into view with the wheel just before the click (below).
    permit.complete_step(DispatchOutcome::Dispatched)?;
    let Some(shared) = result["result"]["sharedId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 1024)
    else {
        return Ok(DispatchOutcome::NotDispatched);
    };
    let shared = shared.to_owned();
    permit.finish();
    // Scroll with the wheel first: the observation that authorizes the click is then taken after the page
    // has moved, so a handler that changed the form while scrolling is seen and refused.
    let before = element_geometry(connection, realm, &shared);
    scroll_with_wheel(connection, &context, realm, &shared, &before);
    let current = observer
        .observe(connection, fill_mode)
        .map_err(|_| unseen("second_observation_failed"))?;
    let text_changed = current.page.snapshot.visible != fresh.page.snapshot.visible
        || current.page.snapshot.frames.first().map(|f| &f.text)
            != fresh.page.snapshot.frames.first().map(|f| &f.text);
    // A focus click submits nothing. When scrolling only changed the page's text (the site's sticky header, a
    // banner that went away) and the document, its kind and its address are the same, the click goes ahead
    // against this new read: the step script resolves the field again and must find the very same element.
    let same_page = source.is_none()
        && current.observation.document == fresh.observation.document
        && current.observation.kind == fresh.observation.kind
        && current.page.snapshot.official;
    // A clock on the page (the site's header shows one on the form) ticked between the two reads: only digits
    // changed. A submission goes ahead too; any other change of the text still stops it.
    let clock_ticked = same_page
        && current.page.snapshot.visible == fresh.page.snapshot.visible
        && only_numbers_differ(
            current.page.snapshot.frames.first().map_or("", |f| f.text.as_str()),
            fresh.page.snapshot.frames.first().map_or("", |f| f.text.as_str()),
        );
    let same_page_moved = (!submission && same_page) || clock_ticked;
    if current.page.snapshot.endpoint != fresh.page.snapshot.endpoint || (text_changed && !same_page_moved) {
        return Err(stale(describe_change(current.observation.kind, &fresh.page.snapshot, &current.page.snapshot)));
    }
    if text_changed {
        let frame = current.page.snapshot.frames.first().ok_or(BrowserError::NoObservation)?;
        payload["expectedText"] = json!(frame.text);
        payload["expectedVisible"] = json!(current.page.snapshot.visible);
    }
    if let Some(source) = &source {
        if current.observation.document != guard.document
            || current.observation.kind != guard.expected_page
            || !current
                .page
                .sources
                .iter()
                .any(|s| s.context == source.context && s.realm == source.realm)
        {
            return Err(stale("document_kind_or_source_changed"));
        }
        let document = read_document(connection, &source.context, fill_mode)
            .map_err(|_| unseen("source_reread_failed"))?;
        if document.realm != source.realm
            || document.snapshot.endpoint != snapshot.endpoint
            || document.snapshot.visible != snapshot.visible
            || document.snapshot.frames.first().map(|f| &f.text)
                != snapshot.frames.first().map(|f| &f.text)
        {
            return Err(stale("source_text_or_realm_changed"));
        }
    }
    // The page has scrolled and been observed again; the target check of the step script (the element and, for the
    // contact step, the typed values) runs once more. A scroll handler that changed a value, or a different
    // element under the same selector, stops the click here.
    let again = resolve_target(connection, realm, &declaration, &payload);
    if !still_the_same_target(connection, realm, &shared, again.as_deref()) {
        return Err(stale("target_changed_after_scroll"));
    }
    let mut permit = if submission {
        gate.begin(guard, &current.observation, action)?
    } else {
        gate.begin_preparation(guard, &current.observation, action)?
    };
    let geometry = element_geometry(connection, realm, &shared);
    let plan = connection.plan_click(&context, pointer_seed(), geometry.reach, geometry.size, geometry.centre, 1.0);
    let params = json!({"context":context,"actions":[{"type":"pointer","id":"ceh-pointer","parameters":{"pointerType":"mouse"},"actions":click_actions(&shared, &plan)}]});
    let mut ticket = None;
    // A late answer is awaited before the dispatch lock is taken (see `BidiConnection::settle_late`).
    connection.settle_late();
    let sent = permit.send(&current.observation, || {
        send(connection, "input.performActions", params, &mut ticket)
    })?;
    // Notify outside the authority lock and before waiting for a possible native
    // certificate dialog. Hook is trusted, bounded controller bookkeeping only.
    if sent == DispatchOutcome::Unknown
        && let Some(hook) = published.as_mut()
    {
        hook();
    }
    let Some(ticket) = ticket else {
        if sent == DispatchOutcome::Unknown {
            permit.complete_step(sent)?;
        }
        return Ok(permit.finish());
    };
    let outcome = match connection.receive(ticket) {
        Ok(_) => DispatchOutcome::Dispatched,
        // Chrome: the gesture stopped before the button or key went down; the page got no click or key.
        Err(ProtocolError::NotPerformed) => DispatchOutcome::NotDispatched,
        Err(_) => DispatchOutcome::Unknown,
    };
    permit.complete_step(outcome)?;
    Ok(permit.finish())
}
thread_local! {
    static STALE_REASON: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
/// Why the last click was refused as stale (which check), for the diagnostics timeline; read once.
pub fn take_stale_reason() -> Option<String> {
    STALE_REASON.with(|r| r.borrow_mut().take())
}
fn stale(reason: impl Into<String>) -> BrowserError {
    STALE_REASON.with(|r| *r.borrow_mut() = Some(reason.into()));
    BrowserError::StaleDocument
}
fn unseen(reason: &'static str) -> BrowserError {
    STALE_REASON.with(|r| *r.borrow_mut() = Some(reason.to_owned()));
    BrowserError::NoObservation
}
/// Whether two page texts are the same once every run of digits is taken as one number (`9:59` and `10:00` match).
fn only_numbers_differ(a: &str, b: &str) -> bool {
    fn shape(text: &str) -> impl Iterator<Item = char> + '_ {
        let mut previous_digit = false;
        text.chars().filter_map(move |c| {
            let digit = c.is_ascii_digit();
            let keep = !(digit && previous_digit);
            previous_digit = digit;
            keep.then_some(if digit { '#' } else { c })
        })
    }
    shape(a).eq(shape(b))
}
/// Which part of the page read changed between two reads: lengths, where the text first differs and, for the
/// public error pages only (no personal data there), a short snippet of both sides.
fn describe_change(kind: PageKind, before: &PageSnapshot, after: &PageSnapshot) -> String {
    let (a, b) = (before.frames.first().map_or("", |f| f.text.as_str()), after.frames.first().map_or("", |f| f.text.as_str()));
    let at = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let mut text = format!(
        "page changed: text_equal={} numbers_only={} visible_equal={} endpoint_equal={} len={}->{} first_diff={at}",
        a == b, only_numbers_differ(a, b), before.visible == after.visible, before.endpoint == after.endpoint, a.chars().count(), b.chars().count()
    );
    if matches!(kind, PageKind::Expired | PageKind::ServerError | PageKind::Blocked | PageKind::RateLimited) {
        let cut = |t: &str| t.chars().skip(at.saturating_sub(20)).take(60).collect::<String>();
        text.push_str(&format!(" before={:?} after={:?}", cut(a), cut(b)));
    } else {
        // Other pages may show personal data: only the shape of the change, letters as `a`, digits as `9`.
        let cut = |t: &str| t.chars().skip(at.saturating_sub(20)).take(60).map(masked).collect::<String>();
        text.push_str(&format!(" shape_before={:?} shape_after={:?}", cut(a), cut(b)));
    }
    text
}
fn masked(c: char) -> char {
    if c.is_alphabetic() { 'a' } else if c.is_numeric() { '9' } else { c }
}
/// The cursor travels the planned path to a point inside the element, hovers, presses and releases there.
pub(crate) fn click_actions(shared: &str, plan: &ceh_core::input::ClickPlan) -> Vec<Value> {
    let origin = json!({"type":"element","element":{"sharedId":shared}});
    let mut actions: Vec<Value> = plan
        .moves
        .iter()
        .map(|step| json!({"type":"pointerMove","duration":step.ms,"x":step.x,"y":step.y,"origin":origin}))
        .collect();
    actions.push(json!({"type":"pause","duration":plan.hover_ms}));
    actions.push(json!({"type":"pointerDown","button":0}));
    actions.push(json!({"type":"pause","duration":plan.press_ms}));
    actions.push(json!({"type":"pointerUp","button":0}));
    actions
}
/// Where the element is and how much room the cursor has around it inside the viewport. `None` fields stay
/// unknown when the geometry cannot be read: the click then collapses onto the centre.
struct ElementGeometry {
    viewport_width: f64,
    viewport_height: f64,
    reach: ceh_core::input::Reach,
    size: ceh_core::input::ElementBox,
    centre: Option<(f64, f64)>,
}
fn element_geometry(connection: &mut BidiConnection, realm: &ceh_core::model::DocumentId, shared: &str) -> ElementGeometry {
    let unknown = ElementGeometry {
        viewport_width: 0.0,
        viewport_height: 0.0,
        reach: ceh_core::input::Reach { left: 0, right: 0, up: 0, down: 0 },
        size: ceh_core::input::ElementBox { width: 0.0, height: 0.0 },
        centre: None,
    };
    let params = json!({"target":{"realm":realm.as_str()},"awaitPromise":false,"arguments":[{"sharedId":shared}],
        "functionDeclaration":"el=>{const r=el.getBoundingClientRect();const w=document.documentElement.clientWidth,h=document.documentElement.clientHeight;const cx=r.left+r.width/2,cy=r.top+r.height/2;return JSON.stringify([cx,w-cx,cy,h-cy,r.width,r.height]);}"});
    let Ok(result) = connection.call("script.callFunction", params) else { return unknown };
    let Some(v) = result["result"]["value"].as_str().and_then(|t| serde_json::from_str::<Vec<f64>>(t).ok()).filter(|v| v.len() == 6) else { return unknown };
    let room = |v: f64| (v.floor() as i32 - 2).max(0);
    ElementGeometry {
        viewport_width: v[0] + v[1],
        viewport_height: v[2] + v[3],
        reach: ceh_core::input::Reach { left: room(v[0]), right: room(v[1]), up: room(v[2]), down: room(v[3]) },
        size: ceh_core::input::ElementBox { width: v[4], height: v[5] },
        centre: Some((v[0], v[2])),
    }
}
/// Runs the target resolution of a step script again and returns the element it names (`None` when the script
/// refuses: the page no longer matches what was observed).
fn resolve_target(connection: &mut BidiConnection, realm: &ceh_core::model::DocumentId, declaration: &str, payload: &Value) -> Option<String> {
    let issued = SystemTime::now().duration_since(UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok())?;
    let mut payload = payload.clone();
    payload["issuedAt"] = json!(issued);
    let params = json!({"target":{"realm":realm.as_str()},"awaitPromise":false,"functionDeclaration":declaration,"arguments":[{"type":"string","value":payload.to_string()}]});
    let result = connection.call("script.callFunction", params).ok()?;
    (result["type"] == "success" && result["result"]["type"] == "node").then(|| result["result"]["sharedId"].as_str().map(str::to_owned)).flatten()
}
fn still_the_same_target(connection: &mut BidiConnection, realm: &ceh_core::model::DocumentId, first: &str, again: Option<&str>) -> bool {
    let Some(again) = again else { return false };
    again == first
        || connection
            .call("script.callFunction", json!({"target":{"realm":realm.as_str()},"awaitPromise":false,"functionDeclaration":"(a,b)=>a===b","arguments":[{"sharedId":first},{"sharedId":again}]}))
            .is_ok_and(|r| r["result"]["value"] == true)
}
thread_local! {
    static SCROLL_FALLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// Whether the last click had to fall back to `scrollIntoView` because the wheel did not bring the element
/// into view (diagnostics); read once.
pub fn take_scroll_fallback() -> bool {
    SCROLL_FALLBACK.with(|f| f.replace(false))
}
/// Scrolls the page with wheel notches until the element is comfortably in view. A script's `scrollIntoView`
/// leaves a scroll with no wheel behind it, which is not what a person produces. When the wheel did not get
/// there (a scroll container that ignores it) the instant scroll is the last resort and is recorded.
/// Returns whether the page was scrolled.
fn scroll_with_wheel(connection: &mut BidiConnection, context: &str, realm: &ceh_core::model::DocumentId, shared: &str, geometry: &ElementGeometry) -> bool {
    let Some((cx, cy)) = geometry.centre else { return false };
    // The wheel only scrolls vertically here: a target to the left or right of the page is brought into view
    // the instant way (and the fallback is recorded).
    if cx < 0.0 || cx > geometry.viewport_width {
        SCROLL_FALLBACK.with(|f| f.set(true));
        let params = json!({"target":{"realm":realm.as_str()},"awaitPromise":false,"arguments":[{"sharedId":shared}],
            "functionDeclaration":"el=>{el.scrollIntoView({block:'center',inline:'center',behavior:'instant'});}"});
        let _ = connection.call("script.callFunction", params);
        return true;
    }
    let seed = pointer_seed() ^ 0x5352;
    let needed = ceh_core::input::scroll_needed(seed, cy, geometry.size.height, geometry.viewport_height);
    if needed == 0 {
        return false;
    }
    // A target pinned to the window (the site's cookie banner at the bottom edge) does not move with the page:
    // the wheel only scrolls the page under it, the site's header changes, and the click is then refused as a
    // changed page. It is already where a person would click it.
    if (0.0..=geometry.viewport_height).contains(&cy) && pinned_to_window(connection, realm, shared) {
        return false;
    }
    let (x, y) = connection.cursor().unwrap_or((cx, geometry.viewport_height / 2.0));
    let (x, y) = (x.round().max(1.0) as i64, y.round().clamp(1.0, (geometry.viewport_height - 1.0).max(1.0)) as i64);
    // Chunks of 20 notches: one command must finish well inside the 5 s command timeout, which a timed-out
    // command would otherwise poison.
    let notches = ceh_core::input::wheel_plan(seed, needed, connection.scroll_pause());
    for chunk in notches.chunks(20) {
        let mut actions = Vec::new();
        for notch in chunk {
            actions.push(json!({"type":"scroll","x":x,"y":y,"deltaX":0,"deltaY":notch.delta,"duration":0,"origin":"viewport"}));
            actions.push(json!({"type":"pause","duration":notch.pause_ms}));
        }
        let params = json!({"context":context,"actions":[{"type":"wheel","id":"ceh-wheel","actions":actions}]});
        if connection.call("input.performActions", params).is_err() {
            break;
        }
    }
    // Smooth scrolling (Chrome) keeps going after the last notch: wait until the element stops moving.
    let mut after = element_geometry(connection, realm, shared);
    for _ in 0..15 {
        std::thread::sleep(std::time::Duration::from_millis(80));
        let next = element_geometry(connection, realm, shared);
        let settled = next.centre.zip(after.centre).is_some_and(|(a, b)| (a.1 - b.1).abs() < 0.5);
        after = next;
        if settled {
            break;
        }
    }
    if let Some((_, cy)) = after.centre
        && ceh_core::input::scroll_needed(seed, cy, after.size.height, after.viewport_height) != 0
    {
        SCROLL_FALLBACK.with(|f| f.set(true));
        let params = json!({"target":{"realm":realm.as_str()},"awaitPromise":false,"arguments":[{"sharedId":shared}],
            "functionDeclaration":"el=>{el.scrollIntoView({block:'center',inline:'nearest',behavior:'instant'});}"});
        let _ = connection.call("script.callFunction", params);
    }
    true
}
/// Whether the element or one of its ancestors is `position: fixed`. Unknown (no answer) counts as not pinned.
fn pinned_to_window(connection: &mut BidiConnection, realm: &ceh_core::model::DocumentId, shared: &str) -> bool {
    let params = json!({"target":{"realm":realm.as_str()},"awaitPromise":false,"arguments":[{"sharedId":shared}],
        "functionDeclaration":"el=>{for(let n=el;n&&n.nodeType===1;n=n.parentElement){if(getComputedStyle(n).position==='fixed')return true;}return false;}"});
    connection
        .call("script.callFunction", params)
        .ok()
        .and_then(|result| result["result"]["value"].as_bool())
        .unwrap_or(false)
}
/// A person's click on an element that a booking step found (Telegram booking): the wheel brings it into view,
/// then the cursor travels a planned path from where it was, hovers, presses and releases inside the element,
/// exactly as the search's own clicks do. Never a jump to the element's centre with an instant press.
/// Returns whether the browser took the gesture.
/// `pace` is the share of the usual travel time ([`ceh_core::input::HURRIED_PACE`] when racing for a free time).
pub(crate) fn person_click(connection: &mut BidiConnection, context: &str, realm: &ceh_core::model::DocumentId, shared: &str, pace: f64) -> bool {
    person_click_while(connection, context, realm, shared, pace, || true)
}
/// [`person_click`] that is dropped when `still` turns false while the element is scrolled into view or the press
/// planned: it is sent only if the booking is still on and in time after both.
pub(crate) fn person_click_while(
    connection: &mut BidiConnection, context: &str, realm: &ceh_core::model::DocumentId, shared: &str, pace: f64,
    still: impl Fn() -> bool,
) -> bool {
    let before = element_geometry(connection, realm, shared);
    if before.centre.is_none() {
        return false;
    }
    scroll_with_wheel(connection, context, realm, shared, &before);
    let geometry = element_geometry(connection, realm, shared);
    if geometry.centre.is_none() || !still() {
        return false;
    }
    let plan = connection.plan_click(context, pointer_seed(), geometry.reach, geometry.size, geometry.centre, pace);
    // Planning reads the page too: the booking may have ended meanwhile, and then the planned end point is not claimed.
    if !still() {
        connection.forget_cursor();
        return false;
    }
    let params = json!({"context":context,"actions":[{"type":"pointer","id":"ceh-pointer","parameters":{"pointerType":"mouse"},"actions":click_actions(shared, &plan)}]});
    performed(connection, params)
}
/// Sends a pointer gesture; when the browser does not take it, the tracked cursor no longer claims its end point.
fn performed(connection: &mut BidiConnection, params: Value) -> bool {
    let taken = connection.call("input.performActions", params).is_ok();
    if !taken {
        connection.forget_cursor();
    }
    taken
}
/// The cursor travels to the element and rests over it, without a press, so the click that follows is short.
/// Only an element already in view is approached: the page is never scrolled for it. Returns whether it moved.
pub(crate) fn person_hover(connection: &mut BidiConnection, context: &str, realm: &ceh_core::model::DocumentId, shared: &str) -> bool {
    let geometry = element_geometry(connection, realm, shared);
    let in_view = geometry.reach.left > 0 && geometry.reach.right > 0 && geometry.reach.up > 0 && geometry.reach.down > 0;
    if geometry.centre.is_none() || !in_view {
        return false;
    }
    let plan = connection.plan_click(context, pointer_seed(), geometry.reach, geometry.size, geometry.centre, 1.0);
    let origin = json!({"type":"element","element":{"sharedId":shared}});
    let moves: Vec<Value> = plan.moves.iter()
        .map(|step| json!({"type":"pointerMove","duration":step.ms,"x":step.x,"y":step.y,"origin":origin}))
        .collect();
    let params = json!({"context":context,"actions":[{"type":"pointer","id":"ceh-pointer","parameters":{"pointerType":"mouse"},"actions":moves}]});
    performed(connection, params)
}
/// Selects all and deletes in the focused field with the platform shortcut, keys held and paused like a person's.
pub(crate) fn person_clear(connection: &mut BidiConnection, context: &str) -> bool {
    let mut actions = vec![json!({"type":"pause","duration":180})];
    for action in clear_actions(cfg!(target_os = "macos")) {
        actions.push(action);
        actions.push(json!({"type":"pause","duration":70}));
    }
    connection.call("input.performActions", json!({"context":context,"actions":[{"type":"key","id":"ceh-keyboard","actions":actions}]})).is_ok()
}
/// Types `text` into the focused field in a person's rhythm around `median_ms` per key (the profile's typing
/// timing): a wait after focus, every key held and a varied pause after it. Returns whether the browser took it.
pub(crate) fn person_type(connection: &mut BidiConnection, context: &str, text: &str, median_ms: u64) -> bool {
    let rhythm = ceh_core::input::typing_rhythm(pointer_seed(), median_ms, text.chars().count());
    let mut actions = Vec::new();
    if rhythm.first_ms > 0 {
        actions.push(json!({"type":"pause","duration":rhythm.first_ms}));
    }
    for (value, stroke) in text.chars().zip(&rhythm.keys) {
        actions.extend(key_actions(value, stroke.hold_ms));
        if stroke.pause_ms > 0 {
            actions.push(json!({"type":"pause","duration":stroke.pause_ms}));
        }
    }
    connection.call("input.performActions", json!({"context":context,"actions":[{"type":"key","id":"ceh-keyboard","actions":actions}]})).is_ok()
}
fn pointer_seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}
fn send(
    connection: &mut BidiConnection,
    method: &str,
    params: Value,
    ticket: &mut Option<crate::bidi::Ticket>,
) -> DispatchOutcome {
    match connection.send(method, params) {
        Ok(value) => {
            *ticket = Some(value);
            DispatchOutcome::Unknown
        }
        Err(ProtocolError::InvalidData | ProtocolError::PendingCommand) => {
            DispatchOutcome::NotDispatched
        }
        Err(_) => DispatchOutcome::Unknown,
    }
}

pub(crate) fn key(
    connection: &mut BidiConnection,
    permit: &mut crate::ActionPermit,
    fresh: &ObservedPage,
    value: char,
    hold_ms: u64,
) -> Result<DispatchOutcome, BrowserError> {
    perform_keys(connection, permit, fresh, key_actions(value, hold_ms))
}
/// A key press: down, held for `hold_ms` (a person's finger does not lift at once), then up.
pub(crate) fn key_actions(value: char, hold_ms: u64) -> Vec<Value> {
    let mut actions = vec![json!({"type":"keyDown","value":value.to_string()})];
    if hold_ms > 0 {
        actions.push(json!({"type":"pause","duration":hold_ms}));
    }
    actions.push(json!({"type":"keyUp","value":value.to_string()}));
    actions
}
/// Key actions that type `text` one character at a time (a select's type-ahead needs them in one chain).
const BACKSPACE: &str = "\u{E003}";
const META: &str = "\u{E03D}";
const CONTROL: &str = "\u{E009}";
/// Key actions that select the whole field and delete it: the platform modifier held around `a`, then Backspace.
pub(crate) fn clear_actions(mac: bool) -> Vec<Value> {
    let modifier = if mac { META } else { CONTROL };
    vec![
        json!({"type":"keyDown","value":modifier}),
        json!({"type":"keyDown","value":"a"}),
        json!({"type":"keyUp","value":"a"}),
        json!({"type":"keyUp","value":modifier}),
        json!({"type":"keyDown","value":BACKSPACE}),
        json!({"type":"keyUp","value":BACKSPACE}),
    ]
}
/// Select-all and delete in the focused field with the browser's own keyboard input.
pub(crate) fn clear_field(
    connection: &mut BidiConnection,
    permit: &mut crate::ActionPermit,
    fresh: &ObservedPage,
) -> Result<DispatchOutcome, BrowserError> {
    perform_keys(connection, permit, fresh, clear_actions(cfg!(target_os = "macos")))
}
fn perform_keys(
    connection: &mut BidiConnection,
    permit: &mut crate::ActionPermit,
    fresh: &ObservedPage,
    actions: Vec<Value>,
) -> Result<DispatchOutcome, BrowserError> {
    let context = &fresh
        .page
        .sources
        .first()
        .ok_or(BrowserError::NoObservation)?
        .context;
    let params = json!({"context":context,"actions":[{"type":"key","id":"ceh-keyboard","actions":actions}]});
    let mut ticket = None;
    // A late answer is awaited before the dispatch lock is taken (see `BidiConnection::settle_late`).
    connection.settle_late();
    let sent = permit.send(&fresh.observation, || {
        send(connection, "input.performActions", params, &mut ticket)
    })?;
    let Some(ticket) = ticket else {
        if sent == DispatchOutcome::Unknown {
            permit.complete_step(sent)?;
        }
        return Ok(sent);
    };
    let outcome = match connection.receive(ticket) {
        Ok(_) => DispatchOutcome::Dispatched,
        // Chrome: the gesture stopped before the button or key went down; the page got no click or key.
        Err(ProtocolError::NotPerformed) => DispatchOutcome::NotDispatched,
        Err(_) => DispatchOutcome::Unknown,
    };
    permit.complete_step(outcome)?;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_click_moves_along_a_curve_hovers_then_presses_inside_the_element() {
        let plan = ceh_core::input::click_plan(42, ceh_core::input::Reach { left: 500, right: 500, up: 500, down: 500 }, ceh_core::input::ElementBox { width: 120.0, height: 30.0 }, Some((200, 90)));
        let actions = super::click_actions("node-1", &plan);
        let moves: Vec<_> = actions.iter().filter(|a| a["type"] == "pointerMove").collect();
        assert!(moves.len() >= 8, "several moves, not one jump");
        assert!(moves.iter().all(|m| m["origin"]["element"]["sharedId"] == "node-1"));
        let last = moves.last().unwrap();
        assert_eq!((last["x"].as_i64(), last["y"].as_i64()), (Some(plan.end.0 as i64), Some(plan.end.1 as i64)));
        let tail: Vec<_> = actions.iter().rev().take(4).map(|a| (a["type"].as_str().unwrap(), a["duration"].as_u64())).collect();
        assert_eq!(tail, [("pointerUp", None), ("pause", Some(plan.press_ms)), ("pointerDown", None), ("pause", Some(plan.hover_ms))]);
    }

    use super::*;
    /// A click no step prepared for (a recovery click, a booking asked for from Telegram) still finds out that the
    /// page is hidden and takes the short path there.
    #[test]
    fn every_click_reads_whether_the_page_is_hidden_before_it_is_planned() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let mut seen = Vec::new();
            for state in ["visible", "hidden"] {
                let asked: Value = serde_json::from_str(&ws.read().unwrap().into_text().unwrap()).unwrap();
                seen.push((asked["method"].as_str().unwrap().to_owned(), asked["params"]["target"]["context"].as_str().unwrap().to_owned()));
                let answer = json!({"type":"success","id":asked["id"],"result":{"realm":"r","result":{"type":"string","value":state}}});
                ws.send(tungstenite::Message::Text(answer.to_string().into())).unwrap();
            }
            seen
        });
        let mut connection = BidiConnection::connect(address, std::time::Duration::from_secs(2)).unwrap();
        let reach = ceh_core::input::Reach { left: 500, right: 500, up: 500, down: 500 };
        let size = ceh_core::input::ElementBox { width: 120.0, height: 30.0 };
        let shown = connection.plan_click("page-1", 42, reach, size, Some((200.0, 90.0)), 1.0);
        assert!(shown.moves.len() > ceh_core::input::HIDDEN_PAGE_MOVES, "the full path on a shown page");
        connection.forget_cursor();
        let hidden = connection.plan_click("page-1", 42, reach, size, Some((200.0, 90.0)), 1.0);
        assert!(hidden.moves.len() <= ceh_core::input::HIDDEN_PAGE_MOVES, "{} moves on a hidden page", hidden.moves.len());
        let seen = server.join().unwrap();
        assert!(seen.iter().all(|(method, context)| method == "script.evaluate" && context == "page-1"), "{seen:?}");
    }
    #[test]
    fn a_ticking_clock_is_the_only_change_numbers_may_make() {
        assert!(super::only_numbers_differ("Tiempo 9:59 CITA PREVIA", "Tiempo 10:00 CITA PREVIA"));
        assert!(super::only_numbers_differ("same", "same"));
        assert!(!super::only_numbers_differ("Tiempo 9:59 CITA", "Tiempo 9:59 CITAS"));
        assert!(!super::only_numbers_differ("NIE Y1234", "NIE X1234"));
        assert!(!super::only_numbers_differ("12 citas", "citas"));
    }
    const TALL_PAGE: &str = "<!doctype html><title>t</title><body style='margin:0'><div style='height:3000px'>spacer</div><button id='b' style='height:40px;width:160px'>go</button><div style='height:800px'></div><script>const note=k=>document.documentElement.setAttribute('data-log',(document.documentElement.getAttribute('data-log')||'')+k+',');addEventListener('wheel',()=>note('wheel'),{passive:true});addEventListener('scroll',()=>note('scroll'),{passive:true});</script>";
    /// A button 3000 px down is reached by wheel notches: the page sees `wheel` before every `scroll`.
    fn wheel_scrolls_to_a_button_below_the_screen(mut browser: crate::firefox::OwnedFirefox) {
        let context = browser.context().to_owned();
        let url = format!("data:text/html;base64,{}", base64_encode(TALL_PAGE.as_bytes()));
        browser.connection().call("browsingContext.navigate", json!({"context":context,"url":url,"wait":"complete"})).unwrap();
        let node = browser.connection().call("script.evaluate", json!({"expression":"document.getElementById('b')","target":{"context":context},"awaitPromise":false,"resultOwnership":"root"})).unwrap();
        let shared = node["result"]["sharedId"].as_str().unwrap().to_owned();
        let realm = ceh_core::model::DocumentId::new(node["realm"].as_str().unwrap()).unwrap();
        let geometry = element_geometry(browser.connection(), &realm, &shared);
        assert!(geometry.centre.unwrap().1 > geometry.viewport_height, "below the fold to begin with");
        assert!(scroll_with_wheel(browser.connection(), &context, &realm, &shared, &geometry));
        let after = element_geometry(browser.connection(), &realm, &shared);
        let (_, y) = after.centre.unwrap();
        assert!(y > 0.0 && y < after.viewport_height, "in view now: {y} of {}", after.viewport_height);
        assert!(!take_scroll_fallback(), "the wheel was enough");
        let log = browser.connection().call("script.evaluate", json!({"expression":"document.documentElement.getAttribute('data-log')||''","target":{"context":context},"awaitPromise":false})).unwrap();
        let log: Vec<String> = log["result"]["value"].as_str().unwrap().split(',').filter(|e| !e.is_empty()).map(str::to_owned).collect();
        assert!(log.iter().filter(|e| *e == "wheel").count() >= 10, "{log:?}");
        assert_eq!(log.first().map(String::as_str), Some("wheel"), "the first scroll is caused by a wheel: {log:?}");
        let _ = browser.stop();
    }
    /// A button 3000 px to the right is brought into view (the wheel is vertical only) and the fallback is recorded.
    fn horizontal_target_is_scrolled_into_view(mut browser: crate::firefox::OwnedFirefox) {
        let context = browser.context().to_owned();
        let page = "<!doctype html><title>t</title><body style='margin:0'><div style='width:5000px;height:120px;position:relative'><button id='b' style='position:absolute;left:3000px;top:20px;width:160px;height:40px'>go</button></div>";
        let url = format!("data:text/html;base64,{}", base64_encode(page.as_bytes()));
        browser.connection().call("browsingContext.navigate", json!({"context":context,"url":url,"wait":"complete"})).unwrap();
        let node = browser.connection().call("script.evaluate", json!({"expression":"document.getElementById('b')","target":{"context":context},"awaitPromise":false,"resultOwnership":"root"})).unwrap();
        let shared = node["result"]["sharedId"].as_str().unwrap().to_owned();
        let realm = ceh_core::model::DocumentId::new(node["realm"].as_str().unwrap()).unwrap();
        let before = element_geometry(browser.connection(), &realm, &shared);
        assert!(before.centre.unwrap().0 > before.viewport_width, "off the right edge to begin with");
        let _ = take_scroll_fallback();
        assert!(scroll_with_wheel(browser.connection(), &context, &realm, &shared, &before));
        let after = element_geometry(browser.connection(), &realm, &shared);
        let x = after.centre.unwrap().0;
        assert!(x > 0.0 && x < after.viewport_width, "in view now: {x} of {}", after.viewport_width);
        assert!(take_scroll_fallback(), "the instant scroll is recorded");
        let _ = browser.stop();
    }
    #[test]
    #[ignore = "launches the installed Firefox"]
    fn firefox_scrolls_a_horizontally_offscreen_target_into_view() {
        use crate::firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease};
        let Ok(installation) = FirefoxInstallation::discover() else { return crate::skip_missing_browser("Firefox") };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary(runtime.path()).unwrap();
        horizontal_target_is_scrolled_into_view(OwnedFirefox::start(&installation, lease, false, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
    fn base64_encode(bytes: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= chunk.len() { out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char) } else { out.push('=') }
            }
        }
        out
    }
    #[test]
    #[ignore = "launches the installed Firefox"]
    fn firefox_scrolls_with_the_wheel_before_a_click() {
        use crate::firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease};
        let Ok(installation) = FirefoxInstallation::discover() else { return crate::skip_missing_browser("Firefox") };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary(runtime.path()).unwrap();
        wheel_scrolls_to_a_button_below_the_screen(OwnedFirefox::start(&installation, lease, false, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
    #[test]
    #[ignore = "launches the installed Chrome"]
    fn chrome_scrolls_with_the_wheel_before_a_click() {
        use crate::firefox::{OwnedFirefox, ProfileKind, ProfileLease};
        let Ok(installation) = crate::chromium::ChromiumInstallation::discover(ProfileKind::Chrome) else { return crate::skip_missing_browser("Chrome") };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary_kind(runtime.path(), ProfileKind::Chrome).unwrap();
        wheel_scrolls_to_a_button_below_the_screen(OwnedFirefox::start_chromium(&installation, lease, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
    /// The site's cookie banner: pinned to the bottom edge of a page longer than the window, under a header that
    /// changes once the page scrolls. The wheel cannot bring a pinned element anywhere, and scrolling the page
    /// under it changed the header text, so the click was refused as a changed page and the search waited for a
    /// person (issue #70, Windows laptops). The page must stay where it is and the banner be clickable.
    const PINNED_BANNER_PAGE: &str = "<!doctype html><title>t</title><body style='margin:0'><header id='h' style='position:sticky;top:0;background:#fff'>Sede electronica</header><div style='height:3000px'>content</div><div id='bar' style='position:fixed;bottom:0;left:0;right:0;height:36px;background:#eee'>Utilizamos cookies <a id='ok' href='#' onclick='this.parentNode.remove();return false'>Acepto</a></div><script>addEventListener('scroll',()=>{document.getElementById('h').textContent=scrollY>40?'Sede electronica INICIO PROCEDIMIENTOS':'Sede electronica';},{passive:true});</script>";
    fn a_pinned_banner_is_clicked_where_it_is(mut browser: crate::firefox::OwnedFirefox) {
        let context = browser.context().to_owned();
        let url = format!("data:text/html;base64,{}", base64_encode(PINNED_BANNER_PAGE.as_bytes()));
        browser.connection().call("browsingContext.navigate", json!({"context":context,"url":url,"wait":"complete"})).unwrap();
        let node = browser.connection().call("script.evaluate", json!({"expression":"document.getElementById('ok')","target":{"context":context},"awaitPromise":false,"resultOwnership":"root"})).unwrap();
        let shared = node["result"]["sharedId"].as_str().unwrap().to_owned();
        let realm = ceh_core::model::DocumentId::new(node["realm"].as_str().unwrap()).unwrap();
        let geometry = element_geometry(browser.connection(), &realm, &shared);
        let (_, cy) = geometry.centre.unwrap();
        assert_ne!(
            ceh_core::input::scroll_needed(1, cy, geometry.size.height, geometry.viewport_height),
            0,
            "the banner sits in the edge zone where a plain target would be scrolled: {cy} of {}",
            geometry.viewport_height
        );
        let _ = take_scroll_fallback();
        assert!(!scroll_with_wheel(browser.connection(), &context, &realm, &shared, &geometry), "a pinned target is not scrolled to");
        assert!(!take_scroll_fallback());
        let state = browser.connection().call("script.evaluate", json!({"expression":"JSON.stringify([scrollY, document.getElementById('h').textContent])","target":{"context":context},"awaitPromise":false})).unwrap();
        assert_eq!(state["result"]["value"], json!("[0,\"Sede electronica\"]"), "the page and its header did not move");
        let _ = browser.stop();
    }
    #[test]
    #[ignore = "launches the installed Firefox"]
    fn firefox_does_not_scroll_the_page_under_a_pinned_banner() {
        use crate::firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease};
        let Ok(installation) = FirefoxInstallation::discover() else { return crate::skip_missing_browser("Firefox") };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary(runtime.path()).unwrap();
        a_pinned_banner_is_clicked_where_it_is(OwnedFirefox::start(&installation, lease, false, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
    #[test]
    #[ignore = "launches the installed Chrome"]
    fn chrome_does_not_scroll_the_page_under_a_pinned_banner() {
        use crate::firefox::{OwnedFirefox, ProfileKind, ProfileLease};
        let Ok(installation) = crate::chromium::ChromiumInstallation::discover(ProfileKind::Chrome) else { return crate::skip_missing_browser("Chrome") };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary_kind(runtime.path(), ProfileKind::Chrome).unwrap();
        a_pinned_banner_is_clicked_where_it_is(OwnedFirefox::start_chromium(&installation, lease, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
    /// The same element resolved twice is the same target even when the browser hands out a new handle for it
    /// (CDP object ids change on every evaluation); another element is not.
    fn the_same_element_is_recognised_across_resolutions(mut browser: crate::firefox::OwnedFirefox) {
        let context = browser.context().to_owned();
        let page = "<!doctype html><title>t</title><body><button id='a'>a</button><button id='b'>b</button>";
        let url = format!("data:text/html;base64,{}", base64_encode(page.as_bytes()));
        browser.connection().call("browsingContext.navigate", json!({"context":context,"url":url,"wait":"complete"})).unwrap();
        let node = browser.connection().call("script.evaluate", json!({"expression":"document.body","target":{"context":context},"awaitPromise":false,"resultOwnership":"root"})).unwrap();
        let realm = ceh_core::model::DocumentId::new(node["realm"].as_str().unwrap()).unwrap();
        let declaration = "p=>document.getElementById(JSON.parse(p).id)";
        let mut resolve = |id: &str| resolve_target(browser.connection(), &realm, declaration, &json!({"id":id})).unwrap();
        let (first, again, other) = (resolve("a"), resolve("a"), resolve("b"));
        assert!(still_the_same_target(browser.connection(), &realm, &first, Some(&again)));
        assert!(!still_the_same_target(browser.connection(), &realm, &first, Some(&other)));
        assert!(!still_the_same_target(browser.connection(), &realm, &first, None));
        let _ = browser.stop();
    }
    #[test]
    #[ignore = "launches the installed Chrome"]
    fn chrome_recognises_the_same_element_across_resolutions() {
        use crate::firefox::{OwnedFirefox, ProfileKind, ProfileLease};
        let Ok(installation) = crate::chromium::ChromiumInstallation::discover(ProfileKind::Chrome) else { return crate::skip_missing_browser("Chrome") };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary_kind(runtime.path(), ProfileKind::Chrome).unwrap();
        the_same_element_is_recognised_across_resolutions(OwnedFirefox::start_chromium(&installation, lease, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
    #[test]
    #[ignore = "launches the installed Firefox"]
    fn firefox_recognises_the_same_element_across_resolutions() {
        use crate::firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease};
        let Ok(installation) = FirefoxInstallation::discover() else { return crate::skip_missing_browser("Firefox") };
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary(runtime.path()).unwrap();
        the_same_element_is_recognised_across_resolutions(OwnedFirefox::start(&installation, lease, false, &std::sync::atomic::AtomicBool::new(false)).unwrap());
    }
    #[test]
    fn a_key_is_held_between_down_and_up_only_when_a_hold_is_set() {
        let held: Vec<_> = key_actions('7', 64).iter().map(|a| (a["type"].as_str().unwrap().to_owned(), a["duration"].as_u64())).collect();
        assert_eq!(held, [("keyDown".to_owned(), None), ("pause".to_owned(), Some(64)), ("keyUp".to_owned(), None)]);
        assert_eq!(key_actions('7', 0).len(), 2);
    }
    #[test]
    fn clear_holds_the_platform_modifier_around_a_then_deletes() {
        for (mac, modifier) in [(true, META), (false, CONTROL)] {
            let actions = clear_actions(mac);
            let sequence: Vec<_> = actions.iter().map(|a| (a["type"].as_str().unwrap(), a["value"].as_str().unwrap())).collect();
            assert_eq!(sequence, vec![
                ("keyDown", modifier), ("keyDown", "a"), ("keyUp", "a"), ("keyUp", modifier),
                ("keyDown", BACKSPACE), ("keyUp", BACKSPACE),
            ]);
        }
    }

    /// Launches the installed Firefox (headless, temporary profile) on a 127.0.0.1 page: run with `-- --ignored`.
    #[test]
    #[ignore = "launches the installed Firefox"]
    fn real_firefox_reports_only_trusted_events_for_clear_text_and_select() {
        use crate::firefox::{FirefoxInstallation, OwnedFirefox, ProfileLease};
        use std::io::{Read, Write};
        let Ok(installation) = FirefoxInstallation::discover() else { return crate::skip_missing_browser("Firefox") };
        let page = include_str!("../../tests/fixtures/trusted-events.html");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buffer = [0u8; 1024];
                let _ = stream.read(&mut buffer);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            }
        });
        let runtime = tempfile::tempdir().unwrap();
        let lease = ProfileLease::temporary(runtime.path()).unwrap();
        let mut browser = OwnedFirefox::start(&installation, lease, true, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        let context = browser.context().to_owned();
        let call = |browser: &mut OwnedFirefox, method: &str, params: Value| {
            let result = browser.connection().call(method, params).unwrap();
            let _ = browser.connection().take_events();
            result
        };
        call(&mut browser, "browsingContext.navigate", json!({"context":context,"url":url,"wait":"complete"}));
        let eval = |browser: &mut OwnedFirefox, expression: &str| -> Value {
            let result = call(browser, "script.evaluate", json!({"expression":format!("JSON.stringify({expression})"),"target":{"context":context},"awaitPromise":false}));
            serde_json::from_str(result["result"]["value"].as_str().unwrap()).unwrap()
        };
        let text_actions = |text: &str| -> Vec<Value> {
            text.chars().flat_map(|c| [json!({"type":"keyDown","value":c.to_string()}), json!({"type":"keyUp","value":c.to_string()})]).collect()
        };
        let keys = |browser: &mut OwnedFirefox, actions: Vec<Value>| {
            browser.connection().call("input.performActions", json!({"context":context,"actions":[{"type":"key","id":"k","actions":actions}]})).unwrap();
            let _ = browser.connection().take_events();
            std::thread::sleep(std::time::Duration::from_millis(150));
        };
        // Test-only focus; production focus is a trusted pointer press.
        let focus = |browser: &mut OwnedFirefox, id: &str| {
            let _ = browser.connection().call("script.evaluate", json!({"expression":format!("document.getElementById('{id}').focus()"),"target":{"context":context},"awaitPromise":false}));
        };
        focus(&mut browser, "txtIdCitado");
        keys(&mut browser, text_actions("Y1234567X"));
        assert_eq!(eval(&mut browser, "document.getElementById('txtIdCitado').value"), json!("Y1234567X"));
        keys(&mut browser, clear_actions(cfg!(target_os = "macos")));
        assert_eq!(eval(&mut browser, "document.getElementById('txtIdCitado').value"), json!(""));
        let events = eval(&mut browser, "window.__events.filter(e=>['input'].includes(e.type)).map(e=>e.trusted)");
        assert!(events.as_array().unwrap().len() >= 9 && events.as_array().unwrap().iter().all(|v| v == true), "{events}");
        assert_eq!(eval(&mut browser, "window.__events.filter(e=>!e.trusted).length"), json!(0));
        let _ = browser.stop();
    }
}
