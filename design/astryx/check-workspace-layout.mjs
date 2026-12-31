import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
const git=(...args)=>execFileSync('git',['-c','safe.directory=C:/code/devdeck',...args],{encoding:'utf8'}).trim()
const allowed=new Set([
 'src/components/CalendarPage.tsx','src/components/CalendarSidebar.tsx','src/components/CommunityView.tsx','src/components/ConnectionsSidebar.tsx','src/components/ConnectionsView.tsx','src/components/Home.tsx','src/components/RepositoryDiscovery.tsx','src/components/RepositoryFiles.tsx','src/components/Today.tsx','src/components/agents/AgentDirectory.tsx','src/components/agents/ReusableTeams.tsx','src/components/agents/workforce.css','src/components/ui/design-system.css','src/components/work/WorkPage.tsx','src/plugins/catalogue.ts'
])
const modified=git('diff','--name-only','450e5f3','--','src','src-tauri').split('\n').filter(Boolean)
assert.deepEqual(modified.filter(p=>!allowed.has(p)),[],'Unexpected scope outside approved Priority 1 files')
assert.equal(git('diff','ae206f64','--','src/App.tsx','src/components/BottomBar.tsx','src/shell/Rail.tsx'),'','Original shell, nav structure and bottom bar must stay unchanged.')
console.log('PASS: original shell and bottom bar unchanged; only approved Priority 1 source files differ.')
