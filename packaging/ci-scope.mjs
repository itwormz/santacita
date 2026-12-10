// Fail closed: unknown paths or unavailable comparisons always run application checks.
import {spawnSync} from 'node:child_process';import {resolve} from 'node:path';import {fileURLToPath} from 'node:url';
export function classifyPaths(files,comparisonOk=true){
 if(!comparisonOk||!files.length)return 'full';
 return files.every(file=>!file.split('/').includes('..')&&(/^(README(?:\.[a-z]{2,3}(?:-[A-Za-z0-9]+)*)?\.md|CHANGELOG\.md|SECURITY\.md|CONTRIBUTING\.md|LICENSE)$/.test(file)||/^docs\/[^\n]+\.(md|svg|png)$/.test(file)))?'docs':'full';
}
/** Paths changed between two commits; a rename lists its source too, so moving code into a docs path is not docs. */
export function changedPaths(base,head,cwd=process.cwd()){
 const result=spawnSync('git',['diff','--name-only','--no-renames','-z',base,head,'--'],{encoding:'utf8',cwd});
 return {files:(result.stdout??'').split('\0').filter(Boolean),ok:!result.error&&result.status===0};
}
if(process.argv[1]&&resolve(process.argv[1])===fileURLToPath(import.meta.url)){
 const [base,head]=process.argv.slice(2);let mode='full';
 if(/^[a-f0-9]{40}$/.test(base??'')&&/^[a-f0-9]{40}$/.test(head??'')){
  const {files,ok}=changedPaths(base,head);
  mode=classifyPaths(files,ok);
 }
 console.log(mode);
}
