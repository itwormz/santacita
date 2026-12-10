import {defineConfig} from 'vite';
import {svelte} from '@sveltejs/vite-plugin-svelte';
import {fileURLToPath} from 'node:url';
import {rmSync} from 'node:fs';
import {join} from 'node:path';
const local=(path:string)=>fileURLToPath(new URL(path,import.meta.url));
/** The catalogs reach the window through the bundle; their copy from the public folder is never read. */
let outDir='';
const dropLocales={name:'drop-locale-copies',apply:'build' as const,configResolved(config:{build:{outDir:string}}){outDir=config.build.outDir;},closeBundle(){rmSync(join(outDir,'locales'),{recursive:true,force:true});}};
export default defineConfig({
 plugins:[svelte(),dropLocales],publicDir:local('../assets/'),cacheDir:local('../.local/builds/work/rust-vite-cache/'),
 build:{outDir:local('../.local/builds/work/rust-ui-dist/'),emptyOutDir:true},
 server:{host:'127.0.0.1',port:1420,strictPort:true,cors:{origin:'http://127.0.0.1:1420'},fs:{allow:[local('./'),local('../assets/'),local('../.local/builds/work/rust-ui/node_modules/'),local('../.local/builds/work/rust-vite-cache/')],deny:['.env','.env.*','*.{crt,pem}','**/.git/**','**/.local/builds/runtime/**','**/tasks.yml']}},clearScreen:false
});
