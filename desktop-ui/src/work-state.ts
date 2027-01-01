export const pages:Record<string,string>={province:'Выбор провинции',procedure:'Выбор услуги',auth:'Вход с Cl@ve',auth_wait:'Авторизация',service_info:'Сведения об услуге',applicant:'Форма заявителя',applicant_no_slots:'Форма заявителя · сит нет',request_menu:'Меню запроса',request_no_slots:'Сит нет',request_no_slots_restart:'Сит нет · новый проход',post_contact_no_slots:'Сит нет после выбора офиса',office:'Выбор офиса',contact:'Контактные данные',booking:'Выбор даты и времени',expired:'Сессия истекла',server_error:'Ошибка сервера',blocked:'Доступ временно ограничен',rate_limited:'HTTP 429',captcha:'CAPTCHA',loading:'Загрузка',unreachable:'Сайт недоступен',unknown:'Неизвестная страница'};
export const statuses:Record<string,string>={processing:'В работе',passed:'Пройдено',checked:'Проверено',waiting:'Ожидание',login_required:'Авторизация',choice_required:'Требуется выбор',offices_found:'Найдены офисы',date_available:'Доступна сита',recovering:'Восстановление',review_required:'Требуется участие',failed:'Ошибка',new_pass:'Новый проход',interrupted:'Прервано',unconfirmed:'Переход не подтверждён',paused:'Пауза',cancelled:'Остановлено'};
export const searchErrors:Record<string,string>={repeat_request_unsafe:"Этот запрос нельзя безопасно повторить. Выберите другой способ продолжения.",search_event_gap:"Часть событий браузера пропущена. Проверьте вкладку и запустите поиск заново.",site_certificate_untrusted:'Браузер трижды подряд не смог проверить сертификат сайта. Поиск остановлен: проверьте, не подменяет ли сеть или антивирус HTTPS, и запустите поиск снова.',browser_show_unavailable:'Окно браузера нельзя поднять в этой среде. Откройте его вручную.',budget_in_use:'Этот бюджет используется другим поиском',appointment_budget_unavailable:'Не удалось сохранить бюджет на сегодня',profile_not_found:'Не удалось открыть профиль',notification_secrets_unavailable:'Не удалось прочитать секреты уведомлений. Откройте настройки уведомлений профиля: отключите канал или введите данные заново.',notification_transport_unavailable:'Не удалось подготовить отправку уведомлений.',browser_resume_failed:'Не удалось продолжить поиск в открытом окне. Окно браузера сохранено.',search_manual:'«Попробовать сейчас» недоступно, пока браузер у вас.',search_not_manual:'Продолжить поиск можно, только когда браузер передан вам.',invalid_target:'Бюджет должен быть целым числом от 1 до 2 147 483 647.',browser_auth_entry_changed:'Страница входа изменилась до клика. Поиск остановлен.',browser_auth_entry_unconfirmed:'Браузер не подтвердил клик «Войти с Cl@ve». Поиск остановлен.',browser_auth_entry_unavailable:'Не удалось нажать «Войти с Cl@ve». Поиск остановлен.',browser_access_limited:"Сайт ограничил доступ. Поиск остановлен, окно браузера сохранено.",legacy_in_use:'Закройте прежнюю версию приложения и повторите.',legacy_not_found:'Данные прежней версии не найдены.',legacy_import_failed:'Не удалось импортировать данные.',browser_profile_busy:'Браузер прежнего поиска ещё открыт. Закройте его окно и повторите запуск.',browser_changed_after_block:'После блокировки поиск идёт в другом браузере.',browser_certificate_cache_deferred:'Цепочка сертификатов сайта не подготовлена. Поиск запущен, проверка HTTPS остаётся строгой.',browser_certificate_cache_failed:'Не удалось подготовить цепочку сертификатов Firefox',browser_navigation_failed:'Не удалось открыть сайт. Проверить сообщение в браузере.',firefox_not_installed:'Firefox не найден. Установить Firefox и повторить запуск.',browser_in_background:'Клик не прошёл: окно Firefox скрыто за другими окнами. Выведите окно вперёд и запустите поиск заново. Chrome и Brave работают в фоне.',browser_not_installed:'Выбранный браузер не найден. Установить его или выбрать другой в настройках профиля.',browser_unsupported:'Этот браузер пока не поддерживается.',profile_invalid:'Проверить данные профиля',browser_start_failed:'Не удалось запустить браузер',browser_profile_unavailable:'Не удалось создать отдельный профиль браузера',browser_connection_lost:'Связь с браузером потеряна. Открытое окно сохранено.',browser_observation_failed:'Не удалось прочитать страницу. Окно браузера сохранено.',browser_action_failed:'Действие не подтверждено. Окно браузера сохранено.',browser_recovery_required:'Требуется восстановление браузера. Открытое окно сохранено.',statistics_unavailable:'Не удалось записать статистику. Окно браузера сохранено.',search_control_failed:'Не удалось изменить состояние поиска. Окно браузера сохранено.'};
export function countdown(deadline:number|null,now:number){if(deadline===null)return '—';const seconds=Math.max(0,Math.ceil((deadline-now)/1000));return `${Math.floor(seconds/60).toString().padStart(2,'0')}:${(seconds%60).toString().padStart(2,'0')}`;}

