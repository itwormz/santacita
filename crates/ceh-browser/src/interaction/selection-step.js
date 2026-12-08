step => {
  try {
    const shown = el => {
      if (!el || !el.isConnected) return false;
      const style = getComputedStyle(el), box = el.getBoundingClientRect();
      return style.visibility !== 'hidden' && style.visibility !== 'collapse' && box.width > 0 && box.height > 0;
    };
    const selectors = step.office ? '#idSede, select[name="idSede"]' : step.province ? '#form' : 'select[id^="tramiteGrupo["]';
    // Service labels differ between provinces by case, accent and the spacing around '-'; the
    // similar 4088 TIE-collection service keeps a different wording, so only these rules are ignored.
    const norm = s => String(s).normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/\s*-\s*/g, '-').replace(/\s+/g, ' ').trim().toLowerCase();
    const matchesLabel = label => step.province || step.office
      ? step.labels.includes(label)
      : step.labels.some(expected => norm(expected) === norm(label));
    const choices = [];
    for (const select of document.querySelectorAll(selectors)) {
      if (select.tagName !== 'SELECT' || select.disabled || !shown(select)) continue;
      for (const option of select.options) {
        if ((step.office ? (!['','0','-1'].includes(option.value.trim()) && !/selecci[oó]n|seleccione|seleccionar|elija|cualquier oficina/i.test(option.text)) : matchesLabel(option.label)) && !option.disabled && !(option.parentElement.tagName === 'OPTGROUP' && option.parentElement.disabled)) choices.push({select,option});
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
    if (step.operation === 'verify') return select.selectedOptions[0] === option ? 'unchanged' : 'refused';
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
