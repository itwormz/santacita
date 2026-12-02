() => {
 if (location.origin !== "https://icp.administracionelectronica.gob.es" ||
     !/^\/icpplus(?:tieb)?\/+acGrabarCita\/?$/.test(location.pathname)) return null;
 const visible = el => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible";
 const headings = [...document.querySelectorAll("h3")];
 const proof = document.querySelectorAll("#justificanteFinal");
 if (proof.length !== 1 || !visible(proof[0]) ||
     !headings.some(el => visible(el) && el.innerText.trim() === "CITA CONFIRMADA")) return null;
 const value = proof[0].innerText.trim();
 return /^[A-Z0-9-]{5,64}$/i.test(value) ? value : null;
}