/** Public text for a failed daily-budget save: accepts an IPC code string or an Error carrying one. */
export function budgetErrorText(failure: unknown): string {
  const code = failure instanceof Error ? failure.message : String(failure);
  const known = ['budget_in_use', 'invalid_target', 'profile_not_found', 'appointment_budget_unavailable'];
  return known.includes(code) ? searchErrors[code] : 'Не удалось сохранить бюджет на сегодня';
}

/** Why «Запустить» cannot be pressed: there is no profile, none is chosen or the chosen one is not filled in correctly. */
export type StartBlock='none'|'unselected'|'invalid';
export function startBlock(profiles:unknown[],chosen:{valid:boolean}|undefined):StartBlock|null{return !profiles.length?'none':!chosen?'unselected':chosen.valid?null:'invalid';}
export const startBlockText:Record<StartBlock,{status:string;next:string}>={none:{status:'Профиль не выбран',next:'Создать профиль'},unselected:{status:'Профиль не выбран',next:'Выбрать профиль'},invalid:{status:'Профиль не готов',next:'Исправить профиль'}};

/** Which action button is the primary one: the browser while the user must act or a kept browser is open. */
export function promotedControl(search:{active:boolean;manual:boolean;attention:boolean;browser_pid:number|null}|null):'start'|'browser'{
 if(!search)return 'start';
 return search.manual||search.attention||(!search.active&&search.browser_pid!==null)?'browser':'start';
}

/** The start button turns into the pause button in the same place: a second click of a double click lands on it. */
export const PAUSE_GRACE_MS=1200;
export function pauseTooSoon(startedAt:number|null,now:number):boolean{return startedAt!==null&&now>=startedAt&&now-startedAt<PAUSE_GRACE_MS;}

/** A command of the search is carried out at the worker's next step, or after the browser has started, which can take
 * seconds; the window shows the click as taken at once and drops that when the real state shows it. */
export const PENDING_CONTROL_MS=20000;
export const PENDING_STOP_MS=60000;
export type PendingControl={command:'start'|'pause'|'resume'|'stop'|'takeover';since:number};
type PendingSearch={active:boolean;paused:boolean;manual:boolean;browser_pid?:number|null;error?:unknown}|null;
export function pendingControl(pending:PendingControl|null,search:PendingSearch,now:number):PendingControl['command']|null{
 if(!pending)return null;
 const age=now-pending.since;
 switch(pending.command){
  case 'start':
   if(age>=PENDING_STOP_MS)return null;
   if(!search||!search.active)return age<3000?'start':null;
   return search.browser_pid||search.error?null:'start';
  case 'stop':
   return search?.active&&age<PENDING_STOP_MS?'stop':null;
  case 'takeover':
   return search?.active&&search.manual&&age<PENDING_CONTROL_MS?'takeover':null;
  case 'pause':
  case 'resume':
   if(!search||!search.active||search.manual||age>=PENDING_CONTROL_MS)return null;
   if(pending.command==='pause'&&search.paused)return null;
   if(pending.command==='resume'&&!search.paused)return null;
   return pending.command;
 }
}
