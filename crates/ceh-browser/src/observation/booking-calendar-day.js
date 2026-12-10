raw => {
  // A calendar page: a month calendar that reloads the table of free times for the day pressed in it.
  const {phase,date} = JSON.parse(raw);
  if (location.origin !== "https://icp.administracionelectronica.gob.es") return null;
  const visible = el => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible"
    && !el.closest("[hidden],[inert],[aria-hidden=true]");
  const tables = [...document.querySelectorAll("#CitaMAP_HORAS #VistaMapa_Datatable")].filter(visible);
  const table = tables.length === 1 ? tables[0] : null;
  if (phase === "layout") {
    const picker = document.querySelector("#datepicker.hasDatepicker");
    const radios = document.querySelectorAll("input[type=radio][name=rdbCita i]");
    return !!(table && visible(picker) && radios.length === 0 && document.querySelector("#comp19_captcha input#captcha"));
  }
  // The table itself: pressing a day replaces it, so a new node tells that the free times were read again.
  if (phase === "table") return table;
  const [year,month,day] = (date || "").split("-");
  if (phase === "day") {
    // The day in the month the calendar shows; another month is not turned to.
    const cells = [...document.querySelectorAll("#datepicker td[data-handler=selectDay]")].filter(cell =>
      cell.dataset.year === year && Number(cell.dataset.month) + 1 === Number(month)
      && !cell.classList.contains("ui-state-disabled"));
    const links = cells.map(cell => cell.querySelector(":scope > a")).filter(link =>
      visible(link) && Number(link.innerText.trim()) === Number(day));
    return links.length === 1 ? links[0] : null;
  }
  if (phase !== "free" || !table) return null;
  // The free times of one day of the table, or of its first day that has any, in the order of the page.
  const columns = [];
  for (const header of table.querySelectorAll("thead th")) {
    const column = [...header.classList].find(name => /^colFecha\d+$/.test(name));
    const shown = header.innerText.match(/\b(\d{2})\/(\d{2})\/(\d{4})\b/);
    if (column && shown && visible(header)) columns.push({column, date: shown[3]+"-"+shown[2]+"-"+shown[1]});
  }
  const rows = [...table.querySelectorAll("tbody > tr")].filter(visible);
  const free = ({column}) => rows.flatMap(row => {
    const time = row.querySelector(":scope > th")?.innerText.trim();
    if (!/^(?:[01]\d|2[0-3]):[0-5]\d$/.test(time || "")) return [];
    const cells = [...row.querySelectorAll(":scope > td")].filter(cell => cell.classList.contains(column) && visible(cell));
    // Only a time the booking step can press counts: the same test as booking-calendar-slot.js.
    const libre = cells.flatMap(cell => [...cell.querySelectorAll("a[role=button]")]).filter(link =>
      visible(link) && !link.closest("[disabled],[aria-disabled=true]") && link.innerText.trim().toUpperCase() === "LIBRE"
      && /^confirmarHueco\(\s*this\s*,\s*(?:\d+|"\d+"|\x27\d+\x27)\s*\)\s*;?$/.test(link.getAttribute("onclick") || ""));
    return libre.length === 1 ? [time] : [];
  });
  const chosen = date ? columns.filter(entry => entry.date === date) : columns;
  for (const entry of chosen) {
    const times = free(entry);
    if (times.length || date) return JSON.stringify({date: entry.date, times});
  }
  return JSON.stringify({date: date || null, times: []});
}
