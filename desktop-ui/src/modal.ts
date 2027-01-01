/** Shows a modal dialog; the returned cleanup closes it and gives the focus back to what had it before. */
export function openModal(dialog:HTMLDialogElement):()=>void{
 const opener=document.activeElement;dialog.showModal();
 return()=>{dialog.close();if(opener instanceof HTMLElement&&opener.isConnected)opener.focus();};
}
