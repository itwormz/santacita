() => {
 // The CAPTCHA page the site opened again after a wrong code. Its notice is answered first: the button to press
 // ("Sí" of the confirmation, else "OK"/"Aceptar" of the notice), or "ready" once no notice is open.
 if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
 const visible = el => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible"
   && !el.closest("[hidden],[inert],[aria-hidden=true]") && !el.matches(":disabled");
 const text = el => (el?.innerText || "").replace(/\s+/g," ").trim().toLocaleUpperCase("es");
 const form = document.forms.namedItem("procedimientos");
 if (!form || document.querySelectorAll("#comp19_captcha input#captcha").length !== 1) return null;
 const modals = [...document.querySelectorAll(".jconfirm-box")].filter(visible);
 if (modals.length === 0) return "ready";
 if (modals.length > 1) return null;
 const buttons = [...modals[0].querySelectorAll(".jconfirm-buttons button")].filter(visible);
 for (const label of ["SÍ", "SI", "OK", "ACEPTAR"]) {
   const found = buttons.filter(button => text(button) === label);
   if (found.length === 1) return found[0];
 }
 return null;
}
