//! Recogida de TIE over synthetic intercepted pages, never the ICP network: the first pass goes at once, a
//! "no slots" answer brings the search back to the office information page, the next attempt waits there
//! (before «Entrar», not on the form), and a person's own key or wheel on the waited page is noticed while the
//! app's own idle cursor moves are not.
use super::{Client, Result, portal_fixture::Fixture};
use ceh_browser::{DispatchGate, bidi::PersonActivity, session_driver::SessionDriver};
use ceh_core::{flow::FlowEffect, model::*, profiles::ProfileDraft, timings::AssistTimings};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
const ENTRY: &str = "/icpplus/index.html";
const CITAR: &str = "/icpplus/citar";
const INFO: &str = "/icpplus/acInfo";
const APPLICANT: &str = "/icpplus/acEntrada";
const REQUEST: &str = "/icpplus/acValidarEntrada";
const OFFICES: &str = "/icpplus/acCitar";
const OFFICE: &str = "CNP OFICINA FIXTURE";
const WAIT_MS: u64 = 90_000;
fn guarded() -> &'static str {
    "onclick='if(!event.isTrusted)event.preventDefault()'"
}
fn person(client: &mut Client, context: &str, restart: bool) -> Result<PersonActivity> {
    Ok(client.bidi()?.person_activity(context, restart))
}
pub fn run(client: &mut Client, context: &str) -> Result<()> {
    let mut fixture = Fixture::new(client, context, vec![])?;
    fixture.serve(vec![
        ("GET", ENTRY, format!("<body><form method='post' action='{CITAR}'><select id='form'><option>Seleccionar</option><option>Murcia</option></select><button id='btnAceptar' {}>Aceptar</button></form></body>", guarded())),
        ("POST", CITAR, format!("<body><form method='post' action='{INFO}'><select id='sede' name='sede'><option value=''>Seleccionar</option><option value='9'>{OFFICE}</option></select><select id='tramiteGrupo[0]'><option>Seleccionar</option><option>POLICIA - RECOGIDA DE TARJETA DE IDENTIDAD DE EXTRANJERO (TIE)</option></select><button id='btnAceptar' {}>Aceptar</button></form></body>", guarded())),
        ("POST", INFO, format!("<body style='min-height:2400px'><h1>Información de la provincia y trámite</h1><p>Último lote entregado en la oficina: 207</p><form method='post' action='{APPLICANT}'><button id='btnEntrar' {}>Entrar</button></form></body>", guarded())),
        ("POST", APPLICANT, format!("<body><form method='post' action='{REQUEST}'><input type='radio' name='rdbTipoDoc' id='rdbTipoDocNie' value='N.I.E.' checked><input id='txtIdCitado' maxlength='9'><input id='txtDesCitado'><button id='btnEnviar' {}>Aceptar</button></form></body>", guarded())),
        ("POST", REQUEST, format!("<body><form method='post' action='{OFFICES}'><button id='btnEnviar' value='Solicitar cita' {}>Solicitar cita</button></form></body>", guarded())),
        ("POST", OFFICES, format!("<body><p>En este momento no hay citas disponibles.</p><a id='btnSalir' href='{ENTRY}' {}>Salir</a></body>", guarded())),
    ]);
    fixture.navigate(client, context, ENTRY)?;
    let cases: Value = serde_json::from_str(include_str!("../../../../../contracts/fixtures/profile-validation.json"))?;
    let mut profile: ProfileDraft = serde_json::from_value(cases["cases"][0]["expected"]["normalized"].clone())?;
    profile.province = "Murcia".into();
    profile.procedure = "recoger".into();
    profile.office = OFFICE.into();
    profile.access_mode = "without_clave".into();
    profile.fill_mode = "manual".into();
    profile.full_name = "Alex Example".into();
    profile.document_type = "NIE".into();
    profile.document_number = "X1234567L".into();
    let session = SessionId::new("recogida-wait")?;
    let mut driver = SessionDriver::new(context, session.clone(), profile, AssistTimings::default(), DispatchGate::new(session))
        .map_err(|e| format!("driver init {e:?}"))?;
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as u64 + 1;
    let mut cursor = 0;
    let mut pages: Vec<(PageKind, Vec<String>)> = vec![];
    let mut deadline: Option<u64> = None;
    let mut waited_on_info = false;
    let mut checked_person = false;
    let mut entered_after_wait = false;
    while start.elapsed() < Duration::from_secs(300) {
        fixture.pump(client)?;
        for event in client.events_since(cursor) {
            driver.ingest(event).map_err(|_| "fixture event")?;
        }
        cursor = client.event_count();
        let step = match driver.plan(client.bidi()?, now()) {
            Ok(step) => step,
            Err(ceh_browser::BrowserError::NoObservation) => {
                client.collect_bidi_events()?;
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            Err(e) => return Err(format!("plan: {e:?}").into()),
        };
        let kind = step.update().observation.kind;
        let effects: Vec<String> = step.update().effects.iter().map(|e| format!("{e:?}").split([' ', '{', '(']).next().unwrap_or("").to_owned()).collect();
        if pages.last().is_none_or(|(last, e)| *last != kind || *e != effects) {
            pages.push((kind, effects.clone()));
        }
        // The first pass is not held anywhere; its "no slots" answer schedules the next attempt.
        if kind == PageKind::RequestNoSlots && deadline.is_none() {
            let at = now() + WAIT_MS;
            driver.set_appointment_schedule(at, false);
            deadline = Some(at);
        }
        if deadline.is_some() && kind == PageKind::Applicant && step.update().effects.iter().any(|e| matches!(e, FlowEffect::WaitUntil(_))) {
            return Err("the second pass waited on the filled-in form".into());
        }
        if deadline.is_some() && kind == PageKind::ServiceInfo && step.update().effects.iter().any(|e| matches!(e, FlowEffect::WaitUntil(_))) {
            waited_on_info = true;
            if !checked_person {
                checked_person = true;
                // Nothing yet: the app's own clicks before the wait are forgotten.
                if person(client, context, true)? != PersonActivity::None {
                    return Err("restart did not forget earlier input".into());
                }
                // The app's own idle moves are not a person.
                driver.idle_motion(client.bidi()?, context, 7);
                std::thread::sleep(Duration::from_millis(1500));
                let own = person(client, context, false)?;
                // A trusted wheel turn is a person looking.
                client.call("input.performActions", json!({"context":context,"actions":[{"type":"wheel","id":"fixture-wheel","actions":[{"type":"scroll","x":20,"y":20,"deltaX":0,"deltaY":120}]}]}))?;
                std::thread::sleep(Duration::from_millis(300));
                let looks = person(client, context, false)?;
                // A trusted key is a person acting.
                client.call("input.performActions", json!({"context":context,"actions":[{"type":"key","id":"fixture-keys","actions":[{"type":"keyDown","value":"a"},{"type":"keyUp","value":"a"}]}]}))?;
                std::thread::sleep(Duration::from_millis(300));
                let acts = person(client, context, false)?;
                let again = person(client, context, false)?;
                println!("{}", json!({"own_idle_moves":format!("{own:?}"),"wheel":format!("{looks:?}"),"key":format!("{acts:?}"),"after_read":format!("{again:?}")}));
                if (own, looks, acts, again) != (PersonActivity::None, PersonActivity::Looks, PersonActivity::Acts, PersonActivity::None) {
                    return Err("person activity mismatch".into());
                }
            }
        }
        if waited_on_info && kind == PageKind::ServiceInfo && step.update().effects.iter().any(|e| matches!(e, FlowEffect::Activate { action: ActionKind::Enter, .. })) {
            let at = deadline.ok_or("no deadline")?;
            if now() + 50 < at {
                return Err(format!("«Entrar» {} ms before the planned attempt", at - now()).into());
            }
            entered_after_wait = true;
        }
        if entered_after_wait && kind == PageKind::Applicant && step.update().effects.iter().any(|e| matches!(e, FlowEffect::Prepare { action: ActionKind::Applicant, .. })) {
            println!("{}", serde_json::to_string_pretty(&json!({
                "pages": pages.iter().map(|(k, e)| format!("{k:?} {e:?}")).collect::<Vec<_>>(),
                "first_pass_at_once": true,
                "waited_before_entrar": waited_on_info,
                "form_filled_after_entrar_without_wait": true,
                "waited_ms": WAIT_MS,
                "no_live_site_requests": true,
                "post_requests": fixture.posts,
            }))?);
            return Ok(());
        }
        driver.execute(client.bidi()?, step).map_err(|e| format!("execute on {kind:?}: {e:?}"))?;
        client.collect_bidi_events()?;
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("did not finish: {:?}", pages.iter().map(|(k, e)| format!("{k:?} {e:?}")).collect::<Vec<_>>()).into())
}
