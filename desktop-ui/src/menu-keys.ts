/** Keyboard of a popup list of buttons: arrows, Home and End move, Escape and Tab close it; the focus returns to the button that opened it. */
export function menuKeys(node:HTMLElement,close:()=>void){
 const active=document.activeElement;
 const opener=node.parentElement?.querySelector<HTMLElement>(':scope > [aria-expanded]')??(active instanceof HTMLElement?active:null);
 const items=()=>[...node.querySelectorAll<HTMLElement>('button:not(:disabled)')];
 // After the press that opened the menu: the button under the pointer takes the focus with it.
 const timer=setTimeout(()=>(node.querySelector<HTMLElement>('[aria-selected="true"],.chosen')??items()[0])?.focus());
 const key=(event:KeyboardEvent)=>{
  if(event.key==='Escape'||event.key==='Tab'){if(event.key==='Escape'){event.preventDefault();event.stopPropagation();}opener?.focus();close();return;}
  const list=items();const at=list.indexOf(document.activeElement as HTMLElement);
  const next=event.key==='ArrowDown'?Math.min(list.length-1,at+1):event.key==='ArrowUp'?Math.max(0,at-1):event.key==='Home'?0:event.key==='End'?list.length-1:-1;
  if(next<0)return;event.preventDefault();list[next]?.focus();
 };
 node.addEventListener('keydown',key);
 // The popup may already be out of the page, its focused button with it: the focus is then on the body. A press outside moves the
 // focus once more after this, so look again when it is over; a control that took the focus keeps it.
 const giveBack=()=>{const now=document.activeElement;if(!now||now===document.body||node.contains(now))opener?.focus();};
 return{destroy(){clearTimeout(timer);node.removeEventListener('keydown',key);giveBack();setTimeout(giveBack);}};
}
