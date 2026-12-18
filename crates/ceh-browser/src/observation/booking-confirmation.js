() => {
 // The page after “Confirmar” shows “Nº de Justificante de cita: 9F4D78AF” in a grey box, then the person's and the
 // appointment's data. It is read by its visible text, so its markup may change; the page is only read, never touched.
 // Only the origin is checked: each family of provinces has its own first folder (Madrid's is `icpplustiem`).
 if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
 const text = (document.body && document.body.innerText) || "";
 const match = /N\s*[º°o]?\s*\.?\s*de\s+justificante\s+de\s+(?:la\s+)?cita\s*:?\s*([A-Z0-9-]{5,64})(?![A-Za-z0-9-])/i.exec(text);
 // A number has a digit and no lower case: the next word on the page (“DATOS …”) is never taken for it.
 return match && /\d/.test(match[1]) && match[1] === match[1].toUpperCase() ? match[1] : null;
}
