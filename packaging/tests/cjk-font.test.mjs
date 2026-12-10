import test from 'node:test';import assert from 'node:assert/strict';import {readFileSync} from 'node:fs';
import {chineseTexts,cjkCharacters} from '../cjk-characters.mjs';
const asset=path=>new URL(`../../assets/${path}`,import.meta.url);

/** Code points a TrueType font maps to glyphs, read from its Windows Unicode cmap (format 4 or 12). */
function mapped(bytes){
 const view=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength);
 let cmap=-1;
 for(let i=0;i<view.getUint16(4);i++){const entry=12+i*16;if(String.fromCharCode(...bytes.subarray(entry,entry+4))==='cmap')cmap=view.getUint32(entry+8);}
 assert.ok(cmap>=0,'no cmap table');
 const found=new Set();
 for(let i=0;i<view.getUint16(cmap+2);i++){
  const record=cmap+4+i*8;if(view.getUint16(record)!==3)continue;
  const table=cmap+view.getUint32(record+4);const format=view.getUint16(table);
  if(format===12)for(let g=0;g<view.getUint32(table+12);g++){const group=table+16+g*12;for(let c=view.getUint32(group);c<=view.getUint32(group+4);c++)found.add(c);}
  if(format===4){const segments=view.getUint16(table+6)/2;const ends=table+14,starts=ends+segments*2+2,deltas=starts+segments*2,offsets=deltas+segments*2;
   for(let s=0;s<segments;s++){const end=view.getUint16(ends+s*2),start=view.getUint16(starts+s*2),delta=view.getInt16(deltas+s*2),offset=view.getUint16(offsets+s*2);
    for(let c=start;c<=end&&c!==0xffff;c++){const glyph=offset?view.getUint16(offsets+s*2+offset+(c-start)*2):(c+delta)&0xffff;if(glyph)found.add(c);}}}
 }
 return found;
}

test('the bundled Chinese subset draws every Chinese character the app shows in both weights',()=>{
 const characters=cjkCharacters(chineseTexts(asset('locales/')));
 assert.ok(characters.length>300,`only ${characters.length} characters found`);
 for(const style of ['Regular','SemiBold']){
  const glyphs=mapped(readFileSync(asset(`fonts/NotoSansSC-${style}.subset.ttf`)));
  const missing=characters.filter(character=>!glyphs.has(character.codePointAt(0)));
  assert.deepEqual(missing,[],`${style} lacks ${missing.join('')}; run node packaging/cjk-font.mjs <NotoSansSC[wght].ttf>`);
 }
});
test('the cmap reader sees a missing character',()=>{
 const glyphs=mapped(readFileSync(asset('fonts/NotoSansSC-Regular.subset.ttf')));
 assert.ok(glyphs.has('预'.codePointAt(0)));
 assert.ok(!glyphs.has('龘'.codePointAt(0)));
});
