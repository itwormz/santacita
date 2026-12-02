() => {
 if (location.origin !== "https://www2.agenciatributaria.gob.es" ||
     !location.pathname.endsWith("/ObtenerClaveMovilQR")) return null;
 const visible = el => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible";
 const image = document.querySelector("#imgQRAcceso");
 const code = document.querySelector("#codigo-verificacion")?.innerText.trim();
 const clock = document.body.innerText.match(/\b([0-5]?\d):([0-5]\d)\b/);
 if (!visible(image) || visible(document.querySelector("#divFinTiempo")) ||
     !/^[a-z0-9]{3}$/i.test(code || "") || !clock) return null;
 const seconds = Number(clock[1]) * 60 + Number(clock[2]);
 if (seconds < 8 || seconds > 300 || !image.src.startsWith("data:image/png;base64,")) return null;
 const source = decodeURIComponent(image.src.slice("data:image/png;base64,".length)).replace(/\s/g,"");
 if (source.length > 131072) return null;
 return JSON.stringify({image:"data:image/png;base64,"+source,code,seconds});
}
