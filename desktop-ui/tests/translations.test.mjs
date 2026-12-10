import test from 'node:test';import assert from 'node:assert/strict';import {readFileSync,readdirSync,existsSync} from 'node:fs';
const read=path=>JSON.parse(readFileSync(new URL(path,import.meta.url),'utf8'));
const registry=read('../../assets/locales/languages.json');
const catalogs=Object.fromEntries(registry.languages.filter(({code})=>code!==registry.source).map(({code})=>[code,read(`../../assets/locales/${code}.json`)]));
const sources=new URL('../src/',import.meta.url);
/** Strings that are identical in every language (protocol names, brand and network names). */
const SAME=new Set(['CAPTCHA','HTTP 429','Telegram','X','Facebook','Instagram','Reddit','Webhook','TIE','ICP','cod. oper']);
const unescape=text=>text.replace(/\\(['"\\])/g,'$1');
function literals(code){
 const found=new Set();
 for(const match of code.matchAll(/(?<![\w$.])t\(\s*(?:'((?:[^'\\\n]|\\.)*)'|"((?:[^"\\\n]|\\.)*)")\s*[,)]/g))found.add(unescape(match[1]??match[2]));
 for(const match of code.matchAll(/(?<![\w$.])t\([^()'"]*\?\s*'((?:[^'\\\n]|\\.)*)'\s*:\s*'((?:[^'\\\n]|\\.)*)'\s*\)/g)){found.add(unescape(match[1]));found.add(unescape(match[2]));}
 return found;
}
test('every interface string passed to t() has a real translation in every language',()=>{
 const missing=[];let total=0;
 for(const file of readdirSync(sources).filter(name=>/\.(svelte|ts)$/.test(name))){
  for(const key of literals(readFileSync(new URL(file,sources),'utf8'))){
   total++;if(SAME.has(key)||!/[\p{L}]/u.test(key))continue;
   for(const [language,catalog] of Object.entries(catalogs)){
    const value=catalog[key];
    if(typeof value!=='string'||!value.trim()||value===key)missing.push(`${language}: ${file}: ${key}`);
   }
  }
 }
 assert.ok(total>150,`only ${total} t() literals found; the extractor is broken`);
 assert.deepEqual(missing,[],`untranslated strings:\n${missing.join('\n')}`);
});
test('the extractor reads single, double quoted, escaped and ternary literals',()=>{
 const found=literals(`t('One')+t("Two")+t('It\\'s')+t(flag?'Yes':'No')+x.t('Skip')+t(dynamic)`);
 assert.deepEqual([...found].sort(),["It's",'No','One','Two','Yes']);
});
test('every language of the registry has a catalog with the same texts and placeholders',()=>{
 assert.deepEqual(registry.languages.map(({code})=>code).filter(code=>code!==registry.source).sort(),Object.keys(catalogs).sort());
 assert.deepEqual(readdirSync(new URL('../../assets/locales/',import.meta.url)).sort(),['languages.json','proverbs.json',...Object.keys(catalogs).map(code=>`${code}.json`)].sort());
 const keys=new Set(Object.values(catalogs).flatMap(Object.keys));
 const placeholders=text=>(text.match(/\{\{?[a-z_0-9]+\}?\}/g)??[]).sort().join(' ');
 const problems=[];
 for(const [language,catalog] of Object.entries(catalogs))for(const key of keys){
  const text=catalog[key];
  if(typeof text!=='string'||!text.trim())problems.push(`${language}: missing ${key}`);
  else if(placeholders(text)!==placeholders(key))problems.push(`${language}: placeholders differ in ${key}`);
 }
 assert.deepEqual(problems,[],problems.join('\n'));
});
test('the interface and Rust read the same catalog list',async()=>{
 const {catalogs:bundled}=await import('../src/i18n.ts');
 assert.deepEqual(Object.keys(bundled).sort(),Object.keys(catalogs).sort());
 const rust=readFileSync(new URL('../../crates/ceh-core/src/text/i18n.rs',import.meta.url),'utf8');
 assert.deepEqual([...rust.matchAll(/\("([a-z]+)", include_str!/g)].map(match=>match[1]).sort(),Object.keys(catalogs).sort());
});
test('the page language tag gives Chinese its Simplified glyph forms',async()=>{
 const {languageTag}=await import('../src/i18n.ts');
 assert.equal(languageTag('zh'),'zh-Hans');
 assert.equal(languageTag('es'),'es');
});
test('every README the registry names exists, so About → README opens a real page',()=>{
 for(const {code,readme} of registry.languages)if(readme)assert.ok(existsSync(new URL(`../../${readme}`,import.meta.url)),`${code}: ${readme}`);
 assert.ok(registry.languages.every(({readme})=>readme),'every language has its own README');
});
