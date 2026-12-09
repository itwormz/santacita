(fillMode) => {
  // Read only. Never focus, scroll, click, capture pixels or read editable values.
  const shown = el => {
    if (!el) return false;
    const style = getComputedStyle(el);
    if (style.visibility === 'hidden' || style.visibility === 'collapse') return false;
    const box = el.getBoundingClientRect();
    return box.width > 0 && box.height > 0;
  };
  const selectors = ['body', '#form', '#btnAccesoClave', '#btnEntrar', '#txtIdCitado', '#btnCopiar', '#btnEnviar',
    '#idSede', "select[name='idSede']", '#txtTelefonoCitado', '#emailUNO', '#emailDOS',
    "input[name*='fecha']", "select[name*='fecha']", "input[name*='hora']", "select[name*='hora']",
    '.ui-datepicker', "input[type='radio'][name*='cita' i]", '#captcha', "input[name*='captcha' i]",
    "img[src*='captcha' i]", 'form[action="salirInicio"] #btnSubmit'];
  const visible = selectors.filter(selector => Array.from(document.querySelectorAll(selector)).some(shown));
  if (Array.from(document.querySelectorAll('select[id^="tramiteGrupo["]')).some(shown)) visible.push('select[id^="tramiteGrupo["]:visible');
  const text = document.body?.innerText ?? '';
  if (text.length > 65536) throw new Error('document inspection limit');
  // The browser's own error page (the site did not open): its code, never its words. Firefox keeps the code in the
  // address of the page (about:neterror?e=...), Chrome in the text (ERR_..., DNS_PROBE_...).
  const networkError = (() => {
    let code = '';
    if (location.protocol === 'chrome-error:') code = (/\b(ERR_[A-Z0-9_]+|DNS_PROBE_[A-Z0-9_]+)\b/.exec(text) || [])[1] || 'chrome_error';
    else if (String(document.documentURI).startsWith('about:neterror')) code = (/[?&]e=([A-Za-z0-9]+)/.exec(document.documentURI) || [])[1] || 'neterror';
    return code.slice(0, 64);
  })();
  const applicant = document.querySelector('#txtIdCitado');
  const restart = document.querySelector('form[action="salirInicio"] #btnSubmit');
  const request = document.querySelector('#btnEnviar');
  const button = shown(restart) ? restart : request;
  // The office select that shares the service form (Madrid `selectSede`): only a `sede`/`idSede` select
  // inside the very same `<form>` as `select[id^="tramiteGrupo["]` counts. Read only, bounded, labels only.
  const prefilter = (() => {
    const service = Array.from(document.querySelectorAll('select[id^="tramiteGrupo["]')).find(shown);
    if (!service || !service.form) return null;
    const office = Array.from(service.form.querySelectorAll('select#sede, select[name="sede"], select#idSede, select[name="idSede"]'))
      .find(el => el.tagName === 'SELECT' && !el.disabled && shown(el));
    if (!office) return null;
    const texts = select => Array.from(select.options).filter(o => !o.disabled).slice(0, 64).map(o => String(o.text).trim().slice(0, 200));
    const selected = office.selectedOptions[0] ? String(office.selectedOptions[0].text).trim().slice(0, 200) : '';
    // After the office is chosen the site may keep more than one service group (Málaga: Extranjería and
    // Policía): the wanted service can be in any of them, so all groups of the form count.
    const services = Array.from(service.form.querySelectorAll('select[id^="tramiteGrupo["]')).filter(shown);
    const serviceTexts = services.flatMap(select => texts(select)).slice(0, 64);
    return { selected, options: texts(office), service_options: serviceTexts };
  })();
  return JSON.stringify({visible, frames:[{text}], official:location.hostname==='icp.administracionelectronica.gob.es', network_error:networkError,
    endpoint:location.pathname.split('/').pop() ?? '', fill_mode:fillMode,
    applicant_editable:!!applicant && !applicant.disabled && !applicant.readOnly && applicant.type!=='hidden',
    button_label:button ? (button.getAttribute('value') || button.innerText || '').trim() : '',
    prefilter,
    shape:{forms:document.forms.length,selects:document.querySelectorAll('select').length,
      buttons:document.querySelectorAll('button,input[type=submit]').length,
      inputs:['text','password','checkbox','radio','email','tel','date'].map(type=>document.querySelectorAll('input[type="'+type+'"]').length)}
  });
}
