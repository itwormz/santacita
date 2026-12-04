() => {
 if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
 const text = document.body?.innerText || "";
 // The site writes it in red under the CAPTCHA; the exact words vary, so any "code … wrong" phrasing counts.
 const rejected = /incorrectamente el c[oó]digo|(?:c[oó]digo|captcha|texto de la imagen)[^.\n]{0,60}(?:incorrect|err[oó]ne|no (?:es )?v[aá]lid|no coincide)/i.test(text);
 const inputs = document.querySelectorAll("#comp19_captcha input#captcha");
 const images = document.querySelectorAll("#comp19_captcha img[alt=captcha]");
 if (inputs.length !== 1 || images.length !== 1 || inputs[0].value ||
     !images[0].getClientRects().length || !images[0].src.startsWith("data:image/png;base64,")) return null;
 return images[0].src.length <= 131072 ? JSON.stringify({image:images[0].src,rejected}) : null;
}
