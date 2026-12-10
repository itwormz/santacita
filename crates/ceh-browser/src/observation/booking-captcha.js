(raw, calendarSlot) => {
 const requested = JSON.parse(raw);
 if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
 const inputs = document.querySelectorAll("#comp19_captcha input#captcha");
 const images = document.querySelectorAll("#comp19_captcha img[alt=captcha]");
 if (inputs.length !== 1 || images.length !== 1) return null;
 const [input] = inputs, [image] = images;
 const selected = document.querySelector("input[type=radio][name=rdbCita i]:checked");
 if (!input.form || (selected && selected.form !== input.form) || input.disabled || input.readOnly ||
     !input.getClientRects().length || !image.getClientRects().length ||
     !image.src.startsWith("data:image/png;base64,") || image.src.length > 131072) return null;
 const label = selected ? Array.from(selected.labels).map(el => el.innerText).join(" ") : "";
 const slot = label.match(/D[ií]a\s*:\s*(\d{2})\/(\d{2})\/(\d{4})\s+Hora\s*:\s*(\d{2}:\d{2})/i);
 // A day of a calendar page is booked later: its table is enough here, the time is picked after the code.
 const cell = !selected && (requested.day
   ? document.querySelector("#CitaMAP_HORAS #VistaMapa_Datatable") : calendarSlot(requested.date, requested.time));
 if (!(slot || (cell && input.form.contains(cell)))) return null;
 const date = slot ? slot[3]+"-"+slot[2]+"-"+slot[1] : requested.date;
 const time = slot ? slot[4] : requested.time;
 return JSON.stringify({image:image.src, date, time, empty:!input.value, focused:document.activeElement===input});
}
