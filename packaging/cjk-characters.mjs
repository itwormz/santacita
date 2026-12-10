import {readFileSync} from "node:fs";
/** Han, CJK punctuation and full-width forms: what the bundled Chinese subset draws instead of Plex. */
const CJK=/[\u2e80-\u9fff\uf900-\ufaff\uff00-\uffef]/u;
/** Every Chinese text the app shows: the catalog, the proverbs and the language names of the registry. */
export function chineseTexts(locales){
 const read=name=>JSON.parse(readFileSync(new URL(name,locales),"utf8"));
 return [...Object.values(read("zh.json")),...read("proverbs.json").zh,...read("languages.json").languages.map(language=>language.name)];
}
/** Characters of `texts` the bundled Chinese subset must draw. */
export function cjkCharacters(texts){
 const found=new Set();
 for(const text of texts)for(const character of text)if(CJK.test(character))found.add(character);
 return [...found].sort();
}
