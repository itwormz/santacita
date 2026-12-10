import registry from '../../assets/locales/languages.json' with {type:'json'};
import en from '../../assets/locales/en.json' with {type:'json'};
import es from '../../assets/locales/es.json' with {type:'json'};
import zh from '../../assets/locales/zh.json' with {type:'json'};
/** Interface languages from `assets/locales/languages.json`; the source language has no catalog. */
export const languages:{code:string;tag:string;name:string}[]=registry.languages;
export const sourceLanguage=registry.source;
/** Translated catalogs; a test keeps them equal to the registry. */
export const catalogs:Record<string,Record<string,string>>={en,es,zh};
export function translate(key:string,language:string):string{return language===sourceLanguage?key:catalogs[language]?.[key]??key;}
/** BCP 47 tag of `language` for the page, so Chinese text gets Chinese glyph forms. */
export function languageTag(language:string):string{return languages.find(entry=>entry.code===language)?.tag??language;}
