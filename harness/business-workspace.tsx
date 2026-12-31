import {StrictMode} from 'react'
import {createRoot} from 'react-dom/client'
import App from '../src/App'
import {useApp} from '../src/store'
import {plugins} from '../src/plugins/runtime'
import {SEED} from './seed'
import type {Sales} from '../src/components/business/salesModel'
import '../src/index.css'
const seed=SEED as Record<string,(args?:Record<string,unknown>)=>unknown>
const nodes=[{id:100,parent_id:null,kind:'workspace',name:'Example business',dir:'C:/fixture',rel_path:'Example business',sort:0,color:null,label:'Business',path:null},{id:101,parent_id:100,kind:'project',name:'PageUsher',dir:'C:/fixture/pageusher',rel_path:'Example business/PageUsher',sort:0,color:null,label:'Product',path:'C:/fixture/pageusher'},{id:200,parent_id:null,kind:'workspace',name:'Other business',dir:'C:/other',rel_path:'Other business',sort:1,color:null,label:'Business',path:null},{id:201,parent_id:200,kind:'project',name:'Other product',dir:'C:/other/product',rel_path:'Other business/Other product',sort:0,color:null,label:'Product',path:'C:/other/product'}]
seed.tree_list=()=>nodes
seed.vault_scan=()=>nodes
seed.issue_monitor_get=()=>({raw:'',enabled:false,briefings:false,dispatch_enabled:false,sources:[],dispatches:[],bindings:[],warnings:[]})
seed.visibility_snapshot=()=>({products:[],sessions:[],warnings:[],config_raw:''})
seed.business_list=()=>[{node_id:100,name:'Example business',website:'https://example.test',products:1,services:0,mailboxes:0,directors:0,set_up:true,step:'done',made:true}]
const initial=():Sales=>({revision:0,profile:{product:'',offer:'',audience:'',regions:''},leads:[],research_items:[],session_links:[]})
function read(n:number){return JSON.parse(localStorage.getItem('fixture.sales.'+n)||'null') as Sales|null||initial()}
seed.sales_get=a=>read(Number(a?.node))
seed.sales_save=a=>{const n=Number(a?.node),old=read(n),s=structuredClone(a?.sales) as Sales;if(old.revision!==a?.expected)throw Error('stale');s.revision++;s.leads.forEach(l=>{l.updated_at=new Date().toISOString();if(l.stage==='approved')l.approved_draft=l.draft});localStorage.setItem('fixture.sales.'+n,JSON.stringify(s));return s}
seed.business_observed_sessions=a=>Number(a?.node)===101?[{provider:'Claude',id:'fixture-session',title:'Claude session · fixture',last_seen:'2026-12-31T08:00:00Z',source:'claude --resume fixture-session'}]:[{provider:'Codex',id:'other',title:'Other business session',last_seen:'2026-12-31T08:00:00Z',source:'codex resume other'}]
seed.work_records_list=()=>JSON.parse(localStorage.getItem('fixture.work')||'[]')
seed.sales_prepare=a=>{const n=Number(a?.node),s=read(n),id='local:sales:'+a?.request,w={id,node:n,title:s.profile.product+' – lead research',description:s.profile.audience,acceptance:'Review public evidence',goal:'',source_url:'',status:'queued',revision:2,runs:[{node:n,template:'fixture',workflow:'work-run-fixture'}]};s.revision++;s.research_items.push(id);localStorage.setItem('fixture.sales.'+n,JSON.stringify(s));localStorage.setItem('fixture.work',JSON.stringify([...JSON.parse(localStorage.getItem('fixture.work')||'[]'),w]));return w}
seed.folder_workflow_get=a=>({raw:'fixture-revision',definition:{title:'Research',steps:[{id:'discover',title:'Discover suitable businesses',status:localStorage.getItem('fixture.checkpoint')?'review':'pending',needs:[],target:a?.node}]},path:'fixture',body:''})
seed.folder_workflow_checkpoint=a=>{if(a?.node!==101||a?.workflow!=='work-run-fixture'||a?.step!=='discover'||a?.submit!==true||a?.expected!=='fixture-revision')throw Error('Unexpected checkpoint');localStorage.setItem('fixture.checkpoint',JSON.stringify(a));return seed.folder_workflow_get(a)}
seed.workers_list=()=>[]
seed.schedules_list=()=>JSON.parse(localStorage.getItem('fixture.schedules')||'[]')
seed.schedule_save=a=>{const s={id:1,node_id:a?.nodeId,name:a?.name,kind:a?.kind,enabled:true,next_run:Date.now()+86400000};localStorage.setItem('fixture.schedules',JSON.stringify([s]));return 1}
seed.schedule_enable=a=>{const s=JSON.parse(localStorage.getItem('fixture.schedules')||'[]');s.forEach((x:{enabled:boolean})=>x.enabled=Boolean(a?.on));localStorage.setItem('fixture.schedules',JSON.stringify(s))}
useApp.setState({bottomCollapsed:true})
Object.assign(window,{__app:useApp,__plugins:plugins})
createRoot(document.getElementById('root')!).render(<StrictMode><App/></StrictMode>)
