() => {
 if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
 const text = document.body?.innerText || "";
 const rejected = /has introducido incorrectamente el código de la imagen|código de (?:la )?imagen (?:es )?incorrecto|captcha (?:es )?incorrect[oa]/i.test(text);
 const inputs = document.querySelectorAll("#comp19_captcha input#captcha");
 const images = document.querySelectorAll("#comp19_captcha img[alt=captcha]");
 if (inputs.length !== 1 || images.length !== 1 || inputs[0].value ||
     !images[0].getClientRects().length || !images[0].src.startsWith("data:image/png;base64,")) return null;
 return images[0].src.length <= 131072 ? JSON.stringify({image:images[0].src,rejected}) : null;
}
