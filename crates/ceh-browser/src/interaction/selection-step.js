step => {
  try {
    const shown = el => {
      if (!el || !el.isConnected) return false;
      const style = getComputedStyle(el), box = el.getBoundingClientRect();
      return style.visibility !== 'hidden' && style.visibility !== 'collapse' && box.width > 0 && box.height > 0;
    };
    // Service labels differ between provinces by case, accent and the spacing around '-'; the
    // similar 4088 TIE-collection service keeps a different wording, so only these rules are ignored.
    const norm = s => String(s).normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/\s*-\s*/g, '-').replace(/\s+/g, ' ').trim().toLowerCase();
    const matchesLabel = label => step.province || step.office
      ? step.labels.includes(label)
      : step.labels.some(expected => norm(expected) === norm(label));
    // The office select that shares the service form (Madrid `selectSede`); never the booking-page `#idSede`.
    const serviceForm = () => {
      const service = Array.from(document.querySelectorAll('select[id^="tramiteGrupo["]')).find(shown);
      return service ? service.form : null;
    };
    const officeInForm = form => form
      ? Array.from(form.querySelectorAll('select#sede, select[name="sede"], select#idSede, select[name="idSede"]'))
          .find(el => el.tagName === 'SELECT' && !el.disabled && shown(el))
      : null;
    const choices = [];
    if (step.sede) {
      const form = serviceForm();
      if (!form) return 'refused';
      const select = officeInForm(form);
      if (!select) return 'refused';
      for (const option of select.options) {
        // A placeholder or "Cualquier oficina" is never a target: only the profile's own office label.
        if (['', '0', '-1'].includes(String(option.value).trim()) ||
            /selecci[oó]n|seleccione|seleccionar|elija|cualquier oficina/i.test(option.text)) continue;
        if (matchesLabel(option.text) && !option.disabled && !(option.parentElement.tagName === 'OPTGROUP' && option.parentElement.disabled)) choices.push({select, option});
      }
    } else {
      const selectors = step.office ? '#idSede, select[name="idSede"]' : step.province ? '#form' : 'select[id^="tramiteGrupo["]';
      for (const select of document.querySelectorAll(selectors)) {
        if (select.tagName !== 'SELECT' || select.disabled || !shown(select)) continue;
        for (const option of select.options) {
          if ((step.office ? (!['','0','-1'].includes(option.value.trim()) && !/selecci[oó]n|seleccione|seleccionar|elija|cualquier oficina/i.test(option.text)) : matchesLabel(option.label)) && !option.disabled && !(option.parentElement.tagName === 'OPTGROUP' && option.parentElement.disabled)) choices.push({select,option});
        }
      }
    }
    let candidates = choices;
    if (step.office && step.officeOptions?.length) {
      // The callback names an option in this exact list, never a site option value.
      if (choices.length !== step.officeOptions.length ||
          choices.some(({select, option}, i) => select !== choices[0].select || option.text !== step.officeOptions[i])) return 'refused';
      candidates = choices.filter(({option}) => step.labels.includes(option.text));
      if (candidates.length !== 1) return 'refused';
      const target = candidates[0].option;
      if (choices.some(({option}) => option !== target && (option.value === target.value || option.selected))) return 'refused';
    }
    if (candidates.length !== 1) return 'refused';
    const {select, option} = candidates[0];
    // Python `_select_without_focus`: one input and one change event, no focus, no keyboard or pointer events.
    if (step.operation === 'select') {
      if (select.selectedOptions[0] === option) return 'unchanged';
      select.value = option.value;
      select.dispatchEvent(new Event('input', {bubbles: true, composed: true}));
      select.dispatchEvent(new Event('change', {bubbles: true}));
      return select.isConnected && select.selectedOptions[0] === option ? 'changed' : 'unknown';
    }
    if (step.operation === 'verify') {
      if (select.selectedOptions[0] !== option) return 'refused';
      // Before the service form is submitted, the office chosen in the same form must still stand.
      if (step.verifyOffice) {
        const office = officeInForm(serviceForm());
        if (!office) return 'refused';
        const chosen = office.selectedOptions[0];
        if (!chosen || ['','0','-1'].includes(String(chosen.value).trim()) ||
            /selecci[oó]n|seleccione|seleccionar|elija|cualquier oficina/i.test(chosen.text) ||
            !step.verifyOffice.some(expected => norm(expected) === norm(chosen.text))) return 'refused';
      }
      return 'unchanged';
    }
    if (step.operation === 'target') return select;
    if (step.operation === 'label') return 'label:' + option.label;
    if (step.operation !== 'submit') return 'refused';
    if (select.selectedOptions[0] !== option) return 'refused';
    const buttons = Array.from(document.querySelectorAll(step.office ? 'button, input[type=submit], input[type=button], a' : '#btnAceptar')).filter(el => shown(el) && !el.disabled && (!step.office || /(?:siguiente|aceptar|continuar|confirmar)/i.test(el.tagName === 'INPUT' ? el.value : el.innerText)));
    if (step.office && (!select.form || buttons.length !== 1 || buttons[0].form !== select.form)) return 'refused';
    if (buttons.length !== 1 || (select.form && buttons[0].form && select.form !== buttons[0].form)) return 'refused';
    return buttons[0];
  } catch (_) {
    return 'refused';
  }
}
