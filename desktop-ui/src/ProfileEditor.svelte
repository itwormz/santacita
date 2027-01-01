<script lang="ts">
import {openModal} from './modal';import {onMount,tick,untrack} from 'svelte';
import {loadNotificationEditor,saveProfile,loadBudget,setDailyTarget,loadBrowsers,type ProfileEditorData,type InstalledBrowser} from './bridge';import {browserChoices,fallbackBrowser,preferredBrowser} from './browsers';import {openPublicLink} from './bridge';
import {protectionFields,searchRisk,type ProtectionField} from './protection';import {validateProtection,plannedDayValid,type Protection} from './validation';import {parseDailyTarget,budgetLine,sourceKey,type BudgetSummary} from './budget';import DailyBudgetDialog from './DailyBudgetDialog.svelte';import ConfirmDialog from './ConfirmDialog.svelte';
import {timingInputs,parseTimingInputs,timingValid,timingGroups,timingTitles,type Timings} from './timings';
import NotificationPanel from './NotificationPanel.svelte';
import {notificationError,type NotificationDraft} from './notifications';
import {profileErrors} from './validation';
import {guardProfileSubmit} from './profile-form';
import Icon from './Icon.svelte';import Field from './Field.svelte';import Choice from './Choice.svelte';
let {model,editingId,t,language,onclose,onsaved}: {language:string;model:ProfileEditorData;editingId:string|null;t:(key:string)=>string;onclose:()=>void;onsaved:(id:string)=>void}=$props();
// Each editor owns a draft; cancelling never mutates the loaded profile.
let draft=$state(untrack(()=>({...structuredClone($state.snapshot(model.draft)),browser:model.draft.browser??'firefox'})));let saving=$state(false);let errors=$state<string[]>([]);let dialog:HTMLDialogElement;
let notifications=$state<NotificationDraft|null>(null);let notificationLoading=$state(false);let notificationsDirty=$state(false);let notificationFailure=$state('');let alive=true;
async function notificationTab(){tab='notifications';if(notifications||notificationLoading)return;notificationLoading=true;notificationFailure='';try{const result=await loadNotificationEditor(editingId,model.revision);if(alive)notifications=result.draft;}catch(reason){if(alive)notificationFailure=notificationError(reason,t);}finally{if(alive)notificationLoading=false;}}
let protection=$state<Protection>(untrack(()=>({...model.protection})));let afterBanner=$state(untrack(()=>model.protection.applicant_after_banner??(model.protection.confirm_new_round?'restart':'fill')));let bannerDelay=$state(untrack(()=>String(model.protection.applicant_banner_delay_seconds??5)));let protectionText=$state<Record<string,string>>(untrack(()=>Object.fromEntries(Object.entries(model.protection).filter(([,v])=>typeof v==='number').map(([k,v])=>[k,String(v)]))));let protectionDirty=$state(false);let budgetNote=$state<BudgetSummary|null>(null);let budgetDialog=$state(false);
let tab=$state('data');let timingsDirty=$state(false);let timingFields=$state(untrack(()=>timingInputs(model.timings,{decimals:2,comma:language!=='en'})));
let browsers=$state<InstalledBrowser[]|null>(null);const browserList=$derived(browserChoices(browsers,draft.browser));
const onLinux=/Linux/i.test(navigator.platform);const missingLinks=[{id:'firefox' as const,label:'Firefox'},{id:'chrome' as const,label:'Google Chrome'},{id:'brave' as const,label:'Brave'},{id:'chromium' as const,label:'Chromium'},...(/Win/i.test(navigator.platform)?[{id:'edge' as const,label:'Microsoft Edge'}]:[])];
// Changing the browser on a block needs a second supported browser (unknown while the list loads: not held back).
const secondBrowser=$derived(browsers===null||browsers.filter(b=>b.support==='supported').length>1);
const flagLocked=(field:ProtectionField):boolean=>field.key==='switch_browser_on_block'&&!secondBrowser;
const flagOn=(field:ProtectionField):boolean=>field.source==='timings'?timingFields[field.key]?.[0]!=='false':Boolean((protection as unknown as Record<string,unknown>)[field.key]);
function setFlag(field:ProtectionField,on:boolean){if(field.source==='timings'){timingFields[field.key]=[String(on)];timingsDirty=true;}else{(protection as unknown as Record<string,unknown>)[field.key]=on;protectionDirty=true;}}
const riskMessages=['Пока сайт сообщает, что сит нет, данные не отправляются повторно. Для следующей проверки используется штатная кнопка Salir.','Повторная отправка данных может повысить риск блокировки','Часть настроек защиты отключена. Сайт может временно ограничить отправку запросов.'];
// Recogida de TIE runs a planned day (see «Расписание попыток»): its budget, adaptation, spreading and early retry are not settings.
const RECOGER_HIDDEN=new Set(['daily_target','adaptive_target','distribute_attempts','retry_after_office']);
const recoger=$derived(draft.procedure==='recoger');
const shownProtection=$derived(protectionFields.filter(field=>!(recoger&&RECOGER_HIDDEN.has(field.key))));
const recogerProvinces=untrack(()=>model.provinces.filter(province=>model.recoger_offices?.[province]));
const recogerOffices=$derived(model.recoger_offices?.[draft.province]??[]);
const risk=$derived(searchRisk(draft.applicant_no_slots_mode==='continue'||draft.no_slots_mode==='repeat',Object.fromEntries(shownProtection.filter(field=>field.kind==='flag').map(field=>[field.key,flagOn(field)]))));
const [plannedFrom,plannedUntil]=untrack(()=>(model.protection.working_hours||'08:00-20:00').split('-'));
let hoursFrom=$state(plannedFrom??'08:00');let hoursUntil=$state(plannedUntil??'20:00');
let hotMoments=$state<string[]>(untrack(()=>(model.protection.hot_moments??'').split(/[ ,]+/).filter(Boolean)));let hotDraft=$state('');
const hotLimit=$derived(Math.floor((parseDailyTarget(protectionText.daily_target??'')??10)/2));
function addHot(){const value=hotDraft.trim();if(!/^([01][0-9]|2[0-3]):[0-5][0-9]$/.test(value)||hotMoments.includes(value)||hotMoments.length>=hotLimit)return;hotMoments=[...hotMoments,value].sort();hotDraft='';protectionDirty=true;}
function removeHot(value:string){hotMoments=hotMoments.filter(v=>v!==value);protectionDirty=true;}
// An approximate picture of the day for the strip under the settings: the exact times are chosen by the search.
const clockMinutes=(text:string)=>{const match=/^(\d\d):(\d\d)$/.exec(text.trim());return match&&Number(match[2])<60&&Number(match[1])*60+Number(match[2])<=1440?Number(match[1])*60+Number(match[2]):null;};
/** The hours are rejected together when the start is not before the end. */
const hoursReversed=$derived.by(()=>{const from=clockMinutes(hoursFrom),until=clockMinutes(hoursUntil);return from!==null&&until!==null&&from>=until;});
const dayMarks=$derived.by(()=>{
 const from=clockMinutes(hoursFrom),until=clockMinutes(hoursUntil),target=Math.min(10,parseDailyTarget(protectionText.daily_target??'')??10);
 if(from===null||until===null||from>=until)return null;
 const hot=hotMoments.map(clockMinutes).filter((v):v is number=>v!==null).flatMap(v=>[v+0.5,v+2.5]).slice(0,target).map(at=>({at,hot:true}));
 const rest=target-hot.length;
 return {from,until,marks:[...hot,...Array.from({length:rest},(_,i)=>({at:from+(until-from)*(2*i+1)/(2*rest),hot:false}))]};
});
let access=$state(draft.access_mode==='certificate'?'certificate':draft.access_mode==='clave'?draft.clave_method:'unconfigured');
// Escape closes an untouched editor at once and asks first when there are edits to lose; the browser picked by itself is not an edit.
const original=untrack(()=>({...$state.snapshot(draft)}));const originalAccess=untrack(()=>access);let leaving=$state(false);
const edited=()=>timingsDirty||protectionDirty||notificationsDirty||access!==originalAccess||(Object.keys(original) as (keyof typeof original)[]).some(key=>draft[key]!==original[key]);
let lastDocument=draft.document_type;let regresoDocument=draft.document_type;const documentDrafts=new Map([[draft.document_type,draft.document_number]]);
function documentChanged(type:string){documentDrafts.set(lastDocument,draft.document_number);draft.document_number=documentDrafts.get(type)??'';draft.document_type=type;lastDocument=type;}
let lastProcedure=draft.procedure;
function procedureChanged(service:string){
 if(lastProcedure==='regreso'&&service!=='regreso')regresoDocument=draft.document_type;
 if(service==='regreso')documentChanged(regresoDocument);else documentChanged('NIE');
 // An office is only part of a Recogida profile: chosen from the offices that offer it, dropped on any other service.
 if(service==='recoger'){draft.fill_mode='manual';if(recogerProvinces.length&&!recogerProvinces.includes(draft.province))draft.province=recogerProvinces[0];if(!(model.recoger_offices?.[draft.province]??[]).includes(draft.office))draft.office='';protectionDirty=true;}
 else if(lastProcedure==='recoger'){draft.office='';protectionDirty=true;}
 lastProcedure=service;
}
const choices=(values:string[])=>values.map(value=>({value,label:value}));
onMount(()=>{loadBrowsers().then(value=>{if(!alive)return;browsers=value;const next=editingId===null?preferredBrowser(value):fallbackBrowser(value,draft.browser);if(next&&next!==draft.browser)original.browser=draft.browser=next;}).catch(()=>{});if(editingId)loadBudget(editingId).then(value=>{if(alive)budgetNote=value;}).catch(()=>{});const close=openModal(dialog);dialog.querySelector<HTMLInputElement>('input')?.focus();return()=>{alive=false;notifications=null;close();};});
/** Opens the tab with the rejected value and puts the cursor there. */
async function showInvalid(){tab='timings';await tick();dialog.querySelector<HTMLInputElement>('input[aria-invalid="true"]')?.focus();}
const delayInvalid=$derived((parseDailyTarget(bannerDelay)??3601)>3600);
async function save(){if(saving||notificationLoading)return;if(draft.procedure!=='recoger'&&!['certificate','movil','permanente'].includes(access)){errors=[t('Выбрать способ авторизации')];tab='data';return;}let timings:Timings|null=null;if(timingsDirty){try{timings=parseTimingInputs($state.snapshot(timingFields),model.timings);}catch{errors=[t('Проверить значения интервалов')];void showInvalid();return;}}
 const candidate:Record<string,unknown>={...$state.snapshot(protection)};for(const field of protectionFields)if(field.kind==='int'&&field.source==='protection')candidate[field.key]=parseDailyTarget(protectionText[field.key]??'')??NaN;
 if(protectionDirty&&draft.applicant_no_slots_mode==='wait'){
  candidate.applicant_after_banner=afterBanner;
  if(afterBanner==='reload')candidate.applicant_banner_delay_seconds=parseDailyTarget(bannerDelay)??NaN;
 }
 if(draft.procedure==='recoger'){
  candidate.working_hours=`${hoursFrom.trim()}-${hoursUntil.trim()}`;candidate.hot_moments=hotMoments.join(' ');
  if(!plannedDayValid(candidate)){errors=[t('Проверить расписание попыток')];void showInvalid();return;}
 }else{candidate.working_hours='';candidate.hot_moments='';}
 if(protectionDirty){
  const invalid=validateProtection(candidate);
  if(invalid.length){errors=[t(invalid.includes('applicant_banner_delay_seconds')?'Пауза перед обновлением должна быть от 1 до 3600 секунд.':'Проверить значения защиты от бана')];void showInvalid();return;}
 }
 saving=true;errors=[];if(draft.procedure==='recoger'){draft.access_mode='without_clave';draft.fill_mode='manual';}else{draft.access_mode=access==='certificate'?'certificate':'clave';if(access!=='certificate')draft.clave_method=access;}
 try{const result=await saveProfile(editingId,draft,model.revision,timings,notificationsDirty&&notifications?$state.snapshot(notifications):null,protectionDirty?candidate as unknown as Protection:null);onsaved(result.id);}catch(error){const failure=error as {code?:string;errors?:string[]};errors=failure?.code?.startsWith('secrets_')?[notificationError(failure,t)]:failure?.code==='validation'?profileErrors(failure.errors??['unknown'],t):[t(failure?.code==='conflict'?'Файл изменён извне. Перед сохранением открыть настройки заново.':'Не удалось сохранить профиль')];}finally{saving=false;}}
