import {useEffect,useState} from 'react'
import {useApp} from '../../store'
import {usePlugins} from '../../plugins/runtime'
import {subtreeIds} from '../../lib/tree'
import {Icon} from '../../lib/icons'
import {salesApi} from './salesModel'
import * as ipc from '../../lib/ipc'

type Row={id:number;name:string;drafts:number;queued:number}
export function SalesBriefing(){
  const nodes=useApp(s=>s.nodes),scope=useApp(s=>s.spaceScopeId)
  const ready=usePlugins().plugins.some(p=>p.manifest.id==='devdeck.business-workspace'&&p.status==='ready')
  const [rows,setRows]=useState<Row[]>([]),[partial,setPartial]=useState(false)
  useEffect(()=>{let live=true;if(!ready){setRows([]);return}
    const allowed=scope==null?null:new Set(subtreeIds(nodes,scope))
    const products=nodes.filter(n=>(!allowed||allowed.has(n.id))&&(n.kind==='workspace'||n.kind==='project'||n.kind==='solution'||['business','product'].includes(n.label?.toLowerCase()||'')))
    const poll=async()=>{const work=await ipc.workRecordsList().catch(()=>null)
      const results=await Promise.allSettled(products.slice(0,100).map(async n=>{const s=await salesApi.get(n.id);return {id:n.id,name:s.profile.product||n.name,drafts:s.leads.filter(l=>l.stage==='draft').length,queued:work?.filter(w=>w.node===n.id&&s.research_items.includes(w.id)&&w.status!=='completed').length??0}}))
      if(!live)return;setRows(results.flatMap(r=>r.status==='fulfilled'&&(r.value.drafts||r.value.queued)?[r.value]:[]));setPartial(!work||products.length>100||results.some(r=>r.status==='rejected'))
    }
    void poll();const t=window.setInterval(()=>void poll(),60000);return()=>{live=false;clearInterval(t)}
  },[nodes,scope,ready])
  if(!ready||(!rows.length&&!partial))return null
  return <section className="owner-sales-brief"><header><Icon name="focus" size={15}/><h2>Sales attention</h2><button className="btn-ghost" onClick={()=>useApp.getState().setRailView('plugin:devdeck.business-workspace/sales')}>Open sales</button></header>{rows.map(r=><button key={r.id} className="owner-sales-row" onClick={()=>{localStorage.setItem('devdeck.business.product.'+(scope??'all'),String(r.id));useApp.getState().setRailView('plugin:devdeck.business-workspace/sales')}}><span>{r.name}</span><small>{r.drafts} draft{r.drafts===1?'':'s'} to review · {r.queued} open research plan{r.queued===1?'':'s'}</small><Icon name="chevron-right" size={13}/></button>)}{partial&&<p className="owner-sales-partial">Some sales records could not be read. Open Sales to check.</p>}</section>
}
