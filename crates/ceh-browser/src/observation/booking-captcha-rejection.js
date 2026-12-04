() => {
 if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
 const text = document.body?.innerText || "";
 const inputs = document.querySelectorAll("#comp19_captcha input#captcha");
 const images = document.querySelectorAll("#comp19_captcha img[alt=captcha]");
 if (inputs.length !== 1 || images.length !== 1 ||
     !images[0].getClientRects().length || !images[0].src.startsWith("data:image/png;base64,")) return null;
 // The site writes it in red under the CAPTCHA ("Los caracteres escritos no son correctos.") and leaves the wrong
 // code in the field; the field is cleared before the next code is typed.
 const notice = [...document.querySelectorAll("#comp19_captcha .error[role=alert]")]
   .some(el => el.getClientRects().length && el.innerText.trim());
 const rejected = notice || /caracteres escritos no son correctos|incorrectamente el c[oó]digo|(?:c[oó]digo|captcha|texto de la imagen)[^.\n]{0,60}(?:incorrect|err[oó]ne|no (?:es )?v[aá]lid|no coincide)/i.test(text);
 return images[0].src.length <= 131072 ? JSON.stringify({image:images[0].src,rejected}) : null;
}
