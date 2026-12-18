//! Bounded blocking BiDi transport. Run on the owned browser worker, never the UI thread.
//! No command retries, reconnects, message logging, or remote endpoint discovery.
pub use crate::protocol::ProtocolError;
use serde_json::{Value, json};
use std::{
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

const MAX_MESSAGE: usize = 1024 * 1024;
/// How long one command may take while the page is hidden: a short click there still needs a few seconds.
const HIDDEN_PAGE_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_EVENTS: usize = 256;
const MAX_EVENT_BYTES: usize = 2 * MAX_MESSAGE;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u64);
const MAX_COMMAND_LOG: usize = 5000;

/// A privacy-safe summary of a command for the diagnostics timeline: counts, durations and the hash of our
/// own script text. Typed values, key values, node ids, script arguments and URL queries never appear.
pub fn sanitize_command(method: &str, params: &Value) -> Value {
    match method {
        "input.performActions" => {
            let mut counts = serde_json::Map::new();
            let mut add = |key: &str, amount: u64| {
                let entry = counts.entry(key.to_owned()).or_insert(json!(0));
                *entry = json!(entry.as_u64().unwrap_or(0) + amount);
            };
            for source in params["actions"].as_array().into_iter().flatten() {
                for action in source["actions"].as_array().into_iter().flatten() {
                    let duration = action["duration"].as_u64().unwrap_or(0);
                    match action["type"].as_str().unwrap_or("") {
                        "keyDown" => add("key_down", 1),
                        "keyUp" => add("key_up", 1),
                        "pointerMove" => {
                            add("pointer_move", 1);
                            add("move_ms", duration);
                        }
                        "pointerDown" => add("pointer_down", 1),
                        "pointerUp" => add("pointer_up", 1),
                        "pause" => add("pause_ms", duration),
                        _ => {}
                    }
                }
            }
            Value::Object(counts)
        }
        "script.callFunction" | "script.evaluate" => {
            let text = params["functionDeclaration"].as_str().or_else(|| params["expression"].as_str()).unwrap_or("");
            // FNV-1a: stable between runs, so the same script of ours reads the same in every session.
            let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
            json!({"script_hash": format!("{hash:016x}"), "length": text.len()})
        }
        "browsingContext.navigate" => {
            // Scheme, host, port and path only: no credentials, query, fragment or `;jsessionid` path parameter.
            let clean = params["url"]
                .as_str()
                .and_then(|url| url::Url::parse(url).ok())
                .and_then(|parsed| {
                    let path: Vec<&str> = parsed.path().split('/').map(|segment| segment.split(';').next().unwrap_or("")).collect();
                    let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
                    Some(format!("{}://{}{}{}", parsed.scheme(), parsed.host_str()?, port, path.join("/")))
                })
                .unwrap_or_else(|| "invalid".to_owned());
            json!({"url": clean, "wait": params["wait"].as_str().unwrap_or("")})
        }
        _ => json!({}),
    }
}
/// Why a command could not be written: the browser did not take it in time, or the socket is gone.
fn send_failure(error: &tungstenite::Error) -> &'static str {
    match error {
        tungstenite::Error::Io(io) if matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => "send_timeout",
        _ => "send_closed",
    }
}
fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
/// Raw protocol values may contain credentials; deliberately no Debug/serialization support.
/// How many given-up best-effort answers may be outstanding before the connection counts as failed.
const MAX_ABANDONED: usize = 16;
pub struct BidiConnection {
    socket: Option<WebSocket<TcpStream>>,
    /// Chrome: the same commands answered over CDP (see `cdp.rs`); `socket` is then unused.
    cdp: Option<crate::cdp::CdpWire>,
    deferred: Option<(String, Value)>,
    next: u64,
    pending: Option<(Ticket, Instant)>,
    timeout: Duration,
    /// Why the connection broke (`None` while it works): a broken connection is never used again.
    failure: Option<&'static str>,
    /// Best-effort commands given up on at their deadline (`call_or_abandon`): each late answer is skipped once.
    abandoned: Vec<u64>,
    events: Vec<Value>,
    event_bytes: usize,
    /// Learning mode while a person drives: nobody reads the events then, so a flood is dropped, not fatal.
    drop_events_on_overflow: bool,
    event_gap: bool,
    preserve_dialogs: bool,
    native_select_commit:bool,
    /// Sanitized rows of the commands sent, drained by the diagnostics timeline.
    command_log: Vec<Value>,
    /// The row of the command the connection broke on, kept when the log is taken.
    broken_on: Option<Value>,
    in_flight: Option<(Instant, i64, String, Value)>,
    /// Where the pointer was last left, in viewport coordinates: the next move starts there (a person's
    /// cursor does not jump between actions).
    cursor: Option<(f64, f64)>,
    /// The pause between wheel notches (the profile's scroll timing), in milliseconds.
    scroll_pause_ms: (u64, u64),
    person_cause: Option<String>,
    /// While the page reports itself hidden: the command timeout to go back to once it is shown again.
    page_hidden: Option<Duration>,
    /// A command that ran out of time while the page was hidden, and until when its late answer is awaited.
    late: Option<(u64, Instant)>,
}
impl BidiConnection {
    pub fn connect(address: SocketAddr, timeout: Duration) -> Result<Self, ProtocolError> {
        if !address.ip().is_loopback() || address.port() == 0 {
            return Err(ProtocolError::InvalidEndpoint);
        }
        if timeout.is_zero() || timeout > Duration::from_secs(30) {
            return Err(ProtocolError::InvalidData);
        }
        let stream = TcpStream::connect_timeout(&address, timeout)
            .map_err(|_| ProtocolError::Unavailable)?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|_| ProtocolError::Unavailable)?;
        stream
            .set_write_timeout(Some(timeout.min(Duration::from_millis(100))))
            .map_err(|_| ProtocolError::Unavailable)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let (socket, _) = tungstenite::client::client_with_config(
            format!("ws://{address}/session"),
            stream,
            Some(config),
        )
        .map_err(|_| ProtocolError::Unavailable)?;
        Ok(Self {
            socket: Some(socket),
            cdp: None,
            deferred: None,
            next: 0,
            pending: None,
            timeout,
            failure: None,
            abandoned: Vec::new(),
            drop_events_on_overflow: false,
            event_gap: false,
            preserve_dialogs: false,
            events: Vec::new(),
            event_bytes: 0,
            native_select_commit:false,
            command_log: Vec::new(),
            broken_on: None,
            in_flight: None,
            cursor: None,
            scroll_pause_ms: (15, 40),
            person_cause: None,
            page_hidden: None,
            late: None,
        })
    }
    /// Chrome/Brave: connect to the browser websocket named by `DevToolsActivePort` and attach to its page.
    pub fn connect_cdp(address: SocketAddr, path: &str, timeout: Duration) -> Result<Self, ProtocolError> {
        if !address.ip().is_loopback() || address.port() == 0 || !path.starts_with("/devtools/browser/") {
            return Err(ProtocolError::InvalidEndpoint);
        }
        if timeout.is_zero() || timeout > Duration::from_secs(30) {
            return Err(ProtocolError::InvalidData);
        }
        let stream = TcpStream::connect_timeout(&address, timeout).map_err(|_| ProtocolError::Unavailable)?;
        stream.set_read_timeout(Some(timeout)).map_err(|_| ProtocolError::Unavailable)?;
        stream.set_write_timeout(Some(timeout)).map_err(|_| ProtocolError::Unavailable)?;
        let config = WebSocketConfig::default().max_message_size(Some(16 * MAX_MESSAGE)).max_frame_size(Some(16 * MAX_MESSAGE));
        let (socket, _) = tungstenite::client::client_with_config(format!("ws://{address}{path}"), stream, Some(config))
            .map_err(|_| ProtocolError::Unavailable)?;
        let wire = crate::cdp::CdpWire::attach(socket, Instant::now() + timeout.max(Duration::from_secs(10)))?;
        Ok(Self {
            socket: None,
            cdp: Some(wire),
            deferred: None,
            next: 0,
            pending: None,
            timeout,
            failure: None,
            abandoned: Vec::new(),
            drop_events_on_overflow: false,
            event_gap: false,
            preserve_dialogs: false,
            events: Vec::new(),
            event_bytes: 0,
            native_select_commit: false,
            command_log: Vec::new(),
            broken_on: None,
            in_flight: None,
            cursor: None,
            scroll_pause_ms: (15, 40),
            person_cause: None,
            page_hidden: None,
            late: None,
        })
    }
    /// Chrome: ask the browser to quit cleanly (it flushes its cookie store); a no-op for other connections.
    pub fn close_cdp_browser(&mut self) {
        if let Some(wire) = self.cdp.as_mut() {
            wire.close_browser();
        }
    }
    /// The browser target the CDP wire attached to (its id is the page context), when this is a Chrome connection.
    pub fn cdp_target(&self) -> Option<&str> {
        self.cdp.as_ref().map(crate::cdp::CdpWire::target)
    }
    /// A write error is ambiguous: the connection is poisoned, never automatically retried.
    /// Only the write happens here; callers may apply control before receive completes.
    pub fn send(&mut self, method: &str, params: Value) -> Result<Ticket, ProtocolError> {
        if self.failure.is_some() {
            return Err(ProtocolError::Unavailable);
        }
        if self.pending.is_some() {
            return Err(ProtocolError::PendingCommand);
        }
        if !self.settle_late() {
            return Err(ProtocolError::Unavailable);
        }
        if method.is_empty() || method.len() > 128 || !params.is_object() {
            return Err(ProtocolError::InvalidData);
        }
        let id = self.next.checked_add(1).ok_or(ProtocolError::InvalidData)?;
        let packet = json!({"id":id,"method":method,"params":params}).to_string();
        if packet.len() > MAX_MESSAGE {
            return Err(ProtocolError::InvalidData);
        }
        self.next = id;
        self.in_flight = Some((Instant::now(), epoch_ms(), method.to_owned(), sanitize_command(method, &params)));
        let ticket = Ticket(id);
        self.pending = Some((ticket, Instant::now() + self.timeout));
        if self.cdp.is_some() {
            // Answered in `receive`, where the CDP round trips happen.
            self.deferred = Some((method.to_owned(), params));
            return Ok(ticket);
        }
        let Some(socket) = self.socket.as_mut() else { return Err(ProtocolError::Unavailable) };
        if let Err(error) = socket.send(Message::Text(packet.into())) {
            // The command never reached the browser: it is logged here, as no answer will be awaited for it.
            let cause = send_failure(&error);
            self.failure = Some(cause);
            self.pending = None;
            self.log_command(false, Some(cause));
            return Err(ProtocolError::Unavailable);
        }
        Ok(ticket)
    }
    /// The command before ran out of time on a hidden page and may still be under way there (a click Firefox performs
    /// slowly): its answer is awaited first, so nothing new reaches a page that action may still change. `send` does
    /// it too; a guarded write calls it before taking the dispatch lock, so Pause and Stop are not held up by the wait.
    /// False when the answer never came: the connection is then poisoned.
    pub fn settle_late(&mut self) -> bool {
        let Some((id, until)) = self.late.take() else { return self.failure.is_none() };
        if !matches!(self.receive_until(Ticket(id), until), Ok(_) | Err(ProtocolError::Rejected)) {
            self.failure = Some("late_answer_missing");
        }
        self.failure.is_none()
    }
    pub fn receive(&mut self, ticket: Ticket) -> Result<Value, ProtocolError> {
        if self.failure.is_some() {
            return Err(ProtocolError::Unavailable);
        }
        let Some((pending, deadline)) = self.pending else {
            return Err(ProtocolError::InvalidData);
        };
        if ticket != pending {
            return Err(ProtocolError::InvalidData);
        }
        let result = if self.cdp.is_some() { self.receive_cdp(deadline) } else { self.receive_until(ticket, deadline) };
        self.pending = None;
        let timed_out = Instant::now() >= deadline;
        // A hidden page answers late rather than never: the connection is kept and the next command first waits,
        // twice as long again, for this answer. Only an answer that never comes poisons it then.
        let late = result == Err(ProtocolError::Unavailable) && timed_out
            && self.page_hidden.is_some() && self.cdp.is_none() && self.socket.is_some();
        let cause = match &result {
            Ok(_) | Err(ProtocolError::Rejected | ProtocolError::NotPerformed) => None,
            Err(_) if late => None,
            Err(ProtocolError::Unavailable) if timed_out => Some("timeout"),
            Err(ProtocolError::Unavailable) => Some("closed"),
            Err(ProtocolError::InvalidData) => Some("invalid_data"),
            Err(ProtocolError::EventOverflow) => Some("event_overflow"),
            Err(_) => Some("error"),
        };
        self.log_command(result.is_ok(), cause);
        if late {
            self.late = Some((ticket.0, Instant::now() + 2 * self.timeout));
        } else if cause.is_some() {
            self.failure = cause;
        }
        result
    }
    /// The command in flight as a sanitized row of the diagnostics log, with why it broke the connection.
    fn log_command(&mut self, ok: bool, error: Option<&'static str>) {
        let Some((started, at, method, summary)) = self.in_flight.take() else { return };
        if self.command_log.len() >= MAX_COMMAND_LOG {
            self.command_log.remove(0);
        }
        let mut row = json!({
            "t_ms": at, "method": method, "summary": summary, "ok": ok,
            "duration_ms": started.elapsed().as_millis() as u64,
        });
        if let Some(error) = error {
            row["error"] = json!(error);
        }
        if error.is_some() {
            self.broken_on = Some(row.clone());
        }
        self.command_log.push(row);
    }
    fn receive_cdp(&mut self, deadline: Instant) -> Result<Value, ProtocolError> {
        let (method, params) = self.deferred.take().ok_or(ProtocolError::InvalidData)?;
        let wire = self.cdp.as_mut().ok_or(ProtocolError::Unavailable)?;
        let (result, events) = wire.exchange(&method, &params, deadline, self.preserve_dialogs);
        for event in events {
            // The CDP wire already keeps the newest events within its own cap.
            if self.events.len() >= 4096 {
                self.event_gap = true;
                self.events.remove(0);
            }
            self.events.push(event);
        }
        result
    }
    fn receive_until(&mut self, ticket: Ticket, deadline: Instant) -> Result<Value, ProtocolError> {
        loop {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or(ProtocolError::Unavailable)?;
            let socket = self.socket.as_mut().ok_or(ProtocolError::Unavailable)?;
            socket
                .get_mut()
                .set_read_timeout(Some(remaining))
                .map_err(|_| ProtocolError::Unavailable)?;
            let message = socket.read().map_err(|_| ProtocolError::Unavailable)?;
            let text = match message {
                Message::Text(text) => text,
                Message::Ping(_) | Message::Pong(_) => continue,
                _ => return Err(ProtocolError::InvalidData),
            };
            let value: Value =
                serde_json::from_str(&text).map_err(|_| ProtocolError::InvalidData)?;
            if value.get("id").is_some() {
                if let Some(index) = self.abandoned.iter().position(|id| value["id"].as_u64() == Some(*id)) {
                    self.abandoned.swap_remove(index);
                    continue;
                }
                if value["id"].as_u64() != Some(ticket.0) {
                    return Err(ProtocolError::InvalidData);
                }
                if value["type"] == "error" {
                    return Err(ProtocolError::Rejected);
                }
                if value["type"] != "success" || value.get("result").is_none() {
                    return Err(ProtocolError::InvalidData);
                }
                return Ok(value["result"].clone());
            }
            if value["type"] != "event" || !value["method"].is_string() {
                return Err(ProtocolError::InvalidData);
            }
            if self.events.len() >= MAX_EVENTS || self.event_bytes + text.len() > MAX_EVENT_BYTES {
                if !self.drop_events_on_overflow {
                    return Err(ProtocolError::EventOverflow);
                }
                self.event_gap = true;
                self.events.clear();
                self.event_bytes = 0;
            }
            self.event_bytes += text.len();
            self.events.push(value);
        }
    }
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, ProtocolError> {
        let ticket = self.send(method, params)?;
        let result=self.receive(ticket)?;
        if method=="session.new"{self.native_select_commit=result["capabilities"]["browserName"]=="firefox";}
        Ok(result)
    }
    pub fn native_select_commit_supported(&self)->bool{self.native_select_commit}
    pub(crate) fn call_before(
        &mut self,
        method: &str,
        params: Value,
        deadline: Instant,
    ) -> Result<Value, ProtocolError> {
        if Instant::now() >= deadline {
            return Err(ProtocolError::Unavailable);
        }
        let ticket = self.send(method, params)?;
        if let Some((_, pending_deadline)) = &mut self.pending {
            *pending_deadline = (*pending_deadline).min(deadline);
        }
        let result=self.receive(ticket)?;
        if method=="session.new"{self.native_select_commit=result["capabilities"]["browserName"]=="firefox";}
        Ok(result)
    }
    /// A best-effort command whose answer may never come (bringing a window forward that the system keeps
    /// behind): when it times out the connection stays usable and its late answer is skipped. Any other
    /// failure poisons the connection as usual. Not for commands that change the page.
    pub fn call_or_abandon(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value, ProtocolError> {
        let ticket = self.send(method, params)?;
        if self.cdp.is_some() {
            return self.receive(ticket);
        }
        let mut until = deadline;
        if let Some((_, pending_deadline)) = &mut self.pending {
            *pending_deadline = (*pending_deadline).min(deadline);
            until = *pending_deadline;
        }
        let result = self.receive(ticket);
        // Only a wait that ran out is forgiven; a closed or garbled socket stays poisoned.
        // A few answers may still be on their way; beyond that the browser is not answering at all.
        if result == Err(ProtocolError::Unavailable) && Instant::now() >= until && self.socket.is_some()
            && self.abandoned.len() < MAX_ABANDONED
        {
            self.failure = None;
            self.abandoned.push(ticket.0);
            // Its answer is skipped, not awaited: a hidden page's late wait would otherwise expect what it discards.
            if self.late.is_some_and(|(id, _)| id == ticket.0) {
                self.late = None;
            }
        }
        result
    }
    /// The page reports itself hidden (its window minimised, hidden or on another desktop) or is shown again. While
    /// hidden, a click takes a short path ([`ceh_core::input::HIDDEN_PAGE_MOVES`]) and a command more time.
    pub fn set_page_hidden(&mut self, hidden: bool) {
        match (hidden, self.page_hidden) {
            (true, None) => {
                self.page_hidden = Some(self.timeout);
                self.timeout = HIDDEN_PAGE_TIMEOUT;
            }
            (false, Some(normal)) => {
                self.timeout = normal;
                self.page_hidden = None;
            }
            _ => {}
        }
    }
    /// The time one command may take; applies to the next commands.
    pub fn set_command_timeout(&mut self, timeout: Duration) {
        if !timeout.is_zero() && timeout <= Duration::from_secs(60) {
            self.timeout = timeout;
        }
    }
    /// A poisoned transport must never be retried or reused.
    pub fn cursor(&self) -> Option<(f64, f64)> {
        self.cursor
    }
    /// Plan a click relative to the tracked pointer and remember its planned endpoint. Whether the page is hidden is
    /// read first, for every gesture: a recovery click or a booking asked for from Telegram comes from no step that
    /// set it, and on a hidden Firefox page the full path outlasts the command timeout.
    pub(crate) fn plan_click(
        &mut self,
        context: &str,
        seed: u64,
        reach: ceh_core::input::Reach,
        size: ceh_core::input::ElementBox,
        centre: Option<(f64, f64)>,
        pace: f64,
    ) -> ceh_core::input::ClickPlan {
        if self.cdp.is_none() {
            let state = self.call("script.evaluate", serde_json::json!({"expression":"document.visibilityState","target":{"context":context,"sandbox":"ceh"},"awaitPromise":false}));
            if let Some(state) = state.ok().as_ref().and_then(|v| v["result"]["value"].as_str()) {
                self.set_page_hidden(state == "hidden");
            }
        }
        let from = centre.zip(self.cursor).map(|((cx, cy), (x, y))| {
            ((x - cx).round() as i32, (y - cy).round() as i32)
        });
        let plan = ceh_core::input::click_plan_at(seed, reach, size, from, pace);
        let plan = if self.page_hidden.is_some() { plan.condensed(ceh_core::input::HIDDEN_PAGE_MOVES) } else { plan };
        if let Some((cx, cy)) = centre {
            self.cursor = Some((cx + plan.end.0 as f64, cy + plan.end.1 as f64));
        }
        plan
    }
    /// The browser did not take a planned gesture: where the pointer stopped is unknown, and the next path starts
    /// as a session's first one rather than from a point it never reached.
    pub(crate) fn forget_cursor(&mut self) {
        self.cursor = None;
    }
    /// A few small cursor movements while the page is only being waited on. Does nothing (and sends nothing)
    /// unless the app drives the page and the pointer position is known. Returns the wait until the next ones.
    pub(crate) fn idle_motion(&mut self, mode: ceh_core::control::ControlMode, context: &str, seed: u64) -> Option<u64> {
        let position = self.cursor;
        if !ceh_core::input::idle_motion_allowed(mode, position.is_some()) {
            return None;
        }
        let motion = ceh_core::input::idle_motion(seed);
        let position = position?;
        // The page's size is read first: a move outside it is rejected, and a rejected batch would leave the
        // tracked position behind the real pointer. A hidden page gets no moves.
        let viewport = self
            .call("script.evaluate", serde_json::json!({"expression":"[innerWidth,innerHeight,document.visibilityState].join(',')","target":{"context":context,"sandbox":"ceh"},"awaitPromise":false}))
            .ok()
            .and_then(|result| result["result"]["value"].as_str().and_then(ceh_core::input::idle_viewport));
        let Some(viewport) = viewport else { return Some(motion.next_in_ms) };
        let (moves, end) = ceh_core::input::clamp_idle_moves(position, &motion.moves, viewport);
        if moves.is_empty() {
            return Some(motion.next_in_ms);
        }
        let actions: Vec<serde_json::Value> = moves
            .iter()
            .map(|step| serde_json::json!({"type":"pointerMove","duration":step.ms,"x":step.x,"y":step.y,"origin":"pointer"}))
            .collect();
        let params = serde_json::json!({"context":context,"actions":[{"type":"pointer","id":"ceh-pointer","parameters":{"pointerType":"mouse"},"actions":actions}]});
        // A failed batch may have moved the pointer part of the way: forget where it is rather than guess.
        let sent = self.call("input.performActions", params).is_ok();
        self.cursor = sent.then_some(end);
        Some(motion.next_in_ms)
    }
    /// What a person did on the page since the last look, while the app only waits on it. The app's own idle
    /// moves are pointer moves only. Acting is what could change the page: a typed character, Enter, Backspace or
    /// Delete, a typed value, a press on a field, button or link. A reload key (F5, ⌘R), an arrow, a modifier, a
    /// press on blank page or its scrollbar and a wheel turn only look. Events the page makes itself
    /// (`isTrusted` false) are nobody's. `restart` forgets anything seen before (the app's own typing and clicks
    /// before the wait). Unknown on a failed read.
    pub fn person_activity(&mut self, context: &str, restart: bool) -> PersonActivity {
        let expression = format!(
            "(()=>{{const g=globalThis;if(!g.__cehPerson){{const s={{act:0,look:0}};g.__cehPerson=s;\
const field='a,button,input,select,textarea,label,option,summary,[role=button],[role=link],[contenteditable],[onclick]';\
const tag=t=>t instanceof Element?t.tagName.toLowerCase():'document';const press=e=>{{if(!e.isTrusted)return;const t=e.target;const hit=t instanceof Element&&t.closest(field);if(hit)s.act=e.type+':'+hit.tagName.toLowerCase();else s.look=1;}};\
document.addEventListener('mousedown',press,true);document.addEventListener('touchstart',press,{{capture:true,passive:true}});\
document.addEventListener('keydown',e=>{{if(!e.isTrusted)return;const k=e.key||'';\
const typed=k.length===1&&!e.metaKey&&!e.ctrlKey;if(typed||k==='Enter'||k==='Backspace'||k==='Delete')s.act='keydown:'+(typed?'character':k.toLowerCase())+':'+tag(e.target);else s.look=1;}},true);\
document.addEventListener('input',e=>{{if(e.isTrusted)s.act='input:'+tag(e.target);}},true);\
document.addEventListener('wheel',e=>{{if(e.isTrusted)s.look=1;}},{{capture:true,passive:true}});}}\
const s=g.__cehPerson;const seen={restart}?'':s.act?'act:'+s.act:s.look?'look':'';s.act=0;s.look=0;return seen;}})()"
        );
        let result = self.call(
            "script.evaluate",
            serde_json::json!({"expression":expression,"target":{"context":context,"sandbox":"ceh"},"awaitPromise":false}),
        );
        let seen = result.ok().and_then(|value| value["result"]["value"].as_str().map(str::to_owned)).unwrap_or_default();
        if let Some(cause) = seen.strip_prefix("act:") {
            self.person_cause = Some(cause.chars().filter(|c| c.is_ascii_alphanumeric() || *c == ':').take(40).collect());
            return PersonActivity::Acts;
        }
        if seen == "look" { PersonActivity::Looks } else { PersonActivity::None }
    }
    /// What the person's last acting input was (`keydown:character:input`, `input:textarea`, `mousedown:button`, ...): the
    /// event and the element's tag only, never a key's value or a field's content.
    pub fn person_cause(&self) -> Option<&str> {
        self.person_cause.as_deref()
    }
    /// The pause between wheel notches for the next scrolls (the profile's scroll timing).
    pub fn set_scroll_pause(&mut self, pause_ms: (u64, u64)) {
        if pause_ms.0 <= pause_ms.1 {
            self.scroll_pause_ms = pause_ms;
        }
    }
    pub(crate) fn scroll_pause(&self) -> (u64, u64) {
        self.scroll_pause_ms
    }
    /// Leave Chromium JavaScript dialogs open while a person controls the page.
    pub fn preserve_dialogs(&mut self, preserve: bool) {
        self.preserve_dialogs = preserve;
    }
    pub fn available(&self) -> bool {
        self.failure.is_none()
    }
    /// Why the connection broke: `send_timeout` or `send_closed` (a command that could not be written),
    /// `timeout`, `closed`, `invalid_data`, `event_overflow` or `late_answer_missing`. `None` while it works.
    pub fn failure(&self) -> Option<&'static str> {
        self.failure
    }
    /// Sanitized rows of the commands sent since the last call (see [`sanitize_command`]).
    /// The row of the command the connection broke on, even after the log was taken for the timeline.
    pub fn broken_on(&self) -> Option<&Value> {
        self.broken_on.as_ref()
    }
    pub fn take_command_log(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.command_log)
    }
    /// Only for a developer recording while a person drives the browser (nobody reads the events then): events
    /// over the buffer are dropped instead of ending the connection. Off by default and while the app drives.
    pub fn set_drop_events_on_overflow(&mut self, on: bool) {
        self.drop_events_on_overflow = on;
    }
    pub fn event_gap(&self) -> bool {
        self.event_gap
    }

    pub fn take_events(&mut self) -> Vec<Value> {
        self.event_bytes = 0;
        std::mem::take(&mut self.events)
    }
    /// The events received and not yet taken, left in place for the page observer.
    pub(crate) fn pending_events(&self) -> &[Value] {
        &self.events
    }
}

/// A person's own input on a page the app only waits on (see [`BidiConnection::person_activity`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonActivity {
    None,
    /// Scrolls the page: the app keeps its pointer still for a while.
    Looks,
    /// Types, clicks or fills a field: the page is the person's, the app pauses.
    Acts,
}
