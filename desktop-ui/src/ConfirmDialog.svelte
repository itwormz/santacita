<script lang="ts">
import {openModal} from './modal';import {onMount} from 'svelte';
let {title,text,confirm,cancel,onconfirm,oncancel}:{title:string;text:string;confirm:string;cancel:string;onconfirm:()=>void;oncancel:()=>void}=$props();
let dialog:HTMLDialogElement;let keep:HTMLButtonElement;
onMount(()=>{const close=openModal(dialog);keep.focus();return close;});
</script>
<dialog class="confirm-dialog" aria-labelledby="confirm-title" bind:this={dialog} oncancel={event=>{event.preventDefault();oncancel();}}>
<h2 id="confirm-title">{title}</h2><p class="muted">{text}</p>
<div class="actions"><button type="button" onclick={onconfirm}>{confirm}</button><button type="button" class="primary" bind:this={keep} onclick={oncancel}>{cancel}</button></div>
</dialog>
<style>.confirm-dialog{width:min(510px,calc(100vw - 32px));padding:22px;border:1px solid var(--strong);border-radius:12px;background:var(--bg);color:var(--text)}.confirm-dialog::backdrop{background:#0008}h2{font-size:19px;margin:0 0 12px}p{margin:0}.actions{display:flex;justify-content:flex-end;flex-wrap:wrap;gap:10px;margin-top:18px}</style>
