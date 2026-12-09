/** Convert backend validation codes to user-facing messages; never echo unknown payloads. */
export function profileErrors(errors:string[],t:(key:string)=>string):string[]{
 const rules:[string,string][]=[['label','Указать название профиля'],['applicant.contact.phone','Телефон: от 6 до 15 цифр'],['applicant.contact.email','Указать корректную почту'],['request.province','Выбрать провинцию'],['applicant.nationality','Выбрать гражданство'],['applicant.full_name','Имя и фамилия: 1–50 символов, без цифр'],['applicant.document_number','Проверить номер документа'],['applicant.document_type','Выбрать тип документа'],['request.procedure','Выбрать услугу'],['request.access_mode','Выбрать способ авторизации'],['request.clave_method','Выбрать способ авторизации'],['request.no_slots_mode','Выбрать способ повторной проверки'],['request.applicant_no_slots_mode','Выбрать поведение на форме заявителя'],['schedule.timezone','Выбрать корректный часовой пояс']];
 return [...new Set(errors.map(error=>t(error==='Invalid profile timings'?'Проверить значения интервалов':error==='Invalid notification settings'?'Проверить настройки уведомлений':rules.find(([prefix])=>error.startsWith(`${prefix} `)||error.startsWith(`${prefix}:`))?.[1]??'Проверить данные профиля')))];
}

export type ApplicantAfterBanner = "restart" | "reload" | "fill";
export interface Protection {applicant_after_banner?:ApplicantAfterBanner|null;applicant_banner_delay_seconds?:number;confirm_new_round:boolean;daily_target:number;adaptive_target:boolean;distribute_attempts:boolean;retry_after_office:boolean;working_hours?:string;hot_moments?:string}
/** Python `AppointmentProtection()` defaults. */
export const defaultProtection:Protection={confirm_new_round:true,daily_target:10,adaptive_target:true,distribute_attempts:false,retry_after_office:true};
const integerKeys=['daily_target'] as const;
const flagKeys=['confirm_new_round','adaptive_target','distribute_attempts','retry_after_office'] as const;
/** Keys with an invalid value: integers must be 1…2147483647, flags must be booleans. */
export function validateProtection(value:Record<string,unknown>):string[]{
 const bad:string[]=[];
 for(const key of integerKeys){const v=value[key];if(typeof v!=='number'||!Number.isInteger(v)||v<1||v>2147483647)bad.push(key);}
 for(const key of flagKeys)if(typeof value[key]!=='boolean')bad.push(key);
 const mode=value.applicant_after_banner;
 if(mode!=null&&mode!=='restart'&&mode!=='reload'&&mode!=='fill')bad.push('applicant_after_banner');
 const delay=value.applicant_banner_delay_seconds;
 if(delay!==undefined&&(typeof delay!=='number'||!Number.isInteger(delay)||delay<1||delay>3600))bad.push('applicant_banner_delay_seconds');
 return bad;
}
/** A Recogida de TIE planned day: 1–10 attempts, `HH:MM-HH:MM` working hours with the start first, `HH:MM` hot moments
 * of two attempts each that fit into the target (the same rules as `AppointmentPolicy::is_valid`). */
export function plannedDayValid(value:Record<string,unknown>):boolean{
 const clock=(text:string)=>{const match=/^(\d\d):(\d\d)$/.exec(text);if(!match)return null;const minutes=Number(match[1])*60+Number(match[2]);return Number(match[2])<60&&minutes<=1440?minutes:null;};
 const [start,end]=String(value.working_hours??'').split('-');const from=clock(start??''),until=clock(end??'');
 const target=value.daily_target;if(typeof target!=='number'||!Number.isInteger(target)||target<1||target>10)return false;
 const hot=String(value.hot_moments??'').split(' ').filter(Boolean);
 return from!==null&&until!==null&&from<until&&hot.every(moment=>{const minute=clock(moment);return minute!==null&&minute<1440;})&&hot.length*2<=target;
}
