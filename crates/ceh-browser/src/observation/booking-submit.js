(raw, calendarSlot) => {
 const {phase,date,time,code,image} = JSON.parse(raw);
 if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
 const matchesPath = (url, endpoint) => {
   const target = new URL(url, location.href);
   return target.origin === location.origin && new RegExp("^/icpplus(?:tieb)?/+"+endpoint+"/?$").test(target.pathname);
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
 if (!form || form.method.toLowerCase() !== "post") return null;
 let cell = null;
 if (phase === "next" || phase === "reserve") {
   const selected = form.querySelectorAll("input[type=radio][name=rdbCita i]:checked");
   const captcha = form.querySelector("#comp19_captcha input#captcha");
   const picture = form.querySelector("#comp19_captcha img[alt=captcha]");
   if (selected.length > 1 || captcha?.value !== code || picture?.src !== image ||
       !matchesPath(form.action, "acVerificarCita")) return null;
   if (selected.length === 0) {
     cell = calendarSlot(date, time);
     if (!cell || !form.contains(cell)) return null;
   }
   const label = selected.length === 1 ? [...selected[0].labels].map(label => label.innerText).join(" ") : "";
   const slot = label.match(/D[ií]a\s*:\s*(\d{2}\/\d{2}\/\d{4})\s+Hora\s*:\s*(\d{2}:\d{2})/i);
   if (!cell && (!slot || slot[1] !== dateText || slot[2] !== time)) return null;
 }
 if (phase === "next") {
   if (cell) return point(cell);
   const next = one("input#btnSiguiente[type=button]", form);
   return matchesPath(form.action, "acVerificarCita") && next?.getAttribute("onclick") === "envia()" ? point(next) : null;
 }
 if (phase === "reserve") {
   if (!matchesPath(form.action, "acVerificarCita")) return null;
   const text = el => (el?.innerText || "").replace(/\s+/g," ").trim().toLocaleUpperCase("es");
   const modal = one(".jconfirm-box");
   if (!modal || text(one(".jconfirm-title", modal)) !== "VAS A RESERVAR LA CITA SELECCIONADA") return null;
   const yes = [...modal.querySelectorAll(".jconfirm-buttons button")]
     .filter(button => visible(button) && text(button) === "SÍ");
   return yes.length === 1 ? point(yes[0]) : null;
 }
 if (!matchesPath(location.href, "acVerificarCita") || !matchesPath(form.action, "acGrabarCita")) return null;
 const read = label => {
   const fields = [...form.querySelectorAll(".fld")].filter(field =>
     field.querySelector(".label")?.innerText.trim() === label);
   return fields.length === 1 ? one(".mf-psdinput",fields[0])?.innerText.trim() : null;
 };
 if (read("Día de la cita") !== dateText || read("Hora cita") !== time) return null;
 // Every box of the review: the confirmation (required), the e-mail copy and the data-protection consent.
 const boxes = ["chkTotal", "enviarCorreo", "aceptaRgpd"]
   .map(id => one("input#" + id + "[type=checkbox]", form)).filter(Boolean);
 if (!boxes.some(box => box.id === "chkTotal")) return null;
 if (phase === "review") {
   const open = boxes.find(box => !box.checked);
   return open ? point(open) : "checked";
 }
 if (boxes.some(box => !box.checked)) return null;
 const confirm = one("input#btnConfirmar[type=button]");
 return confirm?.getAttribute("onclick") === "envia()" ? point(confirm) : null;
}
