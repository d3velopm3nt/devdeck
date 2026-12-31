import {lazy} from 'react'
import type {PluginDefinition} from '../sdk'
const Brain=lazy(()=>import('../../components/business/BusinessWorkspace').then(m=>({default:m.BrainPage})))
const Sales=lazy(()=>import('../../components/business/BusinessWorkspace').then(m=>({default:m.SalesPage})))
export const businessWorkspacePlugin:PluginDefinition={
 manifest:{id:'devdeck.business-workspace',name:'Business workspace',description:'Scoped product knowledge, sales pipeline and linked research sessions.',version:'1.0.0',apiVersion:1,runtime:'bundled',capabilities:[]},
 activate({contribute}){contribute({pages:[
 {id:'devdeck.business-workspace/brain',title:'Brain',icon:'note',group:'primary',order:45,component:Brain},
 {id:'devdeck.business-workspace/sales',title:'Sales',icon:'focus',group:'primary',order:25,component:Sales}
 ],commands:[
 {id:'devdeck.business-workspace/open-brain',title:'Open Brain',run:host=>host.openPage('devdeck.business-workspace/brain')},
 {id:'devdeck.business-workspace/open-sales',title:'Open Sales',run:host=>host.openPage('devdeck.business-workspace/sales')}
 ]})}
}