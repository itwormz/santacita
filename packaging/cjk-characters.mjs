/** Han, CJK punctuation and full-width forms: what the bundled Chinese subset draws instead of Plex. */
const CJK=/[\u2e80-\u9fff\uf900-\ufaff\uff00-\uffef]/u;
/** Characters of `catalog` the bundled Chinese subset must draw. */
export function cjkCharacters(catalog){
 const found=new Set();
 for(const text of Object.values(catalog))for(const character of text)if(CJK.test(character))found.add(character);
 return [...found].sort();
}
