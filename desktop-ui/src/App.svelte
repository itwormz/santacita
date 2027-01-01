<script lang="ts">
import {version as appVersion} from '../package.json';
import {onMount} from 'svelte';
import {replyBaseline,searchHealth,type SearchHealth} from './search-health';
import {journalText,nextSelection} from './journal-copy';import {buildEntries,displayRows,type DisplayRow} from './journal-view';import {selectionScope,defaultWidths,resizeWidths,loadWidths,saveWidths,type JournalKind} from './journal-columns';import {journalMessage} from './journal-text';
import {developerState,legacyCandidates,checkUpdates,type UpdateStatus,searchSnapshot,startSearch,controlSearch,showSearchBrowser,copyText,resetSession,loadStatistics,loadBudget,loadJournalHistory,setDailyTarget,tryAppointmentNow,resumeSearch,type SearchSnapshot,type SearchRow} from './bridge';
import {budgetLine,sourceKey,waitReasonKey,attemptWindowLabel,showTryNowButton,canResume,type BudgetSummary} from './budget';
import DailyBudgetDialog from './DailyBudgetDialog.svelte';import ImportOfferDialog from './ImportOfferDialog.svelte';
import {promotedControl,pages,statuses,searchErrors,countdown,pauseTooSoon,pendingControl,startBlock,startBlockText,type PendingControl} from './work-state';
import {workCheckTotals,madridDayKey} from './statistics';
import {SerialWrites} from './serial';
import {PersistedValue} from './persisted-value';import {LatestRequest} from './latest-request';
import SettingsPreferences from './SettingsPreferences.svelte';
import StatisticsPanel from './StatisticsPanel.svelte';
import Icon from './Icon.svelte';import AboutDialog from './AboutDialog.svelte';
import {bootstrap,loadEditor,savePreferences,selectProfile,openDiagnostics,type Bootstrap,type ProfileEditorData,type Preferences} from './bridge';
import ProfileEditor from './ProfileEditor.svelte';
import {menuKeys} from './menu-keys';import {translate,languages,languageTag} from './i18n';
let data=$state<Bootstrap|null>(null);let native=$state(false);let error=$state('');let tab=$state('work');let journal=$state('timeline');let selected=$state<string|null>(null);let language=$state('ru');let dark=$state(true);let sound=$state(true);let diagnostics=$state(false);let preventSleep=$state(true);let automaticUpdates=$state(true);let betaUpdates=$state(false);let editor=$state<ProfileEditorData|null>(null);let editingId=$state<string|null>(null);let loadingEditor=$state(false);let profileMenu=$state(false);let languageMenu=$state(false);let about=$state(false);
let search=$state<SearchSnapshot|null>(null);let searchBusy=$state(false);let now=$state(Date.now());let statsRefresh=$state(0);let checkSummary=$state<{profile:string;day:string;today:number|null;all:number|null}|null>(null);
const statisticsDay=$derived(madridDayKey(now));const todayChecks=$derived(checkSummary?.profile===selected&&checkSummary.day===statisticsDay?checkSummary.today:null);const allChecks=$derived(checkSummary?.profile===selected?checkSummary.all:null);
let idleBudget=$state<BudgetSummary|null>(null);let budgetDialog=$state(false);let notice=$state('');let confirmRequest=$state(false);
let idleFor=$state<string|null>(null);let moreMenu=$state(false);let update=$state<UpdateStatus|null>(null);let updateState=$state<'idle'|'checking'|'failed'>('idle');let updateTried=$state(false);
const updateChecks=new LatestRequest<UpdateStatus>();
async function runUpdateCheck(){updateState='checking';const result=await updateChecks.run(async()=>{await writes.settled();return checkUpdates();});if(!updateChecks.isCurrent(result))return;if(result.ok){update=result.value??null;updateState='idle';}else updateState='failed';}
/* Python: a check at start and once a day while the app runs, when automatic checks are on. */
$effect(()=>{document.documentElement.lang=languageTag(language);});
$effect(()=>{if(native&&automaticUpdates&&!updateTried){updateTried=true;void runUpdateCheck();}});
$effect(()=>{if(!native||!automaticUpdates)return;const timer=setInterval(()=>void runUpdateCheck(),24*60*60*1000);return()=>clearInterval(timer);});
let history=$state<SearchRow[]>([]);let historyFor=$state<string|null>(null);
/* The saved log of the profile (all its searches, the running one included) is the journal; it is read again when rows change. */
const rowsKey=$derived(`${search?.profile}|${search?.rows.length}|${search?.rows.at(-1)?.time}|${search?.rows.at(-1)?.status}`);
$effect(()=>{const id=selected;rowsKey;let current=true;if(native&&id)loadJournalHistory(id).then(value=>{if(current){history=value;historyFor=id;}}).catch(()=>{if(current){history=[];historyFor=null;}});return()=>{current=false;};});
let budget=$derived(search?.active&&search.profile===selected?search.appointment_budget:idleFor===selected?idleBudget:null);
$effect(()=>{const id=selected;const active=search?.active;let current=true;if(native&&id&&!active)loadBudget(id).then(value=>{if(current){idleBudget=value;idleFor=id;}}).catch(()=>{if(current){idleBudget=null;idleFor=id;}});return()=>{current=false;};});
let health=$state<SearchHealth|null>(null);
let healthLog=$state<{profile:string;time:number;reason:SearchHealth}[]>([]);
onMount(()=>{
 let disposed=false, pending=false, statsAt=0, lastReply=performance.now(), lastTick=lastReply;
 async function poll(){
  if(pending)return;
  pending=true;
  try{
   const value=await searchSnapshot();
   if(disposed)return;
   lastReply=performance.now();
   search=value;
   if(value.active&&value.profile)selected=value.profile;
   if(Date.now()-statsAt>5000){statsAt=Date.now();statsRefresh++;}
   checkHealth();
  }catch{/* The independent monitor reports a sustained loss of replies. */}
  finally{pending=false;}
 }
 function checkHealth(){
  now=Date.now();
  const tick=performance.now();lastReply=replyBaseline(lastReply,lastTick,tick);lastTick=tick;
  const reason=search?.active?searchHealth(performance.now()-lastReply,search.worker_idle_ms??null):null;
  if(reason&&reason!==health&&search?.profile){
   healthLog=[...healthLog.slice(-249),{profile:search.profile,time:now,reason}];
  }
  health=reason;
 }
 const timer=setInterval(()=>{checkHealth();void poll();},500);
 void poll();
 return()=>{disposed=true;clearInterval(timer);};
});
$effect(()=>{const id=selected;const connected=native;const day=statisticsDay;statsRefresh;let current=true;if(connected&&id)loadStatistics(id).then(value=>{if(current)checkSummary={profile:id,day,...workCheckTotals(value)};}).catch(()=>{if(current)checkSummary=null;});return()=>{current=false;};});
let startedAt:number|null=null;
let pending=$state<PendingControl|null>(null);
let starting=$state(false);
let pendingNow=$derived((()=>{const real=pendingControl(pending,search,now);return starting&&real!=='stop'?'start':real;})());
async function runSearch(){if(!selected||searchBusy)return;searchBusy=true;starting=true;pending={command:'start',since:Date.now()};try{await writes.settled();await startSearch(selected);startedAt=Date.now();error='';search=await searchSnapshot();}catch(e){pending=null;error=searchErrors[String(e)]??'Не удалось запустить поиск';}finally{searchBusy=false;starting=false;}}
async function searchCommand(command:'pause'|'resume'|'stop'){if(command==='pause'&&pauseTooSoon(startedAt,Date.now()))return;pending={command,since:Date.now()};try{await controlSearch(command);search=await searchSnapshot();error='';}catch{pending=null;error='Не удалось изменить состояние поиска';}}
async function commandFailed(e:unknown,fallback:string){const code=String(e);error=searchErrors[code]??fallback;}
async function tryNowCommand(){try{await tryAppointmentNow();error='';notice='Ближайшая попытка разрешена; остальные тайминги сохранены';}catch(e){await commandFailed(e,'Не удалось изменить состояние поиска');}}
async function resumeCommand(){pending={command:'takeover',since:Date.now()};try{await resumeSearch();error='';search=await searchSnapshot();}catch(e){pending=null;await commandFailed(e,'Не удалось изменить состояние поиска');}}
async function saveBudget(target:number|null){const running=Boolean(search?.active&&search.profile===selected);await setDailyTarget(target,selected);budgetDialog=false;notice=running?'Бюджет применится со следующего действия':'';if(!running&&selected){idleBudget=await loadBudget(selected);idleFor=selected;}error='';}
async function resetBrowserSession(){if(!selected||searchBusy)return;searchBusy=true;notice=search?.active?'Перезапускаю сессию…':'Сбрасываю сессию…';error='';try{const done=await resetSession(selected);notice=done==='reset'?'Сессия сброшена. Можно запустить поиск.':'Браузер перезапускается с чистым профилем';error='';}catch(e){notice='';error=searchErrors[String(e)]??'Не удалось запустить поиск';}finally{searchBusy=false;}}
let importOffer=$state<string|null>(null);const importDismissedKey='santacita.import-offer-dismissed';
function importDismissed(){try{return localStorage.getItem(importDismissedKey)==='1';}catch{return false;}}
function dismissImportOffer(){importOffer=null;try{localStorage.setItem(importDismissedKey,'1');}catch{/* Remembering is a convenience only. */}}
async function offerImport(){if(data?.preview_source!=='installed'||data.profiles.length>0||importDismissed())return;try{const names=await legacyCandidates();if(names.length&&!data?.profiles.length)importOffer=names[0];}catch{/* No offer without a readable folder. */}}
async function reloadProfiles(){try{await writes.settled();const result=await bootstrap();data=result.data;applyPreferences(data.preferences);preferenceWrites?.replace({...data.preferences});selectionWrites?.replace(data.selected_profile);updateChecks.invalidate();update=null;updateState='idle';updateTried=false;if(!selected||!data.profiles.some(p=>p.id===selected))selected=data.selected_profile;error='';}catch{error='Не удалось прочитать профили';}}
let browserBusy=$state(false);
async function showBrowser(){if(browserBusy)return;browserBusy=true;try{await showSearchBrowser();error='';}catch(e){await commandFailed(e,'Не удалось показать браузер');}finally{browserBusy=false;}}
let currentPage=$derived(search?.page?pages[search.page]??'Неизвестная страница':'Браузер ещё не открыт');
let profile=$derived(data?.profiles.find(p=>p.id===selected));
let blocked=$derived(data&&native&&!search?.active?startBlock(data.profiles,profile):null);
let searchStatus=$derived(health??(search?.error==='search_browser_lost'?'Браузер или вкладка недоступны':search?.error?'Поиск остановлен с ошибкой':search?.manual?'Ручное управление':search?.paused?'Пауза':search?.attention?'Требуется участие':search?.active?(search.deadline?'Ожидание':'В работе'):blocked?startBlockText[blocked].status:'Готов к запуску'));
let nextAction=$derived(search?.manual?'Выбрать дату, заполнить CAPTCHA и подтвердить запись в браузере':search?.error?'Проверить браузер и запустить поиск заново':search?.paused?'Продолжить поиск':search?.attention?'Продолжить в браузере':search?.active?'Продолжение поиска автоматически':blocked?startBlockText[blocked].next:'Для начала — «Запустить»');
let nextShown=$derived(health?'Ожидаем ответа приложения':search?.active&&!search.manual&&!search.paused&&!search.error&&search.deadline?(waitReasonKey(budget?.wait_reason)??nextAction):nextAction);
let attempt=$derived(attemptWindowLabel(budget));
const navigation=[{id:'work',label:'Работа',icon:'activity'},{id:'statistics',label:'Статистика',icon:'statistics'},{id:'settings',label:'Настройки',icon:'settings'}];
let statisticsSelected=$state<string|null>(null);
function openTab(id:string){if(id==='statistics')statisticsSelected=selected;tab=id;}
const t=(key:string)=>translate(key,language);
/* picked holds row keys, so new rows never move the selection */let picked=$state<string[]>([]);let anchor=$state<string|null>(null);let journalMenu=$state<{x:number;y:number}|null>(null);
const journalHeaders=$derived(journal==='timeline'?[t('Время'),t('Что произошло')]:[t('Время'),t('Доступные офисы')]);
function rowTime(row:SearchRow){return new Date(row.time).toLocaleTimeString(language,{hour12:false});}
function fillText(text:string,values:Record<string,string>){return text.replace(/\{(\w+)\}/g,(_,key)=>values[key]??'');}
function rowWhat(row:SearchRow){const message=journalMessage(row);const destination=message.values.destination;const values={...message.values,destination:destination?t(pages[destination]??destination):'',deadline:row.deadline?new Date(row.deadline).toLocaleTimeString(language,{hour12:false}):''};let text=fillText(t(message.template),values);if(row.stage==='booking'){const lines=[row.booking_details.office,...(row.booking_details.offers??[]).map(v=>[v.date,v.time].filter(Boolean).join(' '))].filter(Boolean).join(' · ');if(lines)text+=' · '+lines;}return text;}
const promoted=$derived(promotedControl(search));
const clockText=(ms:number)=>new Date(ms).toLocaleTimeString(language,{hour12:false});
const minuteText=(ms:number)=>new Date(ms).toLocaleTimeString(language,{hour:'2-digit',minute:'2-digit',hour12:false});
const journalRows=$derived.by((): DisplayRow[]=>{const rows=[...(native&&historyFor===selected?history:(search?.rows??[]))];if(journal==='timeline'){
 const incidents=healthLog.filter(entry=>entry.profile===selected).map((entry,index):SearchRow=>({
  id:Number.MIN_SAFE_INTEGER+index, time:entry.time, event:entry.reason==='Связь с поиском потеряна'?'snapshot_unavailable':'worker_unresponsive',
  stage:null, status:'failed', destination:null, offices:[], selected_office:'', submitted:false, checked:false, applicant_continue:false,
  deadline:null, booking_details:{}
 }));
 return displayRows(buildEntries([...rows,...incidents].sort((a,b)=>a.time-b.time)),{time:clockText,minute:minuteText,what:rowWhat,t,fill:fillText});
 }return rows.reverse().filter(r=>r.offices.length).map(row=>({key:`e${row.id}`,kind:'row' as const,cells:[rowTime(row),row.offices.join(' · ')] as [string,string],icon:null,wrap:true}));});
