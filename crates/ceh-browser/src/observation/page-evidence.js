() => {
  // Read only: a copy of the page as it is now, with what the fields hold, for the diagnostics folder.
  if (location.origin !== 'https://icp.administracionelectronica.gob.es') return null;
  const copy = document.documentElement.cloneNode(true);
  const live = document.documentElement.querySelectorAll('input, textarea, select');
  const copied = copy.querySelectorAll('input, textarea, select');
  if (live.length === copied.length) {
    live.forEach((field, i) => {
      const target = copied[i];
      if (field.type === 'checkbox' || field.type === 'radio') {
        if (field.checked) target.setAttribute('checked', ''); else target.removeAttribute('checked');
      } else if (field.localName === 'select') {
        [...target.options].forEach((option, k) => {
          if (field.options[k]?.selected) option.setAttribute('selected', ''); else option.removeAttribute('selected');
        });
      } else if (field.localName === 'textarea') {
        target.textContent = field.value;
      } else if (field.type !== 'password') {
        target.setAttribute('value', field.value);
      }
    });
  }
  copy.querySelectorAll('script').forEach(script => script.textContent = '');
  const html = '<!doctype html>\n' + copy.outerHTML;
  return html.length <= 4 * 1024 * 1024 ? html : null;
}
