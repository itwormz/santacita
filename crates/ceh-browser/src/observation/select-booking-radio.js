(raw) => {
 const {date, time, expires, verify} = JSON.parse(raw);
 if (location.origin !== "https://icp.administracionelectronica.gob.es" || Date.now() >= expires) return false;
 const visible = el => el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible"
   && !el.closest("[hidden], [inert], [aria-hidden=true]");
 const radios = Array.from(document.querySelectorAll("input[type=radio][name=rdbCita i]"));
 if (radios.length > 32) return false;
 const matches = radios.filter(el => {
   if (el.matches(":disabled") || !visible(el) || !el.form) return false;
   const label = Array.from(el.labels).filter(visible).map(label => label.innerText).join(" ");
   const slot = label.match(/D[ií]a\s*:\s*(\d{2})\/(\d{2})\/(\d{4})\s+Hora\s*:\s*(\d{2}:\d{2})/i);
   return slot && date === slot[3]+"-"+slot[2]+"-"+slot[1] && time === slot[4];
 });
 if (matches.length !== 1) return false;
 const [radio] = matches;
 if (radios.some(other => other !== radio && other.form === radio.form && other.checked)) return false;
 // A ticked radio answers with its id, which the app keeps to check it again before Siguiente.
 if (verify || radio.checked) return radio.checked && "#" + radio.id;
 if (!/^coloreaSel\(['"]\d+['"]\);?$/.test(radio.getAttribute("onclick") || "")) return false;
 // The radio itself: the app scrolls to it with the wheel and moves the cursor there as a person does.
 return radio;
}