const pickedIndexes=$derived(journalRows.map((row,index)=>picked.includes(row.key)?index:-1).filter(index=>index>=0));
const scope=$derived(selectionScope(journal,search?.profile,search?.active));
$effect(()=>{scope;picked=[];anchor=null;journalMenu=null;});
let columnWidths=$state<Record<JournalKind,number[]>>({timeline:loadWidths('timeline'),offices:loadWidths('offices')});
const widths=$derived(columnWidths[journal==='offices'?'offices':'timeline']);
function startResize(event:PointerEvent,index:number){const kind:JournalKind=journal==='offices'?'offices':'timeline';const handle=event.currentTarget as HTMLElement;handle.setPointerCapture(event.pointerId);const startX=event.clientX;const start=[...columnWidths[kind]];const move=(e:PointerEvent)=>{columnWidths[kind]=resizeWidths(start,index,e.clientX-startX);};const stop=()=>{handle.removeEventListener('pointermove',move);handle.removeEventListener('pointerup',stop);handle.removeEventListener('pointercancel',stop);saveWidths(kind,$state.snapshot(columnWidths[kind]));};handle.addEventListener('pointermove',move);handle.addEventListener('pointerup',stop);handle.addEventListener('pointercancel',stop);event.preventDefault();event.stopPropagation();}
function resizeByKey(event:KeyboardEvent,index:number){const step=event.key==='ArrowRight'?10:event.key==='ArrowLeft'?-10:0;if(!step)return;event.preventDefault();const kind:JournalKind=journal==='offices'?'offices':'timeline';const next=resizeWidths($state.snapshot(columnWidths[kind]),index,step);columnWidths[kind]=next;saveWidths(kind,next);}
function resetWidth(index:number){const kind:JournalKind=journal==='offices'?'offices':'timeline';const next=[...columnWidths[kind]];next[index]=defaultWidths(kind)[index];columnWidths[kind]=next;saveWidths(kind,next);}
function pickRow(index:number,event:MouseEvent){const anchorIndex=anchor===null?null:journalRows.findIndex(row=>row.key===anchor);const next=nextSelection(pickedIndexes,index,anchorIndex!==null&&anchorIndex>=0?anchorIndex:null,{toggle:event.metaKey||event.ctrlKey,range:event.shiftKey});picked=next.map(i=>journalRows[i].key);anchor=journalRows[index].key;}
async function copyJournal(all=false){journalMenu=null;try{await copyText(journalText(journalHeaders,journalRows.map(r=>r.cells),all?[]:pickedIndexes));notice='Журнал скопирован';error='';}catch{error='Не удалось скопировать журнал';}}
function journalKey(event:KeyboardEvent){if((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==='c'&&pickedIndexes.length){event.preventDefault();void copyJournal();}else if(event.key==='Escape'){picked=[];journalMenu=null;}}
const writes=new SerialWrites();
let preferenceWrites:PersistedValue<Preferences>|null=null;let selectionWrites:PersistedValue<string|null>|null=null;
let preferences=$derived({dark,sound,diagnostics,automatic_updates:automaticUpdates,beta_updates:betaUpdates,prevent_sleep:preventSleep,language});
function initializeWrites(next:Bootstrap){if(!preferenceWrites){applyPreferences(next.preferences);preferenceWrites=new PersistedValue({...next.preferences},savePreferences,writes);}if(!selectionWrites)selectionWrites=new PersistedValue<string|null>(next.selected_profile,async id=>{if(id)await selectProfile(id);},writes);}
function applyPreferences(value:Preferences){dark=value.dark;sound=value.sound;diagnostics=value.diagnostics;automaticUpdates=value.automatic_updates;betaUpdates=value.beta_updates;preventSleep=value.prevent_sleep;language=value.language;if(data)data.preferences=value;}
async function persistPreferences(){if(!data||!preferenceWrites)return;const controller=preferenceWrites;const result=await controller.set({...preferences});if(controller.isCurrent(result)){applyPreferences(result.value);if(!result.ok)error='Не удалось сохранить настройки';else if(error==='Не удалось сохранить настройки')error='';}}
function changePreference(key:keyof Preferences,value:boolean|string){if(key==='dark')dark=Boolean(value);else if(key==='sound')sound=Boolean(value);else if(key==='diagnostics')diagnostics=Boolean(value);else if(key==='prevent_sleep')preventSleep=Boolean(value);else if(key==='automatic_updates')automaticUpdates=Boolean(value);else if(key==='beta_updates'){betaUpdates=Boolean(value);updateChecks.invalidate();update=null;updateState='idle';updateTried=false;}else if(key==='language')language=String(value);void persistPreferences();}
async function chooseProfile(id:string){if(!selectionWrites)return;selected=id;profileMenu=false;const controller=selectionWrites;const result=await controller.set(id);if(controller.isCurrent(result)){selected=result.value;if(!result.ok)error='Не удалось сохранить выбор профиля';else if(error==='Не удалось сохранить выбор профиля')error='';}}
async function openFolder(){try{await openDiagnostics();}catch{error='Не удалось открыть папку диагностики';}}

const service=(procedure:string)=>t(procedure==='regreso'?'Autorización de regreso':procedure==='recoger'?'Recogida de TIE':'Toma de huellas / TIE');
// The track recording is on (turned on in the developer window): a red dot says so, so it is not left on by accident.
let recording=$state(false);
onMount(()=>{const check=async()=>{try{recording=(await developerState()).learning.on;}catch{/* preview */}};void check();const timer=setInterval(()=>void check(),3000);return()=>clearInterval(timer);});
onMount(()=>{bootstrap().then(result=>{data=result.data;native=result.native;selected=data.selected_profile;language=data.preferences.language;dark=data.preferences.dark;sound=data.preferences.sound;diagnostics=data.preferences.diagnostics;preventSleep=data.preferences.prevent_sleep;automaticUpdates=data.preferences.automatic_updates;betaUpdates=data.preferences.beta_updates;initializeWrites(result.data);void offerImport();}).catch(()=>{error='Не удалось прочитать профили';});});
function closePopups(event:PointerEvent){const target=event.target as Element;if(!target.closest('.profile-picker'))profileMenu=false;if(!target.closest('.language-picker'))languageMenu=false;if(!target.closest('.more-picker'))moreMenu=false;if(!target.closest('.journal-menu'))journalMenu=null;}
// The menu opens at the pointer and is moved back inside the window when it does not fit there.
function insideWindow(node:HTMLElement){const box=node.getBoundingClientRect();node.style.left=`${Math.max(8,Math.min(box.left,window.innerWidth-box.width-8))}px`;node.style.top=`${Math.max(8,Math.min(box.top,window.innerHeight-box.height-8))}px`;}
async function editProfile(id:string|null){if(loadingEditor)return;loadingEditor=true;try{await writes.settled();editor=await loadEditor(id);editingId=id;error='';}catch{error='Не удалось открыть профиль';}finally{loadingEditor=false;}}
async function profileSaved(id:string){editor=null;selected=id;try{if(!selectionWrites){const initial=await bootstrap();data=initial.data;initializeWrites(initial.data);}const selection=await selectionWrites?.set(id);if(selection&&!selection.ok)throw new Error('selection_failed');const result=await bootstrap();data=result.data;error='';}catch{error='Профиль сохранён. Не удалось обновить список профилей';}}
// About is a modal dialog: its own cancel handler takes Escape (back from the developer window or the game, or close).
function keyboard(event:KeyboardEvent){if(event.key==='Escape'){profileMenu=false;languageMenu=false;moreMenu=false;journalMenu=null;}}
</script>
<svelte:window onpointerdown={closePopups} onkeydown={keyboard}/>
<div class:light={!dark} class="app-shell">
<header>
 <nav aria-label={t('Основная навигация')}>
 {#each navigation as item}<button class:active={tab===item.id} onclick={()=>openTab(item.id)}><Icon name={item.icon}/><span>{t(item.label)}</span></button>{/each}
 </nav>
 <div class="utilities">{#if recording}<span class="recording-dot" role="status" title={t('Идёт запись трека')} aria-label={t('Идёт запись трека')}></span>{/if}
  <div class="language-picker"><button class="icon-button language" title={t('Язык')} aria-label={t('Язык')} aria-expanded={languageMenu} onclick={()=>languageMenu=!languageMenu}>{language.toUpperCase()}</button>{#if languageMenu}<div class="popup language-popup" use:menuKeys={()=>languageMenu=false}>{#each languages as {code}}<button class:chosen={language===code} onclick={()=>{language=code;languageMenu=false;persistPreferences();}}>{code.toUpperCase()}</button>{/each}</div>{/if}</div>
  <button class="icon-button" title={t('Тёмная тема')} aria-label={t('Тёмная тема')} aria-pressed={dark} onclick={()=>{dark=!dark;persistPreferences();}}><Icon name={dark?'sun':'moon'}/></button>
  <button class="icon-button" title={t('Звук')} aria-label={t('Звук')} aria-pressed={sound} onclick={()=>{sound=!sound;persistPreferences();}}><Icon name={sound?'bell':'bell_off'}/></button>
  <button class="icon-button" title={t('О приложении')} aria-label={t('О приложении')} onclick={()=>about=true}><Icon name="info"/>{#if update?.available}<span class="update-dot" aria-hidden="true"></span>{/if}</button>
 </div>
</header>
<main>
 {#if error}<p class="error" role="alert">{t(error)}</p>{/if}
 {#if data?.import_incomplete}<p class="error" role="alert">{t('Импорт старых данных не завершён. Повторите импорт в настройках.')}</p>{/if}
 {#if tab==='work'}
 <div class="profile-row"><label for="profile-trigger">{t('Профиль')}</label><div class="profile-picker"><button id="profile-trigger" disabled={Boolean(search?.active)} class="profile-trigger" aria-expanded={profileMenu} aria-haspopup="listbox" onclick={()=>profileMenu=!profileMenu}><span>{profile?.label??t('Выбрать профиль')}</span><Icon name="chevron-down" size={16}/></button>{#if profileMenu}<div class="popup profile-options" use:menuKeys={()=>profileMenu=false} role="listbox" aria-label={t('Профиль')} tabindex="-1">{#each data?.profiles??[] as option}<button role="option" aria-selected={selected===option.id} onclick={()=>chooseProfile(option.id)}>{option.label}</button>{:else}<span class="empty-option">{t('Профилей пока нет')}</span>{/each}</div>{/if}</div></div>
 <div class="service"><Icon name="id" size={16}/><span>{profile?service(profile.procedure):'—'}{profile?.office?` · ${profile.office}`:''}</span></div>
 {#if search?.lot&&search.profile===profile?.id}<div class="service lot"><Icon name="flag" size={16}/><span>{fillText(t('Последний лот в офисе: {lot}'),{lot:search.lot})}</span></div>{/if}
 <section class="status" aria-label={t('Состояние поиска')}>
  <div class="status-lines"><span class="caption">{t('Страница')}</span><strong>{t(currentPage)}</strong><span class="caption">{t('Бот')}</span><strong class:muted={!search?.active} class:attention={search?.attention||health!==null} title={t(searchStatus)}>{t(searchStatus)}</strong><span class="caption">{t('Далее')}</span><strong class="next-action">{t(nextShown)}</strong></div>
  <div class="timer"><b>{countdown(health?null:search?.deadline??null,now)}</b><span>{t('до следующего действия')}</span></div>
 </section>
 <p class="participation muted" class:attention={search?.attention}>{t(search?.attention||search?.manual?'Требуется участие в браузере':search?.paused?'Поиск на паузе — нажмите «Продолжить»':'Участие не требуется')}</p>{#if search?.error&&search.error!=='search_browser_lost'}<p class="error" role="alert">{t(searchErrors[search.error]??'Поиск остановлен с ошибкой')}</p>{/if}{#if search?.active&&search.warning}<p class="muted" role="status">{t(searchErrors[search.warning]??search.warning)}</p>{/if}
 {#if search?.active&&search.manual}<div class="booking-band"><Icon name="calendar_days" size={20}/><span>{t('Сита найдена? После оформления подтвердите запись, чтобы сохранить данные и поделиться статистикой.')}</span><button class="primary" onclick={()=>{confirmRequest=true;openTab('statistics');}}><Icon name="check"/>{t('Подтвердить запись')}</button></div>{/if}
 <div class="controls">{#if canResume(search)}<button class={(promoted==='start'?'primary':'flat')+' state-button'} disabled={pendingNow==='takeover'} onclick={()=>void resumeCommand()}><Icon name="play"/>{t(pendingNow==='takeover'?'Продолжается…':'Продолжить поиск')}</button>{:else if search?.active&&!search.manual}<button class={(promoted==='start'?'primary':'flat')+' state-button'} disabled={Boolean(pendingNow)} onclick={()=>searchCommand(search?.paused?'resume':'pause')}><Icon name={pendingNow?(pendingNow==='pause'||pendingNow==='stop'?'pause':'play'):(search.paused?'play':'pause')}/>{t(pendingNow==='pause'?'Приостанавливается…':pendingNow==='resume'?'Продолжается…':pendingNow==='start'?'Запускается…':pendingNow==='stop'?'Останавливается…':search.paused?'Продолжить':'Пауза')}</button>{:else}<button class={(promoted==='start'?'primary':'flat')+' state-button'} disabled={!native||!profile?.valid||searchBusy||Boolean(search?.active)||pendingNow==='start'} onclick={()=>void runSearch()}><Icon name="play"/>{t(pendingNow==='start'?'Запускается…':'Запустить')}</button>{/if}{#if blocked&&blocked!=='unselected'}<button class="flat" disabled={loadingEditor} onclick={()=>void editProfile(blocked==='none'?null:selected)}><Icon name={blocked==='none'?'plus':'pencil'}/>{t(startBlockText[blocked].next)}</button>{/if}<button class={promoted==='browser'?'primary':'flat'} disabled={!search?.browser_pid||browserBusy} onclick={()=>void showBrowser()}><Icon name="external"/>{t('Браузер')}</button><div class="more-picker"><button class="icon-button" title={t('Ещё')} aria-label={t('Ещё')} aria-expanded={moreMenu} onpointerdown={e=>{if(e.button===0)moreMenu=!moreMenu;}} onclick={e=>{if(e.detail===0)moreMenu=!moreMenu;}}><Icon name="more"/></button>{#if moreMenu}<div class="popup more-popup" role="menu" use:menuKeys={()=>moreMenu=false}><button role="menuitem" disabled={!selected||searchBusy} onclick={()=>{moreMenu=false;void resetBrowserSession();}}><Icon name="restart"/>{t(search?.active?'Перезапустить сессию':'Сбросить сессию')}</button><button role="menuitem" disabled={!selected} onclick={()=>{moreMenu=false;confirmRequest=true;openTab('statistics');}}><Icon name="check"/>{t('Подтвердить запись вручную')}</button></div>{/if}</div>{#if showTryNowButton(search,budget)}<button class="flat" onclick={()=>void tryNowCommand()}><Icon name="clock"/>{t('Попробовать сейчас')}</button>{/if}{#if search?.active}<button class="flat" disabled={pendingNow==='stop'} onclick={()=>void searchCommand('stop')}><Icon name="stop"/>{t(pendingNow==='stop'?'Останавливается…':'Остановить')}</button>{/if}</div>
 <div class="figures">
 <p class="metrics muted">{fillText(t('Проверки за сегодня: {today} · Всего: {total}'),{today:String(todayChecks??'—'),total:String(allChecks??'—')})}</p>
 {#if budget}<div class="budget-row"><p class="muted budget-line">{#each budgetLine(budget,t).split('\n') as part}<span>{part}</span>{/each}</p><button class="icon-button" title={`${t('Изменить на сегодня')}\n${t(sourceKey(budget))}`} aria-label={t('Изменить на сегодня')} onclick={()=>budgetDialog=true}><Icon name="pencil" size={16}/></button></div>{/if}
 {#if attempt.visible}<p class="muted attempt-window"><span>{t(attempt.caption)}</span> <strong title={t('Окно попытки по Мадриду')}>{t(attempt.text)}</strong></p>{/if}
 </div>
 {#if notice}<p class="muted" role="status">{t(notice)}</p>{/if}
 <section class="journals">
  <div class="journal-tabs"><div role="tablist" aria-label={t('Журнал')}><button role="tab" aria-selected={journal==='timeline'} class:active={journal==='timeline'} onclick={()=>journal='timeline'}>{t('Таймлайн')}</button><button role="tab" aria-selected={journal==='offices'} class:active={journal==='offices'} onclick={()=>journal='offices'}>{t('Доступные офисы')}</button></div><button class="icon-button" disabled={!journalRows.length} onclick={()=>void copyJournal()} aria-label={t(pickedIndexes.length?'Копировать выделенное':'Копировать журнал')} title={t(pickedIndexes.length?'Копировать выделенное':'Копировать журнал')+(pickedIndexes.length?' (⌘C / Ctrl+C)':'')}><Icon name="clipboard" size={18}/></button></div>
  <div class="journal-content">{#if journalRows.length}<table class="work-log" role="grid" aria-label={t('Журнал')} tabindex="0" onkeydown={journalKey} oncontextmenu={e=>{e.preventDefault();journalMenu={x:e.clientX,y:e.clientY};}}><colgroup>{#each widths as width}<col style:width={`${width}px`}/>{/each}<col/></colgroup><thead><tr>{#each journalHeaders as head,i}<th>{head}{#if i<widths.length}<span class="col-resizer" role="slider" aria-label={t('Ширина столбца')} aria-valuemin={60} aria-valuemax={1200} title={t('Потяните, чтобы изменить ширину. Двойной щелчок — по умолчанию')} onpointerdown={e=>startResize(e,i)} tabindex="0" aria-valuenow={widths[i]} onkeydown={e=>resizeByKey(e,i)} ondblclick={()=>resetWidth(i)}></span>{/if}</th>{/each}</tr></thead><tbody>{#each journalRows as row,index (row.key)}<tr class:picked={picked.includes(row.key)} class:boundary={row.kind==='pass'} class:warn-row={row.icon==='alert'} class:wrap-row={row.wrap} onclick={e=>pickRow(index,e)}><td>{row.cells[0]}</td><td><span class="what">{#if row.icon}<Icon name={row.icon} size={15}/>{/if}<span>{row.cells[1]}</span></span></td></tr>{/each}</tbody></table>{#if journalMenu}<div class="journal-menu" role="menu" use:insideWindow use:menuKeys={()=>journalMenu=null} style={`left:${journalMenu.x}px;top:${journalMenu.y}px`}><button role="menuitem" disabled={!pickedIndexes.length} onclick={()=>void copyJournal()}>{t('Копировать выделенное')}</button><button role="menuitem" onclick={()=>void copyJournal(true)}>{t('Копировать весь журнал')}</button></div>{/if}{:else}<div class="empty-state"><Icon name={journal==='timeline'?'list':'office'} size={28}/><p>{t(journal==='timeline'?'Записей пока нет':'Офисы пока не появлялись')}</p></div>{/if}</div>
 </section>
 {:else if tab==='settings'}
 <div class="page-heading"><h1><Icon name="settings" size={24}/>{t('Настройки')}</h1></div>
 <section class="settings-profiles"><div class="profiles-heading"><h2><Icon name="user"/>{t('Профили')}</h2><button class="icon-button" title={t('Добавить профиль')} aria-label={t('Добавить профиль')} disabled={loadingEditor} onclick={()=>editProfile(null)}><Icon name="plus"/></button></div>{#if data?.profiles.length}<div class="profile-list">{#each data.profiles as item}<button class:chosen={selected===item.id} onclick={()=>editProfile(item.id)}><Icon name="user"/><span><strong>{item.label}</strong><small>{service(item.procedure)} · {item.province}</small></span><Icon name="pencil" size={16}/></button>{/each}</div>{:else}<div class="settings-empty"><Icon name="user" size={28}/><p>{t('Профилей пока нет')}</p></div>{/if}</section>
 <SettingsPreferences {preferences} {t} onchange={changePreference} onfolder={()=>void openFolder()} onimported={reloadProfiles} busy={Boolean(search?.active)}/>
 {:else}
 <StatisticsPanel live={search?.active&&search.profile===(statisticsSelected??selected)?{active:true,manual:search.manual,budget:search.appointment_budget}:null} {confirmRequest} onconfirmed={()=>confirmRequest=false} revision={statsRefresh} profiles={data?.profiles??[]} selected={statisticsSelected??selected} onselect={id=>statisticsSelected=id} {t} {language} {dark}/>
 {/if}
 <footer><span>{t('Данные хранятся локально')} · {data?.version??appVersion}</span><span class="preview-label">{data?.preview_source==='installed'?'':'Rust Preview'}{data?.preview_source==='legacy_copy'?` · ${t('Копия старых данных')}`:''}{native?'':` · ${t('Превью интерфейса')}`}</span></footer>
</main>
{#if editor}<ProfileEditor model={editor} {editingId} {t} {language} onclose={()=>editor=null} onsaved={id=>{void profileSaved(id);}}/>{/if}
{#if budgetDialog&&budget}<DailyBudgetDialog {budget} {t} onclose={()=>budgetDialog=false} onsave={saveBudget}/>{/if}
{#if importOffer}<ImportOfferDialog name={importOffer} {t} onclose={dismissImportOffer} onimported={reloadProfiles}/>{/if}
{#if about}<AboutDialog version={data?.version??appVersion} {language} {t} {update} {updateState} oncheck={()=>void runUpdateCheck()} onclose={()=>about=false}/>{/if}
</div>

<style>.budget-row{display:flex;align-items:center;gap:8px}.budget-line{margin:0;display:flex;flex-direction:column}.attempt-window{margin:4px 0}.attention{color:var(--warning,#e9b44c)}.work-log{table-layout:fixed;border-collapse:collapse;flex:1 1 auto;width:100%;align-self:flex-start;text-align:left;min-width:0;font-size:13px}.work-log th{color:var(--muted);font-weight:400;position:sticky;top:0;background:var(--surface);z-index:1}.work-log th,.work-log td{padding:11px 12px;border-bottom:1px solid var(--line);vertical-align:top;overflow-wrap:anywhere}.work-log td:first-child{white-space:nowrap;font-variant-numeric:tabular-nums}.work-log th{position:sticky}.work-log tbody tr{user-select:none;cursor:default}.work-log tr.boundary td{background:var(--selection);font-weight:500;border-top:1px solid var(--accent)}.work-log tr.warn-row td:nth-child(2){color:var(--warning,#e9b44c)}.what{display:inline-flex;align-items:center;gap:8px;min-height:20px;vertical-align:top}.work-log td:first-child{line-height:20px}.work-log td:nth-child(1){padding-right:16px}.what :global(svg){flex:none}.what>span{overflow-wrap:anywhere}.col-resizer{position:absolute;right:-5px;top:0;bottom:0;width:11px;cursor:col-resize;z-index:2;touch-action:none}.col-resizer::after{content:'';position:absolute;left:5px;top:22%;bottom:22%;width:1px;background:var(--line)}.col-resizer:hover::after{background:var(--accent);width:2px;left:4px}.work-log td:nth-child(2){white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.work-log tr.wrap-row td:nth-child(2){white-space:normal;overflow:visible;text-overflow:clip}.journal-content{overflow:auto;max-height:55vh;min-height:160px}.timer b{font-variant-numeric:tabular-nums}.icon-button{position:relative}.update-dot{position:absolute;top:5px;right:5px;width:8px;height:8px;border-radius:50%;background:var(--accent-text)}.booking-band{display:flex;align-items:center;gap:12px;border:1px solid var(--accent);background:var(--selection);border-radius:8px;padding:10px 14px;margin:0 0 12px}.booking-band span{flex:1}.more-picker{position:relative}.more-popup{top:40px;left:0;width:max-content;min-width:230px}.more-popup button{justify-content:flex-start}.recording-dot{width:9px;height:9px;border-radius:50%;background:#E4685D;align-self:center;margin-right:6px;box-shadow:0 0 0 3px rgba(228,104,93,.2)}
/* A low window keeps the journal in sight: the same content, set closer. */
@media(max-height:760px){header{height:48px}main{padding-top:12px;padding-bottom:10px}.status{padding-top:6px;min-height:0}.status-lines{grid-auto-rows:minmax(24px,auto)}.timer b{font-size:22px}.timer span{max-width:none}.participation{min-height:0;margin:6px 0}.booking-band{padding:8px 12px;margin-bottom:8px}.controls{gap:4px}.controls .primary,.controls .state-button{min-width:136px}.figures{display:flex;flex-wrap:wrap;align-items:center;gap:0 18px;min-height:36px;margin:4px 0;font-size:12px}.figures .metrics,.figures .attempt-window{margin:0}.journal-tabs{height:42px}.work-log th,.work-log td{padding:7px 12px}footer{padding-top:8px}}
</style>
