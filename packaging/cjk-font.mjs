// Cut Noto Sans SC down to the characters of the Chinese catalog, Regular and SemiBold.
// Usage: node packaging/cjk-font.mjs <NotoSansSC[wght].ttf>
// The source is https://github.com/google/fonts/tree/main/ofl/notosanssc (SIL OFL 1.1); needs fontTools
// (`fonttools`, `pyftsubset`). Run it again whenever assets/locales/zh.json gains a new character.
import {readFile,writeFile,mkdtemp,rm} from 'node:fs/promises';import {execFileSync} from 'node:child_process';
import {tmpdir} from 'node:os';import {join,resolve} from 'node:path';
import {cjkCharacters} from './cjk-characters.mjs';
const root=resolve(import.meta.dirname,'..');
const source=process.argv[2];
if(!source){console.error('usage: node packaging/cjk-font.mjs <NotoSansSC[wght].ttf>');process.exit(2);}
const characters=cjkCharacters(JSON.parse(await readFile(join(root,'assets/locales/zh.json'),'utf8')));
const work=await mkdtemp(join(tmpdir(),'santacita-cjk-'));
try{
 const list=join(work,'characters.txt');await writeFile(list,characters.join(''));
 const subset=join(work,'subset.ttf');
 execFileSync('pyftsubset',[source,`--text-file=${list}`,'--layout-features=*','--no-hinting','--desubroutinize',`--output-file=${subset}`],{stdio:'inherit'});
 for(const [weight,style] of [[400,'Regular'],[600,'SemiBold']])
  execFileSync('fonttools',['varLib.instancer',subset,`wght=${weight}`,'--update-name-table','-q','-o',join(root,'assets/fonts',`NotoSansSC-${style}.subset.ttf`)],{stdio:'inherit'});
 console.log(`Noto Sans SC subset: ${characters.length} characters`);
}finally{await rm(work,{recursive:true,force:true});}
