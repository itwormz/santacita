() => {
 // Consent already given: the site's script hides the bar once it runs, which a hidden window can put off. Until
 // then the bar still has its size, so its look alone does not say whether it is waiting for an answer.
 if (/(?:^|;\s*)viewed_cookie_policy=/.test(document.cookie)) return 'refused';
 const candidates=Array.from(document.querySelectorAll('#cookie-law-info-bar #cookie_action_close_header')).filter(el=>{
  const s=getComputedStyle(el),b=el.getBoundingClientRect();
  return el.isConnected && !el.disabled && s.visibility!=='hidden' && s.visibility!=='collapse' && b.width>0 && b.height>0;
 });
 return candidates.length===1 ? candidates[0] : 'refused';
}