</script>
<dialog class="profile-editor" bind:this={dialog} oncancel={event=>{event.preventDefault();if(saving)return;if(edited())leaving=true;else onclose();}}>
<form novalidate use:guardProfileSubmit onsubmit={event=>{event.preventDefault();void save();}}>
 <h1>{t(editingId?'Редактирование профиля':'Новый профиль')}</h1>
 <div class="editor-tabs" role="tablist" aria-label={t('Настройки профиля')}><button type="button" role="tab" aria-selected={tab==='data'} class:selected={tab==='data'} onclick={()=>tab='data'}>{t('Данные')}</button><button type="button" role="tab" aria-selected={tab==='timings'} class:selected={tab==='timings'} onclick={()=>tab='timings'}>{t('Тайминги и повторы')}</button><button type="button" role="tab" aria-selected={tab==='notifications'} class:selected={tab==='notifications'} onclick={()=>void notificationTab()}>{t('Уведомления')}</button></div>
 <div class="editor-scroll"><fieldset disabled={saving}>
 {#if tab==='data'}<div class="editor-grid">
  <Field label={t('Название профиля')} icon="user" bind:value={draft.label}/>
  <Choice label={t('Провинция')} icon="pin" bind:value={draft.province} options={choices(recoger?recogerProvinces:model.provinces)} onchange={()=>{if(recoger&&!recogerOffices.includes(draft.office))draft.office='';}}/>
  <div class:wide={recoger}><Choice label={t('Услуга')} icon="file_text" bind:value={draft.procedure} options={[{value:'huellas',label:'Toma de huellas / TIE'},{value:'regreso',label:'Autorización de regreso'},{value:'recoger',label:'Recogida de TIE'}]} onchange={procedureChanged}/></div>
  {#if recoger}<div class="wide"><Choice label={t('Офис, где лежит карточка')} icon="office" bind:value={draft.office} options={choices(recogerOffices)} search searchLabel={t('Поиск офиса')}/></div>{/if}
  {#if !recoger}<Choice label={t('Способ авторизации')} icon="key" bind:value={access} options={[{value:'certificate',label:t('Электронный сертификат')},{value:'movil',label:'Cl@ve Móvil'},{value:'permanente',label:'Cl@ve Permanente'}]}/>{/if}
  <div class="wide"><Choice label={t('Браузер')} icon="globe" bind:value={draft.browser} options={browserList.options}/>{#if browsers!==null&&!browsers.some(b=>b.support==='supported')}<p class="error browser-missing" role="alert">{t('Совместимый браузер не найден. Установите:')} {#each missingLinks as link,index}{#if index>0} · {/if}<button type="button" class="link-button" onclick={()=>void openPublicLink(link.id,language)}>{link.label}</button>{/each}</p>{#if onLinux}<p class="muted">{t('Версии из snap не подходят. Установите Chrome из пакета .deb или Firefox из APT-репозитория Mozilla.')}</p>{/if}{/if}</div>
  {#if !recoger}<div class="identity-modes"><div class="mode-buttons" role="group" aria-label={t('NIE и имя')}><button type="button" class:selected={draft.fill_mode==='copy'} aria-pressed={draft.fill_mode==='copy'} onclick={()=>draft.fill_mode='copy'}><Icon name="copy" size={17}/>{t('Из авторизации')}</button><button type="button" class:selected={draft.fill_mode==='manual'} aria-pressed={draft.fill_mode==='manual'} onclick={()=>draft.fill_mode='manual'}><Icon name="pencil" size={17}/>{t('Ввести вручную')}</button></div>{#if draft.fill_mode==='copy'}<small class="muted">{t('NIE и имя будут взяты после входа на сайт.')}</small>{/if}</div>{/if}
  {#if draft.fill_mode!=='copy'}
   <div class="wide document-row">{#if draft.procedure==='regreso'}<div class="document-type"><Choice label={t('Документ')} icon="id" bind:value={draft.document_type} options={[{value:'NIE',label:'NIE'},{value:'DNI',label:'DNI'},{value:'PASSPORT',label:t('Паспорт')}]} onchange={documentChanged}/></div>{/if}
   <div class="document-number"><Field label={draft.document_type==='PASSPORT'?t('Паспорт'):draft.document_type} icon="id" bind:value={draft.document_number} maxlength={20}/></div></div>
   <div class="wide"><Field label={t('Имя и фамилия')} icon="user" bind:value={draft.full_name}/></div>
  {/if}
  <Field label={t('Телефон')} icon="phone" bind:value={draft.phone} type="tel" maxlength={24}/><Field label={t('Почта')} icon="mail" bind:value={draft.email} type="email" maxlength={254}/>
  {#if draft.procedure==='huellas'}<div class="wide"><Choice label={t('Гражданство')} icon="globe" bind:value={draft.nationality} options={choices(model.nationalities)}/></div>{/if}
 </div>{:else if tab==='timings'}
 <div class="timings-grid">
 {#if recoger}<h2>{t('Расписание попыток')}</h2>
 <div class="timing-field" title={t('Не больше 10: столько попыток в день сайт даёт на один NIE и один IP.')}><span>{t('Попыток в день')}</span><div class="timing-values"><input aria-label={t('Попыток в день')} inputmode="numeric" maxlength="2" value={protectionText.daily_target??'10'} aria-invalid={(parseDailyTarget(protectionText.daily_target??'10')??11)>10||hotMoments.length>hotLimit} oninput={event=>{protectionText.daily_target=event.currentTarget.value;protectionDirty=true;}}/><small>{t('из 10')}</small></div></div>
 <div class="timing-field"><span>{t('Рабочее время (Мадрид)')}</span><div class="timing-values"><input aria-label={t('Начало рабочего времени')} inputmode="numeric" maxlength="5" bind:value={hoursFrom} aria-invalid={clockMinutes(hoursFrom)===null||hoursReversed} oninput={()=>protectionDirty=true}/><span class="muted">—</span><input aria-label={t('Конец рабочего времени')} inputmode="numeric" maxlength="5" bind:value={hoursUntil} aria-invalid={clockMinutes(hoursUntil)===null||hoursReversed} oninput={()=>protectionDirty=true}/></div></div>
 <div class="timing-field wide"><span>{t('Важные моменты: 2 попытки, через 30 с и через 2:30 после')}</span><div class="hot-moments">{#each hotMoments as moment}<span class="hot-chip">{moment}<button type="button" class="icon-button" aria-label={t('Убрать')} onclick={()=>removeHot(moment)}><Icon name="close" size={13}/></button></span>{/each}{#if hotMoments.length<hotLimit}<input class="hot-input" aria-label={t('Новый важный момент')} placeholder="09:00" inputmode="numeric" maxlength="5" bind:value={hotDraft} onkeydown={event=>{if(event.key==='Enter'){event.preventDefault();addHot();}}}/><button type="button" class="hot-add" onclick={addHot}><Icon name="plus" size={14}/>{t('Добавить')}</button>{/if}</div></div>
 {#if dayMarks}<div class="day-strip wide" aria-hidden="true"><div class="day-bar"></div><div class="day-work" style:left={`${dayMarks.from/14.4}%`} style:width={`${(dayMarks.until-dayMarks.from)/14.4}%`}></div>{#each dayMarks.marks as mark}<div class="day-mark" class:hot={mark.hot} style:left={`${mark.at/14.4}%`}></div>{/each}{#each [0,6,12,18,24] as hour}<span class="day-hour" style:left={`${hour*100/24}%`}>{String(hour).padStart(2,'0')}</span>{/each}</div>{/if}
 <small class="muted wide">{t('Сайт даёт 10 попыток в день на NIE и на IP. Попытки с этого NIE или этого IP, сделанные в другом месте, тоже расходуют лимит. Попытка — нажатие «Solicitar Cita» с данными; проход до формы попытку не тратит.')}</small>
 {/if}
 <h2>{t('Форма заявителя')}</h2>
 <div class:wide={draft.applicant_no_slots_mode!=='wait'}><Choice label={t('Пока видно «Сит нет»')} icon="user" bind:value={draft.applicant_no_slots_mode} options={[{value:'wait',label:t('Ждать')},{value:'continue',label:t('Заполнить форму')}]}/></div>
 {#if draft.applicant_no_slots_mode==='wait'}
 <div class="banner-preference" class:with-delay={afterBanner==='reload'}>
  <Choice label={t('Когда плашка исчезла')} icon="restart" value={afterBanner} onchange={value=>{if(value==='restart'||value==='reload'||value==='fill'){afterBanner=value;protectionDirty=true;}}} options={[{value:'restart',label:t('Начать заново')},{value:'reload',label:t('Обновить после паузы')},{value:'fill',label:t('Заполнить форму')}]}/>
  {#if afterBanner==='reload'}<div class="timing-field" title={t('Пауза перед обновлением текущей формы')}><span>{t('Пауза')}</span><div class="timing-values"><input aria-label={t('Пауза перед обновлением в секундах')} inputmode="numeric" bind:value={bannerDelay} aria-invalid={delayInvalid} oninput={()=>protectionDirty=true}/><small>{t('с')}</small></div></div>{/if}
 </div>
 {/if}
 <h2>{t('Ответ на запрос ситы')}</h2>
 <div class="wide"><Choice label={t('Если сайт ответил «Сит нет»')} icon="restart" bind:value={draft.no_slots_mode} options={[{value:'reload',label:t('Начать поиск с начала')},{value:'salir',label:t('Нажать Salir')},{value:'repeat',label:t('Повторить запрос')}]}/></div>
 {#if draft.no_slots_mode==='repeat'}<small class="muted wide">{t('Повторная отправка данных расходует одну попытку.')}</small>{/if}
 <h2>{t('Защита от бана')}</h2>
 {#each shownProtection as field}{#if field.kind==='flag'}<div class="protection-card" class:locked={flagLocked(field)} title={t(flagLocked(field)?'Нужен второй браузер: Chrome, Brave, Chromium или Firefox.':field.description)}><span>{t(field.title)}</span><i class="help"><Icon name="info" size={13}/></i><button type="button" class="switch" role="switch" aria-label={t(field.title)} aria-checked={flagOn(field)&&!flagLocked(field)} disabled={flagLocked(field)} onclick={()=>setFlag(field,!flagOn(field))}><span></span></button></div>{:else if field.kind==='timing'}<div class="timing-field with-icon" title={t(field.description)}><i class="lead"><Icon name="shield" size={17}/></i><span>{t(field.title)}</span><i class="help"><Icon name="info" size={13}/></i><div class="timing-values"><input aria-label={t(field.title)} inputmode="decimal" autocomplete="off" spellcheck="false" bind:value={timingFields[field.key][0]} aria-invalid={!timingValid(timingFields,field.key,model.timings)} oninput={()=>timingsDirty=true}/><small>{t('с')}</small></div></div>{:else}<div class="timing-field" title={t(field.description)}><span>{t(field.title)}</span><i class="help"><Icon name="info" size={13}/></i><div class="timing-values"><input aria-label={t(field.title)} inputmode="numeric" maxlength="10" value={protectionText[field.key]} aria-invalid={parseDailyTarget(protectionText[field.key]??'')===null} oninput={event=>{protectionText[field.key]=event.currentTarget.value;protectionDirty=true;}}/>{#if field.unit}<small>{t(field.unit)}</small>{/if}</div></div>{/if}{/each}
 {#if budgetNote&&!recoger}<div class="budget-note"><span class="muted">{budgetLine(budgetNote,t).split('\n')[0]} · {t(sourceKey(budgetNote))}</span><button type="button" class="icon-button" title={t('Изменить на сегодня')} aria-label={t('Изменить на сегодня')} onclick={()=>budgetDialog=true}><Icon name="pencil" size={16}/></button></div>{/if}
 <div class="search-behavior" class:risk={risk.risk}><Icon name={risk.risk?'shield':'check'} size={18}/><div><strong>{t(risk.risk?'Возможны блокировки':'Рекомендуется для обычного поиска')}</strong><p>{t(riskMessages[risk.message])}</p></div></div>
 <small class="muted wide">{t('Выбор поведения не меняет интервалы и паузы восстановления.')}</small>
 {#each timingGroups as group}<h2>{t(group.title)}</h2>{#each group.fields as [key,label]}
 <div class="timing-field with-icon" title={t(timingTitles[key]??label)}><i class="lead"><Icon name={key==='alert_seconds'?'bell':key==='reload_seconds'?'globe':'info'} size={17}/></i><span>{t(label)}</span><i class="help"><Icon name="info" size={13}/></i><div class="timing-values">{#each timingFields[key] as _,index}{#if index>0}<span class="muted">—</span>{/if}<input aria-label={t(label)+(timingFields[key].length===2?(index===0?' · min':' · max'):'')} inputmode="decimal" autocomplete="off" spellcheck="false" bind:value={timingFields[key][index]} aria-invalid={!timingValid(timingFields,key,model.timings)} oninput={()=>timingsDirty=true}/>{/each}<small>{t(key.endsWith('_ms')?'мс':'с')}</small></div></div>
 {/each}{/each}
 </div>{:else}{#if notificationLoading}<p role="status" class="muted">{t('Загрузка…')}</p>{:else if notifications}<NotificationPanel bind:draft={notifications} {t} {language} profile={draft.label} province={draft.province} onchange={()=>notificationsDirty=true}/>{:else}<p class="notification-error" role="alert">{notificationFailure}</p><button type="button" onclick={()=>void notificationTab()}>{t('Повторить')}</button>{/if}{/if}</fieldset></div>
 <p class="editor-note muted">{t('Пароли и подтверждения — только в браузере.')}</p>
 {#if errors.length}<div class="editor-errors" role="alert">{#each errors as error}<p>{t(error)}</p>{/each}</div>{/if}
 <div class="editor-actions"><button type="button" disabled={saving} onclick={onclose}><Icon name="close"/>{t('Отмена')}</button><button class="primary" type="submit" disabled={saving||notificationLoading}><Icon name="check"/>{t('Сохранить профиль')}</button></div>
</form>
{#if budgetDialog&&budgetNote}<DailyBudgetDialog budget={budgetNote} {t} onclose={()=>budgetDialog=false} onsave={async target=>{await setDailyTarget(target,editingId);budgetNote=await loadBudget(editingId!);budgetDialog=false;}}/>{/if}
{#if leaving}<ConfirmDialog title={t('Закрыть без сохранения?')} text={t('Изменения профиля не сохранены.')} confirm={t('Закрыть без сохранения')} cancel={t('Продолжить редактирование')} onconfirm={onclose} oncancel={()=>leaving=false}/>{/if}
</dialog>

<style>
.banner-preference.with-delay{display:grid;grid-template-columns:minmax(0,1fr) 64px;gap:6px;align-items:stretch}
.banner-preference .timing-field{padding-inline:6px}
.banner-preference .timing-values input{max-width:32px}
.banner-preference :global(.profile-field){padding-inline:8px}
.banner-preference :global(.profile-field small){white-space:normal}
@media(max-width:600px){.banner-preference{grid-column:1/-1}}
.hot-moments{display:flex;flex-wrap:wrap;gap:6px;align-items:center}
.hot-chip{display:inline-flex;align-items:center;gap:2px;border:1px solid var(--strong);border-radius:14px;padding:1px 2px 1px 10px;font-family:PlexMono,monospace;font-size:12px}
.hot-chip .icon-button{width:22px;height:22px;min-height:22px;padding:3px}
.hot-input{width:64px;border:0;border-bottom:1px solid var(--line);background:none;color:var(--text);font:inherit;height:26px;padding:2px 4px;outline:none}
.hot-add{min-height:26px;padding:2px 10px;border-style:dashed;color:var(--accent-text);background:none;gap:4px}
.day-strip{position:relative;height:44px;margin:2px 0}
.day-bar{position:absolute;left:0;right:0;top:12px;height:8px;border-radius:4px;background:var(--surface);border:1px solid var(--line)}
.day-work{position:absolute;top:12px;height:8px;border-radius:4px;background:var(--selection)}
.day-mark{position:absolute;top:8px;width:2px;height:16px;margin-left:-1px;background:var(--accent-text)}
.day-mark.hot{background:var(--warning)}
.day-hour{position:absolute;top:28px;font-size:10px;color:var(--muted);transform:translateX(-50%)}
.day-hour:first-of-type{transform:none}
</style>
