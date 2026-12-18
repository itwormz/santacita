(raw, calendarSlot) => {
  const {phase,date,time,radio} = JSON.parse(raw);
  if (location.origin !== "https://icp.administracionelectronica.gob.es") return "foreign_origin";
  // Each family of provinces has its own first folder (`icpplus`, `icpplustieb`, Madrid's `icpplustiem`, `icpco`, ...)
  // and the site may add more: the origin is the check, the folder only has to be a single one. A `;jsessionid=…`
  // after the page name is not part of it.
  const SITE_PATH = /^\/[^/]+\/+([^/;]+)(?:;[^/]*)?\/?$/;
  const matchesPath = (url, endpoint) => {
    const target = new URL(url, location.href);
    return target.origin === location.origin && SITE_PATH.exec(target.pathname)?.[1] === endpoint;
  };
  const visible = el => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible"
    && !el.closest("[hidden],[inert],[aria-hidden=true]") && !el.matches(":disabled");
  const one = (selector, root = document) => {
    const found = [...root.querySelectorAll(selector)].filter(visible);
    return found.length === 1 ? found[0] : null;
  };
  // The element to click: the app scrolls to it with the wheel and moves the cursor there as a person does.
  const point = el => visible(el) ? el : null;
  const form = document.forms.namedItem("procedimientos");
  const [year,month,day] = date.split("-");
  const dateText = day+"/"+month+"/"+year;
  if (!form || form.method.toLowerCase() !== "post") return "no_form";
  let cell = null;
  if (phase === "next" || phase === "reserve") {
    const selected = form.querySelectorAll("input[type=radio][name=rdbCita i]:checked");
    const captcha = form.querySelector("#comp19_captcha input#captcha");
    if (selected.length > 1) return "slot_ambiguous";
    // The site checks the code itself: a wrong one reloads the page, which the app already answers.
    if (!captcha?.value) return "code_empty";
    if (!matchesPath(form.action, "acVerificarCita")) return "form_action_changed";
    if (selected.length === 0) {
      cell = calendarSlot(date, time);
      if (!cell || !form.contains(cell)) return "no_calendar_cell";
    }
    if (selected.length === 1 && radio) {
      // The radio the app ticked for the chosen slot must still be the ticked one; its text no longer matters.
      if (selected[0].id !== radio) return "slot_mismatch";
    } else if (selected.length === 1) {
      const label = [...selected[0].labels].map(label => label.innerText).join(" ");
      const slot = label.match(/D[ií]a\s*:\s*(\d{2}\/\d{2}\/\d{4})\s+Hora\s*:\s*(\d{2}:\d{2})/i);
      if (!slot || slot[1] !== dateText || slot[2] !== time) return "slot_mismatch";
    }
  }
  if (phase === "next") {
    if (cell) return point(cell);
    // The form's one "Siguiente": by its id, or else by its text.
    const named = el => (el.value || el.innerText || "").trim().toLocaleLowerCase("es") === "siguiente";
    const byId = form.querySelector("input#btnSiguiente");
    const byText = [...form.querySelectorAll("input[type=button],input[type=submit],button")].filter(visible).filter(named);
    const next = visible(byId) ? byId : byText.length === 1 ? byText[0] : null;
    return next ? point(next) || "next_hidden" : "no_next_button";
  }
  if (phase === "reserve") {
    const text = el => (el?.innerText || "").replace(/\s+/g," ").trim().toLocaleUpperCase("es");
    const modal = one(".jconfirm-box");
    if (!modal) return "no_reserve_dialog";
    // The one dialog open right after a free time was pressed: its "Sí" is the answer, whatever its title says.
    const yes = [...modal.querySelectorAll(".jconfirm-buttons button")]
      .filter(button => visible(button) && ["SÍ", "SI"].includes(text(button)));
    return yes.length === 1 ? point(yes[0]) || "yes_hidden" : "no_yes_button";
  }
  if (!matchesPath(location.href, "acVerificarCita") || !matchesPath(form.action, "acGrabarCita")) return "not_review_page";
  // A label is read without case, accents, extra spaces or a closing colon; the date and time must still match.
  const read = label => {
    const fields = [...form.querySelectorAll(".fld")].filter(field =>
      label.test((field.querySelector(".label")?.innerText || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").trim()));
    return fields.length === 1 ? one(".mf-psdinput",fields[0])?.innerText.replace(/\s+/g, "") : null;
  };
  const hour = value => value?.replace(/^(\d):/, "0$1:");
  if (read(/^dia\s+de\s+la\s+cita\s*:?$/i) !== dateText || hour(read(/^hora\s+cita\s*:?$/i)) !== time) return "review_slot_mismatch";
  // Every box of the review: the confirmation (required), the e-mail copy and the data-protection consent.
  const boxes = ["chkTotal", "enviarCorreo", "aceptaRgpd"]
    .map(id => one("input#" + id + "[type=checkbox]", form)).filter(Boolean);
  if (!boxes.some(box => box.id === "chkTotal")) return "no_confirm_box";
  if (phase === "review") {
    const open = boxes.find(box => !box.checked);
    return open ? point(open) || "box_hidden" : "checked";
  }
  if (boxes.some(box => !box.checked)) return "box_unchecked";
  // The review page and its form are already checked: the button, which stands outside the form, is known by its id.
  const confirm = one("#btnConfirmar");
  return confirm ? point(confirm) || "confirm_hidden" : "no_confirm_button";
}
