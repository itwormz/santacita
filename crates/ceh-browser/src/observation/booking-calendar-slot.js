(date, time) => {
 const [year,month,day] = date.split("-");
 const dateText = day+"/"+month+"/"+year;
 const table = document.querySelectorAll("#VistaMapa_Datatable");
 if (table.length !== 1) return null;
 const visible = el => el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible"
   && !el.closest("[hidden],[inert],[disabled],[aria-hidden=true],[aria-disabled=true]");
 const headings = [...table[0].querySelectorAll("thead th")].filter(el =>
   visible(el) && el.innerText.match(/\b\d{2}\/\d{2}\/\d{4}\b/)?.[0] === dateText);
 if (headings.length !== 1) return null;
 const column = [...headings[0].classList].find(name => /^colFecha\d+$/.test(name));
 if (!column) return null;
 const rows = [...table[0].querySelectorAll("tbody > tr")].filter(row =>
   visible(row) && row.querySelector(":scope > th")?.innerText.trim() === time);
 if (rows.length !== 1) return null;
 const cells = [...rows[0].querySelectorAll(":scope > td")].filter(cell => cell.classList.contains(column) && visible(cell));
 if (cells.length !== 1) return null;
 const links = [...cells[0].querySelectorAll("a[role=button]")].filter(link =>
   visible(link) && link.innerText.trim().toUpperCase() === "LIBRE" &&
   /^confirmarHueco\(\s*this\s*,\s*(?:\d+|"\d+"|\x27\d+\x27)\s*\)\s*;?$/.test(link.getAttribute("onclick") || ""));
 return links.length === 1 ? links[0] : null;
}
