import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {readFileSync} from 'node:fs'
const git=(...args)=>execFileSync('git',['-c','safe.directory=C:/code/devdeck',...args],{encoding:'utf8'}).trim()
const base='ae206f64'
const normalize=s=>s.replace(/\r\n/g,'\n').trim()
const files=git('ls-tree','-r','--name-only',base,'src').split('\n').filter(p=>/\.(tsx?|jsx?)$/.test(p)&&p!=='src/lib/themes.ts')
for(const p of files){
 const current=normalize(readFileSync(p,'utf8'))
 const original=normalize(git('show',base+':'+p))
 assert.equal(current,p==='src/components/MailAccountEditor.tsx'?original.replace('placeholder="Dewald · DevelTech"','placeholder="Your name · Company"'):original,p+' changed outside styling scope')
}
console.log('PASS: '+files.length+' original runtime source files, layouts and controllers unchanged (generic mail placeholder only).')
