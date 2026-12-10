import test from 'node:test';import assert from 'node:assert/strict';
import {classifyPaths,changedPaths} from '../ci-scope.mjs';
import {spawnSync} from 'node:child_process';import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';import {tmpdir} from 'node:os';import {join} from 'node:path';
test('only maintained documentation skips compilation',()=>{
 assert.equal(classifyPaths(['README.ru.md','docs/BUILD.md','docs/images/workflow-en-dark.svg']),'docs');
 for(const readme of ['README.zh.md','README.fil.md','README.zh-Hant.md','README.pt-BR.md'])assert.equal(classifyPaths([readme]),'docs');
 for(const name of ['README.x.md','README.md.rs','README..md'])assert.equal(classifyPaths([name]),'full');
 for(const files of [[],['README.md','Cargo.toml'],['.github/workflows/build.yml'],['assets/locales/zh.json'],['.github/release-version'],['docs/../../Cargo.toml']])assert.equal(classifyPaths(files),'full');
 assert.equal(classifyPaths(['README.md'],false),'full');
});
test('code renamed into a README still runs the application checks',()=>{
 const dir=mkdtempSync(join(tmpdir(),'ci-scope-'));
 const git=(...args)=>spawnSync('git',['-c','user.name=t','-c','user.email=t@example.test','-c','commit.gpgsign=false',...args],{cwd:dir,encoding:'utf8'});
 try{
  git('init','-q');writeFileSync(join(dir,'lib.rs'),'fn main() {}\n'.repeat(20));git('add','.');git('commit','-qm','a');
  const base=git('rev-parse','HEAD').stdout.trim();
  git('mv','lib.rs','README.fr.md');git('commit','-qm','b');
  const {files,ok}=changedPaths(base,git('rev-parse','HEAD').stdout.trim(),dir);
  assert.ok(ok);assert.deepEqual(files.sort(),['README.fr.md','lib.rs']);
  assert.equal(classifyPaths(files),'full');
 }finally{rmSync(dir,{recursive:true,force:true});}
});
