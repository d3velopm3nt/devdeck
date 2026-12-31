import assert from 'node:assert/strict'
import { mkdir, writeFile } from 'node:fs/promises'
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright')
const browser = await chromium.launch({ headless:true, executablePath:process.env.CHROMIUM_PATH })
const page = await browser.newPage({viewport:{width:1440,height:1000}})
const base = process.env.HARNESS_URL || 'http://127.0.0.1:5199'
const origin = new URL(base).origin
const errors=[], external=[], results=[]
page.on('pageerror',e=>errors.push(e.message))
await page.route('**/*', route=>{
 const url=route.request().url()
 if(url.startsWith(origin+'/') || url.startsWith('data:') || url.startsWith('blob:')) return route.continue()
 external.push(url); return route.abort()
})
const dir='.artifacts/astryx/real'
await mkdir(dir,{recursive:true})
try {
 await page.addInitScript(()=>{
  localStorage.setItem('devdeck.rail.expanded','1')
  localStorage.setItem('devdeck.rail.toolsOpen','1')
  localStorage.setItem('devdeck.railView','today')
 })
 await page.goto(base + '/harness/plugins.html')
 await page.waitForFunction(()=>window.__plugins?.getSnapshot().plugins.every(p=>p.status==='ready'),undefined,{timeout:60000})
 const features=await page.evaluate(()=>[
  ...window.__featureCatalogue,
  {id:'devdeck.analytics',route:'plugin:devdeck.analytics/overview',title:'Analytics'},
  {id:'settings',route:'settings',title:'Settings'}
 ])
 assert.equal(features.length,17)
 for(const theme of ['dark','light']){
  for(const feature of features){
   await page.evaluate(async ({feature,theme})=>{
    if(feature.id==='settings')window.__app.getState().setSettingsTab('plugins')
    window.__app.getState().setRailView(feature.route)
    await window.__app.getState().setTheme(theme)
   },{feature,theme})
   await page.waitForFunction(()=>{
    const main=document.querySelector('main')
    return main && main.innerText.trim() && !main.innerText.includes('Loading feature')
   },undefined,{timeout:60000})
   await page.waitForTimeout(450)
   await page.evaluate(async()=>{await document.fonts.ready})
   const snap=await page.evaluate(()=>({
    font:getComputedStyle(document.body).fontFamily,
    figtree:document.fonts.check('400 14px Figtree'),
    theme:document.documentElement.dataset.theme,
    buttons:[...document.querySelectorAll('main button')].filter(b=>b.getBoundingClientRect().width>0&&b.getBoundingClientRect().height>0).length,
    bodyOverflow:document.documentElement.scrollWidth>innerWidth,
    content:document.querySelector('main').innerText.slice(0,80)
   }))
   assert.equal(snap.theme,theme,feature.title+' theme')
   assert.ok(snap.figtree && snap.font.includes('Figtree'),feature.title+' typography')
   assert.equal(snap.bodyOverflow,false,feature.title+' shell overflow')
   assert.equal(await page.getByRole('heading',{name:'Plugin page unavailable',exact:true}).count(),0)
   await page.screenshot({path:dir+'/'+feature.title.toLowerCase().replaceAll(' ','-')+'-'+theme+'.png'})
   results.push({page:feature.title,...snap}); console.log('PASS:',feature.title,theme,snap.buttons+' visible buttons')
  }
 }
 assert.deepEqual(errors,[])
 assert.deepEqual(external,[])
} finally {
 await writeFile(dir+'/results.json',JSON.stringify({results,errors,blockedExternal:external.map(u=>new URL(u).origin),boundary:'Actual app components and shell, synthetic Tauri IPC; no live services.'},null,2))
 await browser.close()
}