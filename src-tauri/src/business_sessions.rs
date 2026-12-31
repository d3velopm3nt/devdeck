//! Discover bounded session metadata only for a selected project directory.
//! No messages, prompts, tool inputs, credentials or raw logs leave this function.
use crate::db::{self,Db};
use serde::Serialize;
use std::{fs,io::{Read,BufRead,BufReader},path::{Path,PathBuf},time::{SystemTime,Duration}};
#[derive(Clone,Debug,Serialize)]
pub struct Observed {
    pub provider:String, pub id:String, pub title:String, pub last_seen:String, pub source:String,
}
fn scan_files(root:&Path,depth:u8,files:&mut Vec<(SystemTime,PathBuf)>,budget:&mut usize) {
    if depth==0 || *budget==0 {return}
    let Ok(entries)=fs::read_dir(root) else{return};
    for e in entries.flatten() {
        if *budget==0 {break} *budget-=1;
        let Ok(kind)=e.file_type() else{continue}; let p=e.path();
        if kind.is_dir() {scan_files(&p,depth-1,files,budget);}
        else if kind.is_file() && p.extension().is_some_and(|s|s=="jsonl") {
            if let Ok(t)=e.metadata().and_then(|m|m.modified()) {
                if t.elapsed().unwrap_or_default()<Duration::from_secs(45*86400) {files.push((t,p));}
            }
        }
    }
}
fn same_path(a:&Path,b:&Path)->bool {
    match (a.canonicalize(),b.canonicalize()) {
        (Ok(a),Ok(b)) => a==b || a.starts_with(&b),
        _=>false,
    }
}
fn metadata(path:&Path,provider:&str,dir:&Path,mtime:SystemTime)->Option<Observed> {
    let file=fs::File::open(path).ok()?;
    let reader=BufReader::new(file.take(192*1024));
    for line in reader.lines().take(20).map_while(Result::ok) {
        let Ok(v)=serde_json::from_str::<serde_json::Value>(&line) else{continue};
        let (cwd,id)=if provider=="Codex" {
            if v.get("type")?.as_str()? != "session_meta" {continue}
            let p=v.get("payload")?;
            (p.get("cwd")?.as_str()?,p.get("id")?.as_str()?)
        } else {
            let Some(cwd)=v.get("cwd").and_then(|v|v.as_str()) else{continue};
            let Some(id)=v.get("sessionId").and_then(|v|v.as_str()) else{continue};
            (cwd,id)
        };
        if !same_path(Path::new(cwd),dir) {return None}
        if id.len()>80 || !id.chars().all(|c|c.is_ascii_alphanumeric()||c=='-'||c=='_') {return None}
        let last_seen:chrono::DateTime<chrono::Utc>=mtime.into();
        // Never infer lifecycle from inactivity. Give a source command for the
        // user to resume explicitly, not an executable job or process handle.
        let source=if provider=="Codex" {format!("codex resume {id}")} else {format!("claude --resume {id}")};
        return Some(Observed{provider:provider.into(),id:id.into(),title:format!("{provider} session · {}",&id[..id.len().min(8)]),last_seen:last_seen.to_rfc3339(),source});
    }
    None
}
#[tauri::command(async)]
pub fn business_observed_sessions(db:tauri::State<Db>,node:i64)->Result<Vec<Observed>,String>{discover(&db,node)}
pub(crate) fn discover(db:&Db,node:i64)->Result<Vec<Observed>,String>{
    let dir={let c=db.conn();db::node_dir_by_id(&c,node).ok_or("No project folder for this node.")?};
    if !dir.is_dir() {return Err("The selected project folder is unavailable.".into())}
    let home=std::env::var_os("USERPROFILE").or_else(||std::env::var_os("HOME")).map(PathBuf::from).ok_or("User home unavailable.")?;
    let mut out=Vec::new();
    for (provider,root) in [("Claude",home.join(".claude").join("projects")),("Codex",home.join(".codex").join("sessions"))] {
        let mut files=Vec::new();let mut budget=12000;
        scan_files(&root,6,&mut files,&mut budget);files.sort_by(|a,b|b.0.cmp(&a.0));
        for (mtime,path) in files.into_iter().take(800) {
            if let Some(s)=metadata(&path,provider,&dir,mtime) {if !out.iter().any(|x:&Observed|x.id==s.id&&x.provider==s.provider){out.push(s)}}
        }
    }
    out.sort_by(|a,b|b.last_seen.cmp(&a.last_seen));out.truncate(100);Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn scoped_metadata_does_not_return_other_project() {
        let root=std::env::temp_dir().join(format!("devdeck-session-test-{}",SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()));
        let a=root.join("a");let b=root.join("b");fs::create_dir_all(&a).unwrap();fs::create_dir_all(&b).unwrap();
        let log=root.join("test.jsonl");
        fs::write(&log,serde_json::json!({"type":"session_meta","payload":{"cwd":a,"id":"a123","secret":"do not expose"}}).to_string()).unwrap();
        assert!(metadata(&log,"Codex",&b,SystemTime::now()).is_none());
        let s=metadata(&log,"Codex",&a,SystemTime::now()).unwrap();
        assert_eq!(s.id,"a123");assert!(!serde_json::to_string(&s).unwrap().contains("do not expose"));
        let _=fs::remove_file(log);let _=fs::remove_dir(a);let _=fs::remove_dir(b);let _=fs::remove_dir(root);
    }
}
