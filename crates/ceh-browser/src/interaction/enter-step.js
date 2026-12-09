_step => {
  try {
    const buttons = Array.from(document.querySelectorAll('#btnEntrar')).filter(el => {
      const style = getComputedStyle(el), box = el.getBoundingClientRect();
      return el.isConnected && !el.disabled && style.visibility !== 'hidden' && style.visibility !== 'collapse' && box.width > 0 && box.height > 0;
    });
    if (buttons.length !== 1) return 'refused';
    const button = buttons[0];
    const label = button.tagName === 'INPUT' ? button.value : button.innerText;
    const form = button.form;
    if (!/entrar/i.test(label) || !form) return 'refused';
    if ((form.getAttribute('action') || '').split('/').pop() !== 'acEntrada') return 'refused';
    return button;
  } catch (_) { return 'refused'; }
}
